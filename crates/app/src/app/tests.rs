use super::{item_menu::*, pumps::*, settings_door::*, slots::*, windows::*, *};
use crate::{
    omni::{CaptureKind, MenuEffect, PasteState, TemplateStore},
    paste::{PasteWorker, Win32Backend},
    slots::ImportTarget,
    ui::{
        DebugState, SessionModel,
        character_settings::CharacterEvent,
        pending_settings::{PendingSettings, PendingValue},
        settings_window::{SettingsStore, SettingsWindow},
    },
    watch::diagnostics_text,
};
use exile_core::{
    detect::{CalibrationEntry, CaptureMethod},
    geometry::{PhysicalRect, PhysicalSize},
    guide::{guide_files_in, read_guide_files},
    ids::{AreaId, StepId},
    input::Action,
    item_text,
    log::LogEvent,
    progress::StepPos,
    settings::{Hotkey, SettingKey},
    state::{AppState, GuideCopies, RectJson, SlotProgress},
    timer::{CampaignTimer, Split},
};
use exile_platform::hook::{HookInbox, tick_ms};
use exile_platform::log_reader::LogMessage;
use gpui::{AppContext as _, BackgroundExecutor};
use std::cell::{Cell, RefCell};
use std::pin::pin;
use std::rc::Rc;

#[derive(Default)]
struct RecordingHook(RefCell<Vec<OmniProfile>>);

impl OmniProfileSink for RecordingHook {
    fn set_omni_profile(&self, profile: OmniProfile) {
        self.0.borrow_mut().push(profile);
    }
}

fn app_fixtures() -> (Arc<DataPack>, Guide) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    (pack, guide)
}

fn slot_with_saved_area(area: &str) -> SlotState {
    let start = StepPos {
        act: 1,
        step: StepId("a1-001".into()),
    };
    SlotState {
        progress: Some(SlotProgress {
            max: start.clone(),
            display: start,
            last_area: Some(AreaId(area.into())),
        }),
        ..SlotState::default()
    }
}

pub(super) fn reconnect_session(first_slot: SlotState) -> Session {
    let (pack, guide) = app_fixtures();
    let other_slot = slot_with_saved_area("1_1_9a");
    let load = |value| Loaded {
        value,
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new(
        [(1, load(first_slot)), (2, load(other_slot))].into(),
        1,
        &pack,
        &guide,
    )
    .unwrap();
    Session::new(pack, guide, bank, &Settings::default()).unwrap()
}

fn empty_hook_inbox() -> HookInbox {
    HookInbox {
        events: async_channel::bounded(1).1,
        records: async_channel::bounded(1).1,
    }
}

fn unused_hook_feedback() -> Rc<HookFeedback> {
    Rc::new(HookFeedback::new(
        std::rc::Weak::new(),
        1,
        async_channel::bounded(1).0,
    ))
}

fn connect_recording_hook(session: &Session) -> RecordingHook {
    let (hook, _) = connect_hook(
        Ok((RecordingHook::default(), empty_hook_inbox())),
        session,
        &mut DebugState::default(),
    )
    .unwrap();
    hook
}

#[test]
fn toggle_guide_select_uses_the_same_window_as_existing_entries() {
    let mut session = reconnect_session(slot_with_saved_area("1_1_9a"));
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let mut slots = SlotOverlay::default();
    let key = |key, phase| MenuInput::Hook {
        event: HookEvent::Action {
            action: Action { key, phase },
            at: 0,
        },
        generation: 1,
    };
    for entry in [
        key(ActionKey::ToggleGuideSelect, ActionPhase::Press),
        MenuInput::CoastEntered,
        MenuInput::Ui {
            event: SearchMenuEvent::GuideSelect,
            generation: 1,
        },
    ] {
        if matches!(&entry, MenuInput::Ui { .. }) {
            menu.open = Some(omni::MenuRequest::All);
        }
        assert!(guide_select_input(
            &entry,
            &mut slots,
            &mut session,
            &mut menu,
            &mut paste
        ));
        assert!(slots.is_open());
        guide_select_input(
            &key(ActionKey::ToggleGuideSelect, ActionPhase::Release),
            &mut slots,
            &mut session,
            &mut menu,
            &mut paste,
        );
        assert!(slots.is_open());
        assert!(guide_select_input(
            &key(ActionKey::ToggleGuideSelect, ActionPhase::Press),
            &mut slots,
            &mut session,
            &mut menu,
            &mut paste
        ));
        assert!(!slots.is_open());
    }
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_9a".into(),
            level: 3,
            seed: None,
        },
        1,
    );
    assert_eq!(omni_fallback(&session), omni::Fallback::Search);
}

#[test]
fn missing_pob_choice_opens_guide_picker_without_changing_slots() {
    let session = reconnect_session(slot_with_saved_area("1_1_9a"));
    let before = session.active_state().clone();
    let slot_number = session.active_slot();
    let occupancy = |session: &Session| {
        session
            .slot_summaries()
            .into_iter()
            .map(|row| (row.number, row.occupied))
            .collect::<Vec<_>>()
    };
    let before_occupancy = occupancy(&session);
    let mut overlay = SlotOverlay::default();
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    let mut paste = PasteState::default();

    assert!(!overlay.open_for_missing_pob(&session, true, &mut menu, &mut paste));
    assert!(!overlay.is_open());
    assert_eq!(menu.open, Some(omni::MenuRequest::All));
    assert!(overlay.open_for_missing_pob(&session, false, &mut menu, &mut paste));
    assert!(overlay.is_open());
    assert_eq!(menu.open, None);
    assert!(!overlay.has_pending_import());
    assert_eq!(session.active_slot(), slot_number);
    assert_eq!(session.active_state(), &before);
    assert_eq!(occupancy(&session), before_occupancy);
}

#[test]
fn gem_pob_prompt_tracks_import_and_slot_selection() {
    use crate::{session::NoticeAction, ui::toast::NoticeQueue};

    let mut session = reconnect_session(SlotState::default());
    let mut notices = NoticeQueue::default();
    let mut other = UiNotice::new("unrelated", "합성 알림", NoticeLevel::Info);
    other.actions.push(NoticeAction::OpenSlotSelect);
    let unrelated = notices.push(other, None);
    let prompt = notices.push(UiNotice::missing_gem_pob(true), None);
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_some());

    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    let pob = exile_core::pob::parse(raw, session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_some(), "가져오기가 끝날 때까지 유지");
    assert!(session.finish_import(
        token,
        Ok(ImportedPob {
            raw: raw.into(),
            pob
        }),
        "synthetic"
    ));
    assert!(!SlotOverlay::default().open_for_missing_pob(
        &session,
        false,
        &mut MenuState::default(),
        &mut PasteState::default()
    ));
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_none());
    assert_eq!(notices.choose(prompt, NoticeAction::OpenSlotSelect), None);

    session.select_slot(2).unwrap();
    let prompt = notices.push(UiNotice::missing_gem_pob(true), None);
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_some());
    session.select_slot(1).unwrap();
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_none());
    assert_eq!(notices.choose(prompt, NoticeAction::OpenSlotSelect), None);
    assert!(notices.get(unrelated).is_some());
}

#[test]
fn gem_pob_prompt_clears_when_guide_is_disabled_but_plain_notice_remains() {
    use crate::{session::NoticeAction, ui::toast::NoticeQueue};

    let (pack, guide) = app_fixtures();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let session = Session::new(pack, guide, bank, &settings).unwrap();
    let mut notices = NoticeQueue::default();
    let actionable = notices.push(UiNotice::missing_gem_pob(true), None);

    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert_eq!(
        notices.choose(actionable, NoticeAction::OpenSlotSelect),
        None
    );
    assert!(notices.get(actionable).is_none());
    let plain = notices.push(UiNotice::missing_gem_pob(false), None);
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(
        notices
            .get(plain)
            .is_some_and(|notice| notice.actions.is_empty())
    );
}

#[test]
fn disabled_guide_keeps_omni_search_and_ignores_guide_select_events_in_start_area() {
    let (pack, guide) = app_fixtures();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let mut session = Session::new(pack, guide, bank, &settings).unwrap();
    session.apply_log(
        &LogEvent::LevelUp {
            character: "Fixture".into(),
            level: 2,
        },
        0,
    );
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    assert!(!session.guide_paused());
    assert_eq!(omni_fallback(&session), omni::Fallback::Search);

    let mut slots = SlotOverlay::default();
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    let mut paste = PasteState::default();
    assert!(!slots.open_for_missing_pob(&session, false, &mut menu, &mut paste));
    assert!(!slots.is_open());
    for input in [
        MenuInput::CoastEntered,
        MenuInput::Ui {
            event: SearchMenuEvent::GuideSelect,
            generation: 1,
        },
    ] {
        assert!(!guide_select_input(
            &input,
            &mut slots,
            &mut session,
            &mut menu,
            &mut paste
        ));
        assert!(!slots.is_open());
        assert_eq!(menu.open, Some(omni::MenuRequest::All));
    }
}

#[test]
fn disabled_poe1_guide_allows_startup_with_empty_or_invalid_files() {
    let (pack, _) = app_fixtures();
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    for contents in [None, Some("[meta]\nact = [\n")] {
        if let Some(contents) = contents {
            std::fs::write(dirs.user_guide.join("act-1.toml"), contents).unwrap();
        }
        let (startup, guide) = load_startup_files(
            &dirs,
            &pack,
            Some(&dirs.user_guide),
            settings.guide.enabled,
            Vec::new(),
            None,
        )
        .unwrap();
        assert!(startup.watch.is_some());
        assert!(startup.copy_files.is_none());
        assert!(guide.files.is_empty());
        let (_, mut session) = restore_startup_session(
            &dirs.game_home,
            &dirs.state.join("app.json"),
            Arc::clone(&pack),
            guide,
            &settings,
        )
        .unwrap();
        assert_eq!(omni_fallback(&session), omni::Fallback::Search);

        let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
        let pob = exile_core::pob::xml::parse_xml(raw.as_bytes(), session.pack()).unwrap();
        let token = session.begin_import(ImportTarget::Current).unwrap();
        assert!(session.finish_import(
            token,
            Ok(crate::slots::ImportedPob {
                raw: raw.into(),
                pob
            }),
            "fixture",
        ));
        assert!(session.build_plan().is_some());
        session.delete_slot(session.active_slot()).unwrap();
    }
    assert!(
        load_startup_files(&dirs, &pack, Some(&dirs.user_guide), true, Vec::new(), None).is_err()
    );
}

#[test]
fn saved_start_area_routes_omni_to_guide_select_before_the_first_log() {
    let session = reconnect_session(slot_with_saved_area("1_1_1"));
    assert_eq!(omni_fallback(&session), omni::Fallback::GuideSelect);
}

