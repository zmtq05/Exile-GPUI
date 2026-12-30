use std::{collections::HashMap, fs, io::Write};

use exile_core::{
    ids::GemId,
    map_tracker::{MapRunKey, apply_map_run_notes, parse_all_map_runs_csv},
    state::{
        GemChoice, SLOT_FORMAT, SlotState, StoreError, load_or_default, save_atomic,
        save_atomic_bytes,
        store::{ConditionalSave, recover_backup_if_missing, save_atomic_if_matches},
        update_atomic,
    },
};
use tempfile::tempdir;

use super::{Trace, export};

fn slot_writes() -> Trace {
    let mut trace = Trace::new("slot_writes");
    let folder = tempdir().unwrap();
    let path = folder.path().join("slot.json");
    let mut slot = SlotState {
        last_level: Some(1),
        ..Default::default()
    };
    save_atomic(&path, &slot).unwrap();
    for value in [2, 3] {
        slot.last_level = Some(value);
        trace.step("Edit", value, slot.last_level.unwrap());
        save_atomic(&path, &slot).unwrap();
        let read = load_or_default::<SlotState>(&path);
        assert!(read.notices.is_empty());
        assert_eq!(read.value, slot);
        trace.step(
            "FinishOperation",
            value,
            (read.writable, read.value.last_level.unwrap()),
        );
    }
    trace
}

const FUTURE: &[u8] = br#"{"format_version":18446744073709551615,"gem_choices":false}"#;

