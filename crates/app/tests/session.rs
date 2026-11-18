use std::{path::PathBuf, sync::Arc};

use exile_app::session::{PatchState, Session};
use exile_core::{
    datapack::DataPack,
    guide::{Guide, guide_files_in, read_guide_files},
    ids::{AreaId, StepId},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    progress::StepPos,
    settings::Settings,
    state::{SlotProgress, SlotState, store::load_or_default},
};

fn fixtures() -> (Arc<DataPack>, Guide) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut pack = DataPack::load(&root.join("datapack-mini")).unwrap();
    pack.meta.patch = "3.29.3.4".into();
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    (Arc::new(pack), guide)
}

fn session(writable: bool) -> Session {
    let (pack, guide) = fixtures();
    Session::new(
        pack,
        guide,
        1,
        SlotState::default(),
        writable,
        &Settings::default(),
    )
    .unwrap()
}

fn action(s: &mut Session, key: ActionKey, phase: ActionPhase) {
    s.apply_action(Action { key, phase }, 100);
}

#[test]
fn action_labels() {
    use exile_app::session::{NoticeAction, UiNotice};
    assert_eq!(
        NoticeAction::ResetCopy { act: 3 }.label(),
        "기본으로 되돌리기"
    );
    assert_eq!(NoticeAction::KeepCopy { act: 3 }.label(), "사본 유지");
    assert!(UiNotice::new("plain", "일반 알림").actions.is_empty());
}

#[test]
fn n_short_actions_move_n_pages() {
    let mut s = session(true);
    for _ in 0..7 {
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    }
    assert_eq!(s.displayed().step_id, "a1-012");
    assert_eq!(s.max_and_display(), ("a1-012".into(), "a1-012".into()));
}

#[test]
fn long_actions() {
    let mut s = session(true);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "a1-001");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "a1-001");
    assert_eq!(s.take_notices().len(), 1);
}

#[test]
fn area_event_moves() {
    let mut s = session(true);
    // The town page directly follows the max page, so both positions advance.
    s.apply_log(
        &LogEvent::AreaGenerated {
            level: 1,
            area: AreaId("1_1_town".into()),
        },
        3000,
    );
    assert_eq!(s.max_and_display(), ("a1-003".into(), "a1-003".into()));
    s.apply_log(
        &LogEvent::AreaGenerated {
            level: 3,
            area: AreaId("1_1_2".into()),
        },
        3001,
    );
    assert_eq!(s.max_and_display(), ("a1-007".into(), "a1-007".into()));
}

#[test]
fn patch_warnings() {
    let mut s = session(true);
    assert_eq!(s.patch_state(), &PatchState::Unknown);
    s.apply_start_patch(Some("3.29.3.4"));
    assert_eq!(s.patch_state(), &PatchState::Same);
    assert!(s.take_notices().is_empty());
    let hotfix = LogEvent::WebRoot {
        patch: "3.29.3.1.4".into(),
    };
    s.apply_log(&hotfix, 0);
    let notices = s.take_notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].key, "patch-hotfix:3.29.3.1.4");
    assert_eq!(s.patch_state(), &PatchState::Hotfix("3.29.3.1.4".into()));
    s.apply_start_patch(Some("3.29.3.4"));
    s.apply_log(&hotfix, 0);
    assert!(s.take_notices().is_empty());
    s.apply_log(
        &LogEvent::WebRoot {
            patch: "3.28.0".into(),
        },
        0,
    );
    assert_eq!(
        s.patch_state(),
        &PatchState::DifferentMinor {
            pack: "3.29.3.4".into(),
            log: "3.28.0".into()
        }
    );
}

#[test]
fn level_up_sets_character_once() {
    let mut s = session(true);
    s.apply_log(
        &LogEvent::LevelUp {
            character: "가짜".into(),
            level: 2,
        },
        0,
    );
    let bytes = s.take_slot_save().unwrap();
    // Deserialize through the existing state store, without adding a JSON dependency.
    let path = std::env::temp_dir().join(format!("exile-session-{}.json", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path);
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.value.character_name, "가짜");
    s.apply_log(
        &LogEvent::LevelUp {
            character: "가짜".into(),
            level: 3,
        },
        0,
    );
    assert!(s.take_slot_save().is_none());
    s.apply_log(
        &LogEvent::LevelUp {
            character: "다른가짜".into(),
            level: 2,
        },
        0,
    );
    let notices = s.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(!notices[0].text.contains("가짜"));
    assert!(s.take_slot_save().is_none());
}

#[test]
fn save_only_when_dirty_and_writable() {
    for writable in [true, false] {
        let mut s = session(writable);
        assert!(s.take_slot_save().is_none());
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert_eq!(s.take_slot_save().is_some(), writable);
        assert!(s.take_slot_save().is_none());
    }
}

#[test]
fn displayed_page_groups_area_steps_with_korean_names() {
    let mut s = session(true);
    let page = s.displayed();
    let texts: Vec<_> = page.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Kill 힐록 and head for the exit.",
            "Follow the beach to 라이온아이 초소."
        ]
    );
    assert_eq!(page.lines[1].sub.len(), 2);
    assert_eq!(page.target_area.as_deref(), Some("황혼의 해안"));
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "a1-003");
    assert_eq!(s.displayed().lines.len(), 3);
}

