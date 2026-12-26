use super::*;

fn begin_town_press(menu: &mut MenuState) -> u64 {
    menu.begin_omni(
        1,
        OmniProfile::ShortLong,
        0,
        omni::Fallback::Search,
        None,
        Default::default(),
    )
}

fn busy_worker() -> (PasteWorker, impl FnOnce() -> PasteOutcome) {
    use crate::paste::tests::ChannelChatBackend;
    use std::sync::mpsc;

    let (entered_tx, entered) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (worker, results) = PasteWorker::start(
        ChannelChatBackend {
            gates: [(entered_tx, gate)].into(),
        },
        0,
    );
    worker.set_target(Some(1));
    worker.submit_chat("/hideout".into());
    entered.recv().unwrap();
    (worker, move || {
        release.send(()).unwrap();
        results.recv_blocking().unwrap()
    })
}

#[test]
fn recalled_map_cancels_the_first_search_before_wheel_mode() {
    use crate::ui::map_info::MapInfoWindow;
    let mut app = gpui::TestAppContext::single();
    let mut paste = PasteState::default();
    let first = paste
        .pick_generated("검색".into(), vec!["a".into(), "b".into()])
        .unwrap()
        .unwrap();
    let (worker, finish) = busy_worker();
    let first_id = first.id;
    assert!(paste.wheel.is_none());
    worker.submit(first);
    let mut menu = MenuState::default();
    let id = begin_town_press(&mut menu);
    let popup = finish_map_info_open(
        Ok(MapInfoWindow::test_open(&mut app)),
        &mut menu,
        &mut paste,
        None,
        &worker,
        true,
    )
    .unwrap();
    popup.close(&mut app.to_async());
    assert!(paste.pending_id().is_none());
    assert!(
        !menu.omni_hold(1, ActionPhase::Long, 500, 500),
        "맵을 연 뒤 구매 허용"
    );
    assert!(!menu.omni_copy(id, 1, None));
    assert_eq!(finish(), PasteOutcome::Cancelled { id: first_id });
}

#[test]
fn recalled_map_does_not_paste_the_next_search_on_a_queued_wheel_step() {
    check_queued_wheel_step(true);
    check_queued_wheel_step(false);
}

fn check_queued_wheel_step(recall: bool) {
    use crate::ui::map_info::MapInfoWindow;
    let mut app = gpui::TestAppContext::single();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let first = paste
        .pick_generated("검색".into(), vec!["chaos".into(), "divine".into()])
        .unwrap()
        .unwrap();
    assert_eq!(first.text, "chaos");
    paste.outcome(PasteOutcome::Done {
        id: first.id,
        restored: true,
    });
    paste.wheel.as_mut().unwrap().epoch = Some(7);

    let (worker, finish) = busy_worker();
    let press = begin_town_press(&mut menu);
    menu.open = Some(omni::MenuRequest::Universal);
    let step = paste
        .step_for_epoch(false, 7, Default::default())
        .unwrap()
        .unwrap();
    let step_id = step.id;
    assert_eq!(step.text, "divine");
    worker.submit_wheel(step, 7, false);
    let failed = finish_map_info_open(
        Err(anyhow::anyhow!("open failed")),
        &mut menu,
        &mut paste,
        None,
        &worker,
        recall,
    );
    assert!(failed.is_err());
    let done = finish();
    assert_eq!(
        done,
        PasteOutcome::Done {
            id: step_id,
            restored: true
        }
    );
    paste.outcome(done);
    let (worker, finish) = busy_worker();
    assert!(menu.omni_copy(press, 1, None));
    assert_eq!(menu.open, Some(omni::MenuRequest::Universal));
    let queued = paste
        .step_for_epoch(false, 7, Default::default())
        .unwrap()
        .unwrap();
    assert_eq!(queued.text, "chaos");

    let id = queued.id;
    worker.submit_wheel(queued, 7, false);
    let popup = finish_map_info_open(
        Ok(MapInfoWindow::test_open(&mut app)),
        &mut menu,
        &mut paste,
        None,
        &worker,
        recall,
    )
    .unwrap();
    assert_eq!(menu.open, None);
    assert_eq!(finish(), PasteOutcome::Cancelled { id });
    assert_eq!(menu.omni_hold(1, ActionPhase::Long, 500, 500), !recall);
    assert!(paste.step_for_epoch(false, 7, Default::default()).is_none());
    assert!(paste.pending_id().is_none());
    paste.outcome(PasteOutcome::Done { id, restored: true });
    assert!(paste.wheel.is_none());
    popup.close(&mut app.to_async());
}