#[test]
fn start_area_log_opens_guide_select_once_per_entry_and_keeps_it_open_on_departure() {
    let mut app = gpui::TestAppContext::single();
    let model = app.new(|_| SessionModel {
        session: reconnect_session(SlotState {
            character_name: "Fixture".into(),
            ..slot_with_saved_area("1_1_1")
        }),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let mut slots = SlotOverlay::default();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    for (area, close_first, reset_attachment, expected) in [
        ("1_1_1", false, false, true),
        ("1_1_1", true, false, false),
        ("1_1_1", false, true, true),
        ("1_1_1", true, false, false),
        ("1_1_town", false, false, false),
        ("1_1_1", false, false, true),
        ("1_1_town", false, false, true),
    ] {
        if close_first {
            model.update(&mut app, |m, _| slots.close(&mut m.session));
        }
        let entered = model.update(&mut app, |m, _| {
            if reset_attachment {
                let progress = m.session.max_and_display();
                let saved_area = m.session.last_area().cloned();
                assert_eq!(saved_area.as_ref().map(AreaId::as_str), Some("1_1_1"));
                m.session.reset_log_status();
                assert_eq!(m.session.max_and_display(), progress);
                assert_eq!(m.session.last_area(), saved_area.as_ref());
            }
            apply_log_event(
                &mut m.session,
                &LogEvent::AreaGenerated {
                    area: area.into(),
                    level: 1,
                    seed: None,
                },
                0,
                None,
            )
        });
        if entered {
            model.update(&mut app, |m, _| {
                guide_select_input(
                    &MenuInput::CoastEntered,
                    &mut slots,
                    &mut m.session,
                    &mut menu,
                    &mut paste,
                )
            });
        }
        assert_eq!(slots.is_open(), expected);
    }
}

#[test]
fn initial_search_file_creation_is_queued_for_reload() {
    let (pack, _) = app_fixtures();
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    std::fs::write(
        dirs.user_guide.join("act-1.toml"),
        include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
    )
    .unwrap();
    assert!(!dirs.search_strings_file.exists());

    let (startup, guide) = load_startup_files(&dirs, &pack, None, false, Vec::new(), None).unwrap();
    assert!(startup.copy_files.is_none());
    assert!(!guide.files.is_empty());
    let (_watcher, results) = startup.watch.expect("시작 시 파일 감시가 필요합니다");
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = loop {
        match results.try_recv() {
            Ok(result) => break result,
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("초기 검색 목록 갱신 대기 실패: {error}"),
        }
    };
    let WatchResult::SearchStrings(Ok(search)) = result else {
        panic!("초기 검색 목록 쓰기를 감지해야 합니다");
    };
    assert_eq!(search, startup.search);
}

fn empty_session() -> Session {
    use exile_core::guide::{guide_files_in, read_guide_files};
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    Session::new(pack, guide, bank, &Settings::default()).unwrap()
}

fn start_origin_jobs(
    slots: &mut SlotOverlay,
    session: &mut Session,
    executor: &BackgroundExecutor,
) -> (
    futures::channel::oneshot::Sender<()>,
    futures::channel::oneshot::Sender<()>,
    ImportToken,
    ImportToken,
) {
    use futures::channel::oneshot;
    let (guide_tx, guide_rx) = oneshot::channel::<()>();
    let (settings_tx, settings_rx) = oneshot::channel::<()>();
    let guide = slots
        .start_import(session, ImportOrigin::Guide, ImportTarget::New, |_| {
            executor.spawn(async move {
                let _ = guide_rx.await;
            })
        })
        .unwrap();
    let settings = slots
        .start_import(
            session,
            ImportOrigin::Settings(7),
            ImportTarget::Current,
            |_| {
                executor.spawn(async move {
                    let _ = settings_rx.await;
                })
            },
        )
        .unwrap();
    (guide_tx, settings_tx, guide, settings)
}

#[test]
fn closing_the_selector_cancels_only_guide_imports_and_closing_settings_only_its_own() {
    use gpui::TestDispatcher;
    let dispatcher = Arc::new(TestDispatcher::new(21));
    let executor = BackgroundExecutor::new(dispatcher.clone());
    let mut session = empty_session();
    let mut slots = SlotOverlay::default();

    let (guide, settings, guide_token, settings_token) =
        start_origin_jobs(&mut slots, &mut session, &executor);
    dispatcher.run_until_parked();
    slots.close(&mut session);
    dispatcher.run_until_parked();
    assert!(guide.is_canceled(), "the selector's import ends with it");
    assert!(!settings.is_canceled(), "a settings import survives");
    assert!(!session.import_is_current(guide_token));
    assert!(session.import_is_current(settings_token));
    slots.close(&mut session);
    dispatcher.run_until_parked();
    assert!(!settings.is_canceled());

    let mut session = empty_session();
    let mut slots = SlotOverlay::default();
    let (guide, settings, guide_token, settings_token) =
        start_origin_jobs(&mut slots, &mut session, &executor);
    dispatcher.run_until_parked();
    slots.cancel_origin(&mut session, ImportOrigin::Settings(8));
    dispatcher.run_until_parked();
    assert!(
        !guide.is_canceled() && !settings.is_canceled(),
        "another window's id"
    );
    slots.cancel_origin(&mut session, ImportOrigin::Settings(7));
    dispatcher.run_until_parked();
    assert!(settings.is_canceled());
    assert!(
        !guide.is_canceled(),
        "closing settings keeps the selector's import"
    );
    assert!(session.import_is_current(guide_token));
    assert!(!session.import_is_current(settings_token));
}

#[test]
fn import_errors_go_to_their_own_window() {
    use ImportErrorRoute::*;
    for (origin, open, expected) in [
        (ImportOrigin::Guide, None, Notice),
        (ImportOrigin::Guide, Some(3), Notice),
        (ImportOrigin::Settings(3), Some(3), SettingsLine),
        (ImportOrigin::Settings(2), Some(3), Discard),
        (ImportOrigin::Settings(3), None, Discard),
    ] {
        assert_eq!(
            import_error_route(origin, open),
            expected,
            "{origin:?} {open:?}"
        );
    }
}

#[test]
fn guide_select_inputs_need_attachment_current_epoch_foreground_and_no_calibration() {
    let epoch = omni::ForegroundEpoch::default();
    epoch.foreground(true);
    let ui = |generation| MenuInput::Ui {
        event: SearchMenuEvent::GuideSelect,
        generation,
    };
    let current = epoch.current();
    let stale = current.wrapping_sub(1);
    for (event, attached, calibrating, foreground, expected) in [
        (ui(current), true, false, true, true),
        (ui(stale), true, false, true, false),
        (ui(current), true, false, false, false),
        (ui(current), false, false, true, false),
        (ui(current), true, true, true, false),
        (MenuInput::CoastEntered, true, false, true, true),
        (MenuInput::CoastEntered, true, true, true, false),
        (MenuInput::CoastEntered, false, false, true, false),
    ] {
        assert_eq!(
            guide_select_allowed(&event, attached, calibrating, foreground, &epoch),
            expected
        );
    }
}

#[derive(Default)]
struct VanishedSettings(Vec<u64>);

impl SettingsHost for VanishedSettings {
    type Window = u64;

    fn open(&mut self, id: u64, _: SettingsSection) -> Result<u64> {
        Ok(id)
    }

    fn section_handle(&self, _: &Self::Window) -> Rc<Cell<SettingsSection>> {
        unreachable!("the vanished window was not opened by the test")
    }

    fn alive(&mut self, _: &u64) -> bool {
        false
    }

    fn gone(&mut self, id: u64) {
        self.0.push(id);
    }

    fn show(&mut self, _: &u64) -> Result<()> {
        Ok(())
    }

    fn request_close(&mut self, _: &u64) -> Result<bool> {
        panic!("a vanished window cannot request close");
    }

    fn close(&mut self, _: u64) {
        panic!("a vanished window is not closed again");
    }

    fn activate_game(&mut self) -> Result<()> {
        panic!("a vanished window does not request game activation")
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

#[derive(Default)]
struct RecordingDebug(RefCell<Vec<bool>>);

impl DebugRecording for RecordingDebug {
    fn set_debug(&self, on: bool) {
        self.0.borrow_mut().push(on);
    }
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
            state.next_menu_input(|| rx.try_recv().ok(), true, &epoch, || false, None, false),
            Some(MenuInput::Hook { .. })
        ));
        if !request_first {
            state.tray_calibration = true;
        }
        assert!(
            state
                .next_menu_input(|| rx.try_recv().ok(), true, &epoch, || false, None, false)
                .is_none()
        );
        assert!(
            matches!(state.next_menu_input(|| rx.try_recv().ok(), true, &epoch, || true, None,false),
            Some(MenuInput::Ui { event: SearchMenuEvent::Calibrate, generation }) if generation == epoch.current())
        );
        assert!(
            state
                .next_menu_input(|| rx.try_recv().ok(), true, &epoch, || true, None, false)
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
            true,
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
            attached,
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
                attached,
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

const SPLIT_ATTACHMENT: u64 = 1;

fn campaign_before_queued_act_change() -> (Session, MenuInput, Instant) {
    let mut session = reconnect_session(slot_with_saved_area("1_1_town"));
    session.set_campaign_timer_enabled(true);
    assert!(
        session
            .toggle_campaign_timer(|| "test start".into())
            .unwrap()
    );
    let started_at = Instant::now() - Duration::from_secs(5);
    session.sample_campaign_timer(started_at, true, Some(Duration::ZERO));

    let act_change = MenuInput::Log {
        event: LogEvent::AreaGenerated {
            area: "1_2_town".into(),
            level: 1,
            seed: None,
        },
        attachment_id: SPLIT_ATTACHMENT,
        observed_at: started_at + Duration::from_secs(3),
        foreground: true,
        input_age: Some(Duration::from_secs(3)),
    };
    (session, act_change, started_at + Duration::from_secs(4))
}

fn campaign_foreground_loss(observed_at: Instant) -> MenuInput {
    MenuInput::TrackerForeground {
        attachment_id: SPLIT_ATTACHMENT,
        on: false,
        observed_at,
        input_age: Some(Duration::from_secs(4)),
    }
}

fn assert_campaign_split_trace(session: &Session) {
    let mut expected = CampaignTimer::default();
    assert!(expected.start(|| "test start".into()));
    expected.elapse(Duration::from_secs(3));
    assert_eq!(expected.enter_area(Game::Poe1, 2, false), Split::Advanced);
    expected.elapse(Duration::from_secs(1));
    let timer = &session.active_state().campaign_timer;
    assert_eq!(timer, &expected);
    assert_eq!(timer.display(Game::Poe1, true).total, 4);
}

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
                    pumps: Vec::new(),
                    capture: None,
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
fn detach_replays_the_ready_area_before_queued_foreground_loss() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let before = session.area_generation();
    let (tx, rx) = async_channel::unbounded();
    tx.try_send(campaign_foreground_loss(lost_at)).unwrap();
    let pending = drain_departing_campaign(
        &mut session,
        Some(SPLIT_ATTACHMENT),
        Some(act_change),
        &rx,
        lost_at + Duration::from_secs(1),
        Some(Duration::from_secs(5)),
    );
    assert!(matches!(
        pending.as_slice(),
        [MenuInput::Log { .. }, MenuInput::TrackerForeground { .. }]
    ));
    assert!(rx.is_empty());
    assert_eq!(session.area_generation(), before + 1);
    assert_campaign_split_trace(&session);
}

#[test]
fn quit_replays_queued_area_and_foreground_before_closing_campaign_clock() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let before = session.area_generation();
    let (tx, rx) = async_channel::unbounded();
    tx.try_send(act_change).unwrap();
    tx.try_send(campaign_foreground_loss(lost_at)).unwrap();
    drain_departing_campaign(
        &mut session,
        Some(SPLIT_ATTACHMENT),
        None,
        &rx,
        lost_at + Duration::from_secs(1),
        Some(Duration::from_secs(5)),
    );
    assert!(rx.is_empty());
    assert_eq!(session.area_generation(), before + 1);
    assert_campaign_split_trace(&session);
}

#[test]
fn departure_replay_saves_the_same_campaign_splits_after_a_slow_join() {
    for join_delay in [Duration::ZERO, Duration::from_secs(5)] {
        let (mut session, act_change, closed_at) = campaign_before_queued_act_change();
        let (tx, rx) = async_channel::unbounded();
        tx.try_send(act_change).unwrap();
        drain_departing_campaign(
            &mut session,
            Some(SPLIT_ATTACHMENT),
            None,
            &rx,
            closed_at,
            Some(Duration::from_secs(4)),
        );

        tx.try_send(campaign_foreground_loss(closed_at + join_delay))
            .unwrap();
        drain_departing_campaign(
            &mut session,
            None,
            None,
            &rx,
            closed_at,
            Some(Duration::from_secs(4)),
        );

        assert!(rx.is_empty());
        assert_campaign_split_trace(&session);
    }
}

#[test]
fn campaign_departure_ignores_samples_observed_after_cutoff() {
    for late_area in [false, true] {
        let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
        let (_tx, rx) = async_channel::unbounded();
        let late = if late_area {
            act_change
        } else {
            campaign_foreground_loss(lost_at)
        };
        let closed_at = lost_at - Duration::from_secs(2);
        drain_departing_campaign(
            &mut session,
            Some(SPLIT_ATTACHMENT),
            Some(late),
            &rx,
            closed_at,
            Some(Duration::from_secs(2)),
        );
        assert_eq!(session.campaign_timer_display().unwrap().total, 2);
        if late_area {
            assert_eq!(
                session.active_state().campaign_timer.cumulative_splits(),
                [2]
            );
        }
    }
}

#[test]
fn departure_replays_log_pause_before_the_act_split_and_preserves_the_toggle() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let start = lost_at - Duration::from_secs(4);
    let pause_at = start + Duration::from_secs(2);
    let cutoff = start + Duration::from_secs(5);
    let (tx, rx) = async_channel::unbounded();
    tx.try_send(act_change).unwrap();
    tx.try_send(MenuInput::ToggleTrackerLogPause {
        observed_at: cutoff + Duration::from_secs(1),
        foreground: true,
        input_age: Some(Duration::ZERO),
    })
    .unwrap();
    let pending = drain_departing_campaign(
        &mut session,
        Some(SPLIT_ATTACHMENT),
        Some(MenuInput::ToggleTrackerLogPause {
            observed_at: pause_at,
            foreground: true,
            input_age: Some(Duration::ZERO),
        }),
        &rx,
        cutoff,
        Some(Duration::ZERO),
    );
    assert!(matches!(
        pending.as_slice(),
        [
            MenuInput::ToggleTrackerLogPause { .. },
            MenuInput::Log { .. },
            MenuInput::ToggleTrackerLogPause { .. },
        ]
    ));
    assert!(session.campaign_log_paused());
    assert_eq!(session.campaign_timer_display().unwrap().total, 2);
    assert_eq!(
        session.active_state().campaign_timer.cumulative_splits(),
        [2]
    );
}

#[test]
fn departure_replays_log_resume_before_foreground_and_keeps_the_existing_split() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let (tx, rx) = async_channel::unbounded();
    let at = |secs| lost_at + Duration::from_secs(secs);
    for secs in [0, 3] {
        tx.try_send(MenuInput::ToggleTrackerLogPause {
            observed_at: at(secs),
            foreground: true,
            input_age: Some(Duration::ZERO),
        })
        .unwrap();
    }
    tx.try_send(MenuInput::TrackerForeground {
        attachment_id: SPLIT_ATTACHMENT,
        on: true,
        observed_at: at(4),
        input_age: Some(Duration::ZERO),
    })
    .unwrap();
    drain_departing_campaign(
        &mut session,
        Some(SPLIT_ATTACHMENT),
        Some(act_change),
        &rx,
        at(6),
        Some(Duration::ZERO),
    );
    assert!(!session.campaign_log_paused());
    assert_eq!(session.campaign_timer_display().unwrap().total, 6);
    assert_eq!(
        session.active_state().campaign_timer.cumulative_splits(),
        [3]
    );
}

