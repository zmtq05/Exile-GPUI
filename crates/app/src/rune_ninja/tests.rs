use super::*;
use exile_core::settings::PriceSettings;

#[test]
fn rune_icons_work_without_an_ocr_language() {
    use exile_core::detect::Image;
    use exile_platform::ocr::{OcrEngineCache, OcrError};

    // 같은 줄을 조합표가 있을 때는 그림으로, 없을 때는 오른쪽 글자로 읽는다.
    let list = image::RgbaImage::from_fn(600, 110, |x, y| {
        let rune = (75..89).contains(&x) && (15..83).contains(&y);
        let text = (500..520).contains(&x) && (30..60).contains(&y);
        let v = if (9..88).contains(&y) && !rune && !text {
            200
        } else {
            40
        };
        image::Rgba([v, v, v, 255])
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("game")).unwrap();
    std::fs::create_dir(dir.path().join("icons")).unwrap();
    let shapes = r#"[{"runes":["Fire"],"count":2,"reward":"철 룬"}]"#;
    std::fs::write(dir.path().join(RUNESHAPES_FILE), shapes).unwrap();
    image::imageops::crop_imm(&list, 48, 15, 68, 68)
        .to_image()
        .save(dir.path().join("icons/rune_fire.png"))
        .unwrap();

    let mixed = image::RgbaImage::from_fn(600, 205, |x, y| {
        if y < 95 {
            *list.get_pixel(x, y)
        } else {
            *list.get_pixel(if x < 400 { 0 } else { x }, y - 95)
        }
    });
    let mixed = Image::new(600, 205, mixed.into_raw()).unwrap();
    let missing = |runes: &RuneBook| {
        scan::run_ocr_scan(
            mixed.clone(),
            2160,
            false,
            false,
            RewardNames {
                runes,
                index: &PriceIndex::default(),
                rules: &[],
            },
            |_| Err(OcrError::NoLanguage),
        )
    };
    assert_eq!(
        missing(&RuneBook::default()).err(),
        Some(OcrError::NoLanguage.to_string())
    );
    let rows = missing(&RuneBook::load(dir.path()).unwrap()).unwrap().rows;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].reward, RowReward::Resolved("2x 철 룬".into()));
    assert_eq!(rows[1].reward, RowReward::Rejected);
    let list = Image::new(list.width(), list.height(), list.into_raw()).unwrap();
    let ocr = OcrEngineCache::new();
    let lang = OcrLanguage::Korean;
    let scan = |runes: &RuneBook| {
        let names = RewardNames {
            runes,
            index: &PriceIndex::default(),
            rules: &[],
        };
        scan::run_ocr_scan(list.clone(), 2160, false, false, names, |image| {
            ocr.with_engine(lang, |engine| engine.recognize(image))
        })
    };
    let result = scan(&RuneBook::load(dir.path()).unwrap()).unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(
        result.rows[0].reward,
        RowReward::Resolved("2x 철 룬".into())
    );
    assert_eq!(ocr.cached_language(), None);

    match scan(&RuneBook::default()) {
        Ok(_) => assert_eq!(ocr.cached_language(), Some(lang)),
        Err(error) => {
            let missing = if cfg!(windows) {
                OcrError::NoLanguage
            } else {
                OcrError::Unsupported
            };
            assert_eq!(error, missing.to_string());
        }
    }
}

#[cfg(windows)]
#[test]
fn cancel_keeps_ocr_warm_until_clear_or_close() {
    use std::sync::{Arc, mpsc};
    if exile_platform::ocr::available_languages().is_empty() {
        return;
    }
    let app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let mut c = RuneNinjaController::default();
    let lang = OcrLanguage::Auto;
    c.ocr.with_engine(lang, |_| Ok(())).unwrap();
    c.cancel(&mut cx);
    assert_eq!(c.ocr.cached_language(), Some(lang));
    c.clear_ocr_cache();
    assert_eq!(c.ocr.cached_language(), None);

    // 스캔 도중 close_all이 호출돼도 전경을 기다리지 않고, 진행 중이던 캐시는 작업 종료와 함께 해제된다.
    let old = Arc::downgrade(&c.ocr);
    let worker_ocr = Arc::clone(&c.ocr);
    let (entered, started) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        worker_ocr
            .with_engine(lang, |_| {
                entered.send(()).unwrap();
                wait.recv().unwrap();
                Ok(())
            })
            .unwrap();
    });
    started.recv().unwrap();
    c.close_all(&mut cx);
    assert_eq!(c.ocr.cached_language(), None);
    assert!(old.upgrade().is_some());
    resume.send(()).unwrap();
    worker.join().unwrap();
    assert!(old.upgrade().is_none());
}

