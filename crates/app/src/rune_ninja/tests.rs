use super::*;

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
    let settings = RuneNinjaSettings {
        enabled: true,
        hold_ctrl: false,
        ocr_language: "en".into(),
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
    app.executor().run_until_parked();
    assert_eq!(c.ocr.cached_language(), None);
}

#[cfg(windows)]
#[test]
fn cancel_waiting_ocr_then_rescan_returns_new_capture() {
    use exile_core::detect::Image;
    use std::sync::mpsc;
    if exile_platform::ocr::available_languages().is_empty() {
        return;
    }
    let app = gpui::TestAppContext::single();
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
    app.executor().run_until_parked();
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
        &RuneNinjaSettings {
            enabled: true,
            troubleshoot: true,
            hold_ctrl: false,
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
            .unwrap()
    );
    resume.send(()).unwrap();
    app.executor().run_until_parked();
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
        OcrLanguage::Auto,
        &c.ocr,
        |_| true,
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
        app.executor().run_until_parked();
        app.executor()
            .advance_clock(std::time::Duration::from_millis(30));
        app.executor().run_until_parked();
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
pub(super) fn price_pack() -> exile_core::datapack::DataPack {
    exile_core::datapack::DataPack::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../core/tests/fixtures/datapack-mini"),
        exile_core::game::Game::Poe1,
    )
    .unwrap()
}

#[test]
fn reindex_keeps_known_rewards_without_matching_prices() {
    let mut pack = price_pack();
    pack.items.uniques.push(exile_core::datapack::NameEntry {
        en: "Iron Rune".into(),
        ko: "철 룬".into(),
    });
    let rows =
        ["1x 철 룬", "1x Iron Rune", "1x 화염구", "1x Unknown Rune"].map(|text| ScannedRow {
            raw_text: text.into(),
            high_tier: false,
        });
    let mut c = RuneNinjaController::default();
    for (league, price, expected) in [("A", 12., "12.0"), ("B", 7., "7.0")] {
        c.reindex(league, &pack);
        let unpriced = c.price(&rows);
        assert_eq!(unpriced[0].display_price, NO_PRICE);
        assert_eq!(unpriced[1].display_price, NO_PRICE);
        assert_eq!(unpriced[2].display_price, NO_PRICE);
        assert_eq!(unpriced[3].display_price, "???");

        c.cache.snapshot = Some(PriceSnapshot {
            league: league.into(),
            fetched_unix_secs: 100,
            items: [("Iron Rune".into(), price)].into(),
        });
        c.reindex(league, &pack);
        let priced = c.price(&rows);
        assert_eq!(priced[0].display_price, expected);
        assert_eq!(priced[1].display_price, expected);
    }
}

#[test]
fn rune_price_transition_hides_the_previous_league_during_load() {
    let pack = price_pack();
    let mut c = RuneNinjaController::default();
    let snapshot = PriceSnapshot {
        league: "A".into(),
        fetched_unix_secs: 100,
        items: [("Iron Rune".into(), 12.)].into(),
    };
    let app = gpui::TestAppContext::single();
    let cx = app.to_async();
    let dir = tempfile::tempdir().unwrap();
    c.select_prices("A", &pack, &cx, dir.path());
    assert!(matches!(c.prices, PricePhase::Reading(_)));
    c.prices = PricePhase::Reading(Task::ready(economy::EconomyCache {
        snapshot: Some(snapshot),
        leagues: vec![],
    }));
    assert!(c.poll_prices("A", Instant::now(), &cx, dir.path()));
    c.reindex("A", &pack);
    let rows = [ScannedRow {
        raw_text: "1x Iron Rune".into(),
        high_tier: false,
    }];
    assert_eq!(c.price(&rows)[0].unit_price, Some(12.));
    c.select_prices("B", &pack, &cx, dir.path());
    assert!(!matches!(c.prices, PricePhase::Reading(_)));
    c.begin_prices("B", 200, Instant::now(), &cx);
    assert!(c.prices_busy());
    assert_eq!(c.price(&rows)[0].unit_price, None);
    c.select_prices("A", &pack, &cx, dir.path());
    assert!(!matches!(c.prices, PricePhase::Reading(_)));
    assert_eq!(c.price(&rows)[0].unit_price, Some(12.));
}

#[test]
fn rune_price_transition_reattach_keeps_prices_waiting_for_save() {
    let app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let dir = tempfile::tempdir().unwrap();
    let mut c = RuneNinjaController::default();
    let snapshot = |time| PriceSnapshot {
        league: "A".into(),
        fetched_unix_secs: time,
        items: [("Iron Rune".into(), time as f64)].into(),
    };
    let pack = price_pack();
    let now = Instant::now();
    c.select_prices("A", &pack, &cx, dir.path());
    economy::EconomyCache {
        snapshot: Some(snapshot(100)),
        leagues: vec![],
    }
    .save(dir.path());
    app.executor().run_until_parked();
    assert!(c.poll_prices("A", now, &cx, dir.path()));
    c.begin_prices("A", 3700, now, &cx);
    assert!(c.prices_busy());
    c.prices = PricePhase::Fetching(Task::ready(Ok(snapshot(200))));
    assert!(c.poll_prices("A", now, &cx, dir.path()));
    c.close_all(&mut cx);
    c.select_prices("A", &pack, &cx, dir.path());
    assert!(!matches!(c.prices, PricePhase::Reading(_)));
    let disk = economy::EconomyCache::load(dir.path());
    assert_eq!(disk.snapshot, Some(snapshot(100)));
    assert!(!c.poll_prices("A", now, &cx, dir.path()));
    app.executor().run_until_parked();
    assert_eq!(c.cache.snapshot, Some(snapshot(200)));
}

