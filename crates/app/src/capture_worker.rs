use exile_core::{
    detect::{CaptureContext, CaptureMethod, Image, find, find_in, search_region},
    geometry::PhysicalRect,
    state::store::utc_civil,
};
use exile_platform::{
    Hwnd,
    capture::{Capturer, hdr_active},
    game,
};
use std::{
    borrow::Cow,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::SystemTime,
};

pub struct DetectTarget {
    pub list_id: String,
    pub rect: PhysicalRect,
    pub template: Arc<Image>,
}
impl DetectTarget {
    fn rune_rect(&self, size: (u32, u32)) -> Option<(PhysicalRect, bool)> {
        use exile_core::rune_ninja::{
            RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID, RuneshapeGeometry,
        };
        let controller = match self.list_id.as_str() {
            RUNESHAPING_ID => false,
            RUNESHAPING_CONTROLLER_ID => true,
            _ => return None,
        };
        Some((
            RuneshapeGeometry::capture_rect(size, controller),
            controller,
        ))
    }
}
#[derive(Debug)]
pub struct RuneCapture {
    pub image: Image,
    pub controller_mode: bool,
}
pub enum CaptureJob {
    Detect {
        targets: Vec<DetectTarget>,
        client_size: (u32, u32),
        tolerance: u8,
        save_failed: Option<PathBuf>,
    },
    FullClient,
}
#[derive(Debug)]
pub enum CaptureResult {
    Detected { list_id: String },
    NoMatch,
    RuneNinja(RuneCapture),
    FullClient(Image),
    Error(String),
}

const WORKER_STOPPED: &str = "화면 캡처 작업자가 멈췄습니다";

pub trait CaptureSource: 'static {
    fn capture(&mut self, region: PhysicalRect) -> Result<Image, String>;
    fn client_size(&mut self) -> Result<(u32, u32), String>;
}

/// `start_with`의 팩터리에서만 생성한다. WGC 객체를 스레드 사이로 옮기지 않는다.
pub struct WgcSource {
    hwnd: Hwnd,
    capturer: Option<Capturer>,
}
impl WgcSource {
    pub fn new(hwnd: Hwnd) -> Self {
        Self {
            hwnd,
            capturer: None,
        }
    }
}
impl CaptureSource for WgcSource {
    fn capture(&mut self, region: PhysicalRect) -> Result<Image, String> {
        if self.capturer.is_none() {
            self.capturer = Some(Capturer::new().map_err(|error| error.to_string())?);
        }
        let result = self.capturer.as_mut().unwrap().capture(self.hwnd, region);
        if result.as_ref().is_err_and(|error| error.is_device_lost()) {
            self.capturer = None;
        }
        result.map_err(|error| error.to_string())
    }
    fn client_size(&mut self) -> Result<(u32, u32), String> {
        game::client_rect(self.hwnd)
            .map(|rect| (rect.width, rect.height))
            .map_err(|error| error.to_string())
    }
}

pub fn current_context(
    method: CaptureMethod,
    hwnd: Hwnd,
    client_size: (u32, u32),
    scale: f32,
) -> Result<CaptureContext, String> {
    Ok(CaptureContext {
        method,
        hdr: hdr_active(hwnd).map_err(|error| error.to_string())?,
        client_size,
        scale,
    })
}