#[test]
fn campaign_log_pause_closes_the_interval_and_resumes_with_a_fresh_sample() {
    let (mut session, _, lost_at) = campaign_before_queued_act_change();
    let at = |seconds| lost_at + Duration::from_secs(seconds);
    session.set_campaign_log_paused(true, at(0), Some(Duration::ZERO));
    let paused_total = session.campaign_timer_display().unwrap().total;
    assert_eq!(paused_total, 4);
    assert!(!session.sample_campaign_timer(at(1), true, Some(Duration::ZERO)));
    assert!(!session.sample_campaign_timer(at(2), false, Some(Duration::ZERO)));
    assert_eq!(
        session.campaign_timer_display().unwrap().total,
        paused_total
    );
    session.set_campaign_log_paused(false, at(3), Some(Duration::ZERO));
    assert!(!session.sample_campaign_timer(at(3), true, Some(Duration::ZERO)));
    assert!(session.sample_campaign_timer(at(4), true, Some(Duration::ZERO)));
    assert_eq!(
        session.campaign_timer_display().unwrap().total,
        paused_total + 1
    );
}

#[test]
fn hookless_foreground_loss_queues_one_sample_after_the_act_change() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let (tx, rx) = async_channel::unbounded();
    tx.try_send(act_change).unwrap();
    let mut foreground = true;
    let mut poll = || {
        queue_fallback_foreground(
            &tx,
            &mut foreground,
            SPLIT_ATTACHMENT,
            false,
            lost_at,
            Some(Duration::from_secs(4)),
        )
    };
    assert!(poll());
    assert!(!poll());
    assert!(!foreground);
    assert_eq!(rx.len(), 2);

    let mut ready = None;
    while let Some(input) = take_menu_input(&mut ready, &rx, None, || false) {
        match input {
            MenuInput::Log {
                event,
                observed_at,
                foreground,
                input_age,
                ..
            } => {
                apply_sampled_log_event(
                    &mut session,
                    &event,
                    0,
                    None,
                    Some((observed_at, foreground, input_age)),
                );
            }
            input @ MenuInput::TrackerForeground { .. } => {
                assert!(sample_queued_foreground(
                    &mut session,
                    Some(SPLIT_ATTACHMENT),
                    &input,
                ));
            }
            _ => unreachable!(),
        }
    }
    assert_campaign_split_trace(&session);
}

#[test]
fn log_timestamp_invalidates_only_debug_unless_status_changes() {
    use crate::ui::{DebugPanel, GuidePanel, icon_set::IconSet, theme::Theme};
    use exile_core::log::LogTime;
    use exile_platform::log_reader::LogStatus;
    use gpui::TestAppContext;

    let session = reconnect_session(SlotState::default());
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&session.pack().dir));
    });
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (guide, _) = cx.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    let (debug, _) = cx.add_window_view(|_, cx| DebugPanel::new(model.clone(), cx));
    cx.run_until_parked();

    let guide_updates = Rc::new(Cell::new(0));
    let debug_updates = Rc::new(Cell::new(0));
    let _guide_observation = cx.update(|cx| {
        let count = Rc::clone(&guide_updates);
        cx.observe(&guide, move |_, _| count.set(count.get() + 1))
    });
    let _debug_observation = cx.update(|cx| {
        let count = Rc::clone(&debug_updates);
        cx.observe(&debug, move |_, _| count.set(count.get() + 1))
    });

    let (logs, log_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (notices, _notice_rx) = async_channel::unbounded();
    let _pump = cx.update(|cx| log_pump(cx, model.clone(), 1, 0, log_rx, notices, menus));
    let time = |second| LogTime {
        year: 2026,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second,
    };
    let timestamp = |second| logs.try_send(LogMessage::LastLine(time(second))).unwrap();
    let counts = || (guide_updates.get(), debug_updates.get());

    timestamp(1);
    cx.run_until_parked();
    assert_eq!(counts(), (0, 1));
    timestamp(1);
    cx.run_until_parked();
    assert_eq!(counts(), (0, 1));

    let entered = LogEvent::AreaEntered {
        name: "가상의 회랑".into(),
    };
    logs.try_send(LogMessage::Event(entered.clone())).unwrap();
    timestamp(2);
    timestamp(3);
    cx.run_until_parked();
    assert_eq!(counts(), (0, 2));
    assert!(matches!(
        menu_rx.try_recv().unwrap(),
        MenuInput::Log { attachment_id: 1, event, .. } if event == entered
    ));
    assert_eq!(
        model.read_with(&cx, |model, _| model.debug.last_log_line),
        Some(time(3))
    );

    timestamp(4);
    logs.try_send(LogMessage::Status(LogStatus::Stale {
        path: PathBuf::from("synthetic.log"),
    }))
    .unwrap();
    cx.run_until_parked();
    assert_eq!(counts(), (1, 3));
    assert_eq!(
        model.read_with(&cx, |model, _| (
            model.debug.last_log_line,
            model.session.log_status_label()
        )),
        (Some(time(4)), "오래된 파일")
    );

    model.update(&mut cx, |model, _| model.force_redraw = true);
    timestamp(5);
    cx.run_until_parked();
    assert_eq!(counts(), (2, 4));
    timestamp(5);
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    assert_eq!(counts(), (2, 4));
}

#[test]
fn hidden_guide_keeps_log_progress() {
    use exile_core::input::Action;
    use gpui::TestAppContext;
    let key = |phase| HookEvent::Action {
        action: Action {
            key: ActionKey::ToggleGuide,
            phase,
        },
        at: 0,
    };
    let (pack, guide) = app_fixtures();
    let home = std::env::temp_dir().join(format!("guide-toggle-{}", std::process::id()));
    let path = home.join("state/app.json");
    let restore = || {
        restore_startup_session(
            &home,
            &path,
            pack.clone(),
            guide.clone(),
            &Settings::default(),
        )
        .unwrap()
    };
    let (mut state, session) = restore();
    let mut cx = TestAppContext::single();
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (logs, log_rx) = async_channel::unbounded();
    let (notices, _notices_rx) = async_channel::unbounded();
    let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let _hook_task = cx.update(|cx| {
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
    let _log_task =
        cx.update(|cx| log_pump(cx, model.clone(), 1, 0, log_rx, notices, menus.clone()));
    let mut observe = |state: &mut RuntimeAppState| {
        cx.run_until_parked();
        let foreground = model.read_with(&cx, |m, _| m.debug.game_foreground);
        while let Some(event) = state.next_menu_input(
            || menu_rx.try_recv().ok(),
            true,
            &epoch,
            || foreground,
            None,
            false,
        ) {
            match event {
                MenuInput::Log { event, .. } => {
                    model.update(&mut cx, |m, _| {
                        apply_log_event(&mut m.session, &event, tick_ms(), None);
                    });
                }
                MenuInput::Hook {
                    event: HookEvent::Action { action, .. },
                    ..
                } => {
                    model.update(&mut cx, |m, _| m.session.apply_action(action, tick_ms()));
                }
                _ => {}
            }
        }
        let visible = panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground,
            guide_open: state.guide_open,
            ..Default::default()
        });
        visible
            .guide
            .then(|| model.read_with(&cx, |m, _| m.session.displayed().step_id))
    };
    hooks.try_send(HookEvent::Foreground(true)).unwrap();
    assert_eq!(observe(&mut state).as_deref(), Some("a1-001"));
    menus
        .try_send(MenuInput::Hook {
            event: key(ActionPhase::Press),
            generation: epoch.current().wrapping_sub(1),
        })
        .unwrap();
    assert_eq!(
        observe(&mut state).as_deref(),
        Some("a1-001"),
        "stale press must not hide"
    );
    hooks.try_send(key(ActionPhase::Press)).unwrap();
    assert_eq!(observe(&mut state), None);
    hooks.try_send(key(ActionPhase::Release)).unwrap();
    assert_eq!(observe(&mut state), None);
    logs.try_send(LogMessage::Event(LogEvent::AreaGenerated {
        area: "1_1_town".into(),
        level: 1,
        seed: None,
    }))
    .unwrap();
    assert_eq!(observe(&mut state), None);
    hooks.try_send(key(ActionPhase::Press)).unwrap();
    assert_eq!(observe(&mut state).as_deref(), Some("a1-003"));
    hooks.try_send(key(ActionPhase::Press)).unwrap();
    assert_eq!(observe(&mut state), None);
    drop((hooks, logs));
    cx.run_until_parked();

    let (done, done_rx) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    cx.update(|cx| {
        model.update(cx, |m, _| {
            state.enqueue_shutdown(
                &mut m.session,
                &home,
                &path,
                &queue,
                &mut SaveTracker::default(),
            )
        })
    });
    queue.shutdown();
    while let Ok(done) = done_rx.try_recv() {
        done.result.unwrap();
    }
    assert_eq!(
        std::fs::read(&path).unwrap(),
        to_json_bytes(&AppState::default())
    );
    let (fresh, resumed) = restore();
    assert!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: fresh.guide_open,
            ..Default::default()
        })
        .guide
    );
    assert_eq!(resumed.displayed().step_id, "a1-003");
    std::fs::remove_dir_all(home).unwrap();
}

type RequestSettingsClose = Box<dyn FnMut(u64) -> Result<bool>>;

#[derive(Default)]
struct RecordingSettings(Vec<String>, Option<RequestSettingsClose>);

