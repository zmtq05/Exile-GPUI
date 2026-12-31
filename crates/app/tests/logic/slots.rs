use super::fixtures;
use std::{collections::BTreeMap, fs, path::PathBuf};

use exile_app::{
    save_queue::{SaveQueue, SaveTarget, SaveTracker},
    session::{Session, SlotDeleteAction},
    slots::{ImportTarget, ImportedPob, SlotBank},
};
use exile_core::{
    guide::{Bandit, Conditions},
    ids::GemId,
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    pob::PobError,
    settings::Settings,
    state::{GemChoice, Loaded, PobRaw, SlotState, load_or_default, slot_path},
};

const RAW: &str = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
const GEM: &str = "Metadata/Items/Gems/SkillGemFireball";

fn session(loaded: BTreeMap<u8, Loaded<SlotState>>, active: u8) -> Session {
    let (pack, guide) = fixtures();
    let bank = SlotBank::new(loaded, active, &pack, &guide).unwrap();
    Session::new(pack, guide, bank, &Settings::default()).unwrap()
}

fn starting_slot() -> SlotState {
    let (_, guide) = fixtures();
    let view = exile_core::guide::visible_steps(&guide, &Conditions::default(), None);
    SlotState {
        progress: exile_core::progress::Progress::start(&view),
        ..SlotState::default()
    }
}

fn imported() -> ImportedPob {
    let (pack, _) = fixtures();
    ImportedPob::parse(RAW.into(), &pack).unwrap()
}

fn add(s: &mut Session) -> u8 {
    let token = s.begin_import(ImportTarget::New).unwrap();
    assert!(s.finish_import(token, Ok(imported()), "synthetic"));
    assert_eq!(s.slot_state(token.slot).unwrap().tree_selection, [true; 9]);
    token.slot
}

fn next(s: &mut Session) {
    s.apply_action(
        Action {
            key: ActionKey::GuideNext,
            phase: ActionPhase::Short,
        },
        100,
    );
}

#[test]
fn missing_and_read_only_slots_reject_edits_without_changing_selection() {
    let loaded = |writable| Loaded {
        value: starting_slot(),
        writable,
        notices: Vec::new(),
    };
    let mut s = session([(1, loaded(true)), (2, loaded(false))].into(), 1);
    let generation = s.view_generation();
    for (slot, key) in [
        (0, "slot-missing"),
        (2, "slot-read-only"),
        (3, "slot-missing"),
        (u8::MAX, "slot-missing"),
    ] {
        for error in [
            s.rename_slot(slot, "new").unwrap_err(),
            s.track_character(slot, "hero").unwrap_err(),
            s.reset_progress(slot).unwrap_err(),
            s.duplicate_slot(slot).unwrap_err(),
            s.delete_slot(slot).unwrap_err(),
        ] {
            assert_eq!(error.key, key);
        }
        if slot != 2 {
            assert_eq!(s.select_slot(slot).unwrap_err().key, key);
        }
    }
    assert_eq!(s.active_slot(), 1);
    assert_eq!(s.view_generation(), generation);
    assert!(s.take_slot_saves().is_empty());
    assert!(s.take_slot_removals().is_empty());
    s.select_slot(2).unwrap();
    assert_eq!(s.active_state(), &starting_slot());
    assert_eq!(s.set_tree_stage(1).unwrap_err().key, "slot-read-only");
}

#[test]
fn switch_during_save_uses_snapshot_slot() {
    let home = tempfile::tempdir().unwrap();
    let mut s = session(BTreeMap::new(), 1);
    let second = add(&mut s);
    s.take_slot_saves();
    next(&mut s);
    let snapshots = s.take_slot_saves();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].slot, 1);
    s.select_slot(second).unwrap();
    let (tx, _) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    for snapshot in snapshots {
        queue.write(
            SaveTarget::Slot {
                id: snapshot.slot,
                epoch: snapshot.epoch,
            },
            slot_path(home.path(), snapshot.slot).unwrap(),
            snapshot.bytes,
        );
    }
    queue.shutdown();
    let first = load_or_default::<SlotState>(&slot_path(home.path(), 1).unwrap()).value;
    assert_eq!(first.progress.display.step.as_str(), "a1-003");
    assert!(!slot_path(home.path(), second).unwrap().exists());
}