#[cfg(windows)]
#[test]
fn language_change_cancels_pending_ocr_before_populating_new_cache() {
    use exile_core::detect::Image;
    let app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let mut c = RuneNinjaController::default();
    let target = Target {
        generation: 1,
        rect: PhysicalRect {
            x: 0,
            y: 0,
            width: 900,
            height: 700,
        },
        scale: 1.,
        pid: 0,
    };
    c.on_omni_press(1, false);
    let settings = Settings {
        rune_ninja: RuneNinjaSettings {
            enabled: true,
            hold_ctrl: false,
            ocr_language: "en".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    c.start(
        &cx,
        target,
        1,
        RuneCapture {
            image: Image::new(300, 120, vec![0; 300 * 120 * 4]).unwrap(),
            controller_mode: false,
        },
        &settings,
        |_, _| panic!("stale OCR"),
    );
    assert!(matches!(c.hold, RuneNinjaHoldState::WaitingOcr { .. }));
    c.reset_scan(&mut cx);
    c.clear_ocr_cache();
    assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
    app.run_until_parked();
    assert_eq!(c.ocr.cached_language(), None);
}

#[cfg(windows)]
#[gpui::test]
async fn cancel_waiting_ocr_then_rescan_returns_new_capture(app: &gpui::TestAppContext) {
    use exile_core::detect::Image;
    use std::sync::mpsc;
    if exile_platform::ocr::available_languages().is_empty() {
        return;
    }
    let mut cx = app.to_async();
    let mut c = RuneNinjaController::default();
    let scan = Scan {
        token: 1,
        generation: 1,
        client_rect: PhysicalRect {
            x: 0,
            y: 0,
            width: 900,
            height: 700,
        },
        scale: 1.,
        controller_mode: false,
        debug: false,
    };
    let target = Target {
        generation: 1,
        rect: scan.client_rect,
        scale: 1.,
        pid: 0,
    };
    let image = |value| Image::new(300, 120, vec![value; 300 * 120 * 4]).unwrap();
    let (entered, started) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let (finished, completion) = futures::channel::oneshot::channel();
    let ocr = c.ocr.clone();
    let first = std::thread::spawn(move || {
        let text = ocr
            .with_engine(OcrLanguage::Auto, |engine| {
                entered.send(()).unwrap();
                wait.recv().unwrap();
                engine.recognize(&image(0))
            })
            .unwrap();
        let _ = finished.send(text);
    });
    let task = cx.background_executor().spawn(async move {
        if completion.await.is_ok() {
            panic!("cancelled scan delivered a result");
        }
    });
    c.hold = RuneNinjaHoldState::WaitingOcr { scan, _task: task };
    started.recv().unwrap();
    app.run_until_parked();
    c.cancel(&mut cx);
    assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
    c.on_omni_press(1, true);
    let (tx, rx) = mpsc::channel();
    c.start(
        &cx,
        target,
        2,
        RuneCapture {
            image: image(255),
            controller_mode: false,
        },
        &Settings {
            rune_ninja: RuneNinjaSettings {
                enabled: true,
                troubleshoot: true,
                hold_ctrl: false,
                ..Default::default()
            },
            ..Default::default()
        },
        move |token, result| {
            tx.send((token, result)).unwrap();
        },
    );
    // 컨트롤러와 두 작업이 같은 캐시를 소유한다.
    assert_eq!(std::sync::Arc::strong_count(&c.ocr), 3);
    assert!(
        !c.on_scanned(&mut cx, Some(target), 1, Err("stale".into()), || {})
            .await
            .unwrap()
    );
    resume.send(()).unwrap();
    app.run_until_parked();
    first.join().unwrap();
    let (token, result) = rx.try_recv().unwrap();
    assert_eq!(token, 2);
    let output = result.unwrap();
    assert!(output.rows.is_empty());
    assert_eq!(output.debug.unwrap().images, [image(255)]);
    let normal = scan::run_ocr_scan(
        image(255),
        scan.client_rect.height,
        false,
        false,
        RewardNames {
            runes: &RuneBook::default(),
            index: &c.index,
            rules: &[],
        },
        |image| {
            c.ocr
                .with_engine(OcrLanguage::Auto, |engine| engine.recognize(image))
        },
    )
    .unwrap();
    assert!(normal.debug.is_none());
}
#[test]
fn failed_release_retries_until_notice() {
    let app = gpui::TestAppContext::single();
    let cx = app.to_async();
    let (tx, rx) = async_channel::unbounded();
    let mut c = RuneNinjaController::new(move |id| {
        tx.try_send(id).unwrap();
    });
    c.ctrl.held = true;
    assert!(!c.ctrl.release_with(|| false));
    assert!(c.ctrl.held);
    c.schedule_retry(&cx);
    for attempt in 1..=5 {
        app.run_until_parked();
        app.advance_clock(std::time::Duration::from_millis(30));
        app.run_until_parked();
        let id = rx.try_recv().unwrap();
        assert_eq!(c.retry_release(&cx, id, || false), attempt == 5);
        assert!(c.ctrl.held);
    }
    assert!(c.ctrl.release_with(|| true));
    assert!(!c.ctrl.held);
}
#[test]
fn debug_uses_pressed_chord() {
    let mut c = RuneNinjaController::default();
    for alt in [false, true] {
        c.on_omni_press(1, alt);
        assert_eq!(c.debug_requested(true), alt);
        assert!(!c.debug_requested(false));
    }
}
fn price_pack() -> exile_core::datapack::DataPack {
    exile_core::datapack::DataPack::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../core/tests/fixtures/datapack-mini"),
        exile_core::game::Game::Poe1,
    )
    .unwrap()
}

#[test]
fn a_known_reward_shows_no_price_until_its_league_has_one() {
    let mut pack = price_pack();
    pack.items.uniques.push(exile_core::datapack::NameEntry {
        en: "Iron Rune".into(),
        ko: "철 룬".into(),
    });
    let rows =
        ["1x 철 룬", "1x Iron Rune", "1x 화염구", "1x Unknown Rune"].map(|text| ScannedRow {
            raw_text: text.into(),
            reward: RowReward::Resolved(text.into()),
            high_tier: false,
        });
    let mut c = RuneNinjaController::default();
    let shown = |c: &RuneNinjaController| -> Vec<_> {
        c.price(&rows)
            .into_iter()
            .map(|r| r.display_price)
            .collect()
    };
    c.set_index(
        PriceIndex::new(&Default::default(), &pack),
        pack.dir.clone(),
    );
    assert_eq!(shown(&c), [NO_PRICE, NO_PRICE, NO_PRICE, "???"]);
    c.set_index(
        PriceIndex::new(&[("Iron Rune".into(), 12.)].into(), &pack),
        pack.dir.clone(),
    );
    assert_eq!(shown(&c), ["12", "12", NO_PRICE, "???"]);
}

impl RuneNinjaController {
    pub(crate) fn test_show(&mut self, app: &mut gpui::TestAppContext) {
        let (window, debug) = crate::ui::rune_ninja::test_windows(app);
        self.on_omni_press(1, false);
        self.hold = RuneNinjaHoldState::Showing {
            scan: Scan {
                token: 1,
                generation: 1,
                client_rect: PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 900,
                    height: 700,
                },
                scale: 1.,
                controller_mode: false,
                debug: false,
            },
            rows: vec![],
            window,
        };

        assert!(self.is_open());
        self.debug = Some((2, debug, Task::ready(())));
    }
}