pub struct CaptureWorker {
    queue: async_channel::Sender<(u64, CaptureJob)>,
    done: async_channel::Sender<(u64, CaptureResult)>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl CaptureWorker {
    pub fn start_with<S: CaptureSource>(
        factory: impl FnOnce() -> S + Send + 'static,
    ) -> (Self, async_channel::Receiver<(u64, CaptureResult)>) {
        let (queue, requests) = async_channel::unbounded();
        let (done, results) = async_channel::unbounded();
        let worker_done = done.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let worker = thread::spawn(move || {
            struct Pending<'a> {
                in_flight: Option<u64>,
                rx: &'a async_channel::Receiver<(u64, CaptureJob)>,
                done: &'a async_channel::Sender<(u64, CaptureResult)>,
            }
            impl Drop for Pending<'_> {
                fn drop(&mut self) {
                    if !thread::panicking() {
                        return;
                    }
                    self.rx.close();
                    let fail = |id| {
                        let _ = self
                            .done
                            .try_send((id, CaptureResult::Error(WORKER_STOPPED.into())));
                    };
                    if let Some(id) = self.in_flight {
                        fail(id);
                    }
                    while let Ok((id, _)) = self.rx.try_recv() {
                        fail(id);
                    }
                }
            }
            let mut pending = Pending {
                in_flight: None,
                rx: &requests,
                done: &worker_done,
            };
            let mut source = factory();
            while let Ok((id, job)) = requests.recv_blocking() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                pending.in_flight = Some(id);
                let result = perform(&mut source, job, &stop);
                pending.in_flight = None;
                let Some(result) = result else {
                    break;
                };
                if worker_done.send_blocking((id, result)).is_err() {
                    break;
                }
            }
        });
        (
            Self {
                queue,
                done,
                stopping,
                worker: Some(worker),
            },
            results,
        )
    }
    pub fn submit(&self, id: u64, job: CaptureJob) {
        if self.queue.try_send((id, job)).is_err() {
            let _ = self
                .done
                .try_send((id, CaptureResult::Error(WORKER_STOPPED.into())));
        }
    }
    /// 종료를 요청한다. 작업자 스레드는 `stop`에서 합류한다.
    pub fn request_stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.queue.close();
    }
    /// 전경 작업에서는 background_executor로 옮겨 호출한다.
    pub fn stop(self) {}
}
impl Drop for CaptureWorker {
    fn drop(&mut self) {
        self.request_stop();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            log::error!("캡처 작업자 패닉");
        }
    }
}
fn perform(
    source: &mut impl CaptureSource,
    job: CaptureJob,
    stop: &AtomicBool,
) -> Option<CaptureResult> {
    match job {
        CaptureJob::FullClient => {
            let result = source.client_size().and_then(|(width, height)| {
                source.capture(PhysicalRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                })
            });
            Some(match result {
                Ok(image) => CaptureResult::FullClient(image),
                Err(error) => CaptureResult::Error(error),
            })
        }
        CaptureJob::Detect {
            mut targets,
            client_size,
            tolerance,
            save_failed,
        } => {
            targets.retain_mut(|target| {
                target.rect = search_region(target.rect, client_size);
                target.rect.width != 0 && target.rect.height != 0
            });
            let Some(bounds) = targets
                .iter()
                .flat_map(|t| {
                    std::iter::once(t.rect).chain(t.rune_rect(client_size).map(|(rect, _)| rect))
                })
                .reduce(covering_rect)
            else {
                return Some(CaptureResult::NoMatch);
            };
            if stop.load(Ordering::Acquire) {
                return None;
            }
            let result = source.capture(bounds);
            if stop.load(Ordering::Acquire) {
                return None;
            }
            let frame = match result {
                Ok(image) => image,
                Err(error) => return Some(CaptureResult::Error(error)),
            };

            let mut failed = Vec::new();
            for target in targets {
                if stop.load(Ordering::Acquire) {
                    return None;
                }
                let local = (target.rect != bounds).then_some(PhysicalRect {
                    x: target.rect.x - bounds.x,
                    y: target.rect.y - bounds.y,
                    ..target.rect
                });
                let found = if let Some(local) = local {
                    match find_in(&target.template, &frame, local, tolerance) {
                        Ok(found) => found,
                        Err(error) => return Some(CaptureResult::Error(error.to_string())),
                    }
                } else {
                    find(&target.template, &frame, tolerance)
                };
                if found.is_some() {
                    if let Some((rect, controller_mode)) = target.rune_rect(client_size) {
                        return Some(
                            match frame.crop(PhysicalRect {
                                x: rect.x - bounds.x,
                                y: rect.y - bounds.y,
                                ..rect
                            }) {
                                Ok(image) => CaptureResult::RuneNinja(RuneCapture {
                                    image,
                                    controller_mode,
                                }),
                                Err(error) => CaptureResult::Error(error.to_string()),
                            },
                        );
                    }
                    return Some(CaptureResult::Detected {
                        list_id: target.list_id,
                    });
                }
                if save_failed.is_some() && frame.width > 0 && frame.height > 0 {
                    failed.push((target.list_id, local));
                }
            }
            if let Some(dir) = save_failed {
                let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
                for (id, local) in failed {
                    if stop.load(Ordering::Acquire) {
                        return None;
                    }
                    let image = if let Some(local) = local {
                        match frame.crop(local) {
                            Ok(crop) => Cow::Owned(crop),
                            Err(error) => return Some(CaptureResult::Error(error.to_string())),
                        }
                    } else {
                        Cow::Borrowed(&frame)
                    };
                    let path =
                        dir.join(format!("{y:04}{m:02}{d:02}-{h:02}{min:02}{s:02}-{id}.png"));
                    let result = std::fs::create_dir_all(&dir).and_then(|()| {
                        std::fs::write(&path, crate::calibration_store::png_bytes(&image))
                    });
                    if let Err(error) = result {
                        log::warn!(
                            "{}",
                            crate::calibration_store::png_io_failure("실패 캡처 PNG 저장", &error)
                        );
                    }
                }
            }
            Some(CaptureResult::NoMatch)
        }
    }
}