#[test]
fn save_completions_are_checked_by_path_and_generation() {
    use exile_app::save_queue::SaveDone;
    let mut s = session(BTreeMap::new(), 1);
    let mut tracker = SaveTracker::default();
    let path = PathBuf::from("slot-1");
    let epoch = s.slot_epoch(1).unwrap();
    let target = SaveTarget::Slot { id: 1, epoch };
    tracker.record(path.clone(), 2, target);
    let mut done = SaveDone {
        target,
        path: path.clone(),
        generation: 1,
        result: Err("old".into()),
    };
    assert!(!tracker.accepts(&done, |slot| s.slot_epoch(slot)));
    done.generation = 2;
    done.path = PathBuf::from("slot-2");
    assert!(!tracker.accepts(&done, |slot| s.slot_epoch(slot)));
    done.path = path;
    done.target = SaveTarget::AppState;
    assert!(!tracker.accepts(&done, |_| Some(epoch)));
    done.target = SaveTarget::Slot { id: 2, epoch };
    assert!(!tracker.accepts(&done, |_| Some(epoch)));
    done.target = target;
    assert!(tracker.accepts(&done, |slot| s.slot_epoch(slot)));
    s.delete_slot(1).unwrap();
    assert!(!tracker.accepts(&done, |slot| s.slot_epoch(slot)));
}

#[test]
fn delete_then_recreate_rejects_old_import_epoch() {
    let mut s = session(BTreeMap::new(), 1);
    let old = s.begin_import(ImportTarget::Current).unwrap();
    next(&mut s);
    s.delete_slot(1).unwrap();
    let middle = s.begin_import(ImportTarget::Current).unwrap();
    s.delete_slot(1).unwrap();
    let new = s.begin_import(ImportTarget::Current).unwrap();
    assert_ne!(old.request, new.request);
    assert!(!s.finish_import(middle, Ok(imported()), "middle"));
    assert!(!s.finish_import(old, Ok(imported()), "old"));
    assert!(s.finish_import(new, Ok(imported()), "new"));
    assert_eq!(
        s.slot_state(1).unwrap().pob.as_ref().unwrap().imported_at,
        "new"
    );
}

#[test]
fn nine_slots_roundtrip_raw_conditions_progress_and_acquired() {
    let home = tempfile::tempdir().unwrap();
    let mut s = session(BTreeMap::new(), 1);
    let first = s.begin_import(ImportTarget::Current).unwrap();
    assert!(s.finish_import(first, Ok(imported()), "first"));
    for expected in 2..=9 {
        assert_eq!(add(&mut s), expected);
    }
    for number in 1..=9 {
        s.select_slot(number).unwrap();
        s.set_conditions(Conditions {
            bandit: Bandit::Alira,
            league_start: number % 2 == 0,
            library: true,
            optionals: number % 2 != 0,
        })
        .unwrap();
        s.set_acquired(&GemId::from(GEM), true).unwrap();
        s.set_gem_choice(&GemId::from(GEM), Some(GemChoice::Skip))
            .unwrap();
        next(&mut s);
        s.apply_log(
            &LogEvent::AreaGenerated {
                level: 1,
                area: "synthetic-off-route".into(),
                seed: None,
            },
            101,
        );
    }
    let (tx, _) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    let snapshots = s.final_slot_saves();
    assert_eq!(snapshots.len(), 9);
    for snapshot in snapshots {
        queue.write(
            SaveTarget::Slot {
                id: snapshot.slot,
                epoch: snapshot.epoch,
            },
            slot_path(home.path(), snapshot.slot).unwrap(),
            snapshot.bytes,
        );
    }
    queue.shutdown();
    let loaded = (1..=9)
        .map(|n| {
            (
                n,
                load_or_default::<SlotState>(&slot_path(home.path(), n).unwrap()),
            )
        })
        .collect();
    let mut restored = session(loaded, 9);
    for number in 1..=9 {
        restored.select_slot(number).unwrap();
        let state = restored.slot_state(number).unwrap();
        assert_eq!(state.format_version, 2);
        assert_eq!(state.pob.as_ref().unwrap().raw, RAW);
        assert_eq!(
            state.conditions,
            Conditions {
                bandit: Bandit::Alira,
                league_start: number % 2 == 0,
                library: true,
                optionals: number % 2 != 0,
            }
        );
        assert_eq!(state.acquired, [GemId::from(GEM)]);
        assert_eq!(state.gem_choices[&GemId::from(GEM)], GemChoice::Skip);
        assert_eq!(
            state.progress.last_area.as_ref().unwrap().as_str(),
            "synthetic-off-route"
        );
        assert_eq!(restored.displayed().step_id, "a1-003");
        assert!(restored.active_plan().is_some());
    }
}

