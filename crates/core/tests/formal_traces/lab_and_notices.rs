use std::{collections::BTreeMap, fs, path::Path};

use exile_core::{
    DiagnosticKind,
    datapack::DataPack,
    game::Game,
    guide::sources::{
        SourceDirs, copy_act, keep_copy, reset_act_if_matches, resolve_all, review_broken_guide,
        stale_copies,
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

#[derive(Clone, Copy)]
enum Repair {
    Review(u8),
    FixPending(u8),
    Reset(u8),
    Block(u8),
    Recheck,
    Dismiss,
}

fn repair(name: &'static str, kind: &str, steps: &[Repair]) -> Trace {
    use Repair::*;
    let dir = tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap();
    pack.dir = dir.path().join("pack");
    let user = dir.path().join("user");
    let metadata = dir.path().join("copies.json");
    let guide = pack.dir.join("guide");
    let acts = [1, 2];
    let file = |act: u8| format!("act-{act}.toml");
    fs::create_dir_all(&guide).unwrap();
    for act in acts {
        let path = file(act);
        fs::copy(fixtures.join("guide/valid").join(&path), guide.join(path)).unwrap();
        copy_act(act, &user, &pack.dir, &metadata, "3.29").unwrap();
    }
    let duplicate = |act: u8| {
        let path = user.join(file(act));
        let text = fs::read_to_string(&path).unwrap();
        fs::write(
            path,
            text.replace(&format!("a{act}-001"), &format!("a{}-001", 3 - act)),
        )
        .unwrap();
    };
    let broken = "[meta]\nact = [\n";
    match kind {
        "both" => {
            for act in acts {
                fs::write(user.join(file(act)), broken).unwrap();
            }
        }
        "latent" => {
            fs::write(user.join(file(1)), broken).unwrap();
            duplicate(2);
        }
        "conflict" => duplicate(1),
        _ => unreachable!(),
    }
    let original = acts.map(|i| fs::read(user.join(file(i))).unwrap());
    let dirs = SourceDirs {
        guide_dir: None,
        user_dir: &user,
        pack_dir: &pack.dir,
    };
    let disk = || {
        let copies: GuideCopies = serde_json::from_slice(&fs::read(&metadata).unwrap()).unwrap();
        (
            acts.map(|i| user.join(file(i)).is_file()),
            acts.map(|i| copies.files.contains_key(&file(i))),
            acts.map(|i| {
                let backup = user.join("backup").join(format!("{}.trace", file(i)));
                if backup.exists() {
                    assert_eq!(fs::read(backup).unwrap(), original[usize::from(i - 1)]);
                    true
                } else {
                    false
                }
            }),
        )
    };
    let inspect = || {
        let review = review_broken_guide(&dirs, &pack);
        let ok = review.is_none();
        let conflict = review.as_ref().is_some_and(|r| {
            r.diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::ConflictingCopies)
        });
        let copies = review.map(|r| r.copies).unwrap_or_default();
        let targets = acts.map(|i| copies.contains_key(&i));
        (copies, ((ok, conflict, targets), disk()))
    };
    let mut trace = Trace::new(name);
    let (mut copies, initial) = inspect();
    trace.step("InspectBroken", kind, initial);
    for &step in steps {
        match step {
            Review(fixed) => {
                if fixed != 0 {
                    fs::copy(guide.join(file(fixed)), user.join(file(fixed))).unwrap();
                }
                let (reviewed, state) = inspect();
                copies = reviewed;
                trace.step("ReviewBroken", fixed, state);
            }
            FixPending(act) => {
                fs::copy(guide.join(file(act)), user.join(file(act))).unwrap();
                trace.step("FixPending", act, disk());
            }
            Reset(act) | Block(act) => {
                let blocked = matches!(step, Block(_));
                let stamp = if blocked { "busy" } else { "trace" };
                let previous = user.join("backup").join(format!("{}.busy", file(act)));
                if blocked {
                    fs::create_dir_all(user.join("backup")).unwrap();
                    fs::write(&previous, "retained").unwrap();
                }
                let result = reset_act_if_matches(act, &user, &metadata, stamp, copies[&act]);
                if blocked {
                    assert!(result.is_err());
                    assert_eq!(fs::read(previous).unwrap(), b"retained");
                }
                trace.step(
                    "ResetAct",
                    (act, blocked),
                    (matches!(result, Ok(true)), disk()),
                );
            }
            Recheck => trace.step("RecheckBatch", "", inspect().1),
            Dismiss => trace.step("DismissBroken", "", disk()),
        }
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
    use Repair::*;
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
            repair(
                "repair_both",
                "both",
                &[Review(0), Reset(1), Reset(2), Recheck],
            ),
            repair("repair_cancel", "both", &[Dismiss]),
            repair(
                "repair_partial_cancel",
                "both",
                &[Review(0), Reset(1), Block(2), Dismiss],
            ),
            repair(
                "repair_partial_retry",
                "both",
                &[Review(0), Reset(1), Block(2), Review(0), Reset(2), Recheck],
            ),
            repair("repair_user_fixed", "both", &[Review(1), Reset(2), Recheck]),
            repair(
                "repair_after_review",
                "both",
                &[Review(0), Reset(1), FixPending(2), Reset(2), Review(0)],
            ),
            repair(
                "repair_fixed_during_retry",
                "both",
                &[Review(0), Reset(1), Block(2), Review(2)],
            ),
            repair(
                "repair_latent",
                "latent",
                &[Review(0), Reset(1), Recheck, Review(0), Reset(2), Recheck],
            ),
            repair("repair_refused", "conflict", &[]),
            scan("no_directory", false),
            scan("blocked", true),
        ],
    );
}