fn slot_bytes(kind: &str) -> Vec<u8> {
    let mut value = serde_json::to_value(SlotState {
        last_level: Some(7),
        ..Default::default()
    })
    .unwrap();
    match kind {
        "current" => serde_json::to_vec(&value).unwrap(),
        "legacy" => {
            value["format_version"] = 1.into();
            value["progress"] = serde_json::Value::Null;
            value.as_object_mut().unwrap().remove("campaign_timer");
            serde_json::to_vec(&value).unwrap()
        }
        "bom" => [
            b"\xef\xbb\xbf".as_slice(),
            &serde_json::to_vec(&value).unwrap(),
        ]
        .concat(),
        "future" => FUTURE.to_vec(),
        "duplicate" => value
            .to_string()
            .replacen('{', "{\"last_level\":9,", 1)
            .into_bytes(),
        "invalid" | "archiveFailed" => b"{".to_vec(),
        "missing" | "unreadable" => Vec::new(),
        _ => unreachable!(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Update {
    Save,
    Replaced,
    Retry,
}

fn load_file(name: &'static str, kind: &str, update: Update) -> Trace {
    let mut trace = Trace::new(name);
    let folder = tempdir().unwrap();
    let path = if kind == "archiveFailed" {
        folder.path().join("x".repeat(250))
    } else {
        folder.path().join("slot.json")
    };
    let bytes = slot_bytes(kind);
    match kind {
        "missing" => {}
        "unreadable" => fs::create_dir(&path).unwrap(),
        _ => fs::write(&path, &bytes).unwrap(),
    }
    let archived = || {
        let mut copies = fs::read_dir(folder.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.as_path() != path);
        let Some(copy) = copies.next() else {
            return false;
        };
        assert!(
            copy.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .contains(".broken-")
        );
        assert_eq!(fs::read(copy).unwrap(), bytes);
        assert!(copies.next().is_none());
        true
    };
    let image = || (path.is_dir(), fs::read(&path).ok());
    let before = image();
    let loaded = load_or_default::<SlotState>(&path);
    assert_eq!(loaded.value.format_version, SLOT_FORMAT);
    assert_eq!(loaded.value.progress, Default::default());
    if !archived() {
        assert_eq!(image(), before);
    }
    trace.step(
        "ReadSlotFile",
        kind,
        (
            loaded.writable,
            loaded.notices.len(),
            loaded.value.last_level.unwrap_or(0),
            path.try_exists().unwrap(),
            archived(),
        ),
    );
    if update == Update::Replaced {
        fs::write(&path, FUTURE).unwrap();
        trace.step("ReplaceSlotFile", "", fs::read(&path).unwrap() == FUTURE);
    }
    for invalid in [true, false] {
        if invalid && update != Update::Retry {
            continue;
        }
        let before = image();
        let mut called = false;
        let result = update_atomic::<SlotState>(&path, |slot| {
            called = true;
            slot.last_level = Some(8);
            if invalid {
                slot.gem_choices
                    .insert(GemId::from("test"), GemChoice::Act(0));
            }
        });
        let status = match result {
            Ok(saved) => {
                assert_eq!(saved.last_level, Some(8));
                assert_eq!(
                    serde_json::from_slice::<SlotState>(&fs::read(&path).unwrap()).unwrap(),
                    saved
                );
                "saved"
            }
            Err(StoreError::NotWritable(p)) if p == path => "denied",
            Err(StoreError::Json(_)) => "error",
            other => panic!("unexpected update result {other:?}"),
        };
        trace.step(
            "UpdateSlotFile",
            invalid,
            (called, status, image() == before, archived()),
        );
    }
    trace
}

const ROW: &[u8] = b"first,MapX,Test,80,10,0,1,,\n";
const LATER: &[u8] = b"later,MapX,Other,80,20,0,1,,\n";
const NOTE: &str = "quoted, \"value\"";

fn key(stamp: &str) -> MapRunKey {
    MapRunKey {
        started_at: stamp.into(),
        area_id: "MapX".into(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Interruption {
    None,
    Append,
    Duplicate,
    BlockBackup,
}

fn notes(name: &'static str, data: &[u8], unsafe_row: bool, interruption: Interruption) -> Trace {
    let mut trace = Trace::new(name);
    let folder = tempdir().unwrap();
    let path = folder.path().join("maps.csv");
    let backup = folder.path().join("maps.csv.saving-backup");
    save_atomic_bytes(&path, data).unwrap();
    let mut edits = HashMap::from([(key("first"), NOTE.into()), (key("later"), "stale".into())]);
    trace.step("QueueCsvNotes", unsafe_row, edits.len());
    for attempt in 0..=1 {
        let original = fs::read(&path).unwrap();
        let next = apply_map_run_notes(&original, &mut edits);
        trace.step(
            "ReadCsvNotes",
            "",
            (
                next.is_some(),
                edits.contains_key(&key("first")),
                edits.contains_key(&key("later")),
            ),
        );
        let Some(updated) = next else {
            if interruption == Interruption::Duplicate {
                assert_eq!(attempt, 1);
                assert_eq!(original, [data, ROW].concat());
            } else {
                assert_eq!(original, data);
            }
            assert!(edits.is_empty());
            return trace;
        };
        let fault = if attempt == 0 {
            interruption
        } else {
            Interruption::None
        };
        match fault {
            Interruption::Append => {
                fs::OpenOptions::new()
                    .append(true)
                    .open(&path)
                    .unwrap()
                    .write_all(LATER)
                    .unwrap();
                trace.step(
                    "ExternalAppend",
                    "",
                    fs::read(&path).unwrap().ends_with(LATER),
                );
            }
            Interruption::Duplicate => {
                fs::OpenOptions::new()
                    .append(true)
                    .open(&path)
                    .unwrap()
                    .write_all(ROW)
                    .unwrap();
                let rows = fs::read_to_string(&path).unwrap();
                trace.step(
                    "ExternalDuplicate",
                    "",
                    parse_all_map_runs_csv(&rows)
                        .iter()
                        .filter(|r| r.started_at == "first")
                        .count(),
                );
            }
            Interruption::BlockBackup => fs::create_dir(&backup).unwrap(),
            Interruption::None => {}
        }
        let outcome = match save_atomic_if_matches(&path, Some(&original), &updated) {
            Ok(ConditionalSave::Saved) => "saved",
            Ok(ConditionalSave::Stale) => "stale",
            Err(StoreError::Io(_)) => "error",
            Err(e) => panic!("{e}"),
        };
        let bytes = fs::read(&path).unwrap();
        let rows = parse_all_map_runs_csv(std::str::from_utf8(&bytes).unwrap());
        trace.step(
            "PublishCsvNotes",
            fault != Interruption::BlockBackup,
            (
                outcome,
                rows.iter()
                    .any(|r| r.started_at == "first" && r.note == NOTE),
                rows.iter()
                    .any(|r| r.started_at == "later" && r.note.is_empty()),
            ),
        );
        if outcome == "saved" {
            assert_eq!(bytes, updated);
            return trace;
        }
        if fault == Interruption::BlockBackup {
            fs::remove_dir(&backup).unwrap();
        }
        match fault {
            Interruption::Append => assert_eq!(bytes, [data, LATER].concat()),
            Interruption::Duplicate => assert_eq!(bytes, [data, ROW].concat()),
            Interruption::None | Interruption::BlockBackup => assert_eq!(bytes, original),
        }
    }
    panic!("retry did not publish")
}

fn backup(name: &'static str, existing: bool, kind: &str) -> Trace {
    let mut trace = Trace::new(name);
    let folder = tempdir().unwrap();
    let path = folder.path().join("maps.csv");
    let displaced = folder.path().join("maps.csv.saving-backup");
    if existing {
        fs::write(&path, b"foreign").unwrap();
    }
    match kind {
        "regular" => fs::write(&displaced, b"old").unwrap(),
        "directory" => fs::create_dir(&displaced).unwrap(),
        "none" => {}
        _ => unreachable!(),
    }
    let read = || match fs::read_to_string(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "missing".into(),
        Err(error) => panic!("{error}"),
    };
    let original = read();
    let recovered = match recover_backup_if_missing(&path) {
        Ok(true) => "restored",
        Ok(false) => "noop",
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => "error",
        Err(error) => panic!("{error}"),
    };
    trace.step("RecoverDisplaced", (original, kind), (recovered, read()));
    let published = match save_atomic_if_matches(&path, None, b"new") {
        Ok(ConditionalSave::Saved) => "saved",
        Ok(ConditionalSave::Stale) => "stale",
        Err(StoreError::Io(_)) => "error",
        Err(error) => panic!("{error}"),
    };
    trace.step("CreateIfAbsent", "", (published, read()));
    trace
}

fn conditional(
    name: &'static str,
    file: &str,
    backup: &str,
    retry: &str,
    interrupted: bool,
) -> Trace {
    let mut trace = Trace::new(name);
    let folder = tempdir().unwrap();
    let path = folder.path().join("row");
    let displaced = folder.path().join("row.saving-backup");
    if file != "missing" {
        fs::write(&path, file).unwrap();
    }
    match backup {
        "none" => {}
        "directory" => fs::create_dir(&displaced).unwrap(),
        "old" => fs::write(&displaced, backup).unwrap(),
        _ => unreachable!(),
    }
    let bytes = |p: &std::path::Path, absent: &str| {
        if p.is_dir() {
            return "directory".to_owned();
        }
        match fs::read_to_string(p) {
            Ok(s) => s,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => absent.to_owned(),
            Err(error) => panic!("{error}"),
        }
    };
    let image = || (bytes(&path, "missing"), bytes(&displaced, "none"));
    trace.step("StageSwap", (file, backup), image());
    let save = |trace: &mut Trace, expected: &str| {
        let result = match save_atomic_if_matches(&path, Some(expected.as_bytes()), b"new") {
            Ok(ConditionalSave::Saved) => "saved",
            Ok(ConditionalSave::Stale) => "stale",
            Err(StoreError::Io(_)) => "error",
            Err(error) => panic!("{error}"),
        };
        trace.step("Swap", expected, (result, image()));
    };
    if interrupted {
        // Reproduce the on-disk cut after rename without interrupting a real process.
        fs::rename(&path, &displaced).unwrap();
        trace.step("InterruptedSwap", file, image());
    } else {
        save(&mut trace, "old");
    }
    if !retry.is_empty() {
        match retry {
            "unblock" => fs::remove_dir(&displaced).unwrap(),
            "replace" => fs::write(&path, b"foreign").unwrap(),
            "same" => {}
            _ => unreachable!(),
        }
        trace.step("RetrySwap", retry, image());
        let expected = if file == "foreign" { "foreign" } else { "old" };
        save(&mut trace, expected);
    }
    trace
}

#[test]
fn slot_persistence() {
    use Interruption::*;
    export(
        "slot-persistence",
        [
            slot_writes(),
            load_file("empty_slot", "missing", Update::Save),
            load_file("loaded_slot", "current", Update::Save),
            load_file("legacy_null", "legacy", Update::Save),
            load_file("bom", "bom", Update::Save),
            load_file("unsupported", "future", Update::Save),
            load_file("no_read", "unreadable", Update::Save),
            load_file("malformed", "invalid", Update::Save),
            load_file("duplicate_field", "duplicate", Update::Save),
            #[cfg(target_os = "linux")]
            load_file("rename_failed", "archiveFailed", Update::Save),
            load_file("newer_before_update", "current", Update::Replaced),
            load_file("retry_json", "current", Update::Retry),
            load_file("recover_then_retry", "duplicate", Update::Retry),
            backup("interrupted_save", false, "regular"),
            backup("replacement_wins", true, "regular"),
            backup("invalid_backup", false, "directory"),
            backup("new_file", false, "none"),
            notes("ordinary", ROW, false, None),
            notes(
                "legacy",
                b"\xef\xbb\xbffirst,MapX,Old,80,10,0,1\r\n",
                false,
                None,
            ),
            notes("duplicate", &[ROW, ROW].concat(), true, None),
            notes("damaged", b"first,MapX,\xff,80,10,0,1,,\n", true, None),
            notes("concurrent", ROW, false, Append),
            notes("duplicate_on_retry", ROW, false, Duplicate),
            conditional("publish_match", "old", "none", "", false),
            conditional("publish_no_source", "missing", "none", "", false),
            conditional("publish_restore", "missing", "old", "", false),
            conditional("publish_reread", "foreign", "old", "same", false),
            conditional("publish_blocked", "old", "directory", "unblock", false),
            conditional("publish_interrupt", "old", "none", "same", true),
            conditional("publish_new_arrival", "old", "none", "replace", true),
            notes("retry", ROW, false, BlockBackup),
        ],
    );
}
