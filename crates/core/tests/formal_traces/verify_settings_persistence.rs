use std::{cell::RefCell, fs, path::Path};

use exile_core::{
    input::bindings::ResolvedKey,
    map_tracker::{MAX_MAP_NOTES, MapNote, MapTracker},
    settings::{Draft, SavedDraft, SettingKey, Settings, SettingsSaveError},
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

fn write_draft(path: &Path, submitted: &Draft) -> Result<SavedDraft, SettingsSaveError> {
    // Stable, distinct key IDs for this save. The fixture never edits bindings.
    let keys = RefCell::new(Vec::new());
    submitted.save(path, |hotkey| {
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
    })
}

fn save(trace: &mut Trace, path: &Path, draft: &mut Draft, submitted: &Draft) {
    let before = disk(path);
    let status = match write_draft(path, submitted) {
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

const LIST_KEYS: [SettingKey; 2] = [SettingKey::RuneNinjaAutocorrect, SettingKey::GameExeNames];
const RULES: [&str; 4] = [BASE, MINE, OUTSIDE, "d=>d"];
const EXES: [&str; 4] = ["a.exe", "b.exe", "c.exe", "d.exe"];

fn put_lists(path: &Path, ms: u32, [rule, exe]: [usize; 2]) {
    fs::write(path, format!(
        "[rune_ninja]\nautocorrect = ['{}']\n[paths]\ngame_exe_names = ['{}']\n[timing]\ncopy_wait_ms = {ms}\n",
        RULES[rule], EXES[exe]
    )).unwrap();
}

fn read_lists(path: &Path) -> Settings {
    Settings::parse(path, &fs::read_to_string(path).unwrap()).unwrap()
}

fn list_values(settings: &Settings) -> (u32, [usize; 2]) {
    let (ms, rule) = values(settings);
    let [exe] = settings.paths.game_exe_names.as_slice() else {
        panic!("expected one executable name")
    };
    (
        ms,
        [
            RULES.iter().position(|v| *v == rule).unwrap(),
            EXES.iter().position(|v| *v == exe.as_str()).unwrap(),
        ],
    )
}

fn list_view(path: &Path, draft: &Draft) -> [(u32, [usize; 2]); 3] {
    [
        list_values(&read_lists(path)),
        list_values(&draft.seen),
        list_values(&draft.to),
    ]
}

fn paired(name: String, ms: u32, external: [usize; 2], choices: &[&str]) -> Trace {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    put_lists(&path, 100, [0, 0]);
    let from = read_lists(&path);
    let mut draft = Draft::clean(from.clone().into());
    let mut to = from.clone();
    to.rune_ninja.autocorrect = vec![MINE.to_owned()];
    to.paths.game_exe_names = vec![EXES[1].to_owned()];
    to.timing.copy_wait_ms = ms;
    draft.edit(&from, &to);
    put_lists(&path, 100, external);
    let mut trace = Trace::new(name);
    trace.step("StartLists", (ms, external), list_view(&path, &draft));

    let mut choices = choices.iter();
    loop {
        let before = list_values(&read_lists(&path));
        let (status, conflict, written) = match write_draft(&path, &draft) {
            Ok(saved) => {
                let mask = LIST_KEYS.map(|key| !key.same(&saved.written.seen, &saved.written.to));
                draft.settle(&saved.written, saved.settings.into());
                let status = if saved.conflict.is_some() {
                    "partial"
                } else {
                    "saved"
                };
                (status, saved.conflict, mask)
            }
            Err(SettingsSaveError::ListChanged(found)) => ("conflict", Some(found), [false; 2]),
            Err(_) => panic!("unexpected settings write error"),
        };
        let first = conflict.as_ref().map_or(0, |c| {
            1 + LIST_KEYS.iter().position(|key| *key == c.key).unwrap()
        });
        trace.step(
            "SettleLists",
            before,
            (status, first, written, list_view(&path, &draft)),
        );
        let Some(found) = conflict else { break };
        let mode = *choices.next().expect("unresolved conflict");
        if mode == "changed" {
            let (ms, mut lists) = list_values(&read_lists(&path));
            let selected = &mut lists[first - 1];
            *selected = if *selected == 3 { 2 } else { 3 };
            put_lists(&path, ms, lists);
        }
        let current = read_lists(&path);
        let same = found.key.same(&found.file, &current);
        if mode != "cancel" && same {
            draft.discard(found.key);
            draft.rebase(current.into());
        }
        trace.step("ChooseList", mode, (same, list_view(&path, &draft)));
        if choices.len() == 0 {
            break;
        }
    }
    trace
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
    Rebase,
    MatchedRebase,
    Untouched,
    ConcurrentList,
    MatchedList,
}

fn settings(name: &'static str, scenario: Scenario) -> Trace {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, file(BASE)).unwrap();
    let mut trace = Trace::new(name);
    let mut draft = Draft::clean(Settings::parse(&path, &file(BASE)).unwrap().into());
    let rule = if matches!(
        scenario,
        Scenario::Conflict
            | Scenario::Partial
            | Scenario::Same
            | Scenario::Rebase
            | Scenario::MatchedRebase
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
        matches!(
            scenario,
            Scenario::Withdraw | Scenario::Rebase | Scenario::MatchedRebase
        ),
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
    if matches!(scenario, Scenario::Rebase | Scenario::MatchedRebase) {
        let rule = if scenario == Scenario::Rebase {
            OUTSIDE
        } else {
            MINE
        };
        let text = file(rule).replace("= 100", "= 150");
        fs::write(&path, &text).unwrap();
        draft.rebase(Settings::parse(&path, &text).unwrap().into());
        trace.step(
            "RebaseDraft",
            disk(&path),
            (
                draft.seen != draft.to,
                values(&draft.seen),
                values(&draft.to),
            ),
        );
    }
    let submitted = draft.clone();
    match scenario {
        Scenario::Conflict | Scenario::Partial | Scenario::Untouched => {
            fs::write(&path, file(OUTSIDE)).unwrap();
        }
        Scenario::ConcurrentList | Scenario::MatchedList => {
            fs::write(&path, file(OUTSIDE)).unwrap();
            let later = if scenario == Scenario::ConcurrentList {
                MINE
            } else {
                OUTSIDE
            };
            edit(&mut trace, &mut draft, ms, later, false);
        }
        Scenario::Same => fs::write(&path, file(MINE)).unwrap(),
        Scenario::Retry => fs::write(&path, "[broken").unwrap(),
        Scenario::Newer => edit(&mut trace, &mut draft, 210, BASE, false),
        Scenario::Normal | Scenario::Withdraw | Scenario::Rebase | Scenario::MatchedRebase => {}
    }
    save(&mut trace, &path, &mut draft, &submitted);
    if matches!(scenario, Scenario::ConcurrentList | Scenario::MatchedList) {
        let submitted = draft.clone();
        save(&mut trace, &path, &mut draft, &submitted);
    }
    if matches!(
        scenario,
        Scenario::Conflict | Scenario::Partial | Scenario::Rebase | Scenario::ConcurrentList
    ) {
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

fn memo_state(tracker: &MapTracker, accepted: bool) -> (bool, u32, u64) {
    let snapshot = tracker.snapshot();
    let runs = match snapshot.notes.as_slice() {
        [] => 0,
        [note] => {
            assert_eq!(note.text, "memo");
            note.runs_left.unwrap()
        }
        _ => panic!("duplicate memo"),
    };
    (accepted, runs, snapshot.notes_revision)
}

fn memo_history(name: &'static str, update: bool) -> Trace {
    let mut tracker = MapTracker::default();
    let mut trace = Trace::new(name);
    let memo = MapNote::parse("1#memo").unwrap();
    let added = tracker.add_note(memo.clone());
    trace.step("AddMemo", 1, memo_state(&tracker, added));
    let old = tracker.snapshot();
    if update {
        for runs in [2, 2, 1] {
            let added = tracker.add_note(MapNote::parse(&format!("{runs}#memo")).unwrap());
            trace.step("AddMemo", runs, memo_state(&tracker, added));
        }
    } else {
        let removed = tracker.remove_note("memo");
        trace.step("RemoveMemo", "", memo_state(&tracker, removed));
        let restored = tracker.insert_note(usize::MAX, memo);
        trace.step("UndoMemo", 1, memo_state(&tracker, restored));
    }
    for expected in [old, tracker.snapshot()] {
        let cleared = tracker.clear_notes_if_unchanged(expected.notes_revision, &expected.notes);
        trace.step(
            "ClearMemo",
            (
                expected.notes_revision,
                expected.notes[0].runs_left.unwrap(),
            ),
            memo_state(&tracker, cleared),
        );
    }
    trace
}

#[test]
fn verify_settings_persistence() {
    let mut cases = vec![
        settings("ordinary", Scenario::Normal),
        settings("newer", Scenario::Newer),
        settings("withdraw", Scenario::Withdraw),
        settings("retry", Scenario::Retry),
        settings("list_conflict", Scenario::Conflict),
        settings("partial", Scenario::Partial),
        settings("same_edit", Scenario::Same),
        settings("rebase", Scenario::Rebase),
        settings("matched_rebase", Scenario::MatchedRebase),
        settings("untouched_list", Scenario::Untouched),
        settings("concurrent_list", Scenario::ConcurrentList),
        settings("matched_list", Scenario::MatchedList),
        memo_history("undo_memo", false),
        memo_history("update_memo", true),
        notes("empty", 0, false, false, false),
        notes("at_limit", MAX_MAP_NOTES + 1, false, false, false),
        notes("duplicate", 1, true, false, false),
        notes("old_revision", 2, false, true, false),
        notes("different_notes", 1, false, false, true),
    ];
    for ms in [100, 170] {
        for rule in 0..=2 {
            for exe in 0..=2 {
                let choices = vec!["take"; usize::from(rule == 2) + usize::from(exe == 2)];
                cases.push(paired(
                    format!("lists_{ms}_{rule}_{exe}"),
                    ms,
                    [rule, exe],
                    &choices,
                ));
            }
        }
    }
    for (name, choices) in [
        ("dismiss", &["cancel"][..]),
        ("reopen", &["cancel", "take", "take"]),
        ("changed_twice", &["changed", "changed", "take", "take"]),
        ("other_changed", &["take", "changed", "take"]),
    ] {
        cases.push(paired(format!("lists_{name}"), 170, [2, 2], choices));
    }
    export("verify-settings-persistence", cases);
}
