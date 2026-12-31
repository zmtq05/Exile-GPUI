use exile_app::{
    capture_worker::{CaptureJob, CaptureResult, CaptureSource, CaptureWorker, DetectTarget},
    omni::{self, MenuEffect, MenuState},
};
use exile_core::{
    detect::{DetectError, Image},
    geometry::PhysicalRect,
    search_strings::SearchStrings,
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

fn start(
    source: impl CaptureSource + Send,
) -> (CaptureWorker, async_channel::Receiver<(u64, CaptureResult)>) {
    CaptureWorker::start_with(move || source)
}

fn image(value: u8, width: u32, height: u32) -> Image {
    Image::new(
        width,
        height,
        [value, value, value, 255].repeat((width * height) as usize),
    )
    .unwrap()
}
struct Fake {
    images: VecDeque<Result<Image, String>>,
    regions: Arc<Mutex<Vec<PhysicalRect>>>,
    size: Result<(u32, u32), String>,
    on_size: Option<Box<dyn FnOnce() + Send>>,
    on_capture: Option<Box<dyn FnOnce() + Send>>,
}
impl CaptureSource for Fake {
    fn capture(&mut self, region: PhysicalRect) -> Result<Image, String> {
        self.regions.lock().unwrap().push(region);
        if let Some(pause) = self.on_capture.take() {
            pause();
        }
        self.images.pop_front().expect("요청한 이미지")
    }
    fn client_size(&mut self) -> Result<(u32, u32), String> {
        if let Some(pause) = self.on_size.take() {
            pause();
        }
        self.size.clone()
    }
}
fn fake(images: Vec<Result<Image, String>>) -> Fake {
    Fake {
        images: images.into(),
        regions: Arc::default(),
        size: Ok((32, 24)),
        on_size: None,
        on_capture: None,
    }
}
fn target(id: &str, value: u8) -> DetectTarget {
    DetectTarget {
        list_id: id.into(),
        rect: PhysicalRect {
            x: 10,
            y: 10,
            width: 1,
            height: 1,
        },
        template: Arc::new(image(value, 1, 1)),
    }
}
fn detect(targets: Vec<DetectTarget>, save_failed: Option<PathBuf>) -> CaptureJob {
    CaptureJob::Detect {
        targets,
        client_size: (32, 24),
        tolerance: 0,
        save_failed,
    }
}
fn receive_channel(
    rx: async_channel::Receiver<(u64, CaptureResult)>,
) -> mpsc::Receiver<(u64, CaptureResult)> {
    let (tx, done) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(result) = rx.recv_blocking() {
            if tx.send(result).is_err() {
                break;
            }
        }
    });
    done
}
fn receive(rx: &mpsc::Receiver<(u64, CaptureResult)>) -> (u64, CaptureResult) {
    rx.recv_timeout(Duration::from_secs(10))
        .expect("캡처 결과 시간 제한")
}