#[test]
fn rune_price_transition_rejects_superseded_disk_leagues_prices_and_failures() {
    let app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let dir = tempfile::tempdir().unwrap();
    let mut c = RuneNinjaController::default();
    let pack = price_pack();
    let now = Instant::now();
    let snapshot = PriceSnapshot {
        league: "A".into(),
        fetched_unix_secs: 100,
        items: [("Iron Rune".into(), 1.)].into(),
    };
    c.prices = PricePhase::Reading(Task::ready(economy::EconomyCache {
        snapshot: Some(snapshot.clone()),
        leagues: vec![],
    }));
    c.close_all(&mut cx);
    c.select_prices("B", &pack, &cx, dir.path());
    c.select_prices("A", &pack, &cx, dir.path());
    c.begin_prices("A", 100, now, &cx);
    assert!(matches!(c.prices, PricePhase::Reading(_)));
    app.executor().run_until_parked();
    assert!(c.poll_prices("A", now, &cx, dir.path()));
    assert!(c.cache.snapshot.is_none());
    for old in [
        PricePhase::Discovering(Task::ready(Ok((
            vec![NinjaLeague {
                name: "B".into(),
                display_name: "B".into(),
            }],
            String::new(),
        )))),
        PricePhase::Fetching(Task::ready(Ok(snapshot.clone()))),
        PricePhase::Fetching(Task::ready(Err("offline".into()))),
    ] {
        c.prices = old;
        c.select_prices("B", &pack, &cx, dir.path());
        assert!(!c.prices_busy());
        c.begin_prices("B", 100, now, &cx);
        assert!(c.prices_busy());
        c.select_prices("A", &pack, &cx, dir.path());
        c.begin_prices("A", 100, now, &cx);
        assert!(!c.poll_prices("A", now, &cx, dir.path()));
        assert!(c.prices_busy());
        assert!(c.cache.leagues.is_empty() && c.cache.snapshot.is_none() && c.saves.is_none());
        assert_eq!(
            c.price(&[ScannedRow {
                raw_text: "1x Iron Rune".into(),
                high_tier: false
            }])[0]
                .unit_price,
            None
        );
    }
    c.prices = PricePhase::Fetching(Task::ready(Ok(snapshot.clone())));
    assert!(c.poll_prices("A", now, &cx, dir.path()));
    assert!(!c.poll_prices("A", now, &cx, dir.path()));
    assert!(!c.prices_busy());
    app.executor().run_until_parked();
    assert_eq!(
        economy::EconomyCache::load(dir.path()).snapshot,
        Some(snapshot)
    );
}