fn covering_rect(a: PhysicalRect, b: PhysicalRect) -> PhysicalRect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = (a.x as u32 + a.width).max(b.x as u32 + b.width);
    let bottom = (a.y as u32 + a.height).max(b.y as u32 + b.height);
    PhysicalRect {
        x,
        y,
        width: right - x as u32,
        height: bottom - y as u32,
    }
}

#[cfg(test)]
mod bench;

#[test]
fn detect_crops_runeshaping_from_one_frame() {
    use exile_core::rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID, RuneshapeGeometry};
    struct Source {
        calls: usize,
        frame: Image,
    }
    impl CaptureSource for Source {
        fn client_size(&mut self) -> Result<(u32, u32), String> {
            unreachable!()
        }
        fn capture(&mut self, rect: PhysicalRect) -> Result<Image, String> {
            self.calls += 1;
            self.frame.crop(rect).map_err(|e| e.to_string())
        }
    }
    let size = (640, 360);
    for (controller, id) in [(false, RUNESHAPING_ID), (true, RUNESHAPING_CONTROLLER_ID)] {
        let mut source = Source {
            calls: 0,
            frame: Image::new(
                640,
                360,
                (0..640 * 360).flat_map(|i: u32| i.to_le_bytes()).collect(),
            )
            .unwrap(),
        };
        let rect = PhysicalRect {
            x: 400,
            y: 50,
            width: 12,
            height: 10,
        };
        let targets = vec![
            DetectTarget {
                list_id: "miss".into(),
                rect,
                template: Arc::new(Image::new(12, 10, vec![255; 480]).unwrap()),
            },
            DetectTarget {
                list_id: id.into(),
                rect,
                template: Arc::new(source.frame.crop(rect).unwrap()),
            },
        ];
        let result = perform(
            &mut source,
            CaptureJob::Detect {
                targets,
                client_size: size,
                tolerance: 0,
                save_failed: None,
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(source.calls, 1);
        let expected = source
            .frame
            .crop(RuneshapeGeometry::capture_rect(size, controller))
            .unwrap();
        let CaptureResult::RuneNinja(capture) = result else {
            panic!("missing OCR crop")
        };
        assert_eq!(capture.controller_mode, controller);
        assert_eq!(capture.image, expected);
    }
}
