use exile_core::{
    detect::{CaptureContext, CaptureMethod, Image, find, search_region},
    geometry::PhysicalRect,
    state::store::utc_civil,
};
use exile_platform::{
    Hwnd,
    capture::{Capturer, hdr_active},
    game,
};
use std::{
    collections::HashMap,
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
            targets,
            client_size,
            tolerance,
            save_failed,
        } => {
            let regions: Vec<PhysicalRect> = targets
                .iter()
                .map(|target| search_region(target.rect, client_size))
                .collect();
            let mut remaining: HashMap<(i32, i32, u32, u32), usize> = HashMap::new();
            for &region in &regions {
                if region.width > 0 && region.height > 0 {
                    *remaining
                        .entry((region.x, region.y, region.width, region.height))
                        .or_insert(0) += 1;
                }
            }
            let mut captured: HashMap<(i32, i32, u32, u32), Image> = HashMap::new();
            let mut failed = Vec::new();
            for (target, region) in targets.into_iter().zip(regions) {
                if stop.load(Ordering::Acquire) {
                    return None;
                }
                if region.width == 0 || region.height == 0 {
                    continue;
                }
                let key = (region.x, region.y, region.width, region.height);
                let uses_left = remaining.get_mut(&key).map(|n| {
                    *n -= 1;
                    *n
                });
                let image = if let Some(cached) = captured.remove(&key) {
                    cached
                } else {
                    let result = source.capture(region);
                    if stop.load(Ordering::Acquire) {
                        return None;
                    }
                    match result {
                        Ok(image) => image,
                        Err(error) => return Some(CaptureResult::Error(error)),
                    }
                };
                if find(&target.template, &image, tolerance).is_some() {
                    return Some(CaptureResult::Detected {
                        list_id: target.list_id,
                    });
                }
                let keep_cached = uses_left.unwrap_or(0) > 0;
                if save_failed.is_some() && image.width > 0 && image.height > 0 {
                    if keep_cached {
                        failed.push((target.list_id, image.clone()));
                        captured.insert(key, image);
                    } else {
                        failed.push((target.list_id, image));
                    }
                } else if keep_cached {
                    captured.insert(key, image);
                }
            }
            if let Some(dir) = save_failed {
                let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
                for (id, image) in failed {
                    if stop.load(Ordering::Acquire) {
                        return None;
                    }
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
