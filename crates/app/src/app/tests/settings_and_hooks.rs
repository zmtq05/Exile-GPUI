use super::*;

#[test]
#[ignore = "requires a native Windows desktop and low-level hooks"]
fn attachment_stop_closes_open_map_info_before_joining_hook_and_allows_reconnect() {
    use crate::ui::{
        map_info::{MapInfoPlacement, MapInfoView, MapInfoWindow},
        theme::Theme,
    };
    use exile_core::{input::Bindings, map_info::MapReport, settings::Timing};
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
    let report = || MapReport {
        title: "Synthetic map".into(),
        item_rarity: None,
        tier: Some(1),
        quantity: None,
        atlas_loot: None,
        rarity: None,
        pack_size: None,
        waystone: None,
        unidentified: false,
        corrupted: false,
        explicit_lines: 0,
        mods: Vec::new(),
        unknown_mods: Vec::new(),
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
        });
        let host = crate::overlay::open_hidden_overlay(cx, rect, 1., |_, _| {
            MapInfoView::new(report(), false)
        })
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
                    MapInfoView::new(report(), false),
                    rect,
                    1.,
                    None,
                    Some(Rc::clone(&hook)),
                    |_, _| {},
                )
                .unwrap();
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
    let mut door = SettingsDoor::<u64>::default();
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
            guide_open: true,
            guide_fade: GuideFadeWatch::default(),
            debug_open: false,
            tray_calibration: false,
        };
        if request_first {
            state.tray_calibration = true;
        }
        epoch.foreground(false);
        tx.try_send(MenuInput::Hook {
            event: HookEvent::Foreground(false),
            generation: epoch.current(),
        })
        .unwrap();
        assert!(matches!(
            state.next_menu_input(
                || rx.try_recv().ok(),
                Some(&Settings::default()),
                &epoch,
                || false,
                None,
                false
            ),
            Some(MenuInput::Hook { .. })
        ));
        if !request_first {
            state.tray_calibration = true;
        }
        assert!(
            state
                .next_menu_input(
                    || rx.try_recv().ok(),
                    Some(&Settings::default()),
                    &epoch,
                    || false,
                    None,
                    false
                )
                .is_none()
        );
        assert!(
            matches!(state.next_menu_input(|| rx.try_recv().ok(), Some(&Settings::default()), &epoch, || true, None,false),
            Some(MenuInput::Ui { event: SearchMenuEvent::Calibrate, generation }) if generation == epoch.current())
        );
        assert!(
            state
                .next_menu_input(
                    || rx.try_recv().ok(),
                    Some(&Settings::default()),
                    &epoch,
                    || true,
                    None,
                    false
                )
                .is_none()
        );
    }
}

