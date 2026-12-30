mod campaign_and_logs;
mod guide_and_slots;
mod menus_and_overlays;
mod settings_and_hooks;
mod startup_and_reload;

use super::{item_menu::*, pumps::*, settings_door::*, slots::*, windows::*, *};
use crate::{
    omni::{MenuEffect, PasteState, TemplateStore, hook_profile},
    paste::{PasteWorker, Win32Backend},
    slots::ImportTarget,
    ui::{
        DebugState, SessionModel,
        character_settings::CharacterEvent,
        pending_settings::{PendingSettings, PendingValue},
        settings_window::{SettingsSection, SettingsStore, SettingsWindow},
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
    state::{AppState, GuideCopies, RectJson},
    timer::{CampaignTimer, Split},
};
use exile_platform::hook::tick_ms;
use exile_platform::log_reader::LogMessage;
use gpui::{AppContext as _, BackgroundExecutor};
use std::cell::{Cell, RefCell};
use std::pin::pin;
use std::rc::Rc;

pub(super) fn app_fixtures() -> (Arc<DataPack>, Guide) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    (pack, guide)
}

pub(super) fn poe2_app_fixtures() -> (Arc<DataPack>, Guide) {
    let (mut pack, guide) = app_fixtures();
    let data = Arc::get_mut(&mut pack).unwrap();
    data.meta.game = Game::Poe2;
    let town = data.names.areas.remove(&AreaId::from("1_1_town")).unwrap();
    data.names.areas.insert("G1_town".into(), town);
    (pack, guide)
}

pub(super) fn map_report() -> exile_core::map_info::MapReport {
    exile_core::map_info::MapReport {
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
    }
}

fn slot_with_saved_area(area: &str) -> SlotState {
    let start = StepPos {
        act: 1,
        step: StepId("a1-001".into()),
    };
    SlotState {
        progress: exile_core::progress::Progress {
            max: start.clone(),
            display: start,
            last_area: Some(AreaId(area.into())),
            last_manual_at: None,
        },
        ..SlotState::default()
    }
}

/// 2막 상인에게 살 젬이 남은 슬롯.
pub(super) fn slot_with_gem_to_buy(area: &str) -> SlotState {
    let act_two = StepPos {
        act: 2,
        step: "a2-001".into(),
    };
    let mut slot = slot_with_saved_area(area);
    slot.progress.max = act_two.clone();
    slot.progress.display = act_two;
    slot.pob = Some(exile_core::state::PobRaw {
        raw: r#"<PathOfBuilding><Build className="Witch"/><Skills><SkillSet id="1">
            <Skill><Gem nameSpec="Tempest Shield"/></Skill>
        </SkillSet></Skills></PathOfBuilding>"#
            .into(),
        imported_at: "synthetic".into(),
    });
    slot.skill_set_selection = vec![true];
    slot
}

pub(super) fn reconnect_session(first_slot: SlotState) -> Session {
    reconnect_session_with(first_slot, &Settings::default())
}

fn reconnect_session_with(first_slot: SlotState, settings: &Settings) -> Session {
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
    Session::new(pack, guide, bank, settings).unwrap()
}

fn unused_hook_feedback() -> Rc<HookFeedback> {
    Rc::new(HookFeedback::new(
        std::rc::Weak::new(),
        1,
        async_channel::bounded(1).0,
    ))
}