impl SettingsHost for RecordingSettings {
    type Window = (u64, Rc<Cell<SettingsSection>>);

    fn open(&mut self, id: u64, section: SettingsSection) -> Result<Self::Window> {
        self.0.push(format!("open {id} {}", section.token()));
        Ok((id, Rc::new(Cell::new(section))))
    }

    fn section_handle(&self, window: &Self::Window) -> Rc<Cell<SettingsSection>> {
        window.1.clone()
    }

    fn alive(&mut self, _: &Self::Window) -> bool {
        true
    }

    fn gone(&mut self, id: u64) {
        self.0.push(format!("gone {id}"));
    }

    fn show(&mut self, (id, _): &Self::Window) -> Result<()> {
        self.0.push(format!("show {id}"));
        Ok(())
    }

    fn request_close(&mut self, (id, _): &Self::Window) -> Result<bool> {
        self.0.push(format!("request close {id}"));
        self.1.as_mut().map_or(Ok(false), |request| request(*id))
    }

    fn close(&mut self, (id, _): Self::Window) {
        self.0.push(format!("close {id}"));
    }

    fn activate_game(&mut self) -> Result<()> {
        self.0.push("activate game".into());
        Ok(())
    }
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
        let _events = app.update(|cx| {
            cx.subscribe(
                &view,
                settings_events(settings, tx, 1, close_requested.clone()),
            )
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
            true,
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
    let _events = app.update(|cx| {
        cx.subscribe(
            &view,
            settings_events(ui_settings.clone(), menus.clone(), 1, Rc::default()),
        )
    });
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
fn fresh_hook_uses_saved_area_before_first_log() {
    let mut session = reconnect_session(slot_with_saved_area("1_3_17_1"));
    let hook = connect_recording_hook(&session);
    assert_eq!(*hook.0.borrow(), [OmniProfile::ShortLong]);

    session.select_slot(2).unwrap();
    let hook = connect_recording_hook(&session);
    assert_eq!(*hook.0.borrow(), [OmniProfile::Immediate]);
}

#[test]
fn last_logged_area_not_displayed_act_controls_profile() {
    let (pack, guide) = app_fixtures();
    let second_act_town = StepPos {
        step: StepId("a2-001".into()),
        act: 2,
    };
    let loaded = Loaded {
        value: SlotState {
            progress: Some(SlotProgress {
                max: second_act_town.clone(),
                display: second_act_town,
                last_area: None,
            }),
            ..SlotState::default()
        },
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let shown = session.displayed();
    assert_eq!(shown.act, 2);
    assert_eq!(shown.step_id, "a2-001");
    assert!(shown.area.is_some());
    assert_eq!(
        omni::omni_profile(
            Game::Poe1,
            Some(&AreaId("1_2_town".into())),
            &session.pack().names,
        ),
        OmniProfile::ShortLong,
    );

    for (time, id, expected) in [
        (1000, "1_1_9a", OmniProfile::Immediate),
        (1001, "1_3_17_1", OmniProfile::ShortLong),
    ] {
        let area = AreaId(id.into());
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 1,
                area: area.clone(),
                seed: None,
            },
            time,
        );
        assert_eq!(session.last_area(), Some(&area));
        assert_eq!(session.displayed().step_id, "a2-001");
        restore_omni_profile(&session, |profile| assert_eq!(profile, expected));
    }
}

fn check_reconnect_after_slot_edit(edit: impl FnOnce(&mut Session)) {
    use gpui::{AppContext as _, TestAppContext};

    let session = reconnect_session(SlotState::default());
    assert_eq!(session.active_slot(), 1);

    let mut cx = TestAppContext::single();
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let area_event = |area: &str| LogEvent::AreaGenerated {
        area: AreaId(area.into()),
        level: 12,
        seed: None,
    };
    let first = RecordingHook::default();
    model.update(&mut cx, |m, _| {
        apply_log_event(
            &mut m.session,
            &area_event("1_3_17_1"),
            tick_ms(),
            Some(&first),
        );
    });
    assert_eq!(*first.0.borrow(), [OmniProfile::ShortLong]);

    model.update(&mut cx, |model, _| edit(&mut model.session));
    let second = model.read_with(&cx, |model, _| connect_recording_hook(&model.session));
    assert_eq!(*second.0.borrow(), [OmniProfile::ShortLong]);

    model.update(&mut cx, |m, _| {
        apply_log_event(
            &mut m.session,
            &area_event("1_1_9a"),
            tick_ms(),
            Some(&second),
        );
    });
    assert_eq!(
        *second.0.borrow(),
        [OmniProfile::ShortLong, OmniProfile::Immediate]
    );
}

#[test]
fn reconnect_keeps_observed_town_after_slot_selection() {
    check_reconnect_after_slot_edit(|session| {
        session.select_slot(2).unwrap();
        assert_eq!(session.last_area().unwrap().as_str(), "1_1_9a");
    });
}

#[test]
fn reconnect_keeps_observed_town_after_conditions_reset() {
    use exile_core::guide::Conditions;

    check_reconnect_after_slot_edit(|session| {
        session
            .set_conditions(Conditions {
                library: true,
                ..Conditions::default()
            })
            .unwrap();
        assert!(session.last_area().is_none());
    });
}

#[test]
fn reconnect_keeps_observed_town_after_current_slot_import() {
    check_reconnect_after_slot_edit(|session| {
        let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
        let imported = ImportedPob {
            raw: raw.into(),
            pob: exile_core::pob::parse(raw, session.pack()).unwrap(),
        };
        let before = session.last_area().cloned();
        let token = session.begin_import(ImportTarget::Current).unwrap();
        assert!(session.finish_import(token, Ok(imported), "synthetic"));
        assert_eq!(session.last_area(), before.as_ref());
    });
}

#[test]
fn startup_reparses_stored_raw_without_rewriting_slots() {
    use exile_core::{
        pob,
        state::{PobRaw, initial_skill_selection, store::save_atomic},
    };

    const CODE: &str = include_str!("../../../core/tests/fixtures/pob/urlsafe_unpadded.txt");
    const XML: &str = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");

    let (pack, guide) = app_fixtures();
    let name = format!("exile-pobbin-startup-restore-{}", std::process::id());
    let home = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&home);
    let app_state_path = home.join("state/app.json");
    save_atomic(
        &app_state_path,
        &AppState {
            active_slot: 3,
            ..AppState::default()
        },
    )
    .unwrap();

    let parsed = pob::parse(CODE, &pack).unwrap();
    let stored = |raw: &str, imported_at: &str| SlotState {
        pob: Some(PobRaw {
            raw: raw.into(),
            imported_at: imported_at.into(),
        }),
        skill_set_selection: initial_skill_selection(&parsed),
        ..SlotState::default()
    };
    let slots = [
        (1, stored(CODE, "stored-one")),
        (3, stored(XML, "stored-three")),
    ];
    let files = slots.each_ref().map(|(number, state)| {
        let path = slot_path(&home, *number).unwrap();
        save_atomic(&path, state).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    });

    let (app_state, mut session) =
        restore_startup_session(&home, &app_state_path, pack, guide, &Settings::default()).unwrap();
    assert_eq!(app_state.saved.value.active_slot, 3);
    assert_eq!(session.active_slot(), 3);
    for (number, state) in &slots {
        assert_eq!(session.slot_state(*number).unwrap(), state);
    }
    assert_eq!(session.active_pob(), Some(&parsed));
    assert!(session.active_plan().is_some());
    assert!(session.take_slot_saves().is_empty());
    for (path, bytes) in files {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    let slots_dir = home.join("state/slots");
    assert_eq!(std::fs::read_dir(slots_dir).unwrap().count(), 2);

    session.select_slot(1).unwrap();
    assert_eq!(session.active_pob(), Some(&parsed));
    assert!(session.active_plan().is_some());
    assert!(session.take_slot_saves().is_empty());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn search_reload_invalidates_pending_paste_before_templates_finish() {
    use futures::{FutureExt as _, channel::oneshot};

    let parse = |name| {
        SearchStrings::parse(
            Path::new("synthetic-search.toml"),
            &format!(
                "[[list]]\nid = \"universal\"\nname = \"{name}\"\n\
                 [[list.entry]]\nname = \"검색\"\nstrings = [\"x\"]\n"
            ),
        )
        .unwrap()
    };
    let mut search = parse("이전");
    let mut paste = PasteState::default();
    let pending = paste
        .pick_generated("상인 정규식".into(), vec!["^x$".into(), "^y$".into()])
        .unwrap()
        .unwrap();
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::Universal);
    let (send, events) = async_channel::unbounded();
    let (release, held) = oneshot::channel();
    let mut publication = pin!(publish_search_reload(&send, parse("새 목록"), async {
        held.await.unwrap();
        TemplateStore::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests"))
            .reload_templates()
    }));

    assert!(publication.as_mut().now_or_never().is_none());
    let MenuInput::SearchReloaded(result) = events.try_recv().expect("list before templates")
    else {
        panic!("expected immediate search reload");
    };
    let notice = apply_search_reload(&mut menu, &mut paste, &mut search, result);
    assert_eq!(notice.key, "search-reload");
    assert_eq!(search.lists[0].name, "새 목록");
    assert!(menu.open.is_none());
    assert!(paste.pending_id().is_none());
    assert!(
        paste
            .outcome(crate::paste::PasteOutcome::Done {
                id: pending.id,
                restored: true,
            })
            .is_none()
    );
    assert!(paste.wheel.is_none());
    assert!(events.is_empty(), "template refresh is still pending");

    release.send(()).unwrap();
    assert_eq!(publication.as_mut().now_or_never(), Some(true));
    assert!(matches!(
        events.try_recv(),
        Ok(MenuInput::TemplatesReloaded(_))
    ));
}

#[test]
fn confirmed_slot_edit_cancels_only_its_stale_import() {
    use exile_core::guide::{Conditions, guide_files_in, read_guide_files};
    use futures::channel::oneshot;
    use gpui::{AppContext as _, TestAppContext, TestDispatcher};

    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack.clone(), guide, bank, &Settings::default()).unwrap();
    let mut app = TestAppContext::single();
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState {
            game_foreground: true,
            ..DebugState::default()
        },
        force_redraw: false,
    });
    let dispatcher = Arc::new(TestDispatcher::new(15));
    let executor = BackgroundExecutor::new(dispatcher.clone());
    let (edited, pending_edit) = oneshot::channel::<()>();
    let (other, pending_other) = oneshot::channel::<()>();
    let (events, _) = async_channel::unbounded();
    let mut slots = SlotOverlay::default();
    model.update(&mut app, |model, _| {
        slots
            .start_import(
                &mut model.session,
                ImportOrigin::Settings(1),
                ImportTarget::Current,
                |_| {
                    executor.spawn(async move {
                        let _ = pending_edit.await;
                    })
                },
            )
            .unwrap();
        slots
            .start_import(
                &mut model.session,
                ImportOrigin::Guide,
                ImportTarget::New,
                |_| {
                    executor.spawn(async move {
                        let _ = pending_other.await;
                    })
                },
            )
            .unwrap();
    });
    dispatcher.run_until_parked();
    assert!(!edited.is_canceled());
    assert!(!other.is_canceled());

    let conditions = Conditions {
        library: true,
        ..Conditions::default()
    };
    model.update(&mut app, |model, cx| {
        apply_slot_event(
            model,
            cx,
            &mut slots,
            &CharacterEvent::ConfirmConditions(conditions),
            ImportOrigin::Settings(1),
            &events,
        )
        .unwrap();
        assert_eq!(model.session.active_state().conditions, conditions);
        assert_eq!(
            model.session.begin_import(ImportTarget::New).unwrap().slot,
            3
        );
    });
    dispatcher.run_until_parked();
    assert!(edited.is_canceled());
    assert!(!other.is_canceled());
}

