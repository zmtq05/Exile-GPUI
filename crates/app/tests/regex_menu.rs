use std::{
    cell::RefCell,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
};

use exile_app::{
    app::{OmniProfileSink, log_pump, panel_visibility, restore_hook_profile},
    omni::{MenuState, PasteState},
    paste::PasteOutcome,
    session::Session,
    slots::SlotBank,
    ui::{
        DebugState, SessionModel,
        regex_menu::{RegexMenuEvent, RegexMenuState},
    },
};
use exile_core::{
    datapack::DataPack,
    guide::{Guide, guide_files_in, read_guide_files},
    ids::{AreaId, GemId, StepId},
    input::OmniProfile,
    progress::StepPos,
    settings::Settings,
    state::{Loaded, PobRaw, SlotProgress, SlotState},
};
use exile_platform::log_reader::LogMessage;
use gpui::{AppContext as _, TestAppContext};

const KINETIC_BOLT: &str = "Metadata/Items/Gems/SkillGemKineticBolt";
const RAW: &str = r#"<PathOfBuilding>
    <Build className="Ranger"/>
    <Skills activeSkillSet="1"><SkillSet id="1"><Skill>
        <Gem nameSpec="Kinetic Bolt"/>
    </Skill></SkillSet></Skills>
</PathOfBuilding>"#;

