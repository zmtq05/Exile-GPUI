use std::fs;

use exile_core::{
    guide::sources::{SourceDirs, copy_act, reset_act_if_matches, resolve_all, stale_copies},
    lab::{Compass, Tracker},
    state::GuideCopies,
};
use tempfile::tempdir;

use super::{Trace, export};

const ROOM: &str = "Labyrinth_Mock";
const NAME: &str = "사유지 보도";

fn view(tracker: &Tracker) -> (usize, bool, bool) {
    (
        tracker.current().map_or(0, |i| i + 1),
        tracker.visited(0),
        tracker.last_entered_name() == Some(NAME),
    )
}

fn rooms(name: &'static str, entered: bool, gap: bool) -> Trace {
    let compass = Compass::parse(
        r#"{"difficulty":"Normal","rooms":[
        {"id":1,"name":"Estate Path","x":10,"y":20}
    ]}"#,
    )
    .unwrap();
    let mut trace = Trace::new(name);
    let mut tracker = if entered {
        Tracker::start(&compass, ROOM, Some(NAME), Some(4))
    } else {
        Tracker::start(&compass, "town", None, None)
    };
    trace.step("RebuildTracker", entered, view(&tracker));
    if !entered {
        tracker.on_entered(&compass, NAME);
        trace.step("IgnoreName", "", view(&tracker));
        tracker.on_area(&compass, ROOM, Some(4));
        trace.step("GenerateRoom", "", view(&tracker));
        tracker.on_entered(&compass, NAME);
        trace.step("EnterRoom", "", view(&tracker));
    }
    // A later name without another generation cannot consume a new latch.
    tracker.on_entered(&compass, "late");
    trace.step("IgnoreName", "", view(&tracker));
    if gap {
        tracker = Tracker::new(compass.rooms.len());
        trace.step("ResetLocation", true, view(&tracker));
        tracker.on_entered(&compass, NAME);
        trace.step("IgnoreName", "", view(&tracker));
        tracker = Tracker::start(&compass, "town", None, None);
        trace.step("RebuildTracker", false, view(&tracker));
    }
    trace
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    None,
    Edit,
    Move,
    ReadOnly,
    Conflict,
}

fn reset(name: &'static str, change: Change) -> Trace {
    let folder = tempdir().unwrap();
    let pack = folder.path().join("pack");
    let user = folder.path().join("user");
    let metadata = folder.path().join("copies.json");
    let original = pack.join("guide/act-1.toml");
    let source = user.join("act-1.toml");
    let backup = user.join("backup/act-1.toml.trace");
    fs::create_dir_all(pack.join("guide")).unwrap();
    fs::write(&original, "original").unwrap();
    copy_act(1, &user, &pack, &metadata, "1").unwrap();
    fs::write(&original, "updated").unwrap();
    let mut trace = Trace::new(name);
    let mut change = change;
    for _ in 0..2 {
        let before = fs::read(&metadata).unwrap();
        let copies: GuideCopies = serde_json::from_slice(&before).unwrap();
        let notices = stale_copies(&copies, &user, &pack);
        let [notice] = notices.as_slice() else {
            panic!("one stale copy expected")
        };
        let condition = match change {
            Change::None => "match",
            Change::Edit => {
                fs::write(&source, "edited").unwrap();
                "changed"
            }
            Change::Move => {
                fs::rename(&source, user.join("moved")).unwrap();
                "unreadable"
            }
            Change::Conflict => {
                fs::create_dir_all(backup.parent().unwrap()).unwrap();
                fs::write(&backup, "keep").unwrap();
                "conflict"
            }
            Change::ReadOnly => {
                fs::write(&metadata, br#"{"format_version":999}"#).unwrap();
                "rollback"
            }
        };
        let saved = fs::read(&metadata).unwrap();
        let content = fs::read(&source).ok();
        let result = reset_act_if_matches(notice.act, &user, &metadata, "trace", notice.user_hash);
        let after = fs::read(&metadata).unwrap();
        let removed = if result.is_ok() {
            let copies: GuideCopies = serde_json::from_slice(&after).unwrap();
            !copies.files.contains_key("act-1.toml")
        } else {
            assert_eq!(after, saved);
            false
        };
        trace.step(
            "ResetCopy",
            condition,
            (
                matches!(result, Ok(true)),
                source.is_file(),
                backup.is_file(),
                removed,
            ),
        );
        if result.is_ok() {
            assert_eq!(fs::read(&backup).unwrap(), content.unwrap());
            break;
        }
        assert_eq!(fs::read(&source).ok(), content);
        if change == Change::Conflict {
            assert_eq!(fs::read(&backup).unwrap(), b"keep");
        }
        if change != Change::Edit {
            break;
        }
        change = Change::None;
    }
    trace
}

fn scan(name: &'static str, blocked: bool) -> Trace {
    let folder = tempdir().unwrap();
    let user = folder.path().join("user");
    if blocked {
        fs::write(&user, b"not a directory").unwrap();
    }
    let files = resolve_all(&SourceDirs {
        guide_dir: None,
        user_dir: &user,
        pack_dir: folder.path(),
    });
    let mut trace = Trace::new(name);
    let status = match files {
        Ok(files) => {
            assert!(files.is_empty());
            "continue"
        }
        Err(error) => {
            assert_eq!(error.dir, user);
            "ReadBlocked"
        }
    };
    trace.step(
        "ScanGuide",
        if blocked { "dir error" } else { "missing dir" },
        status,
    );
    trace
}

#[test]
fn lab_and_notices() {
    export(
        "lab-and-notices",
        [
            rooms("room", false, false),
            rooms("late_tracker", true, false),
            rooms("log_gap", false, true),
            reset("backup", Change::None),
            reset("edit_retry", Change::Edit),
            reset("missing", Change::Move),
            reset("conflict", Change::Conflict),
            reset("metadata_error", Change::ReadOnly),
            scan("no_directory", false),
            scan("blocked", true),
        ],
    );
}