#[test]
fn settings_notice_hides_native_error_chain() {
    let error = anyhow::anyhow!("Access denied: private-dir-xyz").context("CreateWindowEx");
    let notice = settings_open_failed(error);
    assert_eq!(notice.text, "설정 창을 열지 못했습니다. 다시 시도하세요");
    assert_eq!(notice.detail, None);
}

#[test]
#[ignore = "requires a native Windows desktop and low-level hooks"]
fn attachment_stop_closes_open_map_info_before_joining_hook_and_allows_reconnect() {
    use crate::ui::{
        map_info::{MapInfoPlacement, MapInfoView, MapInfoWindow},
        theme::Theme,
    };
    use exile_core::{input::Bindings, settings::Timing};
    use exile_platform::{
        Hwnd,
        hook::{GameTarget, HookThread},
    };
    use futures::FutureExt as _;
    use std::panic::{AssertUnwindSafe, resume_unwind};

    let rect = PhysicalRect {
        x: 100,
        y: 100,
        width: 800,
        height: 600,
    };
    let result = Rc::new(RefCell::new(None));
    let test_result = Rc::clone(&result);
    exile_platform::dpi::enable_per_monitor_v2().unwrap();
    gpui_platform::application().run(move |cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        });
        let host = crate::overlay::open_hidden_overlay(
            cx,
            crate::overlay::WindowTheme::Overlay(exile_core::settings::OverlayKind::MapInfo),
            rect,
            1.,
            |_, _| MapInfoView::new(map_report(), false),
        )
        .unwrap();
        cx.spawn(async move |cx| {
            let outcome = AssertUnwindSafe(async {
                let start = || {
                    HookThread::start(
                        GameTarget {
                            pid: u32::MAX,
                            hwnd: Hwnd(0),
                        },
                        std::array::from_fn(|_| Bindings::empty()),
                        &Timing::default(),
                    )
                    .unwrap()
                };
                let (hook, inbox) = start();
                let hook = Rc::new(hook);
                let weak = Rc::downgrade(&hook);
                let mut popup = MapInfoWindow::open(
                    cx,
                    MapInfoView::new(map_report(), false),
                    rect,
                    1.,
                    None,
                    |_, _| {},
                )
                .unwrap();
                popup.watch(Rc::clone(&hook));
                let deadline = Instant::now() + Duration::from_secs(2);
                while !matches!(popup.place(cx, rect, || true), MapInfoPlacement::Shown) {
                    assert!(Instant::now() < deadline, "map panel watcher did not arm");
                    cx.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                }
                assert_eq!(Rc::strong_count(&hook), 2);
                let panel_id = popup.id();
                let (capture, captures) = crate::capture_worker::CaptureWorker::start_with(|| {
                    crate::capture_worker::WgcSource::new(Hwnd(0))
                });
                let attached = Attached {
                    attachment_id: 1,
                    game: exile_platform::game::Game {
                        pid: u32::MAX,
                        hwnd: Hwnd(0),
                        exe_path: PathBuf::new(),
                    },
                    rect,
                    scale: 1.,
                    hook: Some(hook),
                    hook_rx: None,
                    hook_feedback: None,
                    log: None,
                    log_path: PathBuf::new(),
                    game_keys: Default::default(),
                    log_pump: None,
                    pumps: Vec::new(),
                    capture,
                    captures,
                };
                Attached::stop_after_closing_map_info(Some(attached), Some(popup), cx).await;
                assert!(weak.upgrade().is_none());
                assert!(inbox.events.is_closed());
                assert!(cx.update(|cx| cx.windows().iter().all(|w| w.window_id() != panel_id)));
                let (reconnected, _) = start();
                cx.background_executor()
                    .spawn(async move { reconnected.join().unwrap() })
                    .await;
            })
            .catch_unwind()
            .await;
            *test_result.borrow_mut() = Some(outcome);
            cx.update(|cx| cx.quit());
            let _ = host;
        })
        .detach();
    });
    if let Err(panic) = result.borrow_mut().take().expect("teardown test completed") {
        resume_unwind(panic);
    }
}

