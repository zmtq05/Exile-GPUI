use super::*;
use crate::{
    app::{PanelVisibilityInput, panel_visibility, tests::reconnect_session},
    capture_worker::{CaptureWorker, WgcSource},
    ui::{notepad::QolModel, theme},
};
use exile_core::{
    game::Game,
    state::{PobRaw, SlotState, load_or_default},
};
use exile_platform::hook::TextKey;
use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowContext as _};
use std::{cell::Cell, rc::Rc, time::Duration};

const CLIENT: PhysicalRect = PhysicalRect {
    x: 0,
    y: 0,
    width: 1280,
    height: 720,
};

pub(super) fn coordinator(app: &mut TestAppContext) -> Coordinator {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let game = Game::Poe1;
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().into(), game);
    let mut settings = Settings::default();
    settings.guide.guide_fade_seconds = 1;
    let settings = Arc::new(settings);
    let model = app.new(|_| SessionModel {
        session: reconnect_session(SlotState {
            pob: Some(PobRaw {
                raw: "<PathOfBuilding><Build className=\"Ranger\"/><Notes>Act 1\nnote</Notes></PathOfBuilding>".into(),
                imported_at: "synthetic".into(),
            }),
            ..Default::default()
        }),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (pob_notes, visual) = app.add_window_view(|_, cx| PobNotesView::new(model.clone(), cx));
    let window = visual.window_handle();
    let (worker, outcomes) = PasteWorker::start(Win32Backend, 0);
    let (menu_tx, menu_rx) = async_channel::unbounded();
    let (tx, rx) = async_channel::unbounded();
    let now = Instant::now();
    Coordinator {
        _subscriptions: vec![],
        app_file: dirs.state.join("app.json"),
        campaign_runs_file: dirs.game_home.join("runs.csv"),
        map: MapTracking {
            notes_writable: true,
            tracker: MapTracker::default(),
            runs_file: dirs.game_home.join("maps.csv"),
            history: None,
            clipboard_note: Default::default(),
        },
        map_events: Default::default(),
        settings_store: app.new(|_| {
            SettingsStore::new(
                settings.clone(),
                dirs.settings_file.clone(),
                dirs.search_strings_file.clone(),
                |_| unreachable!(),
            )
        }),
        settings,
        presets: PresetState {
            model: app.new(|_| Default::default()),
            changed: Rc::default(),
        },
        pob_notes,
        menu: app.new(|_| SearchMenu::default()),
        calibration: Calibration {
            view: app.new(|_| CalibrateView::default()),
            hwnd: Hwnd(0),
            settings_handoff: None,
            settings_context: None,
            phase: Default::default(),
            save: None,
        },
        menu_hwnd: Hwnd(0),
        menu_tx,
        inbox: Inbox::new(menu_rx),
        notices: NoticeChannel {
            tx,
            rx,
            on_choice: Rc::new(|_| unreachable!()),
        },
        saves: SavePipeline {
            queue: Rc::default(),
            tracker: Rc::default(),
            done_rx: async_channel::unbounded().1,
            placement_save: None,
        },
        safety: {
            let file = dirs.state.join("safety.json");
            safety::Safety::new(file.clone(), load_or_default(&file))
        },
        outcomes,
        acquire_input: Rc::new(|_, _| unreachable!()),
        foreground_epoch: Rc::default(),
        worker: Rc::new(worker),
        slots: Rc::default(),
        app_state: RuntimeAppState {
            game,
            saved: load_or_default(&dirs.state.join("app.json")),
            guide_fade: Default::default(),
            debug_open: false,
            tray_calibration: false,
        },
        windows: Windows {
            guide_placement: Some(PhysicalRect {
                x: i32::MIN,
                y: i32::MIN,
                ..CLIENT
            }),
            notes_size: Some(CLIENT.size()),
            ..Windows::new(
                gpui::WeakEntity::new_invalid(),
                PanelMap::new(|_| Hwnd(0)),
                CLIENT,
            )
        },
        model,
        search: SearchStrings { lists: vec![] },
        watch_pump: None,
        copy_pump: None,
        overlays: TransientOverlays::new(TreeOverlay::new(|_| unreachable!())),
        qol: QolState {
            model: app.new(|_| QolModel::load(dirs.home.join("notes.json"), Rc::default())),
            last_cheatsheet_tab: SheetTab::Betrayal,
            anoints_stock: vec![],
            anoints_stock_status: exile_core::anoints::StockLoadStatus::Missing,
            anoints_stock_failed: false,
            anoints_search: Default::default(),
            pending_alarm_notices: vec![],
        },
        lab: LabState::new(&dirs.game_home),
        layout_zones: hold_view::LayoutZones::load(&app.to_async(), dirs.home.clone()),
        update_restart: Default::default(),
        omni_target: Default::default(),
        guide_mover: WindowMover::new(Rc::default()),
        guide_window: window,
        notepad_mover: WindowMover::new(Rc::default()),
        notepad_window: window,
        rune_ninja: Default::default(),
        prices: Default::default(),
        stash: stash_ninja::StashState::new(game),
        menu_state: MenuState::new(game),
        paste_state: Default::default(),
        attached: None,
        next_attachment_id: 0,
        templates: TemplateState {
            store: Arc::new(TemplateStore::new(dirs.state.clone())),
            cache: Default::default(),
            revision: Default::default(),
        },
        dirs,
        shown: Default::default(),
        settings_door: SettingsDoor::new(),
        settings_folder_task: Task::ready(()),
        map_runs_folder_task: Task::ready(()),
        health: AttachmentHealth::default(),
        schedule: TickSchedule {
            next_fullscreen_check: now,
            next_search: now,
            next_check: now,
            next_stats: now,
            next_campaign_tick: now,
        },
    }
}

pub(super) fn attached() -> Attached {
    let (capture, captures) = CaptureWorker::start_with(|| WgcSource::new(Hwnd(0)));
    Attached {
        attachment_id: 1,
        game: exile_platform::game::Game {
            pid: 0,
            hwnd: Hwnd(0),
            exe_path: PathBuf::new(),
        },
        rect: CLIENT,
        scale: 1.,
        hook: None,
        hook_rx: None,
        hook_feedback: None,
        log: None,
        log_path: PathBuf::new(),
        log_pump: None,
        pumps: vec![],
        capture,
        captures,
        game_keys: Default::default(),
    }
}

#[test]
fn game_switch_waits_for_a_failed_slot_save_to_recover() {
    let mut app = TestAppContext::single();
    let c = coordinator(&mut app);
    let now = Instant::now();
    let slot = c.model.read_with(&app, |m, _| m.session.active_slot());
    assert!(c.allow_game_switch(&mut app.to_async()));
    c.model.update(&mut app, |m, _| {
        m.session.finish_slot_save(slot, &Err("full".into()), now);
    });
    assert!(
        !c.allow_game_switch(&mut app.to_async()),
        "저장 실패 후 자동 전환"
    );
    c.model.update(&mut app, |m, _| {
        m.session
            .bank
            .snapshots(false, now + Duration::from_secs(3));
        m.session
            .finish_slot_save(slot, &Ok(()), now + Duration::from_secs(3));
    });
    assert!(c.allow_game_switch(&mut app.to_async()));
}

#[test]
fn tray_quit_warns_before_discarding_a_map_note() {
    use crate::tray::TrayCommand;
    let mut app = TestAppContext::single();
    let mut c = coordinator(&mut app);
    app.update(|cx| {
        cx.set_global(crate::ui::map_tracker::MapDisplay {
            enabled: true,
            ..Default::default()
        })
    });
    let settings = OpenSettings::test_open(&mut app, c.settings_store.clone(), c.model.clone());
    let handle = settings.handle();
    c.settings_door.open = Some((1, settings));
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(1100.)));
    handle
        .update(cx, |view, window, cx| view.show_map_notes(window, cx))
        .unwrap();
    cx.run_until_parked_with_frame();
    let input = cx.debug_bounds("settings-map-note-input").unwrap().center();
    cx.simulate_click(input, Modifiers::default());
    cx.simulate_input("초안");
    cx.run_until_parked();
    assert!(
        !crate::ui::settings_window::SettingsWindow::allow_external_restart(
            &c.settings_store,
            Some(handle),
            cx
        )
    );
    assert!(
        !app.foreground_executor()
            .block_on(c.handle_tray_command(&mut app.to_async(), TrayCommand::Quit))
    );
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-close-warning").is_some());
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.run_until_parked();
    assert!(
        app.foreground_executor()
            .block_on(c.handle_tray_command(&mut app.to_async(), TrayCommand::Quit))
    );

    assert!(c.allow_game_switch(&mut app.to_async()));
    cx.simulate_input("남은 초안");
    cx.run_until_parked();
    assert!(
        !app.foreground_executor()
            .block_on(c.handle_tray_command(&mut app.to_async(), TrayCommand::Quit))
    );
    cx.run_until_parked_with_frame();
    let toggle = cx
        .debug_bounds("settings-map_tracker-enabled")
        .unwrap()
        .center();
    cx.simulate_click(toggle, Modifiers::default());
    cx.run_until_parked();
    assert!(
        app.foreground_executor()
            .block_on(c.handle_tray_command(&mut app.to_async(), TrayCommand::Quit))
    );
    assert!(
        crate::ui::settings_window::SettingsWindow::allow_external_restart(
            &c.settings_store,
            Some(handle),
            cx
        )
    );
    assert!(
        !c.allow_game_switch(&mut app.to_async()),
        "자동 게임 전환으로 초안 손실"
    );
}