/// 훅 이벤트를 앱의 입력으로 옮기는 진짜 펌프. 돌려준 작업을 놓으면 멈춘다.
pub(super) fn pump_hooks(
    app: &mut gpui::TestAppContext,
    hooks: async_channel::Receiver<HookEvent>,
    menus: async_channel::Sender<MenuInput>,
) -> (gpui::Task<()>, Rc<omni::ForegroundEpoch>) {
    let model = app.new(|_| SessionModel {
        session: empty_session(),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let task = app.update(|cx| {
        hook_pump(
            cx,
            model,
            hooks,
            menus,
            Rc::new(worker),
            epoch.clone(),
            unused_hook_feedback(),
        )
    });
    (task, epoch)
}

pub(super) fn empty_session() -> Session {
    let (pack, guide) = app_fixtures();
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

#[derive(Default)]
struct VanishedSettings(Vec<u64>);

impl SettingsHost for VanishedSettings {
    type Window = u64;

    async fn open(
        &mut self,
        _: u64,
        _: SettingsSection,
    ) -> Result<(u64, Rc<Cell<SettingsSection>>)> {
        unreachable!("the vanished window was not opened by the test")
    }

    fn alive(&mut self, _: &u64) -> bool {
        false
    }

    fn gone(&mut self, id: u64) {
        self.0.push(id);
    }

    fn select(&mut self, _: &u64, _: SettingsSection) -> Result<()> {
        panic!("a vanished window cannot change its section")
    }

    fn show(&mut self, _: &u64) -> Result<()> {
        Ok(())
    }

    fn request_close(&mut self, _: &u64) -> Result<bool> {
        panic!("a vanished window cannot request close");
    }

    fn close(&mut self, _: u64, _: u64) {
        panic!("a vanished window is not closed again");
    }

    fn activate_game(&mut self) -> Result<()> {
        panic!("a vanished window does not request game activation")
    }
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

    let act_change = MenuInput::Tracking(TrackingInput::Log {
        event: LogEvent::AreaGenerated {
            area: "1_2_town".into(),
            level: 1,
            seed: None,
        },
        attachment_id: SPLIT_ATTACHMENT,
        observed_at: started_at + Duration::from_secs(3),
        foreground: true,
        input_age: Some(Duration::from_secs(3)),
    });
    (session, act_change, started_at + Duration::from_secs(4))
}

fn campaign_foreground_loss(observed_at: Instant) -> MenuInput {
    MenuInput::Tracking(TrackingInput::Foreground {
        generation: 0,
        attachment_id: SPLIT_ATTACHMENT,
        on: false,
        observed_at,
        input_age: Some(Duration::from_secs(4)),
    })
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

type RequestSettingsClose = Box<dyn FnMut(u64) -> Result<bool>>;

#[derive(Default)]
struct RecordingSettings(Vec<String>, Option<RequestSettingsClose>);

impl SettingsHost for RecordingSettings {
    type Window = (u64, Rc<Cell<SettingsSection>>);

    async fn open(
        &mut self,
        id: u64,
        section: SettingsSection,
    ) -> Result<(Self::Window, Rc<Cell<SettingsSection>>)> {
        self.0.push(format!("open {id} {}", section.token()));
        let section = Rc::new(Cell::new(section));
        Ok(((id, section.clone()), section))
    }

    fn alive(&mut self, _: &Self::Window) -> bool {
        true
    }

    fn gone(&mut self, id: u64) {
        self.0.push(format!("gone {id}"));
    }

    fn select(&mut self, (id, current): &Self::Window, section: SettingsSection) -> Result<()> {
        if current.get() != section {
            self.0.push(format!("select {id} {}", section.token()));
            current.set(section);
        }
        Ok(())
    }

    fn show(&mut self, (id, _): &Self::Window) -> Result<()> {
        self.0.push(format!("show {id}"));
        Ok(())
    }

    fn request_close(&mut self, (id, _): &Self::Window) -> Result<bool> {
        self.0.push(format!("request close {id}"));
        self.1.as_mut().map_or(Ok(false), |request| request(*id))
    }

    fn close(&mut self, id: u64, (window, _): Self::Window) {
        assert_eq!(id, window);
        self.0.push(format!("close {id}"));
    }

    fn activate_game(&mut self) -> Result<()> {
        self.0.push("activate game".into());
        Ok(())
    }
}

fn check_reconnect_after_slot_edit(edit: impl FnOnce(&mut Session)) {
    use gpui::{AppContext as _, TestAppContext};

    let session = reconnect_session(SlotState::default());
    assert_eq!(session.active_slot(), 1);
    // 슬롯마다 살 젬이 다르므로 스마트키가 보는 지역만 확인한다.
    let area_profile = |session: &Session| {
        omni::omni_profile(
            session.game(),
            session.last_area_for_omni(),
            &session.pack().names,
        )
    };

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
    model.update(&mut cx, |m, _| {
        apply_log_event(&mut m.session, &area_event("1_3_17_1"), tick_ms(), None);
        assert_eq!(area_profile(&m.session), OmniProfile::ShortLong);
    });
    model.update(&mut cx, |model, _| edit(&mut model.session));
    model.update(&mut cx, |m, _| {
        assert_eq!(area_profile(&m.session), OmniProfile::ShortLong);
        apply_log_event(&mut m.session, &area_event("1_1_9a"), tick_ms(), None);
        assert_eq!(area_profile(&m.session), OmniProfile::Immediate);
    });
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