#[test]
fn a_vanished_settings_window_reports_its_id_once() {
    let mut door = SettingsDoor::<u64>::new();
    let mut host = VanishedSettings::default();
    door.open = Some((4, 4));
    assert!(!door.is_open(&mut host));
    assert!(!door.is_open(&mut host));
    assert_eq!(host.0, [4]);
}

#[test]
fn tray_calibration_outlives_foreground_loss_in_either_order() {
    for request_first in [false, true] {
        let (tx, rx) = async_channel::unbounded();
        let epoch = omni::ForegroundEpoch::default();
        let mut state = RuntimeAppState {
            game: Game::Poe1,
            saved: Loaded {
                value: AppState::default(),
                writable: false,
                notices: vec![],
            },
            guide_fade: GuideFadeWatch::default(),
            debug_open: false,
            tray_calibration: false,
        };
        if request_first {
            state.tray_calibration = true;
        }
        epoch.foreground(false);
        tx.try_send(campaign_foreground_loss(Instant::now()))
            .unwrap();
        assert!(matches!(
            rx.try_recv().ok(),
            Some(MenuInput::Tracking(TrackingInput::Foreground {
                on: false,
                ..
            }))
        ));
        if !request_first {
            state.tray_calibration = true;
        }
        assert!(
            state
                .take_tray_calibration(|| false, epoch.current())
                .is_none()
        );
        assert!(
            matches!(state.take_tray_calibration(|| true,epoch.current()),Some(MenuInput::Ui{event:SearchMenuEvent::Calibrate { opening_id: None },generation}) if generation == epoch.current())
        );
        assert!(
            state
                .take_tray_calibration(|| true, epoch.current())
                .is_none()
        );
    }
}

#[test]
fn keyboard_install_status_tracks_startup_reinstall_and_detach_without_debug_stats() {
    let mut debug = DebugState::default();
    let failure = std::io::Error::from_raw_os_error(1428);
    record_hook_install(&mut debug, Some(&failure));
    assert_eq!(debug.key_start_error.as_deref(), Some("오류 1428"));
    assert!(!debug.hook_ready);
    record_hook_install(&mut debug, None);
    assert!(debug.key_start_error.is_none());
    assert!(debug.hook_ready);
    assert!(debug.stats.is_none());

    let stats = exile_platform::hook::StatsSnapshot {
        last_event_ms: 0,
        overflow: 0,
        passthrough: 0,
        reinstalls: 0,
        last_install_error: Some(1428),
        mouse_hook_installed: false,
        wheel_active: false,
    };
    assert!(debug.refresh_hook_install(stats));
    assert!(!debug.hook_ready);
    assert!(debug.key_start_error.is_some());
    assert!(debug.stats.is_none());
    assert!(
        debug.refresh_hook_install(exile_platform::hook::StatsSnapshot {
            last_install_error: None,
            ..stats
        })
    );
    assert!(debug.hook_ready);
    assert!(debug.key_start_error.is_none());
    assert!(debug.stats.is_none());

    debug.clear_hook();
    assert!(!debug.hook_ready);
    assert!(debug.stats.is_none());
    assert!(debug.key_start_error.is_none());
}