#[test]
fn settings_menus_calibration_and_debug_hold_until_closed() {
    use crate::app::{item_menu::OpenItemMenu, menu_widget::OpenMenuWidget};
    use exile_core::detect::{CaptureContext, CaptureMethod};
    let mut app = TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    let settings = OpenSettings::test_open(&mut app, c.settings_store.clone(), c.model.clone());
    c.settings_door.open = Some((1, settings));
    assert!(c.any_user_window(&cx, true));
    c.settings_door.open = None;
    c.attached = Some(attached());
    c.app_state.debug_open = true;
    assert!(c.any_user_window(&cx, true));
    c.app_state.debug_open = false;
    c.calibration.phase =
        calibration::CalibrationPhase::Capturing(crate::app::windows::CalibrationCapture {
            id: 1,
            generation: 0,
            context: None,
            target: omni::CalibrationTarget {
                id: "vendor".into(),
                name: "상인".into(),
            },
        });
    assert!(!c.any_user_window(&cx, true));
    c.calibration.phase = calibration::CalibrationPhase::Editing {
        id: 1,
        context: CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (640, 480),
            scale: 1.,
        },
    };
    assert!(c.any_user_window(&cx, true));
    c.calibration.cancel(&mut cx);
    c.overlays.menu_widget = Some(OpenMenuWidget::test_open(&mut app, CLIENT));
    assert!(c.any_user_window(&cx, true));
    c.overlays.menu_widget.take().unwrap().close(&mut cx, None);
    c.overlays.item_menu = Some(OpenItemMenu::test_open(&mut app));
    assert!(c.any_user_window(&cx, true));
    c.overlays.item_menu.take().unwrap().close(&mut cx, None);
    c.overlays.essence_table = Some(crate::ui::essence_table::EssenceTableWindow::test_open(
        &mut app,
    ));
    assert!(c.any_user_window(&cx, true));
    c.overlays.close_essence_table(&mut cx);
    assert!(!c.any_user_window(&cx, true));
}

