use crate::startup_messages::LogDetail as _;
use exile_core::{
    detect::{CaptureContext, CaptureMethod, Image, find, find_in, search_region},
    geometry::PhysicalRect,
    state::store::utc_civil,
};
use exile_platform::{
    Hwnd, WgcTiming,
    capture::{Capturer, hdr_active},
    game,
};
use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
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

impl CaptureJob {
    pub(crate) fn detect(
        targets: Vec<DetectTarget>,
        client_size: (u32, u32),
        tolerance: u32,
        save_failed: Option<PathBuf>,
    ) -> Self {
        Self::Detect {
            targets,
            client_size,
            tolerance: u8::try_from(tolerance).unwrap_or(u8::MAX),
            save_failed,
        }
    }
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
    fn capture_with_timing(
        &mut self,
        region: PhysicalRect,
        _timing: Option<&mut WgcTiming>,
    ) -> Result<Image, String> {
        self.capture(region)
    }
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
        self.capture_with_timing(region, None)
    }
    fn capture_with_timing(
        &mut self,
        region: PhysicalRect,
        timing: Option<&mut WgcTiming>,
    ) -> Result<Image, String> {
        if self.capturer.is_none() {
            self.capturer = Some(Capturer::new().map_err(|error| error.to_string())?);
        }
        let result = self
            .capturer
            .as_mut()
            .unwrap()
            .capture_with_timing(self.hwnd, region, timing);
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

struct Request {
    id: u64,
    job: CaptureJob,
    pressed_at: Option<u32>,
}

#[derive(Default)]
struct OmniTiming {
    capture: Option<Duration>,
    wgc: WgcTiming,
    search: Option<Duration>,
}

impl OmniTiming {
    fn report(&self, status: &str, key_to_result_ms: u32) {
        let us =
            |d: Option<Duration>| d.map_or_else(|| "na".to_owned(), |d| d.as_micros().to_string());
        log::trace!(target: "exile_perf::omni",
            "status={status} key_to_result_ms={key_to_result_ms} capture_us={} frame_select_us={} read_region_us={} search_us={}",
            us(self.capture), us(self.wgc.frame_select), us(self.wgc.read_region), us(self.search));
    }
}

pub struct CaptureWorker {
    queue: async_channel::Sender<Request>,
    done: async_channel::Sender<(u64, CaptureResult)>,
    worker: Option<JoinHandle<()>>,
}
impl CaptureWorker {
    pub fn start_with<S: CaptureSource>(
        factory: impl FnOnce() -> S + Send + 'static,
    ) -> (Self, async_channel::Receiver<(u64, CaptureResult)>) {
        let (queue, requests) = async_channel::unbounded();
        let (done, results) = async_channel::unbounded();
        let worker_done = done.clone();
        let worker = thread::spawn(move || {
            struct Pending<'a> {
                in_flight: Option<u64>,
                rx: &'a async_channel::Receiver<Request>,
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
                    while let Ok(request) = self.rx.try_recv() {
                        fail(request.id);
                    }
                }
            }
            let mut pending = Pending {
                in_flight: None,
                rx: &requests,
                done: &worker_done,
            };
            let mut source = factory();
            while let Ok(Request {
                id,
                job,
                pressed_at,
            }) = requests.recv_blocking()
            {
                if worker_done.is_closed() {
                    break;
                }
                pending.in_flight = Some(id);
                let mut timing = pressed_at
                    .filter(|_| {
                        matches!(&job, CaptureJob::Detect { .. })
                            && log::log_enabled!(target: "exile_perf::omni", log::Level::Trace)
                    })
                    .map(|at| (at, OmniTiming::default()));
                let result = perform(
                    &mut source,
                    job,
                    || worker_done.is_closed(),
                    timing.as_mut().map(|(_, t)| t),
                );
                pending.in_flight = None;
                let sample = timing.map(|(at, timing)| {
                    (
                        timing,
                        exile_core::input::elapsed_ticks(at, exile_platform::hook::tick_ms()),
                    )
                });
                let (sent, status) = match result {
                    Some(result) => {
                        let status = if sample.is_some() {
                            match &result {
                                CaptureResult::Detected { .. } | CaptureResult::RuneNinja(_) => {
                                    Some("match")
                                }
                                CaptureResult::NoMatch => Some("no_match"),
                                CaptureResult::Error(_) => Some("error"),
                                CaptureResult::FullClient(_) => None,
                            }
                        } else {
                            None
                        };
                        match worker_done.send_blocking((id, result)) {
                            Ok(()) => (true, status),
                            Err(_) => (false, Some("receiver_closed")),
                        }
                    }
                    None => (false, Some("cancelled")),
                };
                if let Some(((timing, ms), status)) = sample.zip(status) {
                    timing.report(status, ms);
                }
                if !sent {
                    break;
                }
            }
        });
        (
            Self {
                queue,
                done,
                worker: Some(worker),
            },
            results,
        )
    }
    pub fn submit(&self, id: u64, job: CaptureJob) {
        self.submit_with_omni_press(id, job, None);
    }
    pub(crate) fn submit_with_omni_press(&self, id: u64, job: CaptureJob, pressed_at: Option<u32>) {
        if self
            .queue
            .try_send(Request {
                id,
                job,
                pressed_at,
            })
            .is_err()
        {
            let _ = self
                .done
                .try_send((id, CaptureResult::Error(WORKER_STOPPED.into())));
        }
    }
    /// 새 결과 전송과 요청 접수를 닫는다. 진행 중인 OS 호출은 `stop`에서 기다린다.
    pub fn request_stop(&self) {
        self.done.close();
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
    stopped: impl Fn() -> bool,
    mut timing: Option<&mut OmniTiming>,
) -> Option<CaptureResult> {
    match job {
        CaptureJob::FullClient => {
            let (width, height) = match source.client_size() {
                Ok(size) => size,
                Err(error) => return Some(CaptureResult::Error(error)),
            };
            if stopped() {
                return None;
            }
            let region = PhysicalRect {
                x: 0,
                y: 0,
                width,
                height,
            };
            Some(match source.capture(region) {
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
            if stopped() {
                return None;
            }
            let capturing = timing.as_ref().map(|_| Instant::now());
            let result =
                source.capture_with_timing(bounds, timing.as_deref_mut().map(|t| &mut t.wgc));
            if let Some((timing, start)) = timing.as_deref_mut().zip(capturing) {
                timing.capture = Some(start.elapsed());
            }
            if stopped() {
                return None;
            }
            let frame = match result {
                Ok(image) => image,
                Err(error) => return Some(CaptureResult::Error(error)),
            };

            let mut failed = Vec::new();
            for target in targets {
                if stopped() {
                    return None;
                }
                let local = (target.rect != bounds).then_some(PhysicalRect {
                    x: target.rect.x - bounds.x,
                    y: target.rect.y - bounds.y,
                    ..target.rect
                });
                let searching = timing.as_ref().map(|_| Instant::now());
                let found = if let Some(local) = local {
                    find_in(&target.template, &frame, local, tolerance)
                } else {
                    Ok(find(&target.template, &frame, tolerance))
                };
                if let Some((timing, start)) = timing.as_deref_mut().zip(searching) {
                    *timing.search.get_or_insert(Duration::ZERO) += start.elapsed();
                }
                let found = match found {
                    Ok(found) => found,
                    Err(error) => return Some(CaptureResult::Error(error.to_string())),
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
                    if stopped() {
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
                    let namespace = if id.starts_with("builtin:") {
                        "builtin-"
                    } else {
                        ""
                    };
                    let id = crate::calibration_store::calibration_png_id(&id);
                    let stamp = format!("{namespace}{y:04}{m:02}{d:02}-{h:02}{min:02}{s:02}");
                    if let Err(error) = save_failed_capture(&dir, &stamp, &id, &image) {
                        log::warn!("실패 캡처 PNG 저장 실패: {}", error.log_detail());
                    }
                }
            }
            Some(CaptureResult::NoMatch)
        }
    }
}

fn save_failed_capture(dir: &Path, stamp: &str, id: &str, image: &Image) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut path = dir.join(format!("{stamp}-{id}.png"));
    let mut suffix = 0;
    loop {
        match File::create_new(&path) {
            Ok(mut file) => return file.write_all(&crate::calibration_store::png_bytes(image)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                // 번호는 시각에 붙여 'vendor-1' 같은 다른 목록의 이름을 보존한다.
                suffix += 1;
                path = dir.join(format!("{stamp}.{suffix}-{id}.png"));
            }
            Err(error) => return Err(error),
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
fn detection_clamps_tolerance_and_keeps_failure_output_optional() {
    for (input, expected, directory) in [
        (0, 0, None),
        (15, 15, Some(PathBuf::from("failed-captures"))),
        (255, 255, None),
        (256, 255, Some(PathBuf::from("failed-captures"))),
        (u32::MAX, 255, None),
    ] {
        let CaptureJob::Detect {
            tolerance,
            save_failed,
            client_size,
            ..
        } = CaptureJob::detect(Vec::new(), (640, 360), input, directory.clone())
        else {
            panic!()
        };
        assert_eq!(tolerance, expected);
        assert_eq!(save_failed, directory);
        assert_eq!(client_size, (640, 360));
    }
}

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
            || false,
            None,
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

#[cfg(test)]
mod timing_tests;