#[test]
fn toggle_debug_shares_tray_state() {
    let (menus, menu_rx) = async_channel::unbounded();
    let epoch = omni::ForegroundEpoch::default();
    let mut state = RuntimeAppState {
        game: Game::Poe1,
        saved: Loaded {
            value: AppState::default(),
            writable: false,
            notices: Vec::new(),
        },
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
        tray_calibration: false,
    };
    let press = |state: &mut RuntimeAppState, phase, generation, foreground| {
        menus
            .try_send(MenuInput::Hook {
                event: HookEvent::Action {
                    action: Action {
                        key: ActionKey::ToggleDebug,
                        phase,
                    },
                    at: 0,
                    mode_ticket: 0,
                    alt: false,
                },
                generation,
            })
            .unwrap();
        let MenuInput::Hook {
            event: HookEvent::Action { action, .. },
            generation,
        } = menu_rx.try_recv().unwrap()
        else {
            unreachable!()
        };
        if accepts_action(
            action,
            Some(&Settings::default()),
            &epoch,
            generation,
            || foreground,
        ) {
            state.toggle_debug(None);
        }
        assert!(
            menu_rx.is_empty(),
            "토글 입력은 다른 명령으로 넘어가지 않는다"
        );
    };
    let now = epoch.current();

    assert!(state.toggle_debug(None));
    assert!(state.debug_open);
    press(&mut state, ActionPhase::Release, now, true);
    assert!(state.debug_open, "뗌은 패널을 바꾸지 않는다");
    press(&mut state, ActionPhase::Press, now, true);
    assert!(!state.debug_open);

    press(&mut state, ActionPhase::Press, now, true);
    assert!(state.debug_open);
    assert!(!state.toggle_debug(None));
    assert!(!state.debug_open);

    press(&mut state, ActionPhase::Press, now, false);
    press(&mut state, ActionPhase::Press, now.wrapping_sub(1), true);
    assert!(!state.debug_open);

    assert!(state.toggle_debug(None));
    assert!(state.debug_open);
}

#[test]
fn disabled_actions_in_the_queue_cannot_toggle_panels_or_change_the_guide() {
    let epoch = omni::ForegroundEpoch::default();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    settings.cheatsheets.enabled = false;
    settings.qol.alarm_enabled = false;
    settings.qol.notepad_enabled = false;
    settings.anoints.enabled = false;
    settings.map_tracker.enabled = false;
    let mut state = RuntimeAppState {
        game: Game::Poe1,
        saved: Loaded {
            value: AppState::default(),
            writable: false,
            notices: Vec::new(),
        },
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
        tray_calibration: false,
    };
    for key in [
        ActionKey::ToggleGuide,
        ActionKey::ToggleCheatSheet,
        ActionKey::ToggleAlarm,
        ActionKey::ToggleNotepad,
        ActionKey::QuickNote,
        ActionKey::ToggleAnoints,
        ActionKey::ToggleMapTracker,
        ActionKey::PortalReminder,
        ActionKey::GuideNext,
        ActionKey::ToggleSettings,
    ] {
        let accepted = accepts_action(
            Action {
                key,
                phase: ActionPhase::Press,
            },
            Some(&settings),
            &epoch,
            epoch.current(),
            || true,
        );
        if accepted && key == ActionKey::ToggleGuide {
            state.toggle_window(SavedWindow::Guide, 1, Path::new("app.json"), None);
        }
        assert_eq!(accepted, key == ActionKey::ToggleSettings, "{key:?}");
    }
    assert!(
        state.saved.value.guide_open,
        "꺼진 가이드에 대기 중이던 키가 표시 상태를 바꿨습니다"
    );
}

#[test]
fn cheatsheet_hotkey_routes_only_a_current_foreground_press() {
    check_press(ActionKey::ToggleCheatSheet, &Settings::default());
}

#[test]
fn map_tracker_hotkey_routes_current_foreground_presses_in_both_games() {
    for game in Game::ALL {
        let settings = Settings {
            game,
            ..Settings::default()
        };
        check_press(ActionKey::ToggleMapTracker, &settings);
    }
}