#[test]
fn tenth_slot_is_rejected() {
    let mut s = session(BTreeMap::new(), 1);
    let mut tokens = Vec::new();
    for expected in 2..=9 {
        let token = s.begin_import(ImportTarget::New).unwrap();
        assert_eq!(token.slot, expected);
        tokens.push(token);
    }
    assert!(s.begin_import(ImportTarget::New).is_err());
    s.cancel_import(tokens.pop().unwrap());
    assert_eq!(s.begin_import(ImportTarget::New).unwrap().slot, 9);
}

#[test]
fn failed_import_creates_no_new_slot() {
    let mut s = session(BTreeMap::new(), 1);
    let token = s.begin_import(ImportTarget::New).unwrap();
    assert!(s.take_slot_saves().is_empty());
    assert!(!s.finish_import(token, Err(PobError::Empty), "failed"));
    assert!(s.slot_state(2).is_none());
    assert!(s.take_slot_saves().is_empty());
    assert_eq!(s.begin_import(ImportTarget::New).unwrap().slot, 2);
    assert!(
        s.take_notices()
            .iter()
            .any(|notice| notice.key == "pob-import")
    );
}

#[test]
fn newer_format_slot_cannot_be_deleted_or_overwritten() {
    let home = tempfile::tempdir().unwrap();
    let path = slot_path(home.path(), 1).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = b"{\"format_version\":999}";
    fs::write(&path, bytes).unwrap();
    let mut s = session(
        BTreeMap::from([(1, load_or_default::<SlotState>(&path))]),
        1,
    );
    assert!(s.delete_slot(1).is_err());
    assert!(s.begin_import(ImportTarget::Current).is_err());
    assert!(
        s.set_conditions(Conditions {
            library: true,
            ..Conditions::default()
        })
        .is_err()
    );
    assert!(s.set_skill_selected(0, true).is_err());
    assert!(s.set_skill_sets_all(true).is_err());
    assert!(s.set_trees_all(true).is_err());
    assert!(
        s.set_gem_choice(&GemId::from(GEM), Some(GemChoice::Skip))
            .is_err()
    );
    assert!(s.set_acquired(&GemId::from(GEM), true).is_err());
    next(&mut s);
    assert!(s.final_slot_saves().is_empty());
    assert!(s.take_slot_removals().is_empty());
    assert_eq!(s.begin_import(ImportTarget::New).unwrap().slot, 2);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn delete_last_slot_creates_clean_slot_one() {
    let mut s = session(BTreeMap::new(), 1);
    let second = add(&mut s);
    s.delete_slot(1).unwrap();
    s.select_slot(second).unwrap();
    next(&mut s);
    s.delete_slot(second).unwrap();
    assert_eq!(s.active_slot(), 1);
    assert_eq!(s.slot_state(1).unwrap(), &starting_slot());
    assert_eq!(s.displayed().step_id, "a1-001");
    let snapshots = s.take_slot_saves();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].slot, 1);
    assert_eq!(
        s.take_slot_removals()
            .iter()
            .map(|removal| removal.slot)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn stored_raw_reparse_failure_preserves_saved_state() {
    let state = SlotState {
        pob: Some(PobRaw {
            raw: "broken synthetic export".into(),
            imported_at: "original".into(),
        }),
        skill_set_selection: vec![false, true],
        acquired: vec![GEM.into()],
        ..starting_slot()
    };
    let loaded = Loaded {
        value: state.clone(),
        writable: true,
        notices: Vec::new(),
    };
    let mut s = session(BTreeMap::from([(1, loaded)]), 1);
    assert!(s.active_plan().is_none());
    assert_eq!(s.slot_state(1).unwrap(), &state);
    assert!(s.take_slot_saves().is_empty());
    let token = s.begin_import(ImportTarget::Current).unwrap();
    assert!(!s.finish_import(token, Err(PobError::Empty), "failed"));
    assert_eq!(s.slot_state(1).unwrap(), &state);
}

#[test]
fn condition_confirmation_resets_only_target_progress() {
    let mut s = session(BTreeMap::new(), 1);
    let second = add(&mut s);
    next(&mut s);
    s.select_slot(second).unwrap();
    next(&mut s);
    let generation = s.view_generation();
    s.set_conditions(Conditions {
        library: true,
        ..Conditions::default()
    })
    .unwrap();
    assert!(s.view_generation() > generation);
    assert_eq!(s.displayed().step_id, "a1-001");
    s.select_slot(1).unwrap();
    assert_eq!(s.displayed().step_id, "a1-003");
}

#[test]
fn optionals_keep_the_current_page_or_advance_past_a_hidden_detour() {
    let (pack, mut guide) = fixtures();
    guide.files[0].sections[0].pages[1].steps[0].when.optionals = Some(true);
    guide.files[0].sections[1].pages[0].steps[0].when.optionals = Some(true);
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut s = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let off = Conditions::default();
    let on = Conditions {
        optionals: true,
        ..off
    };

    s.set_conditions(on).unwrap();
    next(&mut s);
    assert_eq!(s.displayed().step_id, "a1-003");
    s.apply_log(
        &LogEvent::AreaGenerated {
            level: 1,
            area: "1_1_town".into(),
            seed: None,
        },
        101,
    );
    s.set_conditions(off).unwrap();
    assert_eq!(s.displayed().step_id, "a1-004");
    assert_eq!(s.last_area().map(|area| area.as_str()), Some("1_1_town"));

    s.set_conditions(on).unwrap();
    assert_eq!(s.displayed().step_id, "a1-003");
    next(&mut s);
    assert_eq!(s.displayed().step_id, "a1-007");
    s.set_conditions(off).unwrap();
    assert_eq!(s.max_and_display(), ("a1-008".into(), "a1-008".into()));

    s.set_conditions(on).unwrap();
    assert_eq!(s.displayed().step_id, "a1-008");
}

#[test]
fn confirmed_edit_rejects_late_import() {
    for edit in 0..4 {
        let mut s = session(BTreeMap::new(), 1);
        let initial = s.begin_import(ImportTarget::Current).unwrap();
        assert!(s.finish_import(initial, Ok(imported()), "initial"));
        let late = s.begin_import(ImportTarget::Current).unwrap();
        let generation = s.view_generation();
        match edit {
            0 => s
                .set_conditions(Conditions {
                    library: true,
                    ..Conditions::default()
                })
                .unwrap(),
            1 => s.set_skill_selected(0, true).unwrap(),
            2 => s
                .set_gem_choice(&GemId::from(GEM), Some(GemChoice::Skip))
                .unwrap(),
            _ => s.set_acquired(&GemId::from(GEM), true).unwrap(),
        }
        assert!(s.view_generation() > generation);
        assert!(!s.finish_import(late, Ok(imported()), "late"));
        assert_eq!(
            s.slot_state(1).unwrap().pob.as_ref().unwrap().imported_at,
            "initial"
        );
    }
}

#[test]
fn cancelled_new_import_releases_reservation() {
    let mut s = session(BTreeMap::new(), 1);
    let old = s.begin_import(ImportTarget::New).unwrap();
    s.cancel_import(old);
    let new = s.begin_import(ImportTarget::New).unwrap();
    assert_eq!(new.slot, old.slot);
    assert_ne!(new.request, old.request);
    s.cancel_import(old);
    assert!(!s.finish_import(old, Ok(imported()), "old"));
    assert!(s.finish_import(new, Ok(imported()), "new"));
}

#[test]
fn old_cancel_does_not_cancel_new_request() {
    let mut s = session(BTreeMap::new(), 1);
    let old = s.begin_import(ImportTarget::Current).unwrap();
    let new = s.begin_import(ImportTarget::Current).unwrap();
    s.cancel_import(old);
    assert!(s.finish_import(new, Ok(imported()), "new"));
    assert!(!s.finish_import(old, Ok(imported()), "old"));
}

#[test]
fn new_import_does_not_steal_active_slot() {
    let mut s = session(BTreeMap::new(), 1);
    let generation = s.view_generation();
    assert_eq!(add(&mut s), 2);
    assert_eq!(s.active_slot(), 1);
    assert_eq!(s.view_generation(), generation);
    s.select_slot(2).unwrap();
    assert!(s.view_generation() > generation);
}

#[test]
fn reimport_into_current_slot_keeps_conditions_progress_and_gem_records() {
    const ABSENT: &str = "Metadata/Items/Gems/SkillGemAbsentFromPob";
    let mut s = session(BTreeMap::new(), 1);
    s.set_conditions(Conditions {
        bandit: Bandit::Oak,
        league_start: false,
        library: true,
        optionals: true,
    })
    .unwrap();
    s.set_acquired(&GEM.into(), true).unwrap();
    s.set_acquired(&ABSENT.into(), true).unwrap();
    s.set_gem_choice(&GEM.into(), Some(GemChoice::Skip))
        .unwrap();
    next(&mut s);
    let displayed = s.displayed().step_id;
    assert_ne!(displayed, "a1-001");
    assert!(s.active_state().progress.last_manual_at.is_some());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    std::fs::write(&path, s.take_slot_saves().remove(0).bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path).value;
    assert_eq!(saved.progress.display.step.as_str(), displayed);
    assert_eq!(saved.progress.last_manual_at, None);
    let token = s.begin_import(ImportTarget::Current).unwrap();
    let value = imported();
    let bandit = value.pob.bandit;
    assert!(s.finish_import(token, Ok(value), "new"));
    let state = s.slot_state(1).unwrap();
    assert_eq!(
        state.conditions,
        Conditions {
            bandit,
            league_start: false,
            library: true,
            optionals: true,
        }
    );
    assert_eq!(state.progress.last_manual_at, None);
    assert_eq!(state.skill_set_selection, [true; 9]);
    assert_eq!(state.tree_selection, [true; 9]);
    assert_eq!(
        state.gem_choices,
        BTreeMap::from([(GemId::from(GEM), GemChoice::Skip)])
    );
    assert_eq!(state.acquired, [GemId::from(GEM), GemId::from(ABSENT)]);
    assert_eq!(s.displayed().step_id, displayed);
}

#[test]
fn bulk_skill_and_tree_selections_save_once_and_independently() {
    let home = tempfile::tempdir().unwrap();
    let path = slot_path(home.path(), 1).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut s = session(BTreeMap::new(), 1);
    let token = s.begin_import(ImportTarget::Current).unwrap();
    assert!(s.finish_import(token, Ok(imported()), "synthetic"));
    s.take_slot_saves();

    for (set_group, selected, sets, trees) in [
        (true, false, false, true),
        (false, false, false, false),
        (true, true, true, false),
        (false, true, true, true),
    ] {
        let change = if set_group {
            Session::set_skill_sets_all
        } else {
            Session::set_trees_all
        };
        let generation = s.view_generation();
        change(&mut s, selected).unwrap();
        assert_eq!(s.view_generation(), generation + 1);
        let saves = s.take_slot_saves();
        let [save] = saves.as_slice() else {
            panic!("expected one slot save, got {}", saves.len());
        };
        assert_eq!(save.slot, 1);
        fs::write(&path, &save.bytes).unwrap();
        let saved = load_or_default::<SlotState>(&path).value;
        assert_eq!(saved.skill_set_selection, [sets; 9]);
        assert_eq!(saved.tree_selection, [trees; 9]);

        change(&mut s, selected).unwrap();
        assert_eq!(s.view_generation(), generation + 1);
        assert!(s.take_slot_saves().is_empty());
    }
}

#[test]
fn saved_slot_without_a_tree_selection_selects_every_tree_of_its_pob() {
    let mut json = serde_json::to_value(SlotState {
        pob: Some(PobRaw {
            raw: RAW.into(),
            imported_at: "synthetic".into(),
        }),
        ..starting_slot()
    })
    .unwrap();
    json.as_object_mut().unwrap().remove("tree_selection");
    let value = serde_json::from_value(json).unwrap();
    let s = session(
        BTreeMap::from([(
            1,
            Loaded {
                value,
                writable: true,
                notices: Vec::new(),
            },
        )]),
        1,
    );
    assert_eq!(s.slot_state(1).unwrap().tree_selection, [true; 9]);
}

#[test]
fn mismatched_saved_selections_cannot_be_bulk_changed() {
    let state = SlotState {
        pob: Some(PobRaw {
            raw: RAW.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        tree_selection: vec![true],
        ..starting_slot()
    };
    let loaded = Loaded {
        value: state.clone(),
        writable: true,
        notices: Vec::new(),
    };
    let mut s = session(BTreeMap::from([(1, loaded)]), 1);
    assert!(s.active_pob().is_some());
    assert!(s.set_skill_sets_all(false).is_err());
    assert!(s.set_trees_all(false).is_err());
    assert_eq!(s.active_state(), &state);
    assert!(s.take_slot_saves().is_empty());
}

#[test]
fn rejected_condition_edit_keeps_progress_generation_and_import() {
    let (pack, mut guide) = fixtures();
    for file in &mut guide.files {
        for section in &mut file.sections {
            for step in section.pages.iter_mut().flat_map(|page| &mut page.steps) {
                step.when.library = Some(false);
            }
        }
    }
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut s = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    next(&mut s);
    let before = s.max_and_display();
    let generation = s.view_generation();
    let token = s.begin_import(ImportTarget::Current).unwrap();
    assert!(
        s.set_conditions(Conditions {
            library: true,
            ..Conditions::default()
        })
        .is_err()
    );
    assert_eq!(s.max_and_display(), before);
    assert_eq!(s.view_generation(), generation);
    assert!(s.finish_import(token, Ok(imported()), "still-current"));
}

#[test]
fn reload_relocates_inactive_slots_and_shutdown_cancels_all_imports() {
    let mut s = session(BTreeMap::new(), 1);
    add(&mut s);
    let (_, mut guide) = fixtures();
    guide.files[0].sections[0].pages[0].steps.remove(0);
    let generation = s.view_generation();
    s.reload_guide(guide).unwrap();
    assert!(s.view_generation() > generation);
    s.select_slot(2).unwrap();
    assert_eq!(s.displayed().step_id, "a1-002");
    let token = s.begin_import(ImportTarget::Current).unwrap();
    s.final_slot_saves();
    assert!(!s.finish_import(token, Ok(imported()), "after-shutdown"));
}

#[test]
fn deletion_discards_dirty_snapshot_and_reuses_number_with_new_epoch() {
    let mut s = session(BTreeMap::new(), 1);
    let second = add(&mut s);
    s.select_slot(second).unwrap();
    let epoch = s.slot_epoch(second);
    let old = s.begin_import(ImportTarget::Current).unwrap();
    next(&mut s);
    s.delete_slot(second).unwrap();
    // 파일이 없던 기본 1번 슬롯은 두 번째 슬롯이 생길 때 함께 저장된다.
    let saved: Vec<_> = s.take_slot_saves().iter().map(|save| save.slot).collect();
    assert_eq!(saved, [1]);
    let new = s.begin_import(ImportTarget::New).unwrap();
    assert_eq!(new.slot, second);
    assert_ne!(s.slot_epoch(second), epoch);
    assert!(!s.finish_import(old, Ok(imported()), "old"));
    assert!(s.finish_import(new, Ok(imported()), "new"));
    let mut saves = s.take_slot_saves();
    saves.retain(|save| save.slot != 1);
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].slot, second);
    assert_eq!(Some(saves[0].epoch), s.slot_epoch(second));
}

#[test]
fn last_deletion_invalidates_reserved_replacement_number() {
    let mut s = session(BTreeMap::new(), 1);
    let second = add(&mut s);
    s.delete_slot(1).unwrap();
    let reservation = s.begin_import(ImportTarget::New).unwrap();
    assert_eq!(reservation.slot, 1);
    s.delete_slot(second).unwrap();
    assert_eq!(s.active_slot(), 1);
    assert!(!s.finish_import(reservation, Ok(imported()), "stale-reservation"));
    assert_eq!(s.slot_state(1).unwrap(), &starting_slot());
    assert_eq!(s.begin_import(ImportTarget::New).unwrap().slot, 2);
}

#[test]
fn blank_slot_actions_survive_reload_and_renumbering() {
    let mut s = session(BTreeMap::new(), 1);
    assert_eq!(s.slot_summaries()[0].delete_action, None);
    s.add_slot().unwrap();
    for row in &s.slot_summaries()[..2] {
        assert_eq!(row.delete_action, Some(SlotDeleteAction::Delete));
    }
    s.delete_slot(1).unwrap();
    assert_eq!(s.slot_summaries()[1].delete_action, None);
    let snapshot = s
        .take_slot_saves()
        .into_iter()
        .find(|save| save.slot == 2)
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let path = slot_path(home.path(), 2).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, snapshot.bytes).unwrap();
    let mut loaded = load_or_default::<SlotState>(&path);
    assert!(loaded.value.progress.has_position());
    assert_eq!(
        session([(2, loaded.clone())].into(), 2).slot_summaries()[1].delete_action,
        None
    );
    loaded.value.progress.last_area = Some("1_1_town".into());
    assert_eq!(
        session([(2, loaded.clone())].into(), 2).slot_summaries()[1].delete_action,
        Some(SlotDeleteAction::Clear)
    );
    loaded.writable = false;
    assert_eq!(
        session([(2, loaded)].into(), 2).slot_summaries()[1].delete_action,
        None
    );
}

#[test]
fn lone_slot_content_can_be_cleared_once() {
    let mut s = session(BTreeMap::new(), 1);
    let changes: &[fn(&mut Session)] = &[
        |s| s.rename_slot(s.active_slot(), "guide").unwrap(),
        next,
        |s| {
            let mut c = Conditions::default();
            c.library = !c.library;
            s.set_conditions(c).unwrap();
        },
        |s| {
            add(s);
            s.delete_slot(1).unwrap();
        },
    ];
    for change in changes {
        change(&mut s);
        let slot = s.active_slot();
        assert_eq!(
            s.slot_summaries()[usize::from(slot - 1)].delete_action,
            Some(SlotDeleteAction::Clear)
        );
        s.delete_slot(slot).unwrap();
        s.take_slot_saves();
        assert_eq!(s.active_slot(), 1);
        assert_eq!(s.slot_summaries()[0].delete_action, None);
    }
}