#[test]
fn capture_worker_reports_in_flight_queued_and_late_requests_after_panic() {
    struct Panics {
        entered: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }
    impl CaptureSource for Panics {
        fn capture(&mut self, _: PhysicalRect) -> Result<Image, String> {
            self.entered.send(()).unwrap();
            self.release.recv_timeout(Duration::from_secs(10)).unwrap();
            panic!("시험 캡처 패닉");
        }

        fn client_size(&mut self) -> Result<(u32, u32), String> {
            Ok((32, 24))
        }
    }

    let (entered, capture) = mpsc::channel();
    let (allow_panic, release) = mpsc::channel();
    let (worker, rx) = start(Panics { entered, release });
    let rx = receive_channel(rx);
    worker.submit(1, CaptureJob::FullClient);
    capture.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit(2, CaptureJob::FullClient);
    allow_panic.send(()).unwrap();
    let expect_error = |expected_id| {
        let (id, result) = receive(&rx);
        assert_eq!(id, expected_id);
        assert!(
            matches!(result, CaptureResult::Error(error) if error == "화면 캡처 작업자가 멈췄습니다")
        );
    };
    expect_error(1);
    expect_error(2);
    worker.submit(3, CaptureJob::FullClient);
    expect_error(3);
    drop(worker);
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(10)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}
#[test]
fn first_matching_list_wins() {
    let source = fake(vec![Ok(image(7, 17, 17)), Ok(image(7, 17, 17))]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    worker.submit(
        1,
        detect(vec![target("first", 7), target("second", 7)], None),
    );
    assert!(matches!(receive(&rx), (1, CaptureResult::Detected { list_id }) if list_id == "first"));
    worker.stop();
    assert_eq!(
        *regions.lock().unwrap(),
        vec![PhysicalRect {
            x: 2,
            y: 2,
            width: 17,
            height: 17
        }]
    );
}
#[test]
fn identical_regions_reuse_one_capture_within_a_detect_job() {
    let source = fake(vec![Ok(image(8, 17, 17))]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    worker.submit(
        1,
        detect(vec![target("first", 7), target("second", 8)], None),
    );
    assert!(
        matches!(receive(&rx), (1, CaptureResult::Detected { list_id }) if list_id == "second")
    );
    worker.stop();
    assert_eq!(regions.lock().unwrap().len(), 1);
}
#[test]
fn disjoint_regions_share_one_capture_and_match_only_their_own_pixels() {
    let mut second_only = image(8, 30, 22);
    let end = second_only.bgra.len();
    second_only.bgra[end - 4..].copy_from_slice(&[7, 7, 7, 255]);
    let source = fake(vec![
        Ok(second_only),
        Ok(image(7, 30, 22)),
        Ok(image(8, 30, 22)),
    ]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    let job = || {
        let mut second = target("second", 7);
        second.rect.x = 29;
        second.rect.y = 22;
        detect(vec![target("first", 7), second], None)
    };

    worker.submit(1, job());
    assert!(
        matches!(receive(&rx), (1, CaptureResult::Detected { list_id }) if list_id == "second")
    );
    worker.submit(2, job());
    assert!(matches!(receive(&rx), (2, CaptureResult::Detected { list_id }) if list_id == "first"));
    worker.submit(3, job());
    assert!(matches!(receive(&rx), (3, CaptureResult::NoMatch)));
    worker.stop();
    let bounds = PhysicalRect {
        x: 2,
        y: 2,
        width: 30,
        height: 22,
    };
    assert_eq!(*regions.lock().unwrap(), vec![bounds; 3]);
}

#[test]
fn overlapping_regions_clipped_at_client_corner_keep_bounds_and_priority() {
    // 32×24 클라이언트에서 첫 영역은 [2, 19)×[2, 19), 둘째는 [17, 32)×[14, 24).
    let bounds = PhysicalRect {
        x: 2,
        y: 2,
        width: 30,
        height: 22,
    };
    for (x, y, expected) in [
        (19, 18, Some("second")), // 첫 영역 바로 바깥
        (18, 18, Some("first")),  // 두 영역이 겹치는 곳
        (31, 23, Some("second")), // 클라이언트 마지막 픽셀
        (31, 2, None),            // 캡처 범위 안이지만 두 영역 모두 바깥
    ] {
        let mut frame = image(8, bounds.width, bounds.height);
        let pixel = (y - bounds.y) as usize * bounds.width as usize + (x - bounds.x) as usize;
        frame.bgra[pixel * 4..][..3].fill(7);
        let source = fake(vec![Ok(frame)]);
        let regions = source.regions.clone();
        let (worker, rx) = start(source);
        let rx = receive_channel(rx);
        let mut second = target("second", 7);
        second.rect.x = 25;
        second.rect.y = 22;
        worker.submit(1, detect(vec![target("first", 7), second], None));
        let actual = match receive(&rx) {
            (1, CaptureResult::Detected { list_id }) => Some(list_id),
            (1, CaptureResult::NoMatch) => None,
            other => panic!("({x}, {y}) 예상 밖의 응답: {other:?}"),
        };
        worker.stop();
        assert_eq!(actual.as_deref(), expected, "({x}, {y})");
        assert_eq!(*regions.lock().unwrap(), vec![bounds], "({x}, {y})");
    }
}

#[test]
fn empty_and_offscreen_targets_do_not_capture() {
    let source = fake(vec![]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    let mut outside = target("outside", 7);
    outside.rect.x = 100;
    worker.submit(1, detect(vec![], None));
    worker.submit(2, detect(vec![outside], None));
    assert!(matches!(receive(&rx), (1, CaptureResult::NoMatch)));
    assert!(matches!(receive(&rx), (2, CaptureResult::NoMatch)));
    worker.stop();
    assert!(regions.lock().unwrap().is_empty());
}

#[test]
fn no_match_returns_no_match() {
    let (worker, rx) = start(fake(vec![Ok(image(8, 17, 17))]));
    let rx = receive_channel(rx);
    worker.submit(2, detect(vec![target("vendor", 7)], None));
    assert!(matches!(receive(&rx), (2, CaptureResult::NoMatch)));
    worker.stop();
}
#[test]
fn capture_error_reports_once_and_menu_stays_closed() {
    let (worker, rx) = start(fake(vec![Err("게임 연결 종료".into())]));
    let rx = receive_channel(rx);
    let mut menu = MenuState::default();
    let context = exile_core::detect::CaptureContext {
        method: exile_core::detect::CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (32, 24),
        scale: 1.0,
    };
    let data = SearchStrings::parse(
        std::path::Path::new("search_strings.toml"),
        "[[list]]\nid='first'\nname='first'\n[[list]]\nid='second'\nname='second'",
    )
    .unwrap();
    let templates = omni::TemplateCache(
        ["first", "second"]
            .into_iter()
            .map(|id| {
                let t = target(id, 7);
                (
                    id.into(),
                    vec![Ok(exile_app::calibration_store::Template {
                        entry: exile_core::detect::CalibrationEntry {
                            id: id.into(),
                            rect: t.rect.into(),
                            context: context.clone(),
                            saved_at: String::new(),
                        },
                        image: t.template,
                    })],
                )
            })
            .collect(),
    );
    let id = menu.begin_omni(
        0,
        exile_core::input::OmniProfile::Immediate,
        0,
        omni::Fallback::Search,
        None,
        Default::default(),
    );
    let targets = menu
        .prepare_detection(Ok(context.clone()), &data, &templates)
        .unwrap();
    assert_eq!(
        targets
            .iter()
            .map(|target| target.list_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    worker.submit(id, detect(targets, None));
    let (reply, result) = receive(&rx);
    assert_eq!(reply, id);
    assert!(menu.complete_capture(reply, 0, result));
    assert!(!menu.complete_capture(reply, 0, CaptureResult::NoMatch));
    assert!(menu.omni_copy(id, 0, None));
    let effect = menu.omni_effect(
        omni::OmniContext::new(&Default::default()),
        0,
        |_| unreachable!(),
        &data,
        || Ok(context),
        &templates,
    );
    assert!(
        matches!(effect, MenuEffect::Notice(notice) if notice.text == "게임 화면을 캡처하지 못했습니다. 게임 창을 활성화하고 다시 시도하세요")
    );
    assert!(menu.open.is_none());
    worker.stop();
    assert!(rx.recv_timeout(Duration::from_secs(10)).is_err());
}
#[test]
fn failed_capture_saved_only_when_enabled() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("failed_captures");
    assert!(!dir.exists());
    let (worker, rx) = start(fake(vec![Ok(image(8, 17, 17)), Ok(image(9, 17, 17))]));
    let rx = receive_channel(rx);
    worker.submit(1, detect(vec![target("vendor", 7)], None));
    assert!(matches!(receive(&rx), (1, CaptureResult::NoMatch)));
    assert!(!dir.exists());
    worker.submit(2, detect(vec![target("vendor", 7)], Some(dir.clone())));
    assert!(matches!(receive(&rx), (2, CaptureResult::NoMatch)));
    worker.stop();
    let files = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_str().unwrap();
    assert_eq!(name.len(), "20261117-123456-vendor.png".len());
    assert!(name.ends_with("-vendor.png"));
    let saved = image::open(&files[0]).unwrap().to_rgba8();
    assert_eq!(saved.dimensions(), (17, 17));
    assert_eq!(saved.get_pixel(0, 0).0, [9, 9, 9, 255]);
}
#[test]
fn results_carry_request_id_in_order() {
    let (worker, rx) = start(fake(vec![Ok(image(7, 17, 17)), Ok(image(8, 17, 17))]));
    let rx = receive_channel(rx);
    worker.submit(19, detect(vec![target("first", 7)], None));
    worker.submit(4, detect(vec![target("second", 8)], None));
    assert!(
        matches!(receive(&rx), (19, CaptureResult::Detected { list_id }) if list_id == "first")
    );
    assert!(
        matches!(receive(&rx), (4, CaptureResult::Detected { list_id }) if list_id == "second")
    );
    worker.stop();
}
#[test]
fn full_client_captures_source_size_once() {
    let source = fake(vec![Ok(image(5, 32, 24))]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    worker.submit(3, CaptureJob::FullClient);
    assert!(
        matches!(receive(&rx), (3, CaptureResult::FullClient(image)) if image.width == 32 && image.height == 24)
    );
    worker.stop();
    assert_eq!(
        *regions.lock().unwrap(),
        vec![PhysicalRect {
            x: 0,
            y: 0,
            width: 32,
            height: 24
        }]
    );
}
#[test]
fn full_client_size_error_does_not_capture() {
    let mut source = fake(vec![]);
    source.size = Err("크기 조회 실패".into());
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    worker.submit(5, CaptureJob::FullClient);
    assert!(matches!(receive(&rx), (5, CaptureResult::Error(error)) if error == "크기 조회 실패"));
    worker.stop();
    assert!(regions.lock().unwrap().is_empty());
}

#[test]
fn full_client_shutdown_during_size_skips_capture() {
    check_full_client_shutdown(true);
}

#[test]
fn full_client_shutdown_during_capture_discards_result() {
    check_full_client_shutdown(false);
}

fn check_full_client_shutdown(during_size: bool) {
    let (entered, ready) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let pause = Box::new(move || {
        entered.send(()).unwrap();
        resume.recv().unwrap();
    });
    let mut source = fake(vec![Ok(image(5, 32, 24))]);
    if during_size {
        source.on_size = Some(pause);
    } else {
        source.on_capture = Some(pause);
    }
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    worker.submit(1, CaptureJob::FullClient);
    if let Err(error) = ready.recv_timeout(Duration::from_secs(10)) {
        drop(release);
        panic!("캡처 작업이 중단 지점에 도달하지 못했습니다: {error}");
    }
    worker.request_stop();
    release.send(()).unwrap();
    worker.stop();

    assert_eq!(regions.lock().unwrap().len(), usize::from(!during_size));
    assert!(matches!(
        rx.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
}

#[test]
fn factory_keeps_non_send_source_on_one_worker_thread() {
    struct Local {
        origin: std::thread::ThreadId,
        _local: std::rc::Rc<()>,
        dropped: mpsc::Sender<std::thread::ThreadId>,
    }
    impl CaptureSource for Local {
        fn capture(&mut self, _: PhysicalRect) -> Result<Image, String> {
            assert_eq!(std::thread::current().id(), self.origin);
            Ok(image(4, 2, 3))
        }
        fn client_size(&mut self) -> Result<(u32, u32), String> {
            Ok((2, 3))
        }
    }
    impl Drop for Local {
        fn drop(&mut self) {
            let _ = self.dropped.send(std::thread::current().id());
        }
    }
    let caller = std::thread::current().id();
    let (created, creation) = mpsc::channel();
    let (dropped, destruction) = mpsc::channel();
    let (worker, rx) = CaptureWorker::start_with(move || {
        let origin = std::thread::current().id();
        created.send(origin).unwrap();
        Local {
            origin,
            _local: std::rc::Rc::new(()),
            dropped,
        }
    });
    let origin = creation.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_ne!(origin, caller);
    let rx = receive_channel(rx);
    worker.submit(11, CaptureJob::FullClient);
    assert!(matches!(receive(&rx), (11, CaptureResult::FullClient(_))));
    worker.stop();
    assert_eq!(
        destruction.recv_timeout(Duration::from_secs(10)).unwrap(),
        origin
    );
}

#[test]
fn same_second_misses_keep_both_captures_for_one_target() {
    let dir = tempfile::tempdir().unwrap();
    let mut frame = image(8, 18, 17);
    frame.bgra[4..8].copy_from_slice(&[9, 9, 9, 255]);
    let (worker, rx) = start(fake(vec![Ok(frame)]));
    let mut second = target("vendor", 7);
    second.rect.x += 1;
    // 한 작업으로 묶어 두 영역의 저장 시각을 맞춘다.
    worker.submit(
        1,
        detect(vec![target("vendor", 7), second], Some(dir.path().into())),
    );
    assert!(matches!(
        rx.recv_blocking(),
        Ok((1, CaptureResult::NoMatch))
    ));
    worker.stop();
    let files = saved_pixels(dir.path());
    assert_eq!(files.len(), 2);
    let stamp = files[0].0.strip_suffix("-vendor.png").unwrap();
    assert_eq!(files[0].1, 8);
    assert_eq!(files[1], (format!("{stamp}.1-vendor.png"), 9));
}

#[test]
fn failed_builtin_and_user_captures_keep_both_regions_when_png_ids_collide() {
    use exile_core::rune_ninja::RUNESHAPING_ID;
    let dir = tempfile::tempdir().unwrap();
    // 룬 화면의 캡처는 찾는 자리보다 한 픽셀 왼쪽에서 시작한다.
    let mut frame = image(8, 19, 17);
    frame.bgra[8..12].copy_from_slice(&[9, 9, 9, 255]);
    let (worker, rx) = start(fake(vec![Ok(frame)]));
    let rx = receive_channel(rx);
    let mut user = target("builtin_runeshaping", 7);
    user.rect.x += 1;
    worker.submit(
        1,
        detect(
            vec![target(RUNESHAPING_ID, 7), user],
            Some(dir.path().into()),
        ),
    );
    assert!(matches!(receive(&rx), (1, CaptureResult::NoMatch)));
    worker.stop();
    let files = saved_pixels(dir.path());
    assert_eq!(files.len(), 2);
    assert!(!files[0].0.starts_with("builtin-"));
    assert_eq!(files[0].1, 9);
    assert_eq!(files[1], (format!("builtin-{}", files[0].0), 8));
}

fn saved_pixels(dir: &std::path::Path) -> Vec<(String, u8)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|file| {
            let file = file.unwrap();
            let image = image::open(file.path()).unwrap().to_rgba8();
            (
                file.file_name().into_string().unwrap(),
                image.get_pixel(0, 0)[0],
            )
        })
        .collect();
    files.sort_unstable();
    files
}

#[test]
fn failed_rune_captures_save_both_pngs() {
    use exile_core::rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
    let dir = tempfile::tempdir().unwrap();
    let (worker, rx) = start(fake(vec![Ok(image(8, 18, 17))]));
    let rx = receive_channel(rx);
    worker.submit(
        1,
        detect(
            vec![
                target(RUNESHAPING_ID, 7),
                target(RUNESHAPING_CONTROLLER_ID, 7),
            ],
            Some(dir.path().into()),
        ),
    );
    assert!(matches!(receive(&rx), (1, CaptureResult::NoMatch)));
    worker.stop();
    let files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    for suffix in [
        "-builtin_runeshaping.png",
        "-builtin_runeshaping_controller.png",
    ] {
        let path = files.iter().find(|p| p.to_str().unwrap().ends_with(suffix));
        assert!(path.is_some(), "missing {suffix}: {files:?}");
        assert_eq!(image::open(path.unwrap()).unwrap().width(), 17);
    }
}

#[test]
fn failed_capture_saves_each_compared_region_only_after_no_match() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("failed_captures");
    assert!(!dir.exists());
    let mut miss = image(8, 18, 17);
    miss.bgra[4..8].copy_from_slice(&[9, 9, 9, 255]);
    let mut hit = image(8, 18, 17);
    hit.bgra[17 * 4..18 * 4].copy_from_slice(&[7, 7, 7, 255]);
    let source = fake(vec![Ok(miss), Ok(hit)]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    let second = || {
        let mut t = target("second", 7);
        t.rect.x = 11;
        t
    };
    worker.submit(
        1,
        detect(vec![target("first", 7), second()], Some(dir.clone())),
    );
    assert!(matches!(receive(&rx), (1, CaptureResult::NoMatch)));
    let files = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 2);
    for (id, value) in [("first", 8), ("second", 9)] {
        let suffix = format!("-{id}.png");
        let path = files
            .iter()
            .find(|p| p.file_name().unwrap().to_str().unwrap().ends_with(&suffix))
            .unwrap();
        let saved = image::open(path).unwrap().to_rgba8();
        assert_eq!(saved.dimensions(), (17, 17));
        assert_eq!(saved.get_pixel(0, 0).0, [value, value, value, 255]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
    worker.submit(
        2,
        detect(vec![target("first", 7), second()], Some(dir.clone())),
    );
    assert!(
        matches!(receive(&rx), (2, CaptureResult::Detected { list_id }) if list_id == "second")
    );
    assert!(!dir.exists());
    worker.stop();
    assert_eq!(regions.lock().unwrap().len(), 2);
}
#[test]
fn smaller_frame_errors_only_when_a_requested_subregion_is_outside() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("failed_captures");
    let source = fake(vec![Ok(image(8, 17, 17)), Ok(image(7, 2, 2))]);
    let regions = source.regions.clone();
    let (worker, rx) = start(source);
    let rx = receive_channel(rx);
    let mut second = target("second", 7);
    second.rect.x = 11;
    worker.submit(
        1,
        detect(vec![target("first", 7), second], Some(dir.clone())),
    );
    assert!(
        matches!(receive(&rx), (1, CaptureResult::Error(error)) if error == DetectError::OutOfBounds.to_string())
    );
    assert!(!dir.exists());

    worker.submit(2, detect(vec![target("first", 7)], None));
    assert!(matches!(receive(&rx), (2, CaptureResult::Detected { list_id }) if list_id == "first"));
    worker.stop();
    let bounds = PhysicalRect {
        x: 2,
        y: 2,
        width: 17,
        height: 17,
    };
    assert_eq!(
        *regions.lock().unwrap(),
        vec![
            PhysicalRect {
                width: 18,
                ..bounds
            },
            bounds
        ]
    );
}

#[test]
fn failed_capture_write_error_preserves_no_match() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("blocked");
    std::fs::write(&path, b"directory blocker").unwrap();
    let (worker, rx) = start(fake(vec![Ok(image(8, 17, 17))]));
    let rx = receive_channel(rx);
    worker.submit(6, detect(vec![target("vendor", 7)], Some(path.clone())));
    assert!(matches!(receive(&rx), (6, CaptureResult::NoMatch)));
    worker.stop();
    assert_eq!(std::fs::read(&path).unwrap(), b"directory blocker");
}
#[test]
fn blocked_capture_does_not_block_submission_and_remains_serial() {
    struct Blocked {
        entered: mpsc::Sender<usize>,
        release: mpsc::Receiver<()>,
        calls: usize,
    }
    impl CaptureSource for Blocked {
        fn capture(&mut self, _: PhysicalRect) -> Result<Image, String> {
            self.calls += 1;
            self.entered.send(self.calls).unwrap();
            self.release.recv_timeout(Duration::from_secs(10)).unwrap();
            Ok(image(7, 17, 17))
        }
        fn client_size(&mut self) -> Result<(u32, u32), String> {
            Ok((17, 17))
        }
    }
    let (entered, calls) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (worker, rx) = start(Blocked {
        entered,
        release: gate,
        calls: 0,
    });
    let rx = receive_channel(rx);
    worker.submit(1, detect(vec![target("first", 7)], None));
    assert_eq!(calls.recv_timeout(Duration::from_secs(10)).unwrap(), 1);
    worker.submit(2, detect(vec![target("second", 7)], None));
    assert!(matches!(calls.try_recv(), Err(mpsc::TryRecvError::Empty)));
    release.send(()).unwrap();
    assert!(matches!(receive(&rx), (1, CaptureResult::Detected { .. })));
    assert_eq!(calls.recv_timeout(Duration::from_secs(10)).unwrap(), 2);
    release.send(()).unwrap();
    assert!(matches!(receive(&rx), (2, CaptureResult::Detected { .. })));
    worker.stop();
}
#[test]
fn shutdown_skips_remaining_detection_targets_and_diagnostic_writes() {
    blocked_detection(true);
}

#[test]
fn receiver_drop_skips_remaining_detection_targets_and_diagnostic_writes() {
    blocked_detection(false);
}

fn blocked_detection(shutdown: bool) {
    struct BlockFirstCapture {
        entered: mpsc::Sender<()>,
        release_first: Option<mpsc::Receiver<()>>,
    }
    impl CaptureSource for BlockFirstCapture {
        fn capture(&mut self, _: PhysicalRect) -> Result<Image, String> {
            self.entered.send(()).unwrap();
            if let Some(release) = self.release_first.take() {
                release.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            Ok(image(8, 17, 17))
        }
        fn client_size(&mut self) -> Result<(u32, u32), String> {
            Ok((32, 24))
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("failed_captures");
    let (entered, calls) = mpsc::channel();
    let (release, release_first) = mpsc::channel();
    let (worker, rx) = start(BlockFirstCapture {
        entered,
        release_first: Some(release_first),
    });
    worker.submit(
        1,
        detect(
            vec![target("first", 7), target("second", 7)],
            Some(dir.clone()),
        ),
    );
    calls.recv_timeout(Duration::from_secs(10)).unwrap();
    if !shutdown {
        drop(rx);
        release.send(()).unwrap();
        assert_eq!(calls.recv(), Err(mpsc::RecvError));
        worker.stop();
        assert!(!dir.exists());
        return;
    }
    worker.request_stop();
    release.send(()).unwrap();

    let (joined, stopped) = mpsc::channel();
    let join = std::thread::spawn(move || {
        worker.stop();
        joined.send(()).unwrap();
    });
    stopped.recv_timeout(Duration::from_secs(2)).unwrap();
    join.join().unwrap();
    assert_eq!(calls.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert!(matches!(
        rx.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
    assert!(!dir.exists());
}

#[test]
fn capture_errors_keep_worker_alive_for_later_requests() {
    let (worker, rx) = start(fake(vec![
        Err("초기화 실패".into()),
        Err("초기화 실패".into()),
    ]));
    let rx = receive_channel(rx);
    worker.submit(1, detect(vec![target("first", 7)], None));
    worker.submit(2, detect(vec![target("second", 7)], None));
    for id in [1, 2] {
        assert!(
            matches!(receive(&rx), (actual, CaptureResult::Error(error)) if actual == id && error == "초기화 실패")
        );
    }
    worker.stop();
}

#[test]
fn empty_search_region_with_failed_saving_keeps_worker_alive() {
    struct Regions;
    impl CaptureSource for Regions {
        fn capture(&mut self, region: PhysicalRect) -> Result<Image, String> {
            Ok(image(7, region.width, region.height))
        }
        fn client_size(&mut self) -> Result<(u32, u32), String> {
            Ok((32, 24))
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("failed_captures");
    assert!(!dir.exists());
    let (worker, rx) = start(Regions);
    let rx = receive_channel(rx);
    let mut outside = target("outside", 7);
    outside.rect.x = 100;
    worker.submit(1, detect(vec![outside], Some(dir.clone())));
    let first = rx.recv_timeout(Duration::from_secs(10));
    if first.is_err() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.stop()));
        panic!("빈 탐색 영역도 NoMatch 결과를 반환해야 합니다: {first:?}");
    }
    assert!(matches!(first, Ok((1, CaptureResult::NoMatch))));
    assert!(!dir.exists());
    let mut outside = target("outside", 7);
    outside.rect.y = 100;
    worker.submit(2, detect(vec![outside], Some(dir.clone())));
    assert!(matches!(receive(&rx), (2, CaptureResult::NoMatch)));
    worker.submit(3, detect(vec![target("vendor", 7)], None));
    assert!(
        matches!(receive(&rx), (3, CaptureResult::Detected { list_id }) if list_id == "vendor")
    );
    worker.stop();
    assert!(!dir.exists());
}
