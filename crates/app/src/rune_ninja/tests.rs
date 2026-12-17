use super::*;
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
        assert!(c.capture_pending(7));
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
