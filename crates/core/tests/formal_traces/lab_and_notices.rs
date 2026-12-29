use std::{collections::BTreeMap, fs};

use exile_core::{
    guide::sources::{
        SourceDirs, copy_act, keep_copy, reset_act_if_matches, resolve_all, stale_copies,
    },
    lab::{Compass, Tracker},
    stash_ninja::{GroupId, view::Requests},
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

fn route_view(tracker: &Tracker) -> (usize, [bool; 4], bool) {
    (
        tracker.current().map_or(0, |i| i + 1),
        std::array::from_fn(|i| tracker.visited(i)),
        tracker.last_entered_name() == Some(NAME),
    )
}

fn route(name: &'static str, exits: &[usize], place: usize) -> Trace {
    let links: BTreeMap<_, _> = exits
        .iter()
        .enumerate()
        .map(|(i, target)| (i.to_string(), target))
        .collect();
    let data = serde_json::json!({
        "difficulty": "Normal",
        "rooms": [
            {"id": 1, "name": "Aspirant's Trial", "x": 5, "y": 1, "exits": links},
            {"id": 2, "name": "Estate Path", "x": 2, "y": 2},
            {"id": 3, "name": "Estate Path", "x": 8, "y": 2},
            {"id": 4, "name": "Aspirant's Trial", "x": 5, "y": 3, "exits": {"a": 3}}
        ]
    });
    let compass = Compass::parse(&data.to_string()).unwrap();
    let mut trace = Trace::new(name);
    let mut tracker = Tracker::start(&compass, ROOM, Some("지망자의 시험"), Some(1));
    trace.step("StartTrial", exits, route_view(&tracker));
    for (op, seed, room) in [("LostRoom", 2, "unknown"), ("FindRoom", 3, NAME)] {
        tracker.on_area(&compass, ROOM, Some(seed));
        tracker.on_entered(&compass, room);
        trace.step(op, "", route_view(&tracker));
    }
    let placed = tracker.place(&compass, place - 1, NAME);
    trace.step("PlaceRoom", place, (placed, route_view(&tracker)));
    if tracker.current().is_some() {
        tracker.on_area(&compass, ROOM, Some(3));
        tracker.on_entered(&compass, NAME);
        trace.step("Backtrack", "", route_view(&tracker));
    }
    tracker.on_area(&compass, "Labyrinth_Airlock", None);
    trace.step("EnterPlaza", "", route_view(&tracker));
    trace
}

fn prices(name: &'static str, newest_first: bool) -> Trace {
    let mut requests = Requests::default();
    let group = GroupId::Currency;
    let mut trace = Trace::new(name);
    let old = requests.begin(group, "A").unwrap();
    trace.step("StartPrice", 1, requests.idle());
    assert!(requests.begin(group, "A").is_none());
    requests.cancel_pending();
    trace.step("CancelPrice", "", requests.idle());
    let new = requests.begin(group, "A").unwrap();
    trace.step("StartPrice", 2, requests.idle());
    let mut replies = [(1, old), (2, new)];
    if newest_first {
        replies.reverse();
    }
    for (id, token) in replies {
        let reply = requests.finish(group, token, "A", "A", false, 5);
        trace.step("PriceReply", id, (reply.accepted(), requests.idle()));
    }
    trace
}

fn keep(name: &'static str, available: bool) -> Trace {
    let folder = tempdir().unwrap();
    let pack = folder.path().join("pack");
    let user = folder.path().join("user");
    let metadata = folder.path().join("copies.json");
    let original = pack.join("guide/act-1.toml");
    let source = user.join("act-1.toml");
    fs::create_dir_all(pack.join("guide")).unwrap();
    fs::write(&original, "pack").unwrap();
    copy_act(1, &user, &pack, &metadata, "1").unwrap();
    fs::write(&source, "edited").unwrap();
    fs::write(&original, "updated").unwrap();
    let read = || serde_json::from_slice::<GuideCopies>(&fs::read(&metadata).unwrap()).unwrap();
    let before = read();
    let stale = stale_copies(&before, &user, &pack);
    let [notice] = stale.as_slice() else {
        panic!("expected one stale copy");
    };
    let moved = folder.path().join("held");
    if !available {
        fs::rename(&original, &moved).unwrap();
    }
    let result = keep_copy(notice.act, &pack, &metadata);
    if !available {
        fs::rename(moved, original).unwrap();
    }
    let after = read();
    assert_eq!(fs::read(source).unwrap(), b"edited");
    assert_eq!(after.files["act-1.toml"].pack_patch, "1");
    if result.is_err() {
        assert_eq!(before, after);
    }
    let mut trace = Trace::new(name);
    trace.step(
        "KeepCopy",
        available,
        (
            result.is_ok(),
            !stale_copies(&after, &user, &pack).is_empty(),
            user.join("backup").exists(),
            !after.files.contains_key("act-1.toml"),
        ),
    );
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
            route("unique_path", &[2, 4], 5),
            route("manual_correction", &[2, 4], 3),
            route("two_candidates", &[2, 3, 4], 2),
            route("next_trial_boundary", &[4], 4),
            prices("late_price", false),
            prices("new_price_first", true),
            keep("keep_edit", true),
            keep("keep_missing_pack", false),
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