#[test]
fn relocates_saved_positions_before_use() {
    let (pack, guide) = fixtures();
    let missing = StepPos {
        step: StepId("removed".into()),
        act: 2,
    };
    let slot = SlotState {
        progress: Some(SlotProgress {
            max: missing.clone(),
            display: missing,
            last_area: None,
        }),
        ..SlotState::default()
    };
    let mut s = Session::new(pack, guide, 1, slot, true, &Settings::default()).unwrap();
    assert_eq!(s.displayed().step_id, "a2-001");
    assert_eq!(
        s.take_notices()[0].text,
        "가이드가 바뀌어 2막 처음으로 옮겼습니다"
    );
    assert!(s.take_slot_save().is_some());
}

#[test]
fn off_route_is_debug_only_and_last_area_is_saved() {
    let mut s = session(true);
    let area = AreaId("unrelated".into());
    s.apply_log(
        &LogEvent::AreaGenerated {
            level: 1,
            area: area.clone(),
        },
        3000,
    );
    assert_eq!(s.off_route(), Some(&area));
    assert!(s.take_notices().is_empty());
    assert!(s.take_slot_save().is_some());
    s.apply_log(
        &LogEvent::AreaGenerated {
            level: 3,
            area: AreaId("1_1_2".into()),
        },
        3001,
    );
    assert!(s.off_route().is_none());
}

#[test]
fn empty_guide_is_rejected_without_panicking() {
    let (pack, _) = fixtures();
    let result = std::panic::catch_unwind(|| {
        Session::new(
            pack,
            Guide::new(Vec::new()),
            1,
            SlotState::default(),
            true,
            &Settings::default(),
        )
    });
    assert!(result.is_ok(), "empty visible view must not panic");
    assert!(result.unwrap().is_err());
}

#[test]
fn unrelated_actions_are_ignored_and_boundaries_notify() {
    let mut s = session(true);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Press);
    action(&mut s, ActionKey::TreeNext, ActionPhase::Short);
    assert!(s.take_slot_save().is_none());
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.take_notices().len(), 1);
    for _ in 0..30 {
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    }
    assert_eq!(s.displayed().step_id, "a2-004");
    assert!(!s.take_notices().is_empty());
}

#[test]
fn reload_replaces_text() {
    let mut s = session(true);
    let (_, mut guide) = fixtures();
    guide.files[0].sections[0].steps[0].text = "다시 읽은 단계".into();
    s.reload_guide(guide).unwrap();
    assert_eq!(s.displayed().lines[0].text, "다시 읽은 단계");
    assert!(s.take_slot_save().is_none());
}

#[test]
fn reload_with_removed_current_step_relocates() {
    let mut s = session(true);
    let (_, mut guide) = fixtures();
    guide.files[0].sections[0].steps.remove(0);
    s.reload_guide(guide).unwrap();
    assert_eq!(s.displayed().step_id, "a1-002");
    assert_eq!(s.max_and_display(), ("a1-002".into(), "a1-002".into()));
    assert!(s.take_slot_save().is_some());
}

#[test]
fn reload_with_no_visible_steps_keeps_old() {
    let mut s = session(true);
    let before = s.displayed();
    let (_, mut guide) = fixtures();
    for file in &mut guide.files {
        for section in &mut file.sections {
            for step in &mut section.steps {
                step.when.league_start = Some(!SlotState::default().conditions.league_start);
            }
        }
    }
    let error = s.reload_guide(guide).unwrap_err();
    assert_eq!(error.text, "현재 조건에 보이는 가이드 단계가 없습니다");
    assert_eq!(s.displayed(), before);
    assert!(s.take_slot_save().is_none());
}

#[test]
fn slot_v2_choices_and_raw_selection_survive_session_progress_save() {
    use exile_core::{
        ids::GemId,
        state::{GemChoice, PobRaw},
    };

    let (pack, guide) = fixtures();
    let mut slot = SlotState {
        pob: Some(PobRaw {
            raw: " synthetic-export\n ".into(),
            imported_at: "2026-11-17T00:00:00Z".into(),
        }),
        skill_set_selection: vec![false, false],
        ..SlotState::default()
    };
    slot.gem_choices.insert(GemId::from("Fireball"), GemChoice::Skip);
    slot.gem_choices.insert(GemId::from("Arc"), GemChoice::Act(10));
    let mut s = Session::new(pack, guide, 1, slot.clone(), true, &Settings::default()).unwrap();
    assert!(s.take_slot_save().is_none(), "opening a slot must not autosave");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let path = std::env::temp_dir().join(format!("exile-session-slot-v2-{}.json", std::process::id()));
    std::fs::write(&path, s.take_slot_save().unwrap()).unwrap();
    let saved = load_or_default::<SlotState>(&path);
    std::fs::remove_file(path).unwrap();
    assert!(saved.writable);
    assert!(saved.notices.is_empty());
    assert_eq!(saved.value.format_version, 2);
    assert_eq!(saved.value.pob, slot.pob);
    assert_eq!(saved.value.skill_set_selection, slot.skill_set_selection);
    assert_eq!(saved.value.gem_choices, slot.gem_choices);
    assert!(saved.value.progress.is_some());
}