#[test]
fn showing_release_preserves_debug_until_cancel() {
    let mut app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let mut c = RuneNinjaController::default();
    c.test_show(&mut app);
    c.on_omni_release(&mut cx);
    assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
    c.reset_scan(&mut cx);
    assert!(c.debug.is_some());
    assert!(c.is_open());
    c.cancel(&mut cx);
    assert!(c.debug.is_none());
    assert!(!c.is_open());
}
#[gpui::test]
async fn empty_ocr_keeps_ctrl_while_omni_is_held(app: &gpui::TestAppContext) {
    let mut cx = app.to_async();
    let target = Target {
        generation: 1,
        rect: PhysicalRect {
            x: 0,
            y: 0,
            width: 900,
            height: 700,
        },
        scale: 1.,
        pid: 1,
    };
    let rows = scan_rows(
        &exile_core::detect::Image::new(300, 120, vec![0; 300 * 120 * 4]).unwrap(),
        target.rect.height,
        false,
        None,
        RewardNames {
            runes: &RuneBook::default(),
            index: &PriceIndex::default(),
            rules: &[],
        },
        |_| Ok::<_, ()>("?".into()),
    )
    .unwrap()
    .rows;
    assert!(
        rows.is_empty(),
        "첫 줄을 읽지 못하면 보상 목록이 비어야 한다"
    );
    let mut c = RuneNinjaController::new(|_| {});
    c.on_omni_press(target.generation, false);
    c.ctrl.held = true;
    c.hold = RuneNinjaHoldState::WaitingOcr {
        scan: Scan {
            token: 5,
            generation: target.generation,
            client_rect: target.rect,
            scale: target.scale,
            controller_mode: false,
            debug: false,
        },
        _task: Task::ready(()),
    };
    let output = RuneNinjaScanOutput {
        rows,
        first_row: None,
        debug: None,
    };
    let shown = c
        .on_scanned(&mut cx, Some(target), 5, Ok(output), || {})
        .await;
    // 단언이 실패해도 Drop이 실제 Ctrl 떼기를 보내지 않게 먼저 비운다.
    let held = std::mem::take(&mut c.ctrl.held);
    assert!(!shown.unwrap(), "보상이 없으면 시세 창을 열지 않아야 한다");
    // Ctrl 해제 전송이 실패한 경우에도 held는 참이므로 재시도 예약까지 확인한다.
    assert!(
        held && c.retry.is_none(),
        "보상을 읽지 못해도 Omni 키를 누르는 동안 Ctrl을 떼려 해서는 안 된다"
    );
    assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
}
#[test]
fn rune_ninja_release() {
    for debug in [true, false] {
        let mut c = RuneNinjaController::default();
        c.on_omni_press(2, debug);
        c.hold = RuneNinjaHoldState::WaitingOcr {
            scan: Scan {
                token: 5,
                generation: 2,
                client_rect: PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 900,
                    height: 700,
                },
                scale: 1.,
                controller_mode: false,
                debug,
            },
            _task: Task::ready(()),
        };
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        c.on_omni_release(&mut cx);
        assert_eq!(
            matches!(c.hold, RuneNinjaHoldState::WaitingOcr { .. }),
            debug
        );
        assert!(c.omni_held_generation.is_none());
        c.on_omni_release(&mut cx);
        assert_eq!(
            matches!(c.hold, RuneNinjaHoldState::WaitingOcr { .. }),
            debug
        );
        assert!(c.omni_held_generation.is_none());
        c.cancel(&mut cx);
        assert!(!matches!(c.hold, RuneNinjaHoldState::WaitingOcr { .. }));
    }
}