fn check_press(key: ActionKey, settings: &Settings) {
    let epoch = omni::ForegroundEpoch::default();
    let current = epoch.current();
    for (phase, generation, attached, foreground, expected) in [
        (ActionPhase::Press, current, true, true, true),
        (ActionPhase::Release, current, true, true, false),
        (ActionPhase::Press, current, true, false, false),
        (ActionPhase::Press, current, false, true, false),
        (
            ActionPhase::Press,
            current.wrapping_sub(1),
            true,
            true,
            false,
        ),
    ] {
        let action = Action { key, phase };
        assert_eq!(
            accepts_action(
                action,
                attached.then_some(settings),
                &epoch,
                generation,
                || foreground
            ),
            expected,
            "{key:?} {:?} {phase:?} generation={generation} attached={attached} foreground={foreground}",
            settings.game
        );
    }
}

#[test]
fn pending_map_tracker_hotkey_can_be_set_and_cleared() {
    let mut settings = PendingSettings::new(Settings::default());
    let key = Hotkey::parse("Ctrl+F8").unwrap();
    settings.set(
        SettingKey::ToggleMapTracker,
        PendingValue::Hotkey(Some(key)),
    );
    assert_eq!(settings.pending().hotkeys.toggle_map_tracker, Some(key));
    assert_eq!(settings.changed_count(), 1);

    settings.set(SettingKey::ToggleMapTracker, PendingValue::Hotkey(None));
    assert_eq!(settings.pending().hotkeys.toggle_map_tracker, None);
    assert_eq!(settings.changed_count(), 0);
}

#[test]
fn map_info_setting_edits_preserve_cheatsheet_binding() {
    let mut settings = PendingSettings::new(Settings::default());
    let key = Hotkey::parse("Ctrl+F8").unwrap();
    settings.set(
        SettingKey::ToggleCheatSheet,
        PendingValue::Hotkey(Some(key)),
    );
    settings.set(SettingKey::MapInfoEnabled, PendingValue::Bool(false));
    assert_eq!(settings.changed_count(), 2);
    assert_eq!(settings.pending().hotkeys.toggle_cheatsheet, Some(key));
    assert!(!settings.pending().map_info.enabled);

    settings.set(SettingKey::ToggleCheatSheet, PendingValue::Hotkey(None));
    assert_eq!(settings.changed_count(), 1);
    settings.revert();
    assert_eq!(settings.changed_count(), 0);
    assert!(settings.pending().map_info.enabled);
}

#[test]
fn settings_door_reopens_the_last_section_and_shutdown_does_not_activate() {
    let mut door = SettingsDoor::new();
    let mut host = RecordingSettings::default();
    door.open(&mut host, SettingsSection::Advanced).unwrap();
    assert_eq!(host.0, ["open 1 advanced", "show 1"]);
    let (_, window) = door.open.as_ref().unwrap();
    window.1.set(SettingsSection::Guide);
    door.close(&mut host, None);
    door.open(&mut host, door.last_section()).unwrap();
    assert_eq!(host.0[2..], ["close 1", "open 2 guide", "show 2"]);
}

#[test]
fn opening_a_section_moves_the_open_settings_window_to_it() {
    let mut door = SettingsDoor::new();
    let mut host = RecordingSettings::default();
    door.open(&mut host, SettingsSection::Advanced).unwrap();
    door.open(&mut host, SettingsSection::SearchStrings)
        .unwrap();
    assert_eq!(host.0[2..], ["select 1 search-strings", "show 1"]);
    assert_eq!(door.last_section(), SettingsSection::SearchStrings);
    host.0.clear();
    door.open(&mut host, SettingsSection::SearchStrings)
        .unwrap();
    assert_eq!(host.0, ["show 1"]);
}