fn stale_fixture(name: &str) -> (PathBuf, AppDirs, PathBuf) {
    let root = std::env::temp_dir().join(format!("exile-stale-{name}-{}", std::process::id()));
    let dirs = AppDirs::new(root.clone(), Game::Poe1);
    dirs.ensure().unwrap();
    let pack = root.join("pack");
    std::fs::create_dir_all(pack.join("guide")).unwrap();
    for act in [1, 3] {
        let name = format!("act-{act}.toml");
        std::fs::write(pack.join("guide").join(&name), "이전 원본").unwrap();
        exile_core::guide::sources::copy_act(
            act,
            &dirs.user_guide,
            &pack,
            &dirs.guide_copies_file,
            "3.29",
        )
        .unwrap();
        std::fs::write(pack.join("guide").join(name), "새 원본").unwrap();
    }
    (root, dirs, pack)
}

#[test]
fn stale_notice_per_act_with_two_actions() {
    let (root, dirs, pack) = stale_fixture("notices");
    let copies = load_or_default::<GuideCopies>(&dirs.guide_copies_file).value;
    let notices = stale_notices(&copies, &dirs.user_guide, &pack);
    assert_eq!(notices.len(), 2);
    for (notice, act) in notices.iter().zip([1, 3]) {
        assert_eq!(notice.key, format!("stale-copy-{act}"));
        assert_eq!(
            notice
                .actions
                .iter()
                .filter_map(|action| action.copy())
                .collect::<Vec<_>>(),
            vec![
                CopyNoticeAction::ResetCopy { act },
                CopyNoticeAction::KeepCopy { act }
            ]
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copy_keep_then_no_notice() {
    let (root, dirs, pack_dir) = stale_fixture("keep");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir,
    };
    let action = select_copy_notice(&files, CopyNoticeAction::KeepCopy { act: 1 });
    assert!(
        apply_notice_action(action, &files, "20261117010203")
            .unwrap()
            .is_none()
    );
    let notices = files.notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].key, "stale-copy-3");
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("act-1.toml")).unwrap(),
        "이전 원본"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copy_reset_then_no_notice_and_backup_exists() {
    let (root, dirs, pack_dir) = stale_fixture("reset");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir,
    };
    let action = select_copy_notice(&files, CopyNoticeAction::ResetCopy { act: 1 });
    let notice = apply_notice_action(action, &files, "20261117010203")
        .unwrap()
        .unwrap();
    assert!(notice.actions.is_empty());
    assert_eq!(notice.level, NoticeLevel::Info);
    assert_eq!(files.notices()[0].key, "stale-copy-3");
    assert_eq!(files.notices().len(), 1);
    assert!(!dirs.user_guide.join("act-1.toml").exists());
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("backup/act-1.toml.20261117010203")).unwrap(),
        "이전 원본"
    );
    std::fs::remove_dir_all(root).unwrap();
}

fn select_copy_notice(files: &CopyNoticeFiles, action: CopyNoticeAction) -> CopyNoticeAction {
    let mut queue = crate::ui::toast::NoticeQueue::default();
    let mut notices = files.notices().into_iter();
    let target = queue.push(notices.next().unwrap(), None);
    let other = queue.push(notices.next().unwrap(), None);
    let chosen = queue
        .choose(target, crate::session::NoticeAction::GuideCopy(action))
        .unwrap()
        .copy()
        .unwrap();
    assert!(queue.get(target).is_none());
    assert!(queue.get(other).is_some());
    chosen
}

#[test]
fn copy_reset_collision_returns_error_without_removing_copy() {
    let (root, dirs, pack_dir) = stale_fixture("collision");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir,
    };
    std::fs::create_dir_all(dirs.user_guide.join("backup")).unwrap();
    std::fs::write(
        dirs.user_guide.join("backup/act-1.toml.20261117010203"),
        "기존 백업",
    )
    .unwrap();
    let error = apply_notice_action(
        CopyNoticeAction::ResetCopy { act: 1 },
        &files,
        "20261117010203",
    )
    .unwrap_err();
    assert_eq!(error.level, NoticeLevel::Error);
    assert!(error.actions.is_empty());
    assert!(dirs.user_guide.join("act-1.toml").exists());
    assert_eq!(files.notices().len(), 2);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reload_diagnostics_use_file_names_lines_and_overflow_count() {
    let diagnostics = (1..=7)
        .map(|line| exile_core::Diagnostic {
            file: PathBuf::from("parent/act-3.toml"),
            line,
            column: 1,
            severity: exile_core::Severity::Error,
            kind: exile_core::DiagnosticKind::Parse,
            message: "검사 실패".into(),
            suggestions: Vec::new(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        diagnostics_text(&diagnostics),
        "act-3.toml:1: 검사 실패\nact-3.toml:2: 검사 실패\nact-3.toml:3: 검사 실패\nact-3.toml:4: 검사 실패\nact-3.toml:5: 검사 실패\n외 2개"
    );
}

#[test]
fn calibrate_requires_attachment_and_foreground() {
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: false,
            foreground: true,
            guide_open: true,
            calibrating: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: false,
            guide_open: true,
            calibrating: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            calibrating: true,
            ..Default::default()
        }),
        PanelVisibility {
            guide: true,
            calibrate: true,
            ..Default::default()
        }
    );
    assert!(
        !panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            ..Default::default()
        })
        .calibrate
    );
}

#[test]
fn calibration_ignores_universal() {
    use exile_core::input::{Action, ActionKey, ActionPhase};

    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let search = SearchStrings { lists: vec![] };
    for editor_open in [true, false] {
        let effect = omni::on_hook_event(
            &mut menu,
            &mut paste,
            HookEvent::Action {
                action: Action {
                    key: ActionKey::Universal,
                    phase: ActionPhase::Press,
                },
                at: 0,
            },
            &search,
            editor_open,
        );
        assert_eq!(matches!(effect, MenuEffect::None), editor_open);
    }
}

#[test]
fn next_omni_closes_menu_and_processes_press() {
    for phase in [ActionPhase::Press, ActionPhase::Pending] {
        let input = OmniInput {
            debug_chord: false,
            phase,
            at: 13,
            generation: 5,
        };
        let mut open = Some("old menu");
        assert_eq!(
            take_dismissed_item_menu(&mut open, &MenuInput::Omni(input), |_| None),
            Some("old menu")
        );
        let mut commands = Vec::new();
        assert!(route_omni_press(
            &mut MenuState::default(),
            input,
            None,
            OmniBarriers {
                debug: false,
                calibrating: false,
                selector_open: false,
                links_open: false,
                fallback: omni::Fallback::Search,
            },
            (&SearchStrings { lists: vec![] }, &TemplateCache::default()),
            || Err("no capture".into()),
            |cmd| commands.push(cmd)
        ));
        assert!(matches!(
            commands.as_slice(),
            [OmniCommand::ResetPaste, OmniCommand::Copy(_)]
        ));
        assert!(open.is_none());
    }
}

#[test]
fn foreground_loss_closes_menu() {
    let mut open = Some(42);
    let event = |on| MenuInput::Hook {
        event: HookEvent::Foreground(on),
        generation: 1,
    };
    assert_eq!(
        take_dismissed_item_menu(&mut open, &event(true), |_| None),
        None
    );
    assert_eq!(
        take_dismissed_item_menu(&mut open, &event(false), |_| None),
        Some(42)
    );
    assert!(open.is_none());
}

#[test]
fn outside_click_closes_menu() {
    let mut open = Some(41);
    let dismiss = MenuInput::Hook {
        event: HookEvent::DismissItemMenu { id: 41 },
        generation: 1,
    };
    assert_eq!(
        take_dismissed_item_menu(&mut open, &dismiss, |id| Some(*id)),
        Some(41)
    );
    assert!(open.is_none());
}

#[test]
fn delayed_dismissal_cannot_close_replacement_menu() {
    let mut open = Some(42);
    let stale = MenuInput::Hook {
        event: HookEvent::DismissItemMenu { id: 41 },
        generation: 1,
    };
    assert_eq!(
        take_dismissed_item_menu(&mut open, &stale, |id| Some(*id)),
        None
    );
    assert_eq!(open, Some(42));
}

#[test]
fn item_menu_stays_hidden_until_mouse_hook_prepares_then_arms_before_show() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    let mut placed = None;
    let prepared = std::cell::Cell::new(None);
    let calls = std::cell::RefCell::new(Vec::new());
    let mut sync = || {
        sync_item_menu_placement(
            &mut placed,
            rect,
            || prepared.get(),
            || {
                calls.borrow_mut().push("place");
                Some(rect)
            },
            || calls.borrow_mut().push("arm"),
            || {
                calls.borrow_mut().push("show");
                true
            },
        )
    };
    assert_eq!(sync(), ItemMenuPlacement::Waiting);
    assert!(calls.borrow().is_empty());
    prepared.set(Some(true));
    assert_eq!(sync(), ItemMenuPlacement::Shown);
    assert_eq!(*calls.borrow(), ["place", "arm", "show"]);
    assert_eq!(placed, Some(rect));
}

#[test]
fn item_menu_not_armed_or_shown_unless_placed_at_requested_rect() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    for actual in [None, Some(PhysicalRect { x: 0, ..rect })] {
        let mut placed = None;
        assert_eq!(
            sync_item_menu_placement(
                &mut placed,
                rect,
                || Some(true),
                || actual,
                || panic!("요청과 다른 사각형을 게시하지 않는다"),
                || panic!("배치되지 않은 창을 표시하지 않는다"),
            ),
            ItemMenuPlacement::Close
        );
        assert_eq!(placed, None);
    }
}

#[test]
fn changed_visible_item_menu_rect_requests_close_instead_of_moving() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };
    let mut placed = Some(rect);
    for changed in [
        PhysicalRect { x: -199, ..rect },
        PhysicalRect { height: 41, ..rect },
    ] {
        assert_eq!(
            sync_item_menu_placement(
                &mut placed,
                changed,
                || panic!("보인 창을 다시 준비하지 않는다"),
                || panic!("보인 창을 옮기지 않는다"),
                || panic!("다른 사각형을 게시하지 않는다"),
                || panic!("다른 사각형에 표시하지 않는다"),
            ),
            ItemMenuPlacement::Close
        );
    }
    assert_eq!(placed, Some(rect));
}

#[test]
fn menu_placement_clamped_to_client() {
    let client = PhysicalRect {
        x: -950,
        y: 40,
        width: 900,
        height: 600,
    };
    let place = |x, y| cursor_menu_rect(client, Some(PhysicalPoint { x, y }), 240, 200);
    assert_eq!(
        place(-900, 100),
        PhysicalRect {
            x: -888,
            y: 112,
            width: 240,
            height: 200
        }
    );
    assert_eq!(
        place(-51, 639),
        PhysicalRect {
            x: -290,
            y: 440,
            width: 240,
            height: 200
        }
    );
    assert_eq!(cursor_menu_rect(client, None, 1000, 800), client);
}