#[test]
fn drain_ctrl_release_without_menu() {
    let mut ctrl = CtrlHoldGuard { held: true };
    let mut attempts = 0;
    futures::executor::block_on(ctrl.drain_ctrl_release_with(
        || std::future::ready(()),
        |guard| {
            attempts += 1;
            guard.release_with(|| attempts == 3)
        },
    ));
    assert!(!ctrl.held);
    assert_eq!(attempts, 3);
}

#[test]
fn drain_stops_after_five_failed_releases_and_keeps_ownership() {
    let mut ctrl = CtrlHoldGuard { held: true };
    let mut attempts = 0;
    futures::executor::block_on(ctrl.drain_ctrl_release_with(
        || std::future::ready(()),
        |guard| {
            attempts += 1;
            guard.release_with(|| false)
        },
    ));
    assert_eq!(attempts, 5);
    assert!(ctrl.is_held());
    assert!(ctrl.release_with(|| true));
}

#[test]
fn mismatched_controller_mode_skips_ctrl_and_ocr() {
    let app = gpui::TestAppContext::single();
    let cx = app.to_async();
    for controller_mode in [false, true] {
        let mut c = RuneNinjaController::default();
        c.on_omni_press(1, false);
        // Entering the Ctrl hold path clears the pending release retry even when PID 0 cannot receive input.
        c.retry = Some(Task::ready(()));
        let target = Target {
            generation: 1,
            rect: PhysicalRect {
                x: 0,
                y: 0,
                width: 900,
                height: 700,
            },
            scale: 1.,
            pid: 0,
        };
        let capture = RuneCapture {
            image: exile_core::detect::Image::new(1, 1, vec![0; 4]).unwrap(),
            controller_mode,
        };
        let settings = Settings {
            rune_ninja: RuneNinjaSettings {
                enabled: true,
                hold_ctrl: true,
                ..Default::default()
            },
            prices: PriceSettings {
                controller_mode: !controller_mode,
                ..Default::default()
            },
            ..Default::default()
        };
        c.start(&cx, target, 1, capture, &settings, |_, _| {
            panic!("unexpected OCR")
        });
        assert!(c.retry.is_some());
        assert!(!c.ctrl.is_held());
        assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
        app.run_until_parked();
    }
}
