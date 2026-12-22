use super::{CaptureJob, CaptureResult, CaptureSource, DetectTarget, Image, PhysicalRect, perform};
use std::{hint::black_box, sync::Arc, time::Instant};

struct Frame {
    image: Image,
    calls: u32,
    pixels: u32,
}

impl CaptureSource for Frame {
    fn capture(&mut self, rect: PhysicalRect) -> Result<Image, String> {
        self.calls += 1;
        self.pixels += rect.width * rect.height;
        Ok(self.image.crop(rect).unwrap())
    }

    fn client_size(&mut self) -> Result<(u32, u32), String> {
        Ok((self.image.width, self.image.height))
    }
}

#[test]
#[ignore = "수동 감지 성능 비교"]
fn synthetic_detection() {
    const WARMUP: usize = 64;
    const SAMPLES: usize = 512;
    let mut bgra = vec![255; 1920 * 1080 * 4];
    for (i, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel[0] = (i % 127) as u8;
        pixel[1] = (i % 251) as u8;
    }
    let mut source = Frame {
        image: Image::new(1920, 1080, bgra).unwrap(),
        calls: 0,
        pixels: 0,
    };
    let first = (160, 120);
    let near = (240, 120);
    let far = (1520, 800);
    for (name, second, expected) in [
        ("single", None, Some("A")),
        ("same", Some(first), Some("B")),
        ("near", Some(near), Some("B")),
        ("far-first", Some(far), Some("A")),
        ("far-second", Some(far), Some("B")),
        ("far-miss", Some(far), None),
    ] {
        let make = |id: &str, (x, y)| {
            let rect = PhysicalRect {
                x,
                y,
                width: 64,
                height: 24,
            };
            let mut image = source.image.crop(rect).unwrap();
            if expected != Some(id) {
                image.bgra[0] = 255;
            }
            (rect, Arc::new(image))
        };
        let a = make("A", first);
        let b = second.map(|pos| make("B", pos));
        let mut samples = Vec::with_capacity(SAMPLES);
        for i in 0..WARMUP + SAMPLES {
            let mut targets = vec![DetectTarget {
                list_id: "A".into(),
                rect: a.0,
                template: a.1.clone(),
            }];
            if let Some((rect, template)) = &b {
                targets.push(DetectTarget {
                    list_id: "B".into(),
                    rect: *rect,
                    template: template.clone(),
                });
            }
            let job = CaptureJob::Detect {
                targets,
                client_size: source.client_size().unwrap(),
                tolerance: 0,
                save_failed: None,
            };
            source.calls = 0;
            source.pixels = 0;
            let start = Instant::now();
            let result = black_box(perform(&mut source, job, || false, None)).unwrap();
            let elapsed = start.elapsed().as_nanos();
            match result {
                CaptureResult::Detected { list_id } => assert_eq!(Some(list_id.as_str()), expected),
                CaptureResult::NoMatch => assert!(expected.is_none()),
                other @ (CaptureResult::RuneNinja(_)
                | CaptureResult::FullClient(_)
                | CaptureResult::Error(_)) => panic!("{other:?}"),
            }
            if i >= WARMUP {
                samples.push(elapsed);
            }
        }
        samples.sort_unstable();
        println!(
            "{name} calls={} pixels={} p50_ns={} p95_ns={}",
            source.calls,
            source.pixels,
            samples[SAMPLES / 2 - 1],
            samples[(SAMPLES * 95).div_ceil(100) - 1],
        );
    }
}

#[test]
#[ignore = "수동 Omni 작업자 왕복 시간 비교 (진단 끔)"]
fn synthetic_omni_roundtrip_trace_off() {
    const WARMUP: u64 = 64;
    const SAMPLES: u64 = 512;
    let rect = PhysicalRect {
        x: 160,
        y: 120,
        width: 64,
        height: 24,
    };
    let mut image = Image::new(1920, 1080, vec![0; 1920 * 1080 * 4]).unwrap();
    image.bgra[(120 * 1920 + 160) * 4] = 93;
    let template = Arc::new(image.crop(rect).unwrap());
    let (worker, rx) = super::CaptureWorker::start_with(move || {
        assert!(!log::log_enabled!(target: "exile_perf::omni", log::Level::Trace));
        Frame {
            image,
            calls: 0,
            pixels: 0,
        }
    });
    let mut samples = Vec::new();
    for id in 0..WARMUP + SAMPLES {
        let job = CaptureJob::Detect {
            targets: vec![DetectTarget {
                list_id: "A".into(),
                rect,
                template: template.clone(),
            }],
            client_size: (1920, 1080),
            tolerance: 0,
            save_failed: None,
        };
        let at = exile_platform::hook::tick_ms();
        let start = Instant::now();
        worker.submit_with_omni_press(id, job, Some(at));
        let (received, result) = rx.recv_blocking().unwrap();
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(received, id);
        assert!(matches!(result, CaptureResult::Detected { list_id } if list_id == "A"));
        if id >= WARMUP {
            samples.push(elapsed);
        }
    }
    worker.stop();
    samples.sort_unstable();
    println!(
        "roundtrip samples={} p50_ns={} p95_ns={}",
        samples.len(),
        samples[samples.len() / 2 - 1],
        samples[(samples.len() * 95).div_ceil(100) - 1]
    );
}