#[test]
fn opens_urls_in_order_and_releases_level_only_after_success() {
    for (failure, level) in [
        (None, Some("83")),
        (None, None),
        (Some("second"), Some("83")),
    ] {
        let links = ItemLinks {
            urls: ["first", "second", "third"].map(String::from).into(),
            clipboard_after: level.map(String::from),
        };
        let mut opened = Vec::new();
        let result = links.open(|url| {
            opened.push(url.to_owned());
            if Some(url) == failure {
                Err("shell".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(opened, ["first", "second", "third"]);
        if failure.is_some() {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap().as_deref(), level);
        }
    }
}

#[test]
fn omni_press_router_submits_only_when_no_overlay_blocks_it() {
    use crate::calibration_store::Template;
    use exile_core::{detect::Image, search_strings::List};
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.0,
    };
    let templates = omni::cache_templates(
        [(
            "vendor".into(),
            vec![Ok(Template {
                entry: CalibrationEntry {
                    id: "vendor".into(),
                    rect: PhysicalRect {
                        x: 0,
                        y: 0,
                        width: 8,
                        height: 8,
                    }
                    .into(),
                    context: context.clone(),
                    saved_at: String::new(),
                },
                image: Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap(),
            })],
        )]
        .into(),
    );
    let search = SearchStrings {
        lists: vec![List {
            enabled: true,
            id: "vendor".into(),
            name: "상인".into(),
            entries: Vec::new(),
        }],
    };
    for phase in [ActionPhase::Press, ActionPhase::Pending] {
        for (request, links_open, calibrating, selector_open) in [
            (Some(omni::MenuRequest::All), false, false, false),
            (Some(omni::MenuRequest::Universal), false, false, false),
            (
                Some(omni::MenuRequest::Detected("vendor".into())),
                false,
                false,
                false,
            ),
            (None, true, false, false),
            (None, false, true, false),
            (None, false, false, true),
            (None, false, false, false),
        ] {
            let allowed = request.is_none() && !links_open && !calibrating && !selector_open;
            let mut menu = MenuState::default();
            menu.open = request;
            let calibration = calibrating.then(|| menu.capture.begin(CaptureKind::FullClient, 0));
            let mut commands = Vec::new();
            assert!(route_omni_press(
                &mut menu,
                OmniInput {
                    debug_chord: false,
                    phase,
                    at: 100,
                    generation: 0,
                },
                None,
                OmniBarriers {
                    debug: false,
                    calibrating,
                    selector_open,
                    links_open,
                    fallback: omni::Fallback::Search
                },
                (&search, &templates),
                || {
                    assert!(allowed, "닫기나 편집 중에는 캡처 맥락을 조회하지 않는다");
                    Ok(context.clone())
                },
                |command| commands.push(command),
            ));
            assert!(menu.open.is_none());
            if allowed {
                assert!(matches!(
                    commands.as_slice(),
                    [OmniCommand::ResetPaste, OmniCommand::Copy(copy), OmniCommand::Detect { id, targets, .. }]
                        if copy == id && targets.len() == 1 && targets[0].list_id == "vendor"
                ));
            } else {
                assert!(
                    !commands.iter().any(|cmd| matches!(
                        cmd,
                        OmniCommand::Copy(_) | OmniCommand::Detect { .. }
                    ))
                );
                assert_eq!(
                    commands
                        .iter()
                        .any(|cmd| matches!(cmd, OmniCommand::CloseLinks)),
                    links_open
                );
                assert_eq!(menu.capture.pending_id(), calibration);
                assert!(!menu.omni_hold(0, ActionPhase::Release, 300, 200));
            }
        }
    }
}

#[test]
fn disconnect_reports_live_detection_once_but_not_after_foreground_loss() {
    let mut state = MenuState::default();
    let mut paste = PasteState::default();
    let ctx = exile_core::detect::CaptureContext {
        client_size: (800, 600),
        scale: 1.,
        hdr: false,
        method: CaptureMethod::GraphicsCapture,
    };
    state
        .capture
        .begin(omni::CaptureKind::Detect(ctx.clone()), 9);
    assert!(state.disconnect(&mut paste, 9, false).is_some());
    assert!(state.disconnect(&mut paste, 9, false).is_none());
    state.capture.begin(omni::CaptureKind::Detect(ctx), 9);
    assert!(state.disconnect(&mut paste, 10, false).is_none());
}

#[test]
fn omni_hook_times_survive_batch_and_queued_release_precedes_deadline() {
    let mut cx = gpui::TestAppContext::single();
    let session = empty_session();
    let pack = Arc::clone(session.pack());
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (worker, _) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let _pump = cx.update(|cx| {
        hook_pump(
            cx,
            model,
            hook_rx.clone(),
            menus,
            Rc::new(worker),
            epoch,
            unused_hook_feedback(),
        )
    });
    let input = |phase, at| HookEvent::Action {
        action: Action {
            key: ActionKey::Omni,
            phase,
        },
        at,
    };
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let gem = |clip: &str| item_text::parse(clip, &pack).map(|item| (item, pack.as_ref()));
    let effect = |state: &mut MenuState| {
        state.omni_effect(
            Default::default(),
            0,
            gem,
            &search,
            || panic!("감지 작업을 보내지 않은 누름"),
            &templates,
        )
    };
    let start = |state: &mut MenuState, press: OmniInput| {
        let mut copy = None;
        assert!(route_omni_press(
            state,
            press,
            None,
            OmniBarriers {
                debug: false,
                calibrating: false,
                selector_open: false,
                links_open: false,
                fallback: omni::Fallback::GuideSelect
            },
            (&search, &templates),
            || Err("HDR".into()),
            |command| if let OmniCommand::Copy(id) = command {
                copy = Some(id)
            },
        ));
        let clip = include_str!("../../../core/tests/fixtures/item_text/gem_active.txt");
        assert!(state.omni_copy(copy.unwrap(), 0, Some(clip.into())));
        assert!(matches!(effect(state), MenuEffect::None));
    };
    let take = |state: &MenuState, now| {
        take_menu_input(&mut None, &menu_rx, Some(&hook_rx), || {
            state.omni_delay(0, now, 200) == Some(0)
        })
    };
    let mut state = MenuState::default();
    hooks.try_send(input(ActionPhase::Press, 100)).unwrap();
    hooks.try_send(input(ActionPhase::Release, 350)).unwrap();
    cx.run_until_parked();
    let Some(MenuInput::Omni(press)) = take(&state, 400) else {
        panic!("누름이 전달되지 않았다")
    };
    start(&mut state, press);
    let Some(MenuInput::Omni(release)) = take(&state, 400) else {
        panic!("뗌이 기한보다 먼저여야 한다")
    };
    assert!(state.omni_hold(0, release.phase, release.at, 200));
    assert!(matches!(effect(&mut state), MenuEffect::GemLinks { .. }));

    hooks.try_send(input(ActionPhase::Press, 1000)).unwrap();
    cx.run_until_parked();
    let Some(MenuInput::Omni(press)) = take(&state, 1000) else {
        panic!("다음 누름이 전달되지 않았다")
    };
    start(&mut state, press);
    hooks.try_send(input(ActionPhase::Release, 1150)).unwrap();
    assert_eq!(state.omni_delay(0, 1250, 200), Some(0));
    assert!(
        take(&state, 1250).is_none(),
        "훅 큐의 뗌을 타이머가 앞서지 않는다"
    );
    cx.run_until_parked();
    let Some(MenuInput::Omni(release)) = take(&state, 1250) else {
        panic!("이미 받은 뗌이 기한보다 먼저여야 한다")
    };
    assert!(state.omni_hold(0, release.phase, release.at, 200));
    assert!(matches!(effect(&mut state), MenuEffect::ItemMenu(_)));
    assert!(take(&state, 1250).is_none(), "뗌이 기한을 취소한다");
}

fn capture_request(id: u64, target: &str) -> CalibrationCapture {
    CalibrationCapture {
        id,
        context: Err("HDR".into()),
        target: omni::CalibrationTarget {
            id: target.into(),
            name: target.into(),
        },
    }
}

#[test]
fn late_full_client_cannot_replace_newer_request() {
    let mut menu = MenuState::default();
    let old = menu.capture.begin(CaptureKind::FullClient, 0);
    let latest = menu.capture.begin(CaptureKind::FullClient, 0);
    let mut pending = Some(capture_request(latest, "vendor"));
    assert!(finish_calibration_capture(&mut menu, &mut pending, old, 0).is_none());
    assert_eq!(menu.capture.pending_id(), Some(latest));
    let (_, target) = finish_calibration_capture(&mut menu, &mut pending, latest, 0).unwrap();
    assert_eq!(target.id, "vendor");
    assert!(finish_calibration_capture(&mut menu, &mut pending, latest, 0).is_none());
    let old = menu.capture.begin(CaptureKind::FullClient, 0);
    pending = Some(capture_request(old, "vendor"));
    menu.capture.clear();
    assert!(finish_calibration_capture(&mut menu, &mut pending, old, 0).is_none());
    let old = menu.capture.begin(CaptureKind::FullClient, 0);
    pending = Some(capture_request(old, "vendor"));
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (32, 24),
        scale: 1.0,
    };
    let detect = menu.capture.begin(CaptureKind::Detect(context), 0);
    assert!(finish_calibration_capture(&mut menu, &mut pending, old, 0).is_none());
    assert_eq!(menu.capture.pending_id(), Some(detect));
    assert!(pending.is_none());
    let old = menu.capture.begin(CaptureKind::FullClient, 0);
    pending = Some(capture_request(old, "vendor"));
    assert!(finish_calibration_capture(&mut menu, &mut pending, old, 1).is_none());
}

#[test]
fn late_capture_for_a_replaced_target_does_not_open_the_screen() {
    let mut menu = MenuState::default();
    let first = menu.capture.begin(CaptureKind::FullClient, 0);
    let mut pending = Some(capture_request(first, "vendor"));
    assert_eq!(pending.as_ref().unwrap().target.id, "vendor");
    let second = menu.capture.begin(CaptureKind::FullClient, 0);
    pending = Some(capture_request(second, "stash"));
    assert!(finish_calibration_capture(&mut menu, &mut pending, first, 0).is_none());
    let (_, target) = finish_calibration_capture(&mut menu, &mut pending, second, 0).unwrap();
    assert_eq!(target.id, "stash");
}

#[test]
fn calibration_without_attachment_cancels_detection_and_notifies() {
    let mut menu = MenuState::default();
    menu.capture.begin(CaptureKind::FullClient, 0);
    let target = omni::CalibrationTarget {
        id: "vendor".into(),
        name: "상인".into(),
    };
    let notice = start_calibration(None, &mut menu, 0, target).err().unwrap();
    assert_eq!(notice.text, "게임에 연결된 뒤 보정할 수 있습니다");
    assert!(menu.capture.pending_id().is_none());
    assert!(menu.open.is_none());
}

#[test]
fn gem_links_keep_the_first_omni_press_cursor() {
    let session = empty_session();
    let pack = session.pack();
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let resolve = |menu: &mut MenuState| {
        menu.omni_effect(
            Default::default(),
            0,
            |clip| item_text::parse(clip, pack).map(|item| (item, pack.as_ref())),
            &search,
            || unreachable!("감지 작업을 보내지 않은 누름"),
            &templates,
        )
    };
    let barriers = || OmniBarriers {
        debug: false,
        calibrating: false,
        selector_open: false,
        links_open: false,
        fallback: omni::Fallback::Search,
    };
    for (first, later) in [
        (ActionPhase::Press, ActionPhase::Release),
        (ActionPhase::Pending, ActionPhase::Long),
    ] {
        let mut menu = MenuState::default();
        let first_cursor = PhysicalPoint { x: -380, y: 70 };
        let press = OmniInput {
            debug_chord: false,
            phase: first,
            at: 100,
            generation: 0,
        };
        let mut copy = None;
        assert!(route_omni_press(
            &mut menu,
            press,
            Some(first_cursor),
            barriers(),
            (&search, &templates),
            || Err("HDR".into()),
            |command| if let OmniCommand::Copy(id) = command {
                copy = Some(id);
            },
        ));
        let clip = include_str!("../../../core/tests/fixtures/item_text/gem_active.txt");
        assert!(menu.omni_copy(copy.unwrap(), 0, Some(clip.into())));
        assert!(matches!(resolve(&mut menu), MenuEffect::None));

        let hold = OmniInput {
            phase: later,
            at: 350,
            ..press
        };
        assert!(!route_omni_press(
            &mut menu,
            hold,
            Some(PhysicalPoint { x: -310, y: 140 }),
            barriers(),
            (&search, &templates),
            || unreachable!("후속 입력에서 감지 맥락을 다시 조회하지 않는다"),
            |_| unreachable!("후속 입력에서 누름 명령을 보내지 않는다"),
        ));
        assert!(menu.omni_hold(hold.generation, hold.phase, hold.at, 200));
        assert!(matches!(
            resolve(&mut menu),
            MenuEffect::GemLinks { cursor: Some(cursor), .. } if cursor == first_cursor
        ));
    }
}

#[test]
fn list_window_changes_height_in_place_and_stays_inside_the_client() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1000,
        height: 600,
    };
    let anchor = menu_rect_at(client, 100, 150, 360, 100);
    assert_eq!((anchor.x, anchor.y), (100, 150));
    let taller = menu_rect(client, Some(anchor), 720, 480);
    assert_eq!((taller.x, taller.y, taller.width), (100, 120, 720));
    assert_eq!(taller.y + taller.height as i32, 600);
    let shorter = menu_rect(client, Some(anchor), 360, 60);
    assert_eq!((shorter.x, shorter.y, shorter.height), (100, 150, 60));
}