fn fixture() -> (Session, Arc<DataPack>, Guide) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini")).unwrap());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    let load = |value| Loaded {
        value,
        writable: true,
        notices: Vec::new(),
    };
    let displayed = StepPos {
        act: 1,
        step: StepId("a1-001".into()),
    };
    let slot = SlotState {
        progress: Some(SlotProgress {
            max: displayed.clone(),
            display: displayed,
            last_area: Some(AreaId("1_3_17_1".into())),
        }),
        pob: Some(PobRaw {
            raw: RAW.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..SlotState::default()
    };
    let bank = SlotBank::new(
        [(1, load(slot)), (2, load(SlotState::default()))].into(),
        1,
        &pack,
        &guide,
    )
    .unwrap();
    let session =
        Session::new(Arc::clone(&pack), guide.clone(), bank, &Settings::default()).unwrap();
    (session, pack, guide)
}

#[test]
fn regex_menu_uses_displayed_act_not_last_area() {
    let (session, pack, _) = fixture();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    menu.sync_view_generation(&mut paste, session.view_generation());
    menu.open_regex(&session).unwrap();
    let shown = menu.regex.as_ref().unwrap();
    assert_eq!(session.last_area().unwrap().as_str(), "1_3_17_1");
    assert_eq!(shown.act, 1);
    assert_eq!(shown.gems, [GemId::from(KINETIC_BOLT)]);
    assert_eq!(shown.patterns, ["^(Kinetic.Bolt)$"]);
    assert!(paste.pending_id().is_none(), "opening must not paste");
    let stale = shown.paste_event().unwrap();
    menu.open_regex(&session).unwrap();
    assert!(menu.on_regex_event(stale, &mut paste).is_none());
    let event = menu.regex.as_ref().unwrap().paste_event().unwrap();
    let request = menu.on_regex_event(event, &mut paste).unwrap().unwrap();
    assert_eq!(request.text, "^(Kinetic.Bolt)$");
    assert!(menu.regex.is_none());
    let other_act = RegexMenuState::for_plan(3, session.active_plan().unwrap(), &pack, 17).unwrap();
    assert!(other_act.gems.is_empty());
    assert!(other_act.patterns.is_empty());
    assert_eq!(other_act.generation, 17);
}

#[test]
fn empty_vendor_targets_never_submit_paste() {
    let (mut session, _, _) = fixture();
    session.select_slot(2).unwrap();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    menu.open_regex(&session).unwrap();
    let shown = menu.regex.as_ref().unwrap();
    assert!(shown.gems.is_empty());
    assert!(shown.patterns.is_empty());
    assert!(shown.paste_event().is_none(), "the button must be disabled");
    let event = RegexMenuEvent::Paste {
        generation: shown.generation,
    };
    assert!(menu.on_regex_event(event, &mut paste).is_none());
    assert!(paste.pending_id().is_none());
    assert!(menu.regex.is_some(), "empty explanation stays visible");
    assert!(
        menu.on_regex_event(RegexMenuEvent::Close, &mut paste)
            .is_none()
    );
    assert!(menu.regex.is_none());
}

#[test]
fn acquired_change_invalidates_open_regex_menu() {
    let (mut session, _, _) = fixture();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    menu.sync_view_generation(&mut paste, session.view_generation());
    menu.open_regex(&session).unwrap();
    let click = menu.regex.as_ref().unwrap().paste_event().unwrap();

    session
        .set_acquired(&GemId::from(KINETIC_BOLT), true)
        .unwrap();
    assert!(menu.sync_view_generation(&mut paste, session.view_generation()));
    assert!(menu.regex.is_none());
    assert!(menu.on_regex_event(click, &mut paste).is_none());
    menu.open_regex(&session).unwrap();
    assert!(menu.regex.as_ref().unwrap().gems.is_empty());
    assert!(paste.pending_id().is_none());
}

#[test]
fn stale_done_cannot_revive_regex_wheel() {
    let (mut session, _, _) = fixture();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    menu.sync_view_generation(&mut paste, session.view_generation());
    let submit = |paste: &mut PasteState| {
        paste
            .pick_generated("상인 검색".into(), vec!["^a$".into(), "^b$".into()])
            .unwrap()
            .unwrap()
    };
    let old = submit(&mut paste);
    session
        .set_acquired(&GemId::from(KINETIC_BOLT), true)
        .unwrap();
    assert!(menu.sync_view_generation(&mut paste, session.view_generation()));
    let current = submit(&mut paste);
    assert_ne!(old.id, current.id);
    let done = |id| PasteOutcome::Done { id, restored: true };
    assert!(paste.outcome(done(old.id)).is_none());
    assert!(paste.wheel.is_none());
    assert_eq!(paste.pending_id(), Some(current.id));
    assert_eq!(paste.outcome(done(current.id)).unwrap().key, "wheel");
    assert!(paste.wheel.is_some());
}

#[test]
fn reload_and_slot_switch_cancel_pending_wheel() {
    let (mut session, _, guide) = fixture();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    menu.sync_view_generation(&mut paste, session.view_generation());
    for reload in [true, false] {
        let first = paste
            .pick_generated("상인 검색".into(), vec!["^a$".into(), "^b$".into()])
            .unwrap()
            .unwrap();
        assert_eq!(
            paste
                .outcome(PasteOutcome::Done {
                    id: first.id,
                    restored: true,
                })
                .unwrap()
                .key,
            "wheel"
        );
        let pending = paste.step(false).unwrap().unwrap();
        if reload {
            session.reload_guide(guide.clone()).unwrap();
        } else {
            session.select_slot(2).unwrap();
        }
        assert!(menu.sync_view_generation(&mut paste, session.view_generation()));
        assert!(paste.pending_id().is_none());
        assert!(
            paste
                .outcome(PasteOutcome::Done {
                    id: pending.id,
                    restored: true,
                })
                .is_none()
        );
        assert!(paste.wheel.is_none());
    }
}

#[test]
fn seven_window_visibility_is_complete() {
    assert_eq!(
        panel_visibility(false, true, true, true, true, true, true, true),
        [false; 7]
    );
    assert_eq!(
        panel_visibility(true, false, true, true, true, true, true, true),
        [false; 7]
    );
    assert_eq!(
        panel_visibility(true, true, true, true, false, false, false, true),
        [true, true, true, false, false, false, true],
    );
    assert_eq!(
        panel_visibility(true, true, true, true, true, true, false, false),
        [true, true, true, true, true, false, false],
    );
    assert_eq!(
        panel_visibility(true, true, false, false, false, false, true, false),
        [true, false, false, false, false, true, false],
    );
}

/// Stands in for the live hook only at its profile setter; the production connect
/// and log paths decide when and with what it is called.
#[derive(Default)]
struct RecordingHook(RefCell<Vec<OmniProfile>>);

impl OmniProfileSink for RecordingHook {
    fn set_omni_profile(&self, profile: OmniProfile) {
        self.0.borrow_mut().push(profile);
    }
}

#[test]
fn reconnect_restores_profile_from_last_logged_area() {
    use exile_core::log::LogEvent;

    let (session, _, _) = fixture();
    let mut cx = TestAppContext::single();
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let area_event = |area: &str, level| {
        LogMessage::Event(LogEvent::AreaGenerated {
            area: AreaId(area.into()),
            level,
        })
    };

    // Connection: the new hook starts from the stored last area.
    let first = Rc::new(RecordingHook::default());
    model.read_with(&cx, |model, _| {
        restore_hook_profile(&model.session, &*first)
    });
    assert_eq!(*first.0.borrow(), [OmniProfile::ShortLong]);

    // A logged area reaches the hook through the real log pump.
    let (log_tx, log_rx) = async_channel::unbounded();
    let (notice_tx, _notices) = async_channel::unbounded();
    let first_hook = Rc::downgrade(&first) as Weak<dyn OmniProfileSink>;
    let pump = cx.update(|app| log_pump(app, model.clone(), log_rx, notice_tx, first_hook));
    log_tx.try_send(area_event("1_1_9a", 12)).unwrap();
    cx.run_until_parked();
    assert_eq!(
        *first.0.borrow(),
        [OmniProfile::ShortLong, OmniProfile::Immediate]
    );

    // Reconnect: a fresh hook is initialized from the last logged area.
    drop(pump);
    let second = Rc::new(RecordingHook::default());
    model.read_with(&cx, |model, _| {
        restore_hook_profile(&model.session, &*second)
    });
    assert_eq!(*second.0.borrow(), [OmniProfile::Immediate]);

    let (log_tx, log_rx) = async_channel::unbounded();
    let (notice_tx, _notices) = async_channel::unbounded();
    let second_hook = Rc::downgrade(&second) as Weak<dyn OmniProfileSink>;
    let pump = cx.update(|app| log_pump(app, model.clone(), log_rx, notice_tx, second_hook));
    log_tx.try_send(area_event("1_3_17_1", 12)).unwrap();
    cx.run_until_parked();
    assert_eq!(
        *second.0.borrow(),
        [OmniProfile::Immediate, OmniProfile::ShortLong]
    );

    drop(pump);
    cx.run_until_parked();
    drop(model);
    cx.run_until_parked();
}

#[test]
fn displayed_act_transition_rejects_stale_done_for_input_and_log() {
    use exile_core::{
        input::{Action, ActionKey, ActionPhase},
        log::LogEvent,
    };

    let next = Action {
        key: ActionKey::GuideNext,
        phase: ActionPhase::Short,
    };
    for via_log in [false, true] {
        let (mut session, _, _) = fixture();
        let initial = session.view_generation();
        session.apply_action(next, 10);
        assert_eq!(session.displayed().step_id, "a1-003");
        assert_eq!(session.view_generation(), initial);
        for _ in 0..20 {
            if session.displayed().step_id == "a1-014" {
                break;
            }
            session.apply_action(next, 10);
        }
        assert_eq!(session.displayed().step_id, "a1-014");
        assert_eq!(session.view_generation(), initial);
        let mut menu = MenuState::default();
        let mut paste = PasteState::default();
        menu.sync_view_generation(&mut paste, initial);
        menu.open_regex(&session).unwrap();
        let pending = paste
            .pick_generated("상인 검색".into(), vec!["^a$".into(), "^b$".into()])
            .unwrap()
            .unwrap();

        if via_log {
            session.apply_log(
                &LogEvent::AreaGenerated {
                    area: AreaId("1_2_town".into()),
                    level: 14,
                },
                2500,
            );
        } else {
            session.apply_action(next, 20);
        }
        assert_eq!(session.displayed().act, 2);
        assert_eq!(session.view_generation(), initial + 1);
        assert!(menu.sync_view_generation(&mut paste, session.view_generation()));
        assert!(menu.regex.is_none());
        assert!(
            paste
                .outcome(PasteOutcome::Done {
                    id: pending.id,
                    restored: true,
                })
                .is_none()
        );
        assert!(paste.wheel.is_none());
    }
}