#[test]
fn keyboard_install_status_tracks_startup_reinstall_and_detach_without_debug_stats() {
    let session = reconnect_session(slot_with_saved_area("1_1_1"));
    let mut debug = DebugState::default();
    let failure = std::io::Error::from_raw_os_error(1428);
    assert!(connect_hook::<RecordingHook>(Err(failure), &session, &mut debug).is_err());
    assert!(debug.key_start_error.as_deref().unwrap().contains("1428"));
    assert!(!debug.hook_ready);
    connect_hook(
        Ok((RecordingHook::default(), empty_hook_inbox())),
        &session,
        &mut debug,
    )
    .unwrap();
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
        guide_open: true,
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
        tray_calibration: false,
    };
    let hook = RecordingDebug::default();
    let hook_log = || hook.0.borrow().clone();
    let press = |state: &mut RuntimeAppState, phase, generation, foreground| {
        menus
            .try_send(MenuInput::Hook {
                event: HookEvent::Action {
                    action: Action {
                        key: ActionKey::ToggleDebug,
                        phase,
                    },
                    at: 0,
                },
                generation,
            })
            .unwrap();
        let rest = state.next_menu_input(
            || menu_rx.try_recv().ok(),
            Some(&Settings::default()),
            &epoch,
            || foreground,
            Some(&hook),
            false,
        );
        assert!(rest.is_none(), "토글 입력은 다른 명령으로 넘어가지 않는다");
    };
    let now = epoch.current();

    assert!(state.toggle_debug(Some(&hook)));
    assert!(state.debug_open);
    assert_eq!(hook_log(), [true]);
    press(&mut state, ActionPhase::Release, now, true);
    assert!(state.debug_open, "뗌은 패널을 바꾸지 않는다");
    assert_eq!(hook_log(), [true], "뗌은 기록 설정도 바꾸지 않는다");
    press(&mut state, ActionPhase::Press, now, true);
    assert!(!state.debug_open);
    assert_eq!(hook_log(), [true, false]);

    press(&mut state, ActionPhase::Press, now, true);
    assert!(state.debug_open);
    assert!(!state.toggle_debug(Some(&hook)));
    assert!(!state.debug_open);
    assert_eq!(hook_log(), [true, false, true, false]);

    press(&mut state, ActionPhase::Press, now, false);
    press(&mut state, ActionPhase::Press, now.wrapping_sub(1), true);
    assert!(!state.debug_open);
    assert_eq!(hook_log(), [true, false, true, false]);

    assert!(state.toggle_debug(None));
    assert!(state.debug_open);
    assert_eq!(hook_log(), [true, false, true, false]);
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
        guide_open: true,
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
        tray_calibration: false,
    };
    let mut events = [
        ActionKey::ToggleGuide,
        ActionKey::ToggleCheatSheet,
        ActionKey::ToggleAlarm,
        ActionKey::ToggleNotepad,
        ActionKey::ToggleAnoints,
        ActionKey::ToggleMapTracker,
        ActionKey::PortalReminder,
        ActionKey::GuideNext,
        ActionKey::ToggleSettings,
    ]
    .into_iter()
    .map(|key| MenuInput::Hook {
        event: HookEvent::Action {
            action: Action {
                key,
                phase: ActionPhase::Press,
            },
            at: 0,
        },
        generation: epoch.current(),
    });
    let next = state.next_menu_input(
        || events.next(),
        Some(&settings),
        &epoch,
        || true,
        None,
        false,
    );
    assert!(
        state.guide_open,
        "꺼진 가이드에 대기 중이던 키가 표시 상태를 바꿨습니다"
    );
    assert!(matches!(
        next,
        Some(MenuInput::Hook {
            event: HookEvent::Action {
                action: Action {
                    key: ActionKey::ToggleSettings,
                    ..
                },
                ..
            },
            ..
        })
    ));
}

#[test]
fn cheatsheet_hotkey_routes_only_a_current_foreground_press() {
    let epoch = omni::ForegroundEpoch::default();
    let current = epoch.current();
    let mut state = RuntimeAppState {
        game: Game::Poe1,
        saved: Loaded {
            value: AppState::default(),
            writable: false,
            notices: Vec::new(),
        },
        guide_open: true,
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
        tray_calibration: false,
    };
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
        let mut event = Some(MenuInput::Hook {
            event: HookEvent::Action {
                action: Action {
                    key: ActionKey::ToggleCheatSheet,
                    phase,
                },
                at: 0,
            },
            generation,
        });
        let routed = state.next_menu_input(
            || event.take(),
            attached.then_some(&Settings::default()),
            &epoch,
            || foreground,
            None,
            false,
        );
        if expected {
            assert!(matches!(routed, Some(MenuInput::ToggleCheatSheet)));
        } else {
            assert!(routed.is_none());
        }
    }
}