#[test]
fn calibration_timestamp_is_utc_rfc3339() {
    assert_eq!(saved_at(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    assert_eq!(
        saved_at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_251_199)),
        "2024-02-29T23:59:59Z"
    );
}

#[test]
fn menu_requires_attachment_and_foreground() {
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: false,
            foreground: true,
            guide_open: true,
            debug: true,
            menu_open: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: false,
            guide_open: true,
            debug: true,
            menu_open: true,
            ..Default::default()
        }),
        PanelVisibility::default()
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            menu_open: true,
            ..Default::default()
        }),
        PanelVisibility {
            guide: true,
            search: true,
            ..Default::default()
        }
    );
    assert_eq!(
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: true,
            ..Default::default()
        }),
        PanelVisibility {
            guide: true,
            ..Default::default()
        }
    );
}

#[test]
fn unreadable_settings_use_defaults_without_overwriting() {
    let path = std::env::temp_dir().join(format!("exile-settings-{}.toml", std::process::id()));
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    let mut notices = Vec::new();
    let settings = load_settings(&path, &mut notices);
    assert_eq!(
        settings.progress.lookahead_steps,
        Settings::default().progress.lookahead_steps
    );
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].key, "settings");
    assert!(notices[0].text.contains("settings.toml"));
    assert!(!notices[0].text.contains(&path.display().to_string()));
    assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn startup_settings_reports_legacy_conflict_and_migrates_remaining_entries() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for dir in ["state", "poe1/state", "guide"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join("state/marker"), b"legacy state").unwrap();
    std::fs::write(home.join("poe1/state/marker"), b"current state").unwrap();
    std::fs::write(home.join("guide/marker"), b"legacy guide").unwrap();

    let mut notices = Vec::new();
    startup_settings(home, &mut notices).unwrap();

    assert_eq!(
        notices,
        [UiNotice::new(
            "legacy-poe1-migration",
            "state 항목이 기존 PoE1 데이터와 겹쳐 이전을 건너뛰었습니다. 두 사본을 보존하고 기존 PoE1 데이터를 사용합니다",
            NoticeLevel::Info,
        )]
    );
    assert_eq!(
        std::fs::read(home.join("state/marker")).unwrap(),
        b"legacy state"
    );
    assert_eq!(
        std::fs::read(home.join("poe1/state/marker")).unwrap(),
        b"current state"
    );
    assert!(!home.join("guide").exists());
    assert_eq!(
        std::fs::read(home.join("poe1/guide/marker")).unwrap(),
        b"legacy guide"
    );
}

#[test]
fn missing_home_pack_error_explains_automatic_and_manual_install() {
    let temp = tempfile::tempdir().unwrap();
    let exe_dir = temp.path().join("exe");
    let home = temp.path().join("home");
    for (game, folder) in [(Game::Poe1, "datapack"), (Game::Poe2, "datapack-poe2")] {
        let default_dir = paths::datapack_dir(&exe_dir, &home, game);
        let (pack_dir, pack) = load_startup_pack(&default_dir, None, game);
        let error = startup_pack_error(pack.unwrap_err(), pack_dir, &exe_dir, &home, game, None);
        let text = format!("{error:#}");
        assert!(text.starts_with("앱을 다시 실행하면 데이터 팩을 자동으로 받습니다."));
        assert!(text.contains(&format!(
            "데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에 풀어 넣으세요"
        )));
        assert!(!text.contains(&exe_dir.display().to_string()));
        assert!(!text.contains(&home.display().to_string()));
    }
}

#[test]
fn incomplete_bundled_pack_error_recommends_replacing_or_removing_it() {
    let temp = tempfile::tempdir().unwrap();
    let exe_dir = temp.path().join("exe");
    let home = temp.path().join("home");
    let game = Game::Poe1;
    let bundled = exe_dir.join("datapack");
    std::fs::create_dir_all(&bundled).unwrap();
    let default_dir = paths::datapack_dir(&exe_dir, &home, game);
    let (pack_dir, pack) = load_startup_pack(&default_dir, None, game);
    let error = startup_pack_error(pack.unwrap_err(), pack_dir, &exe_dir, &home, game, None);
    let text = format!("{error:#}");
    assert!(text.starts_with(
        "실행 파일 옆 datapack 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요: ",
    ));
    assert!(!text.contains(&bundled.display().to_string()));
}

#[test]
fn newer_startup_pack_error_recommends_updating_the_program() {
    let temp = tempfile::tempdir().unwrap();
    let game = Game::Poe1;
    let newer = DATAPACK_FORMAT + 1;
    std::fs::write(
        temp.path().join("meta.json"),
        format!(r#"{{"format_version":{newer}}}"#),
    )
    .unwrap();
    let (pack_dir, pack) = load_startup_pack(temp.path(), None, game);
    let error = startup_pack_error(
        pack.unwrap_err(),
        pack_dir,
        temp.path(),
        temp.path(),
        game,
        None,
    );
    assert!(format!("{error:#}").starts_with(
        "이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요: "
    ));
}

#[test]
fn format_two_pack_warns_about_missing_item_links() {
    let (mut pack, _) = app_fixtures();
    Arc::get_mut(&mut pack).unwrap().meta.format_version = 2;
    let notice = old_pack_format_notice(&pack).unwrap();
    assert_eq!(notice.key, "datapack-format");
    assert_eq!(notice.level, NoticeLevel::Info);
    assert_eq!(
        notice.text,
        format!(
            "데이터 팩 형식 2은 이 프로그램의 형식 {DATAPACK_FORMAT}보다 오래되었습니다. 아이템 링크 메뉴가 비어 있을 수 있으니 새 데이터 팩으로 교체하세요"
        )
    );

    Arc::get_mut(&mut pack).unwrap().meta.format_version = DATAPACK_FORMAT;
    assert!(old_pack_format_notice(&pack).is_none());
}

#[test]
fn panel_visibility_requires_attachment_and_game_foreground() {
    for (attached, foreground, debug, expected) in [
        (false, false, true, PanelVisibility::default()),
        (false, true, true, PanelVisibility::default()),
        (true, false, true, PanelVisibility::default()),
        (
            true,
            true,
            false,
            PanelVisibility {
                guide: true,
                ..Default::default()
            },
        ),
        (
            true,
            true,
            true,
            PanelVisibility {
                guide: true,
                debug: true,
                ..Default::default()
            },
        ),
    ] {
        assert_eq!(
            panel_visibility(PanelVisibilityInput {
                attached,
                foreground,
                guide_open: true,
                debug,
                ..Default::default()
            }),
            expected,
            "attached={attached} foreground={foreground} debug={debug}"
        );
    }
}

#[test]
fn default_panels_are_client_relative_and_clamped() {
    let client = PhysicalRect {
        x: 100,
        y: 200,
        width: 1200,
        height: 800,
    };
    let rects = [0, 1].map(|i| {
        panel_rect(
            &AppState::default(),
            client,
            i,
            PhysicalSize {
                width: 0,
                height: 240,
            },
            360,
            14,
        )
    });
    assert_eq!(
        rects[0],
        PhysicalRect {
            x: 480,
            y: 744,
            width: 440,
            height: 240
        }
    );
    assert_eq!(
        rects[1],
        PhysicalRect {
            x: 636,
            y: 224,
            width: 640,
            height: 360
        }
    );
    let selector = guide_select_rect(client, (250, 120));
    assert_eq!(
        selector,
        PhysicalRect {
            x: 575,
            y: 540,
            width: 250,
            height: 120
        }
    );
    let narrow = guide_select_rect(
        PhysicalRect {
            x: 0,
            y: 0,
            width: 180,
            height: 90,
        },
        (250, 120),
    );
    assert_eq!((narrow.width, narrow.height), (180, 90));
    let tiny = PhysicalRect {
        x: -800,
        y: 0,
        width: 320,
        height: 200,
    };
    for rect in [0, 1].map(|i| {
        panel_rect(
            &AppState::default(),
            tiny,
            i,
            PhysicalSize {
                width: 0,
                height: 240,
            },
            360,
            14,
        )
    }) {
        assert!(rect.x >= tiny.x && rect.y >= tiny.y);
        assert!(rect.x + rect.width as i32 <= tiny.x + tiny.width as i32);
        assert!(rect.y + rect.height as i32 <= tiny.y + tiny.height as i32);
    }
}

#[test]
fn saved_rectangles_are_clamped_without_mutating_state() {
    let mut state = AppState::default();
    state.window_rects.insert(
        "guide".into(),
        RectJson {
            x: 50,
            y: 60,
            width: 900,
            height: 700,
        },
    );
    let client = PhysicalRect {
        x: 100,
        y: 200,
        width: 500,
        height: 400,
    };
    assert_eq!(
        panel_rect(
            &state,
            client,
            0,
            PhysicalSize {
                width: 900,
                height: 1000
            },
            360,
            14
        ),
        client
    );
    assert_eq!(state.window_rects["guide"].x, 50);
}

#[test]
fn debug_panel_height_follows_its_content_even_with_a_saved_rectangle() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 800,
    };
    let default = panel_rect(
        &AppState::default(),
        client,
        1,
        PhysicalSize {
            width: 0,
            height: 240,
        },
        310,
        14,
    );
    assert_eq!(
        (default.x, default.y, default.width, default.height),
        (536, 24, 640, 310)
    );
    let large_font = panel_rect(
        &AppState::default(),
        client,
        1,
        PhysicalSize {
            width: 0,
            height: 240,
        },
        310,
        21,
    );
    assert_eq!(
        (
            large_font.x,
            large_font.y,
            large_font.width,
            large_font.height
        ),
        (216, 24, 960, 310)
    );
    let mut state = AppState::default();
    state.window_rects.insert(
        "debug".into(),
        RectJson {
            x: 100,
            y: 50,
            width: 500,
            height: 360,
        },
    );
    assert_eq!(
        panel_rect(
            &state,
            client,
            1,
            PhysicalSize {
                width: 0,
                height: 240
            },
            520,
            14
        ),
        PhysicalRect {
            x: 100,
            y: 50,
            width: 500,
            height: 520
        }
    );
    let tall = panel_rect(
        &state,
        client,
        1,
        PhysicalSize {
            width: 0,
            height: 240,
        },
        2000,
        14,
    );
    assert_eq!((tall.y, tall.height), (0, 800));
}