#[test]
fn latest_cache_wins() {
    let app = gpui::TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let mut c = RuneNinjaController {
        prices: PricePhase::Ready,
        ..Default::default()
    };
    let now = Instant::now();
    let cx = app.to_async();
    for time in 1..=3 {
        c.begin_prices("A", 4000, now, &cx);
        assert!(c.prices_busy());
        let snapshot = PriceSnapshot {
            league: "A".into(),
            fetched_unix_secs: time,
            items: [("rune".into(), time as f64)].into(),
        };
        c.prices = PricePhase::Fetching(Task::ready(Ok(snapshot)));
        assert!(c.poll_prices("A", now, &cx, dir.path()));
    }
    assert!(!c.poll_prices("A", now, &cx, dir.path()));
    app.executor().run_until_parked();
    assert_eq!(c.cache.snapshot.as_ref().unwrap().fetched_unix_secs, 3);
    assert_eq!(
        economy::EconomyCache::load(dir.path()).snapshot,
        c.cache.snapshot
    );
}
#[test]
fn showing_release_preserves_debug_until_cancel() {
    let mut app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let (window, debug) = crate::ui::rune_ninja::test_windows(&mut app);
    let mut c = RuneNinjaController::default();
    c.on_omni_press(1, false);
    c.hold = RuneNinjaHoldState::Showing {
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
            debug: false,
        },
        rows: vec![],
        window,
    };
    c.debug = Some((2, debug, Task::ready(())));
    c.on_omni_release(&mut cx, 2);
    assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
    c.reset_scan(&mut cx);
    assert!(c.debug.is_some());
    c.cancel(&mut cx);
    assert!(c.debug.is_none());
}
#[test]
fn empty_ocr_keeps_ctrl_while_omni_is_held() {
    let app = gpui::TestAppContext::single();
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
        None,
        |_| false,
        |_| Ok::<_, ()>("?".into()),
    )
    .unwrap();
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
            debug: false,
        },
        _task: Task::ready(()),
    };
    let output = RuneNinjaScanOutput {
        rows,
        first_row: None,
        debug: None,
    };
    let shown = c.on_scanned(&mut cx, Some(target), 5, Ok(output), || {});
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
                debug,
            },
            _task: Task::ready(()),
        };
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        c.on_omni_release(&mut cx, 1);
        assert_eq!(
            matches!(c.hold, RuneNinjaHoldState::WaitingOcr { .. }),
            debug
        );
        assert!(c.omni_held_generation.is_none());
        c.on_omni_release(&mut cx, 2);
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
fn rune_ninja_cache() {
    let now = std::time::Instant::now();
    let dir = tempfile::tempdir().unwrap();
    let mut cache = economy::EconomyCache::default();
    cache.leagues.push(NinjaLeague {
        name: "A".into(),
        display_name: "League".into(),
    });
    cache.snapshot = Some(PriceSnapshot {
        league: "A".into(),
        fetched_unix_secs: 100,
        items: [("a".into(), 2.)].into(),
    });
    cache.save(dir.path());
    let loaded = economy::EconomyCache::load(dir.path());
    assert_eq!(cache.snapshot, loaded.snapshot);
    assert_eq!(cache.leagues, loaded.leagues);
    let app = gpui::TestAppContext::single();
    let cx = app.to_async();
    let mut c = RuneNinjaController {
        prices: PricePhase::Reading(Task::ready(loaded)),
        ..Default::default()
    };
    assert!(c.poll_prices("", now, &cx, dir.path()));
    c.begin_prices("", 3699, now, &cx);
    assert!(!c.prices_busy());
    c.begin_prices("", 3700, now, &cx);
    assert!(c.prices_busy());
    c.prices = PricePhase::Fetching(Task::ready(Err("offline".into())));
    assert!(c.poll_prices("", now, &cx, dir.path()));
    c.begin_prices("", 4300, now + Duration::from_secs(599), &cx);
    assert!(!c.prices_busy());
    let later = now + Duration::from_secs(600);
    c.begin_prices("", 4300, later, &cx);
    assert!(c.prices_busy());
    c.prices = PricePhase::Discovering(Task::ready(Ok((
        vec![NinjaLeague {
            name: "B".into(),
            display_name: "B".into(),
        }],
        String::new(),
    ))));
    assert!(c.poll_prices("", later, &cx, dir.path()));
    c.begin_prices("", 4300, later, &cx);
    assert!(matches!(c.prices, PricePhase::Fetching(_)));
    assert!(c.cache.prices("").is_none());
    c.prices = PricePhase::Fetching(Task::ready(Err("offline".into())));
    assert!(c.poll_prices("", later, &cx, dir.path()));
    c.begin_prices("C", 4300, later, &cx);
    assert!(c.prices_busy());
    drop(std::mem::take(&mut c.prices));
    assert!(c.cache.prices("C").is_none());
    app.executor().run_until_parked();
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
        let settings = RuneNinjaSettings {
            enabled: true,
            hold_ctrl: true,
            controller_mode: !controller_mode,
            ..Default::default()
        };
        c.start(&cx, target, 1, capture, &settings, |_, _| {
            panic!("unexpected OCR")
        });
        assert!(c.retry.is_some());
        assert!(!c.ctrl.is_held());
        assert!(matches!(c.hold, RuneNinjaHoldState::Idle));
        app.executor().run_until_parked();
    }
}

#[gpui::test]
fn replaced_refresh_cannot_publish_queued_results(cx: &mut gpui::TestAppContext) {
    let published = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let app = cx.to_async();
    let start = |league| {
        let (tx, rx) = async_channel::unbounded();
        let out = published.clone();
        let task = app.spawn(async move |_| {
            while let Ok(value) = rx.recv().await {
                out.borrow_mut().push((league, value));
            }
        });
        (tx, task)
    };
    for late in ["disk", "league", "price", "failure"] {
        let (a, old) = start("A");
        cx.executor().run_until_parked();
        if matches!(late, "price" | "failure") {
            a.try_send("league").unwrap();
            cx.executor().run_until_parked();
            assert_eq!(published.borrow_mut().pop(), Some(("A", "league")));
        }
        a.try_send(late).unwrap();
        drop(old);
        let (b, middle) = start("B");
        b.try_send("failure").unwrap();
        drop(middle);
        let (current, task) = start("A");
        cx.executor().run_until_parked();
        assert!(published.borrow().is_empty());
        current.try_send("current").unwrap();
        cx.executor().run_until_parked();
        assert_eq!(published.borrow_mut().pop(), Some(("A", "current")));
        current.try_send("detached").unwrap();
        drop(task);
        cx.executor().run_until_parked();
        assert!(published.borrow().is_empty());
    }
}
