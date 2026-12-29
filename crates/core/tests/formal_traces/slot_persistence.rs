use std::{collections::HashMap, fs, io::Write};

use exile_core::{
    map_tracker::{MapRunKey, apply_map_run_notes, parse_all_map_runs_csv},
    state::{
        SlotState, StoreError, load_or_default, save_atomic, save_atomic_bytes,
        store::{ConditionalSave, recover_backup_if_missing, save_atomic_if_matches},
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
            assert_eq!(original, data);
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
        if fault == Interruption::Append {
            assert_eq!(bytes, [data, LATER].concat());
        } else {
            assert_eq!(bytes, original);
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

#[test]
fn slot_persistence() {
    use Interruption::*;
    export(
        "slot-persistence",
        [
            slot_writes(),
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
            notes("retry", ROW, false, BlockBackup),
        ],
    );
}
