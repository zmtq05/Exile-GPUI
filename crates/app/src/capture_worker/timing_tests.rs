use super::*;
use std::cell::Cell;
use std::sync::Mutex;

thread_local! { static RECORD: Cell<bool> = const { Cell::new(false) }; }
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Recorder;
impl log::Log for Recorder {
    fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
        meta.target() == "exile_perf::omni" && RECORD.get()
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LINES.lock().unwrap().push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}

#[test]
fn only_opted_in_omni_jobs_emit_anonymous_stage_times() {
    // GPUI 시험 실행기도 프로세스 전역 로거를 설치한다.
    const CHILD: &str = "EXILE_TEST_CAPTURE_LOG";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", thread::current().name().unwrap()])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    struct Source(usize);
    impl CaptureSource for Source {
        fn capture(&mut self, rect: PhysicalRect) -> Result<Image, String> {
            self.0 += 1;
            if matches!(self.0, 5 | 7) {
                return Err("private-error".into());
            }
            Ok(Image::new(
                rect.width,
                rect.height,
                vec![0; (rect.width * rect.height * 4) as usize],
            )
            .unwrap())
        }
        fn capture_with_timing(
            &mut self,
            rect: PhysicalRect,
            timing: Option<&mut WgcTiming>,
        ) -> Result<Image, String> {
            let image = self.capture(rect)?;
            if let Some(timing) = timing {
                timing.frame_select = Some(Duration::from_micros(11));
                timing.read_region = Some(Duration::from_micros(17));
            }
            Ok(image)
        }
        fn client_size(&mut self) -> Result<(u32, u32), String> {
            Ok((32, 24))
        }
    }
    let job = |id: &str, blue| CaptureJob::Detect {
        targets: vec![DetectTarget {
            list_id: id.into(),
            rect: PhysicalRect {
                x: 10,
                y: 10,
                width: 1,
                height: 1,
            },
            template: Arc::new(Image::new(1, 1, vec![blue, 0, 0, 0]).unwrap()),
        }],
        client_size: (32, 24),
        tolerance: 0,
        save_failed: None,
    };
    log::set_logger(&Recorder).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    for enable in [false, true] {
        let (worker, rx) = CaptureWorker::start_with(move || {
            RECORD.set(enable);
            Source(0)
        });
        worker.submit(1, job("private-name", 0));
        let key = Some(exile_platform::hook::tick_ms());
        worker.submit_with_omni_press(2, job("private-name", 0), key);
        worker.submit_with_omni_press(3, job("private-name", 1), key);
        worker.submit_with_omni_press(4, job(exile_core::rune_ninja::RUNESHAPING_ID, 0), key);
        worker.submit_with_omni_press(5, job("private-name", 0), key);
        for id in [6, 7] {
            worker.submit_with_omni_press(id, CaptureJob::FullClient, key);
        }
        for id in [1, 2] {
            assert!(
                matches!(rx.recv_blocking(), Ok((got, CaptureResult::Detected { list_id })) if got == id && list_id == "private-name")
            );
        }
        assert!(matches!(
            rx.recv_blocking(),
            Ok((3, CaptureResult::NoMatch))
        ));
        assert!(matches!(
            rx.recv_blocking(),
            Ok((4, CaptureResult::RuneNinja(_)))
        ));
        assert!(
            matches!(rx.recv_blocking(), Ok((5, CaptureResult::Error(e))) if e == "private-error")
        );
        assert!(matches!(
            rx.recv_blocking(),
            Ok((6, CaptureResult::FullClient(image))) if (image.width, image.height) == (32, 24)
        ));
        assert!(
            matches!(rx.recv_blocking(), Ok((7, CaptureResult::Error(e))) if e == "private-error")
        );
        worker.stop();
        let lines = std::mem::take(&mut *LINES.lock().unwrap());
        if !enable {
            assert!(lines.is_empty());
            continue;
        }
        assert_eq!(lines.len(), 4);
        for (line, expected) in lines.iter().zip(["match", "no_match", "match", "error"]) {
            let fields: Vec<_> = line
                .split_whitespace()
                .map(|x| x.split_once('=').unwrap())
                .collect();
            assert_eq!(
                fields.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
                [
                    "status",
                    "key_to_result_ms",
                    "capture_us",
                    "frame_select_us",
                    "read_region_us",
                    "search_us"
                ]
            );
            assert_eq!(fields[0].1, expected);
            assert!(fields[1].1.parse::<u32>().is_ok());
            assert!(fields[2].1.parse::<u128>().is_ok());
            if expected != "error" {
                assert_eq!((fields[3].1, fields[4].1), ("11", "17"));
                assert!(fields[5].1.parse::<u128>().is_ok());
            } else {
                assert_eq!((fields[3].1, fields[4].1, fields[5].1), ("na", "na", "na"));
            }
        }
    }
}