#[test]
fn purchase_map_tree_and_rune_windows_hold_individually() {
    use crate::{
        app::tests::slot_with_gem_to_buy,
        ui::{acquire_popup::AcquireWindow, map_info::MapInfoWindow},
    };
    let mut app = TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    let purchase = c.model.update(&mut app, |m, _| {
        m.session = reconnect_session(slot_with_gem_to_buy("1_1_9a"));
        let id = c.paste_state.purchase(&m.session).unwrap().id;
        let outcome = PasteOutcome::Done { id, restored: true };
        c.paste_state
            .ready_purchase(&outcome, &m.session, true)
            .unwrap()
            .clone()
    });
    c.overlays.acquire = Some(AcquireWindow::test_open(
        &mut app,
        c.model.clone(),
        purchase,
    ));
    assert!(c.any_user_window(&cx, true));
    c.close_acquire(&mut cx);
    c.overlays.map_info = Some((
        MapInfoWindow::test_open(&mut app),
        overlays::MapInfoOrigin::Omni,
    ));
    assert!(c.any_user_window(&cx, true));
    c.overlays.close_map_info(&mut cx);
    c.overlays.tree.test_open(&mut app, CLIENT);
    assert!(c.any_user_window(&cx, true));
    c.overlays.tree.close(&mut cx, None);
    c.rune_ninja.test_show(&mut app);
    assert!(c.any_user_window(&cx, true));
    c.rune_ninja.on_omni_release(&mut cx, 2);
    assert!(c.any_user_window(&cx, true));
    c.rune_ninja.cancel(&mut cx);
    assert!(!c.any_user_window(&cx, true));
}