#[test]
fn in_game_settings_toggle_confirms_each_kind_of_draft_before_game_handoff() {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use crate::ui::settings_window::SettingsEvent;

    for (section, draft) in [
        (SettingsSection::General, None),
        (
            SettingsSection::Advanced,
            Some(("settings-datapack_dir", "settings-apply-band")),
        ),
        (
            SettingsSection::SearchStrings,
            Some(("search-list-name", "search-dirty")),
        ),
    ] {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(crate::ui::theme::Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            });
        });
        let dir = tempfile::tempdir().unwrap();
        // 주석이 있는 검색 목록은 저장을 눌러야 저장한다.
        std::fs::write(
            dir.path().join("search_strings.toml"),
            "# 주석\n[[list]]\nid = \"vendor\"\nname = \"상인\"\n",
        )
        .unwrap();
        let settings = app.new(|_| {
            SettingsStore::new(
                Settings::default(),
                dir.path().join("settings.toml"),
                dir.path().join("search_strings.toml"),
                restart::spawn,
            )
        });
        let model = app.new(|_| SessionModel {
            session: reconnect_session(slot_with_saved_area("1_1_town")),
            debug: DebugState::default(),
            force_redraw: false,
        });
        let handle = app.add_window(|window, cx| {
            SettingsWindow::new(settings.clone(), model, Vec::new(), section, window, cx)
        });
        let view = handle.root(&mut app).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let close_requested = Rc::new(Cell::new(false));
        let mut forward = settings_events(tx, 1, close_requested.clone());
        // 창을 열면 GameKeysRead도 나오므로 넘기지 않는다.
        let _events = app.update(|cx| {
            cx.subscribe(&view, move |view, event: &SettingsEvent, cx| {
                if !matches!(event, SettingsEvent::GameKeysRead { .. }) {
                    forward(view, event, cx);
                }
            })
        });
        let mut async_app = app.to_async();
        let mut host = RecordingSettings(
            Vec::new(),
            Some(Box::new(move |id| {
                assert_eq!(id, 1);
                handle.update(&mut async_app, |view, _, cx| view.request_close(cx))?;
                Ok(!close_requested.get())
            })),
        );
        let mut door = SettingsDoor::new();
        door.open(&mut host, section).unwrap();
        host.0.clear();

        let cx = VisualTestContext::from_window(*handle, &app).into_mut();
        cx.run_until_parked();
        if let Some((field, dirty)) = draft {
            let center = cx.debug_bounds(field).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input("Synthetic draft");
            cx.run_until_parked();
            assert!(cx.debug_bounds(dirty).is_some());
        }

        door.toggle(&mut host).unwrap();
        if draft.is_some() {
            cx.run_until_parked();
            assert!(cx.debug_bounds("settings-close-warning").is_some());
            assert!(door.open.is_some());
            assert!(rx.is_empty());
            assert_eq!(std::mem::take(&mut host.0), ["request close 1", "show 1"]);
            door.toggle(&mut host).unwrap();
            cx.run_until_parked();
            assert!(cx.debug_bounds("settings-close-warning").is_some());
            assert!(rx.is_empty());
            assert_eq!(std::mem::take(&mut host.0), ["request close 1", "show 1"]);
            let discard = cx.debug_bounds("settings-close-discard").unwrap().center();
            cx.simulate_click(discard, Modifiers::default());
        }

        let requested: &[&str] = if draft.is_some() {
            &[]
        } else {
            &["request close 1"]
        };
        assert!(door.open.is_some());
        assert_eq!(host.0, requested);
        let close = rx.try_recv().unwrap();
        let MenuInput::Settings(id, SettingsEvent::Close) = close else {
            panic!("설정 닫기 누락")
        };
        assert_eq!(id, 1);
        door.finish_close(&mut host, Some(id), true);
        assert!(door.open.is_none());
        assert_eq!(host.0[requested.len()..], ["activate game", "close 1"]);
        assert!(rx.is_empty());
    }
}

