use std::{cell::RefCell, fs, path::Path};

use exile_core::{
    input::bindings::ResolvedKey,
    map_tracker::{MAX_MAP_NOTES, MapNote, MapTracker},
    settings::{Draft, SettingKey, Settings, SettingsSaveError},
};
use tempfile::tempdir;

use super::{Trace, export};

const BASE: &str = "a=>a";
const MINE: &str = "b=>b";
const OUTSIDE: &str = "c=>c";

fn file(rule: &str) -> String {
    format!("[rune_ninja]\nautocorrect = ['{rule}']\n[timing]\ncopy_wait_ms = 100\n")
}

fn values(settings: &Settings) -> (u32, &str) {
    let [rule] = settings.rune_ninja.autocorrect.as_slice() else {
        panic!("expected one rule")
    };
    (settings.timing.copy_wait_ms, rule)
}

fn disk(path: &Path) -> (u32, String) {
    let text = fs::read_to_string(path).unwrap();
    match Settings::parse(path, &text) {
        Ok(settings) => {
            let (ms, rule) = values(&settings);
            (ms, rule.to_owned())
        }
        Err(_) => (0, "invalid".to_owned()),
    }
}

fn edit(trace: &mut Trace, draft: &mut Draft, ms: u32, rule: &str, typing: bool) {
    let from = draft.to.clone();
    let mut to = (*from).clone();
    to.timing.copy_wait_ms = ms;
    to.rune_ninja.autocorrect = vec![rule.to_owned()];
    draft.edit(&from, &to);
    trace.step(
        "CommitSetting",
        ((ms, rule), typing),
        (draft.seen != draft.to, values(&draft.to)),
    );
}

fn save(trace: &mut Trace, path: &Path, draft: &mut Draft, submitted: &Draft) {
    let before = disk(path);
    // Stable, distinct key IDs for this save. The fixture never edits bindings.
    let keys = RefCell::new(Vec::new());
    let result = submitted.save(path, |hotkey| {
        let mut keys = keys.borrow_mut();
        let index = keys
            .iter()
            .position(|key| *key == hotkey.key)
            .unwrap_or_else(|| {
                keys.push(hotkey.key);
                keys.len() - 1
            });
        let scan = 64 + u16::try_from(index).unwrap();
        Ok(ResolvedKey {
            vk: scan,
            scan,
            extended: false,
            modifiers: hotkey.modifiers.0,
        })
    });
    let status = match result {
        Ok(saved) => {
            draft.settle(&saved.written, saved.settings.into());
            if saved.conflict.is_some() {
                "partial"
            } else {
                "saved"
            }
        }
        Err(SettingsSaveError::ListChanged(_)) => "conflict",
        Err(_) => "error",
    };
    trace.step(
        "Save",
        before,
        (
            status,
            draft.seen != draft.to,
            disk(path),
            values(&draft.seen),
            values(&draft.to),
        ),
    );
}

#[derive(PartialEq)]
enum Scenario {
    Normal,
    Newer,
    Withdraw,
    Retry,
    Conflict,
    Partial,
    Same,
}

fn settings(name: &'static str, scenario: Scenario) -> Trace {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, file(BASE)).unwrap();
    let mut trace = Trace::new(name);
    let mut draft = Draft::clean(Settings::parse(&path, &file(BASE)).unwrap().into());
    let rule = if matches!(
        scenario,
        Scenario::Conflict | Scenario::Partial | Scenario::Same
    ) {
        MINE
    } else {
        BASE
    };
    let ms = if scenario == Scenario::Conflict {
        100
    } else {
        170
    };
    edit(
        &mut trace,
        &mut draft,
        ms,
        rule,
        scenario == Scenario::Withdraw,
    );
    if scenario == Scenario::Withdraw {
        draft.discard(SettingKey::CopyWaitMs);
        trace.step(
            "WithdrawTyping",
            "",
            (draft.seen != draft.to, values(&draft.to)),
        );
        return trace;
    }
    let submitted = draft.clone();
    match scenario {
        Scenario::Conflict | Scenario::Partial => fs::write(&path, file(OUTSIDE)).unwrap(),
        Scenario::Same => fs::write(&path, file(MINE)).unwrap(),
        Scenario::Retry => fs::write(&path, "[broken").unwrap(),
        Scenario::Newer => edit(&mut trace, &mut draft, 210, BASE, false),
        Scenario::Normal | Scenario::Withdraw => {}
    }
    save(&mut trace, &path, &mut draft, &submitted);
    if matches!(scenario, Scenario::Conflict | Scenario::Partial) {
        let file = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
        draft.discard(SettingKey::RuneNinjaAutocorrect);
        draft.rebase(file.into());
        trace.step(
            "UseFileList",
            disk(&path),
            (
                draft.seen != draft.to,
                values(&draft.seen),
                values(&draft.to),
            ),
        );
    }
    if matches!(scenario, Scenario::Retry | Scenario::Newer) {
        if scenario == Scenario::Retry {
            fs::write(&path, file(BASE)).unwrap();
        }
        let submitted = draft.clone();
        save(&mut trace, &path, &mut draft, &submitted);
    }
    trace
}

fn notes(name: &'static str, count: usize, duplicate: bool, stale: bool, mismatch: bool) -> Trace {
    let mut tracker = MapTracker::default();
    let mut trace = Trace::new(name);
    for i in 0..count {
        let note = MapNote::parse(&format!("note{i}")).unwrap();
        let fits = note.fits_in(tracker.notes());
        let inserted = tracker.insert_note(i, note);
        trace.step(
            "InsertNote",
            false,
            (
                fits,
                inserted,
                tracker.notes().len(),
                tracker.snapshot().notes_revision,
            ),
        );
    }
    let mut expected = tracker.snapshot();
    if duplicate {
        let note = MapNote::parse("2#note0").unwrap();
        let fits = note.fits_in(tracker.notes());
        let inserted = tracker.insert_note(0, note);
        trace.step(
            "InsertNote",
            true,
            (
                fits,
                inserted,
                tracker.notes().len(),
                tracker.snapshot().notes_revision,
            ),
        );
    }
    if stale {
        expected.notes_revision -= 1;
    }
    if mismatch {
        expected.notes[0].runs_left = Some(2);
    }
    let same = tracker.notes() == expected.notes;
    let cleared = tracker.clear_notes_if_unchanged(expected.notes_revision, &expected.notes);
    trace.step(
        "ClearNotes",
        (expected.notes_revision, same),
        (
            cleared,
            tracker.notes().len(),
            tracker.snapshot().notes_revision,
        ),
    );
    trace
}

#[test]
fn verify_settings_persistence() {
    export(
        "verify-settings-persistence",
        [
            settings("ordinary", Scenario::Normal),
            settings("newer", Scenario::Newer),
            settings("withdraw", Scenario::Withdraw),
            settings("retry", Scenario::Retry),
            settings("list_conflict", Scenario::Conflict),
            settings("partial", Scenario::Partial),
            settings("same_edit", Scenario::Same),
            notes("empty", 0, false, false, false),
            notes("at_limit", MAX_MAP_NOTES + 1, false, false, false),
            notes("duplicate", 1, true, false, false),
            notes("old_revision", 2, false, true, false),
            notes("different_notes", 1, false, false, true),
        ],
    );
}