#[test]
fn newer_slot_is_not_treated_as_missing() {
    let home = std::env::temp_dir().join(format!(
        "exile-startup-{}-{}",
        std::process::id(),
        exile_platform::hook::tick_ms()
    ));
    std::fs::create_dir_all(home.join("state/slots")).unwrap();
    let path = home.join("state/slots/2.json");
    let bytes = b"{\"format_version\":999}";
    std::fs::write(&path, bytes).unwrap();
    let loaded = load_slots(&home).unwrap();
    assert_eq!(loaded.len(), 1);
    assert!(!loaded[&2].writable);
    assert!(!home.join("state/slots/1.json").exists());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn delayed_search_header_close_leaves_the_replacement_open() {
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    menu.set_search_opening(41);
    let queued_close = 41;

    menu.close_search();
    menu.open = Some(omni::MenuRequest::Universal);
    menu.set_search_opening(42);
    menu.prepare_search_dismissal(42, || {});
    menu.disarm_search_dismissal();

    assert!(!menu.close_search_opening(queued_close));
    assert_eq!(menu.open, Some(omni::MenuRequest::Universal));
    assert!(menu.close_search_opening(42));
    assert!(menu.open.is_none());
}

#[test]
fn search_menu_dismissal_disarms_and_unmatched_ids_fall_through() {
    let mut menu = MenuState::default();
    let disarmed = std::rc::Rc::new(std::cell::Cell::new(0));
    menu.open = Some(omni::MenuRequest::All);
    let calls = disarmed.clone();
    menu.arm_search_dismissal(42, move || calls.set(calls.get() + 1));

    assert!(!menu.dismiss_search(41));
    assert_eq!(menu.open, Some(omni::MenuRequest::All));
    assert_eq!(disarmed.get(), 0);
    assert!(menu.dismiss_search(42));
    assert!(menu.open.is_none());
    assert_eq!(disarmed.get(), 1);
    assert!(!menu.dismiss_search(42));
}

#[test]
fn prepared_search_dismissal_stays_inactive_until_activated_and_disarms_on_hide() {
    let mut menu = MenuState::default();
    let disarmed = std::rc::Rc::new(std::cell::Cell::new(0));
    menu.open = Some(omni::MenuRequest::All);
    let calls = disarmed.clone();
    menu.prepare_search_dismissal(77, move || calls.set(calls.get() + 1));

    assert_eq!(menu.search_dismissal(), Some((77, false)));
    assert!(!menu.dismiss_search(77));
    assert_eq!(disarmed.get(), 0);

    menu.disarm_search_dismissal();
    assert_eq!(menu.search_dismissal(), None);
    assert_eq!(disarmed.get(), 1);

    let calls = disarmed.clone();
    menu.prepare_search_dismissal(78, move || calls.set(calls.get() + 1));
    menu.activate_search_dismissal(78);
    assert_eq!(menu.search_dismissal(), Some((78, true)));
    assert!(menu.dismiss_search(78));
    assert_eq!(disarmed.get(), 2);
}

#[test]
fn search_menu_pick_cursor_exit_foreground_and_invalidation_disarm() {
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 360,
        height: 240,
    };
    let inside = PhysicalPoint { x: 1, y: 1 };
    let outside = PhysicalPoint { x: 361, y: 1 };
    let disarmed = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut paste = PasteState::default();
    for path in [
        "pick",
        "cursor exit",
        "foreground loss",
        "invalidate",
        "omni",
    ] {
        let mut menu = MenuState::default();
        menu.open = Some(omni::MenuRequest::All);
        let calls = disarmed.clone();
        menu.arm_search_dismissal(42, move || calls.set(calls.get() + 1));
        let before = disarmed.get();
        match path {
            "pick" => assert!(menu.close_search()),
            "cursor exit" => {
                assert!(!menu.exit.left(Some(inside), rect));
                assert!(menu.exit.left(Some(outside), rect));
                menu.open = None;
            }
            "foreground loss" => {
                omni::on_hook_event(
                    &mut menu,
                    &mut paste,
                    HookEvent::Foreground(false),
                    &SearchStrings { lists: vec![] },
                    false,
                );
            }
            "invalidate" => menu.invalidate(&mut paste),
            "omni" => assert!(menu.close_menu_for_omni()),
            _ => unreachable!(),
        }
        assert!(menu.open.is_none(), "{path}");
        assert_eq!(disarmed.get(), before + 1, "{path}");
    }
}

#[test]
fn start_area_signal_requires_bound_slot_and_fresh_entry() {
    for (game, start) in [(Game::Poe1, "1_1_1"), (Game::Poe2, "G1_1")] {
        let (mut pack, guide) = app_fixtures();
        Arc::get_mut(&mut pack).unwrap().meta.game = game;
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut settings = Settings::default();
        settings.guide.enabled = true;
        let mut session = Session::new(pack, guide, bank, &settings).unwrap();
        let area = |session: &mut Session, id: &str| {
            apply_sampled_log_event(
                session,
                &LogEvent::AreaGenerated {
                    area: id.into(),
                    level: 1,
                    seed: None,
                },
                0,
                None,
                None,
            )
        };
        assert!(!area(&mut session, start));
        session.apply_log(
            &LogEvent::LevelUp {
                character: "Fixture".into(),
                level: 2,
            },
            0,
        );
        assert!(!area(&mut session, start));
        for _ in 0..2 {
            assert!(!area(&mut session, "field"));
            assert!(area(&mut session, start));
            assert!(!area(&mut session, start));
        }
    }
}

fn resumed_start_session() -> Session {
    let (mut pack, guide) = app_fixtures();
    Arc::get_mut(&mut pack).unwrap().meta.game = Game::Poe2;
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.apply_log(
        &LogEvent::LevelUp {
            character: "Owner".into(),
            level: 5,
        },
        0,
    );
    assert!(sample_area(&mut session, "G1_1", 1));
    session.select_slot(1).unwrap();
    assert!(!session.guide_paused());
    session
}

fn sample_area(session: &mut Session, area: &str, seed: u64) -> bool {
    apply_sampled_log_event(
        session,
        &LogEvent::AreaGenerated {
            area: area.into(),
            level: 1,
            seed: Some(seed),
        },
        0,
        None,
        None,
    )
}

#[test]
fn start_area_mismatch_protects_resumed_owner() {
    let mut session = resumed_start_session();
    session.set_campaign_timer_enabled(true);
    assert!(session.toggle_campaign_timer(|| "fixture".into()).unwrap());
    let owner = session.active_state().clone();
    let last_area = session.last_area().cloned();
    let requested = apply_sampled_log_event(
        &mut session,
        &LogEvent::LevelUp {
            character: "Next".into(),
            level: 2,
        },
        0,
        None,
        None,
    );
    assert!(
        session
            .take_notices()
            .iter()
            .any(|notice| notice.key == "different-character")
    );
    assert!(requested);
    assert!(session.guide_paused());
    assert!(!sample_area(&mut session, "1_2_town", 2));
    assert_eq!(session.last_area(), last_area.as_ref());
    assert_eq!(session.active_state(), &owner);
}

#[test]
fn start_area_changed_seed_reopens_picker() {
    let mut session = resumed_start_session();
    assert!(!sample_area(&mut session, "G1_1", 1));
    assert!(!session.guide_paused());
    assert!(sample_area(&mut session, "G1_1", 2));
    assert!(session.guide_paused());
}

#[test]
fn late_guide_import_preserves_newer_selection() {
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
    type ResumeAction = fn(&mut Session);
    let cases: [(&str, ResumeAction, u8); 3] = [
        ("select", |session| session.select_slot(2).unwrap(), 2),
        ("reset", |session| session.reset_progress(1).unwrap(), 1),
        ("unbind", Session::unbind_character, 1),
    ];
    for (label, resume, expected_slot) in cases {
        let mut session = reconnect_session(SlotState {
            character_name: "Owner".into(),
            ..Default::default()
        });
        let mut imports = SlotOverlay::default();
        imports.open(&mut MenuState::default(), &mut PasteState::default());
        let token = imports
            .start_import(&mut session, ImportOrigin::Guide, ImportTarget::New, |_| {
                gpui::Task::ready(())
            })
            .unwrap();
        assert_eq!(token.slot, 3, "{label}");
        resume(&mut session);
        let selected = session.active_state().clone();
        let pob = exile_core::pob::xml::parse_xml(raw.as_bytes(), session.pack()).unwrap();
        assert!(
            imports
                .finish_import(
                    &mut session,
                    token,
                    Ok(ImportedPob {
                        raw: raw.into(),
                        pob
                    }),
                    "fixture"
                )
                .unwrap()
                .is_some(),
            "{label}"
        );
        assert_eq!(session.raw_pob(3), Some(raw), "{label}");
        assert_eq!(session.active_slot(), expected_slot, "{label}");
        assert_eq!(session.active_state(), &selected, "{label}");
        assert!(imports.is_open(), "{label}");
    }
}

#[test]
fn paused_picker_resumes_only_after_successful_guide_import() {
    let mut session = reconnect_session(SlotState {
        character_name: "Fixture".into(),
        ..Default::default()
    });
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    assert!(session.guide_paused());
    let mut imports = SlotOverlay::default();
    imports.open(&mut MenuState::default(), &mut PasteState::default());
    let token = imports
        .start_import(
            &mut session,
            ImportOrigin::Guide,
            crate::slots::ImportTarget::New,
            |_| gpui::Task::ready(()),
        )
        .unwrap();
    assert!(
        imports
            .finish_import(
                &mut session,
                token,
                Err(SlotImportError::ClipboardUnavailable),
                "fixture"
            )
            .is_err()
    );
    assert!(imports.is_open());
    assert!(session.guide_paused());
    imports.close(&mut session);
    assert!(session.guide_paused());
    imports.open(&mut MenuState::default(), &mut PasteState::default());
    for origin in [ImportOrigin::Settings(1), ImportOrigin::Guide] {
        let token = imports
            .start_import(
                &mut session,
                origin,
                crate::slots::ImportTarget::New,
                |_| gpui::Task::ready(()),
            )
            .unwrap();
        let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
        let pob = exile_core::pob::xml::parse_xml(raw.as_bytes(), session.pack()).unwrap();
        let result = imports
            .finish_import(
                &mut session,
                token,
                Ok(ImportedPob {
                    raw: raw.into(),
                    pob,
                }),
                "fixture",
            )
            .unwrap();
        assert!(result.is_some());
        let picked = origin == ImportOrigin::Guide;
        assert_eq!(session.guide_paused(), !picked);
        assert_eq!(imports.is_open(), !picked);
        assert_eq!(session.active_slot(), if picked { token.slot } else { 1 });
    }
}

#[gpui::test]
fn paused_guide_hides_both_panels_and_add_click_selects_new_slot(app: &mut gpui::TestAppContext) {
    use crate::ui::{guide_select::GuideSelect, theme::Theme};
    let mut session = reconnect_session(SlotState {
        character_name: "Fixture".into(),
        ..Default::default()
    });
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    assert!(session.guide_paused());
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
    let panels = |session: &Session, state: &RuntimeAppState| {
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: state.guide_visible(session),
            has_pob_notes: true,
            ..Default::default()
        })
    };
    let hidden = panels(&session, &state);
    assert!(!hidden.guide && !hidden.pob_notes);
    let epoch = omni::ForegroundEpoch::default();
    let mut key = Some(MenuInput::Hook {
        event: HookEvent::Action {
            action: Action {
                key: ActionKey::ToggleGuide,
                phase: ActionPhase::Press,
            },
            at: 0,
        },
        generation: epoch.current(),
    });
    let input = state
        .next_menu_input(
            || key.take(),
            true,
            &epoch,
            || true,
            None,
            session.guide_paused(),
        )
        .unwrap();
    assert!(matches!(input, MenuInput::CoastEntered));
    assert!(state.guide_open);
    let slots = Rc::new(RefCell::new(SlotOverlay::default()));
    assert!(guide_select_input(
        &input,
        &mut slots.borrow_mut(),
        &mut session,
        &mut MenuState::default(),
        &mut PasteState::default()
    ));
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        })
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState {
            game_foreground: true,
            ..Default::default()
        },
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let weak = model.downgrade();
    let picker = slots.clone();
    let (tx, _rx) = async_channel::unbounded();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event, cx| {
            weak.update(cx, |model, cx| {
                coordinator::apply_guide_select(model, cx, &mut picker.borrow_mut(), event, &tx)
            })
            .unwrap()
            .unwrap();
        })
    });
    cx.run_until_parked();
    let pos = cx.debug_bounds("guide-add").unwrap().center();
    cx.simulate_click(pos, gpui::Modifiers::default());
    assert!(!slots.borrow().is_open());
    model.read_with(cx, |m, _| {
        assert_eq!(
            m.session
                .slot_summaries()
                .iter()
                .filter(|r| r.occupied)
                .count(),
            3
        );
        assert_eq!(m.session.active_slot(), 3);
        assert!(!m.session.guide_paused());
        let shown = panels(&m.session, &state);
        assert!(shown.guide && shown.pob_notes);
    });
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
    let mut commands = Vec::new();
    route_omni_press(
        &mut MenuState::default(),
        input,
        None,
        OmniBarriers {
            calibrating: false,
            selector_open: false,
            links_open: false,
            fallback: omni::Fallback::Search,
            debug,
        },
        (&SearchStrings { lists: vec![] }, &TemplateCache::default()),
        || Err("no capture".into()),
        |cmd| commands.push(cmd),
    );
    assert!(matches!(
        commands.as_slice(),
        [OmniCommand::ResetPaste, OmniCommand::SkipCopy(_)]
    ));
}