#[test]
fn active_settings_closes_on_its_own_hotkey() {
    use exile_core::input::Action;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use crate::ui::theme::Theme;

    let toggle = |phase| HookEvent::Action {
        action: Action {
            key: ActionKey::ToggleSettings,
            phase,
        },
        at: 0,
        mode_ticket: 0,
        alt: false,
    };
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        })
    });
    let model = app.new(|_| SessionModel {
        session: reconnect_session(slot_with_saved_area("1_1_town")),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let _hook_task = app.update(|cx| {
        hook_pump(
            cx,
            model.clone(),
            hook_rx,
            menus.clone(),
            Rc::new(worker),
            epoch.clone(),
            unused_hook_feedback(),
        )
    });
    let mut door = SettingsDoor::new();
    let mut host = RecordingSettings::default();
    let mut drain = |app: &TestAppContext, host: &mut RecordingSettings| {
        app.run_until_parked();
        let foreground = model.read_with(app, |m, _| m.debug.game_foreground);
        while let Ok(event) = menu_rx.try_recv() {
            #[expect(
                clippy::wildcard_enum_match_arm,
                reason = "이 시험이 다루는 입력만 고른다"
            )]
            match event {
                MenuInput::Hook {
                    event: HookEvent::Action { action, .. },
                    generation,
                } if action.key == ActionKey::ToggleSettings
                    && accepts_action(
                        action,
                        Some(&Settings::default()),
                        &epoch,
                        generation,
                        || foreground,
                    ) =>
                {
                    door.toggle(host).unwrap()
                }
                MenuInput::Settings(id, SettingsEvent::Close) => {
                    door.finish_close(host, Some(id), true)
                }
                _ => {}
            }
        }
        std::mem::take(&mut host.0)
    };

    let dir = std::env::temp_dir().join(format!("settings-toggle-{}", std::process::id()));
    let settings_file = dir.join("settings.toml");
    let mut base = Settings::default();
    base.hotkeys.toggle_settings = Some(exile_core::settings::Hotkey::parse("F2").unwrap());
    let ui_settings = app.new(|_| {
        SettingsStore::new(
            base,
            settings_file.clone(),
            dir.join("search_strings.toml"),
            restart::spawn,
        )
    });
    let model_for_window = ui_settings.clone();
    let session_for_window = model.clone();
    let handle = app.add_window(move |window, cx| {
        SettingsWindow::new(
            model_for_window,
            session_for_window,
            vec!["Gulim".into()],
            SettingsSection::General,
            window,
            cx,
        )
    });
    let view = handle.root(&mut app).unwrap();
    let _events =
        app.update(|cx| cx.subscribe(&view, settings_events(menus.clone(), 1, Rc::default())));
    let window = VisualTestContext::from_window(*handle, &app).into_mut();
    window.run_until_parked();
    let mut click = |selector| {
        let bounds = window.debug_bounds(selector).unwrap();
        window.simulate_click(bounds.center(), Modifiers::default());
    };

    hooks.try_send(HookEvent::Foreground(true)).unwrap();
    assert!(drain(&app, &mut host).is_empty());
    hooks.try_send(toggle(ActionPhase::Press)).unwrap();
    assert_eq!(drain(&app, &mut host), ["open 1 general", "show 1"]);
    hooks.try_send(toggle(ActionPhase::Release)).unwrap();
    assert!(drain(&app, &mut host).is_empty());

    hooks.try_send(HookEvent::Foreground(false)).unwrap();
    hooks.try_send(toggle(ActionPhase::Press)).unwrap();
    assert!(drain(&app, &mut host).is_empty());
    click("settings-size-plus");
    assert_eq!(app.read(|cx| cx.global::<Theme>().font_size), 15);
    click("settings-close");
    assert_eq!(drain(&app, &mut host), ["activate game", "close 1"]);

    hooks.try_send(HookEvent::Foreground(true)).unwrap();
    hooks.try_send(toggle(ActionPhase::Press)).unwrap();
    assert_eq!(drain(&app, &mut host), ["open 2 general", "show 2"]);
    hooks.try_send(HookEvent::Foreground(false)).unwrap();
    hooks.try_send(HookEvent::Foreground(true)).unwrap();
    hooks.try_send(toggle(ActionPhase::Press)).unwrap();
    assert_eq!(drain(&app, &mut host), ["request close 2"]);
    menus
        .try_send(MenuInput::Settings(2, SettingsEvent::Close))
        .unwrap();
    assert_eq!(drain(&app, &mut host), ["activate game", "close 2"]);

    menus
        .try_send(MenuInput::Hook {
            event: toggle(ActionPhase::Press),
            generation: epoch.current().wrapping_sub(1),
        })
        .unwrap();
    assert!(drain(&app, &mut host).is_empty());
    hooks.try_send(toggle(ActionPhase::Press)).unwrap();
    assert_eq!(drain(&app, &mut host), ["open 3 general", "show 3"]);
    click("settings-close");
    assert!(drain(&app, &mut host).is_empty());
    door.open(&mut host, door.last_section()).unwrap();
    assert_eq!(std::mem::take(&mut host.0), ["show 3"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn captured_rune_ninja_debug_chord_resets_paste_and_skips_copy() {
    let epoch = omni::ForegroundEpoch::default();
    let mut disabled = Settings::default();
    disabled.rune_ninja.enabled = false;
    for phase in [ActionPhase::Press, ActionPhase::Release] {
        let action = Action {
            key: ActionKey::RuneNinjaDebug,
            phase,
        };
        assert!(accepts_action(
            action,
            Some(&disabled),
            &epoch,
            epoch.current(),
            || true
        ));
        assert!(!accepts_action(
            action,
            Some(&disabled),
            &epoch,
            epoch.current().wrapping_sub(1),
            || true
        ));
    }
    let input = OmniInput::from_action(
        Action {
            key: ActionKey::RuneNinjaDebug,
            phase: ActionPhase::Press,
        },
        13,
        true,
        5,
    );
    assert!(!input.rune_debug(Game::Poe2, &disabled.rune_ninja));
    let settings = exile_core::settings::RuneNinjaSettings {
        enabled: true,
        troubleshoot: true,
        ..Default::default()
    };
    let debug = input.rune_debug(Game::Poe2, &settings);
    let mut controller = crate::rune_ninja::RuneNinjaController::new(|_| unreachable!());
    controller.on_omni_press(input.generation, debug);
    assert!(controller.debug_requested(true));
    let mut menu = MenuState::new(Game::Poe2);
    let mut paste = PasteState::default();
    paste
        .pick_generated("상인".into(), vec!["a".into()])
        .unwrap()
        .unwrap();
    let search = SearchStrings::parse(
        std::path::Path::new("search_strings.toml"),
        "[[list]]\nid = 'a'\nname = 'a'\n[[list.entry]]\nname = 'a'\nstrings = ['a']\n",
    )
    .unwrap();
    let profile = input.press_profile(false, false).unwrap();
    assert!(!menu.close_for_omni(&mut paste, || false));
    assert!(paste.pending_id().is_none());
    let id = menu.begin_omni(
        input.generation,
        profile,
        input.at,
        omni::Fallback::Search,
        None,
        Default::default(),
    );
    input.submit(
        &mut menu,
        id,
        (&search, &TemplateCache::default()),
        (!debug).then_some(|_| panic!("디버그 누름은 복사하지 않는다")),
        || {
            Ok(CaptureContext {
                method: CaptureMethod::GraphicsCapture,
                client_size: (800, 600),
                scale: 1.,
                hdr: false,
            })
        },
        |_, _, _| unreachable!(),
    );
    assert!(matches!(
        menu.omni_effect(
            omni::OmniContext::new(&Default::default()),
            input.generation,
            |_| unreachable!(),
            &search,
            || unreachable!(),
            &TemplateCache::default()
        ),
        MenuEffect::Open(omni::MenuRequest::All)
    ));
}
