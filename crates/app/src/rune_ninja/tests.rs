use super::*;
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
#[test]
fn latest_cache_wins() {
    let app = gpui::TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let mut c = RuneNinjaController::default();
    for id in 1..=3 {
        c.request = id;
        let snapshot = PriceSnapshot {
            league: "A".into(),
            fetched_unix_secs: id,
            items: [("rune".into(), id as f64)].into(),
        };
        assert!(c.accept_prices(id, snapshot, &app.to_async(), dir.path()));
    }
    let mut stale = c.cache.snapshot.clone().unwrap();
    stale.fetched_unix_secs = 1;
    assert!(!c.accept_prices(1, stale, &app.to_async(), dir.path()));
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
fn rune_ninja_release() {
    for debug in [true, false] {
        let mut c = RuneNinjaController::default();
        c.on_omni_press(2, debug);
        c.hold = RuneNinjaHoldState::WaitingCapture {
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
            capture_id: 7,
        };
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        c.on_omni_release(&mut cx, 1);
        assert_eq!(c.capture_pending(7), debug);
        assert!(c.omni_held_generation.is_none());
        c.on_omni_release(&mut cx, 2);
        assert_eq!(c.capture_pending(7), debug);
        assert!(c.omni_held_generation.is_none());
        c.cancel(&mut cx);
        assert!(!c.capture_pending(7));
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
    let mut loaded = economy::EconomyCache::load(dir.path());
    assert_eq!(cache.snapshot, loaded.snapshot);
    assert_eq!(cache.leagues, loaded.leagues);
    assert!(!loaded.begin("", 3699, now));
    assert!(loaded.begin("", 3700, now));
    loaded.failed(now);
    assert!(!loaded.begin("", 4300, now + std::time::Duration::from_secs(599)));
    assert!(loaded.begin("", 4300, now + std::time::Duration::from_secs(600)));
    loaded.set_leagues(
        vec![NinjaLeague {
            name: "B".into(),
            display_name: "B".into(),
        }],
        "",
    );
    assert!(!loaded.begin("", 4300, now));
    assert!(loaded.snapshot.is_none());
    loaded.failed(now);
    assert!(loaded.begin("C", 4300, now));
    assert!(loaded.snapshot.is_none());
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