#[test]
fn quick_draft_blocks_even_when_typing_stops_until_committed_or_detached() {
    let mut app = TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    c.attached = Some(attached());
    c.edit_quick_note(&mut cx, |q| q.set_quick_note("고정"));
    assert!(!c.any_user_window(&cx, true));
    c.edit_quick_note(&mut cx, QolModel::toggle_quick_draft);
    assert!(c.any_user_window(&cx, true));
    c.edit_quick_note(&mut cx, |q| {
        q.type_quick_note(q.quick_draft_id().unwrap(), TextKey::Char('a'))
    });
    c.edit_quick_note(&mut cx, QolModel::stop_quick_draft);
    assert!(
        c.qol
            .model
            .read_with(&cx, |q, _| q.quick_draft_id().is_none())
    );
    assert!(c.any_user_window(&cx, true));
    c.edit_quick_note(&mut cx, QolModel::toggle_quick_draft);
    assert!(c.any_user_window(&cx, true));
    c.edit_quick_note(&mut cx, |q| {
        q.type_quick_note(q.quick_draft_id().unwrap(), TextKey::Enter)
    });
    assert!(!c.any_user_window(&cx, true));
    c.edit_quick_note(&mut cx, QolModel::toggle_quick_draft);
    assert!(c.any_user_window(&cx, true));
    c.attached = None;
    assert!(!c.any_user_window(&cx, true));
}

#[test]
fn expanded_notes_return_with_the_guide_after_focus_loss_past_timeout() {
    let mut app = TestAppContext::single();
    let mut c = coordinator(&mut app);
    c.attached = Some(attached());
    let mut visual = VisualTestContext::from_window(c.guide_window, &app);
    visual.run_until_parked_with_frame();
    let toggle = visual.debug_bounds("pob-notes-toggle").unwrap().center();
    visual.simulate_click(toggle, Modifiers::default());
    visual.run_until_parked();
    let cx = app.to_async();
    assert!(c.pob_notes.read_with(&cx, |v, _| v.expanded()));
    let start = Instant::now();
    c.app_state.saved.value.guide_open = true;
    for (seconds, foreground) in [(0, true), (1, false), (3, false), (4, true)] {
        c.model
            .update(&mut app, |m, _| m.debug.game_foreground = foreground);
        let (guide_open, _) = c.guide_fade(&cx, start + Duration::from_secs(seconds));
        c.shown = panel_visibility(PanelVisibilityInput {
            attached: c.attached.is_some(),
            foreground,
            guide_open,
            has_pob_notes: c.windows.notes_size.is_some(),
            ..Default::default()
        });
        assert_eq!((c.shown.guide, c.shown.pob_notes), (foreground, foreground));
    }
    c.app_state.saved.value.guide_open = false;
    assert!(!c.any_user_window(&cx, true));
    c.app_state.saved.value.guide_open = true;
    assert!(c.any_user_window(&cx, true));
    Arc::make_mut(&mut c.settings).guide.enabled = false;
    assert!(!c.any_user_window(&cx, true));
    Arc::make_mut(&mut c.settings).guide.enabled = true;
    assert!(c.any_user_window(&cx, true));
    // 시험 창은 곧바로 다시 그려지므로, 숨은 창처럼 그리기 전에 본다.
    let before_draw = Rc::new(Cell::new(None));
    let (seen, notes) = (Rc::clone(&before_draw), c.pob_notes.clone());
    let _watch = app.update(|cx| {
        cx.observe(&c.model, move |_, cx| {
            seen.set(Some(notes.read(cx).expanded()))
        })
    });
    c.model.update(&mut app, |m, cx| {
        let slot = m.session.add_slot().unwrap();
        m.session.select_slot(slot).unwrap();
        cx.notify();
    });
    assert_eq!(before_draw.get(), Some(false), "새 슬롯에는 노트가 없다");
    assert!(!c.any_user_window(&cx, true));
}