#[test]
fn map_tracker_hotkey_routes_current_foreground_presses_in_both_games() {
    let epoch = omni::ForegroundEpoch::default();
    let current = epoch.current();
    for game in Game::ALL {
        let mut state = RuntimeAppState {
            game,
            saved: Loaded {
                value: AppState::default(),
                writable: false,
                notices: Vec::new(),
            },
            guide_open: true,
            guide_fade: GuideFadeWatch::default(),
            debug_open: false,
            tray_calibration: false,
        };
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
            let mut event = Some(MenuInput::Hook {
                event: HookEvent::Action {
                    action: Action {
                        key: ActionKey::ToggleMapTracker,
                        phase,
                    },
                    at: 0,
                },
                generation,
            });
            let routed = state.next_menu_input(
                || event.take(),
                attached.then_some(&Settings::default()),
                &epoch,
                || foreground,
                None,
                false,
            );
            if expected {
                assert!(
                    matches!(routed, Some(MenuInput::ToggleMapTracker)),
                    "{game:?}"
                );
            } else {
                assert!(routed.is_none(), "{game:?} {phase:?}");
            }
        }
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
    let mut door = SettingsDoor::default();
    let mut host = RecordingSettings::default();
    door.open(&mut host, SettingsSection::Advanced).unwrap();
    assert_eq!(host.0, ["open 1 advanced", "show 1"]);
    let (_, window) = door.open.as_ref().unwrap();
    host.section_handle(window).set(SettingsSection::Guide);
    door.close(&mut host, None);
    door.open(&mut host, door.last_section()).unwrap();
    assert_eq!(host.0[2..], ["close 1", "open 2 guide", "show 2"]);
}

#[test]
fn in_game_settings_toggle_confirms_each_kind_of_draft_before_game_handoff() {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use crate::ui::settings_window::SettingsEvent;

    for (section, draft) in [
        (SettingsSection::General, None),
        (
            SettingsSection::Advanced,
            Some(("settings-log_file", "settings-apply-band")),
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
            });
        });
        let dir = tempfile::tempdir().unwrap();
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
        // 이 PC에 게임 설정 파일이 있을 때만 GameKeysRead가 나오므로 넘기지 않는다.
        let _events = app.update(|cx| {
            cx.subscribe(&view, move |view, event: &SettingsEvent, cx| {
                if !matches!(event, SettingsEvent::GameKeysRead { .. }) {
                    forward(view, event, cx);
                }
            })
        });
        // 설정 파일이 없는 PC에서도 위 필터를 거치게 한다.
        view.update(&mut app, |_, cx| {
            cx.emit(SettingsEvent::GameKeysRead {
                game: exile_core::game::Game::Poe1,
                keys: Default::default(),
            });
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
        let mut door = SettingsDoor::default();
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

        let toggle = MenuInput::Hook {
            event: HookEvent::Action {
                action: Action {
                    key: ActionKey::ToggleSettings,
                    phase: ActionPhase::Press,
                },
                at: 0,
            },
            generation: 0,
        };
        settings_input(&mut door, &mut host, &toggle)
            .unwrap()
            .unwrap();
        if draft.is_some() {
            cx.run_until_parked();
            assert!(cx.debug_bounds("settings-close-warning").is_some());
            assert!(door.open.is_some());
            assert!(rx.is_empty());
            assert_eq!(std::mem::take(&mut host.0), ["request close 1", "show 1"]);
            settings_input(&mut door, &mut host, &toggle)
                .unwrap()
                .unwrap();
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
        assert!(matches!(close, MenuInput::SettingsClose(1)));
        settings_input(&mut door, &mut host, &close)
            .unwrap()
            .unwrap();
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
    };
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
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
    let mut state = RuntimeAppState {
        game: Game::Poe1,
        saved: Loaded {
            value: AppState::default(),
            writable: false,
            notices: Vec::new(),
        },
        guide_open: true,
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
        tray_calibration: false,
    };
    let mut door = SettingsDoor::default();
    let mut host = RecordingSettings::default();
    let mut drain = |app: &TestAppContext, host: &mut RecordingSettings| {
        app.run_until_parked();
        let foreground = model.read_with(app, |m, _| m.debug.game_foreground);
        while let Some(event) = state.next_menu_input(
            || menu_rx.try_recv().ok(),
            Some(&Settings::default()),
            &epoch,
            || foreground,
            None,
            false,
        ) {
            if let Some(result) = settings_input(&mut door, host, &event) {
                result.unwrap();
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
    menus.try_send(MenuInput::SettingsClose(2)).unwrap();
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
    let input = OmniInput {
        phase: ActionPhase::Press,
        at: 13,
        generation: 5,
        debug_chord: true,
    };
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
        (&SearchStrings { lists: vec![] }, &TemplateCache::default()),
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
            &SearchStrings { lists: vec![] },
            || unreachable!(),
            &TemplateCache::default()
        ),
        MenuEffect::Open(omni::MenuRequest::All)
    ));
}
