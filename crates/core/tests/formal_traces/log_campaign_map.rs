use std::{
    io::ErrorKind,
    time::{Duration, Instant},
};

use exile_core::{
    datapack::Names,
    game::Game,
    log::{
        LogEvent, parse_line,
        tail::{FileIdentity, MAX_PARTIAL, TailState, scan_startup},
    },
    map_tracker::{AreaKind, MapTracker, classify_area},
    timer::{CampaignTimer, Split},
};

use super::{Trace, export};

#[path = "log_campaign_map/stream.rs"]
mod stream;

const FILE: FileIdentity = FileIdentity {
    volume: 1,
    index: 1,
};

fn choose(name: &'static str, lane: &str) -> Trace {
    let mut trace = Trace::new(name);
    trace.step("Choose", lane, lane);
    trace
}

fn scan_retry() -> Trace {
    let mut trace = choose("scan_retry", "scan");
    let data = b"[synthetic] Web root: https://example.invalid/patch/3.28.0/\n";
    for (cancel, eof) in [(true, true), (false, true), (false, false)] {
        let result = scan_startup(
            FILE,
            data.len() as u64,
            || cancel,
            |_, buffer| {
                assert!(!cancel);
                if eof {
                    return Ok(0);
                }
                buffer.copy_from_slice(data);
                Ok(data.len())
            },
        );
        let status = match result {
            Err(e) if e.kind() == ErrorKind::Interrupted => "cancelled",
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => "short",
            Err(e) => panic!("{e}"),
            Ok((_, patch)) => {
                assert_eq!(patch.as_deref(), Some("3.28.0"));
                "ready"
            }
        };
        trace.step("ScanStartup", (cancel, eof), status);
    }
    trace
}

fn split_scan(name: &'static str, failure: &str, change: &str) -> Trace {
    use std::cell::Cell;

    let mut trace = choose(name, "blocks");
    let mut data = b"\n[synthetic] Web root: https://example.invalid/patch/3.28.0/\n".to_vec();
    let suffix = b"\n[synthetic] Connec";
    data.resize(MAX_PARTIAL + 16 - suffix.len(), b'x');
    data.extend_from_slice(suffix);
    let len = data.len() as u64;

    for fault in [failure, "ok"] {
        if fault.is_empty() {
            continue;
        }
        let polls = Cell::new(0);
        let mut calls = 0;
        let result = scan_startup(
            FILE,
            len,
            || {
                polls.set(polls.get() + 1);
                polls.get() == 2 && fault == "cancel"
            },
            |offset, buf| {
                calls += 1;
                let n = match calls {
                    1 => buf.len(),
                    2 => 3,
                    3 => {
                        assert_eq!((offset, buf.len()), (3, 13));
                        match fault {
                            "eof" => return Ok(0),
                            "error" => return Err(std::io::Error::other("synthetic")),
                            _ => buf.len(),
                        }
                    }
                    _ => panic!("unexpected startup read"),
                };
                let start = offset as usize;
                buf[..n].copy_from_slice(&data[start..start + n]);
                if calls <= 2 {
                    trace.step(
                        if calls == 1 {
                            "ReadSuffix"
                        } else {
                            "ReadFragment"
                        },
                        "",
                        (offset, buf.len(), n, polls.get()),
                    );
                }
                Ok(n)
            },
        );
        let (status, tail, found) = match result {
            Err(e) if e.kind() == ErrorKind::Interrupted => ("cancelled", None, false),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => ("short", None, false),
            Err(e) if e.kind() == ErrorKind::Other => ("failed", None, false),
            Err(e) => panic!("{e}"),
            Ok((tail, patch)) => ("ready", Some(tail), patch.as_deref() == Some("3.28.0")),
        };
        trace.step("FinishBlocks", fault, (status, polls.get(), calls, found));
        assert_eq!(tail.is_some(), fault == "ok");
        if let Some(mut tail) = tail {
            let (file, size) = match change {
                "same" => (FILE, len),
                "rotate" => (FileIdentity { index: 2, ..FILE }, len),
                "truncate" => (FILE, len - 1),
                _ => unreachable!(),
            };
            let offset = tail.next_offset(file, size);
            let continuation = b"ted to test.login.invalid\r\n";
            let chunk = tail.on_bytes(continuation);
            let login = chunk
                .lines
                .iter()
                .filter(|s| parse_line(s) == Some(LogEvent::LoginServerConnected))
                .count();
            trace.step("ResumeSuffix", change, (offset, chunk.lines.len(), login));
            trace.step(
                "RevisitSource",
                continuation.len(),
                tail.next_offset(FILE, len + continuation.len() as u64),
            );
        }
    }
    trace
}

fn line_limit() -> Trace {
    let mut trace = choose("line_limit", "tail");
    let mut tail = TailState::at_end(FILE, 0);
    let full = vec![b'x'; MAX_PARTIAL];
    for bytes in [full.as_slice(), b"y", b"z", b"\n", &full, b"\n"] {
        let chunk = tail.on_bytes(bytes);
        assert!(chunk.lines.len() <= 1);
        let op = if bytes == b"\n" {
            "TailNewline"
        } else {
            "TailAppend"
        };
        trace.step(
            op,
            bytes.len(),
            (chunk.oversized, chunk.lines.first().map_or(0, String::len)),
        );
    }
    trace
}

fn rotation() -> Trace {
    let mut trace = choose("rotation", "reader");
    let mut tail = TailState::at_end(FILE, 0);
    trace.step("ReadPrefix", "", tail.on_bytes(b"discard").lines.len());
    let next = FileIdentity { index: 2, ..FILE };
    trace.step("ResetTail", "", tail.next_offset(next, 200));
    trace.step(
        "ReadPrefix",
        "",
        tail.on_bytes(b"[synthetic] Connec").lines.len(),
    );
    let chunk = tail.on_bytes(b"ted to test.login.invalid\r\n");
    trace.step("ReadDelimiter", "", chunk.lines.len());
    assert_eq!(
        parse_line(&chunk.lines[0]),
        Some(LogEvent::LoginServerConnected)
    );
    trace
}

fn campaign(name: &'static str, tick_at: usize) -> Trace {
    let mut trace = choose(name, "core");
    let mut timer = CampaignTimer::default();
    let game = Game::Poe2;
    let observe = |timer: &CampaignTimer| {
        (
            timer.has_started(),
            timer.is_completed(),
            timer.display(game, false).total,
            timer.cumulative_splits().len(),
        )
    };
    for i in 0..=3 {
        if i == tick_at {
            timer.elapse(Duration::from_secs(1));
            trace.step("CoreElapse", 1, observe(&timer));
        }
        match i {
            0 => {
                assert!(timer.start(|| "synthetic".into()));
                trace.step("StartCampaign", "", observe(&timer));
            }
            1 => {
                for act in 2..=6 {
                    assert_eq!(timer.enter_area(game, act, false), Split::Advanced);
                }
                trace.step("CampaignArea", 6, observe(&timer));
            }
            2 => {
                assert_eq!(timer.enter_area(game, 10, false), Split::Completed);
                trace.step("CampaignArea", 10, observe(&timer));
            }
            _ => assert!(!timer.start(|| unreachable!())),
        }
    }
    trace
}

enum Input {
    Area(&'static str, &'static str, u64),
    Unseeded(&'static str),
    Town,
    Name(u8, &'static str),
    Login,
    Death,
    Finish,
    FinishId(u64),
    EndTracking,
    Sample(bool),
    Pause,
    Drain,
}

impl Input {
    fn log_line(&self) -> Option<String> {
        let (kind, body) = match self {
            Self::Area(_, id, seed) => (
                "DEBUG",
                format!("Generating level 80 area \"{id}\" with seed {seed}"),
            ),
            Self::Unseeded(suffix) => (
                "DEBUG",
                format!("Generating level 80 area \"MapA\"{suffix}"),
            ),
            Self::Town => (
                "DEBUG",
                "Generating level 65 area \"G_Endgame_Town\" with seed 1".into(),
            ),
            Self::Name(_, text) => ("INFO", format!(": {text}에 진입했습니다.")),
            Self::Login => ("INFO", "Connected to test.login.invalid in 5ms.".into()),
            Self::Death => ("INFO", ": 가짜 님이 사망했습니다.".into()),
            Self::Finish
            | Self::FinishId(_)
            | Self::EndTracking
            | Self::Sample(_)
            | Self::Pause
            | Self::Drain => return None,
        };
        Some(format!(
            "2026/01/01 00:00:00 1 00000000 [{kind} Client 1] {body}\r\n"
        ))
    }
}

fn maps(name: &'static str, lane: &str, inputs: &[Input]) -> Trace {
    let mut trace = choose(name, lane);
    let game = if matches!(lane, "respawn" | "names") {
        Game::Poe2
    } else {
        Game::Poe1
    };
    let mut tracker = MapTracker::for_game(game);
    let names = Names::default();
    let mut now = Instant::now();
    let recent = Some(Duration::ZERO);
    let bytes: String = inputs.iter().filter_map(Input::log_line).collect();
    let mut events = stream::checked(bytes.as_bytes());
    let generated = |id: &str, level, seed| LogEvent::AreaGenerated {
        area: id.into(),
        level,
        seed,
    };
    for input in inputs {
        let (op, arg, expected) = match input {
            Input::Area(key, id, seed) => ("Generate", *key, generated(id, 80, Some(*seed))),
            Input::Unseeded(_) => ("Generate", "U", generated("MapA", 80, None)),
            Input::Town => ("LeaveMap", "", generated("G_Endgame_Town", 65, Some(1))),
            Input::Login => ("ConnectLogin", "", LogEvent::LoginServerConnected),
            Input::Death => (
                "DieInMap",
                "",
                LogEvent::PlayerDeath {
                    character: "가짜".into(),
                },
            ),
            Input::Name(_, text) => (
                "EnterName",
                "",
                LogEvent::AreaEntered {
                    name: (*text).into(),
                },
            ),
            Input::Sample(foreground) => {
                now += Duration::from_secs(1);
                let changed = tracker.sample(now, *foreground, recent);
                let current = tracker.snapshot().current.unwrap();
                trace.step(
                    "SampleMap",
                    foreground,
                    (changed, current.elapsed_secs, current.active),
                );
                continue;
            }
            Input::Pause => {
                let stopped = tracker.on_log_paused(now, true, recent);
                let current = tracker.snapshot().current.unwrap();
                trace.step(
                    "PauseMap",
                    "",
                    (stopped, current.elapsed_secs, current.active),
                );
                continue;
            }
            Input::Finish | Input::FinishId(_) | Input::EndTracking => {
                let (op, generation, ok) = if matches!(input, Input::EndTracking) {
                    ("EndTracking", 0, tracker.finish_active(now, true, recent))
                } else {
                    let generation = if let Input::FinishId(id) = input {
                        *id
                    } else {
                        tracker.snapshot().current.unwrap().generation
                    };
                    let ok = tracker.finish_active_generation(generation, now, true, recent);
                    ("FinishMap", generation, ok)
                };
                trace.step(
                    op,
                    generation,
                    (
                        ok,
                        tracker.has_active(),
                        tracker.session_stats().completed_runs,
                    ),
                );
                continue;
            }
            Input::Drain => {
                trace.step("FlushCsv", "", tracker.take_run_changes().finished.len());
                assert!(tracker.take_run_changes().finished.is_empty());
                continue;
            }
        };
        let event = events.next().expect("missing parsed line");
        assert_eq!(event, expected);
        if matches!(input, Input::Town)
            && let LogEvent::AreaGenerated { area, .. } = &event
        {
            assert_eq!(
                classify_area(game, area, &names, tracker.is_ticking()),
                AreaKind::Town
            );
        }
        let changed = tracker.on_log(&event, &names, now, true, recent, || "synthetic".into());
        let snapshot = tracker.snapshot();
        let current = snapshot.current.as_ref();
        if matches!(input, Input::Death) {
            assert_eq!(current.unwrap().deaths, 1);
        }
        let label = current.map_or(0, |m| match m.name.as_str() {
            "절벽" => 1,
            "점술" => 2,
            "해변" => 3,
            _ => {
                assert_eq!(m.name, m.area_id);
                0
            }
        });
        let view = (
            current.map_or(0, |m| m.generation),
            current.map_or("", |m| m.area_id.as_str()),
            current.is_some_and(|m| m.active),
            label,
            snapshot.stats.completed_runs,
        );
        if let Input::Name(origin, _) = input {
            trace.step(op, origin, (changed, view));
        } else if matches!(input, Input::Area(..) | Input::Unseeded(_)) {
            let seeded = matches!(event, LogEvent::AreaGenerated { seed: Some(_), .. });
            trace.step(op, arg, (seeded, view));
        } else {
            trace.step(op, arg, view);
        }
    }
    assert_eq!(events.next(), None);
    trace
}

fn seed_cache(name: &'static str, same_area: bool) -> Trace {
    let mut trace = choose(name, "fifo");
    let mut tracker = MapTracker::for_game(Game::Poe1);
    let names = Names::default();
    let now = Instant::now();
    let recent = Some(Duration::ZERO);
    let visit = |tracker: &mut MapTracker, trace: &mut Trace, area: &str, seed: u64, level: u32| {
        let line = format!("[synthetic] Generating level {level} area \"{area}\" with seed {seed}");
        let event = parse_line(&line).unwrap();
        let changed = tracker.on_log(&event, &names, now, true, recent, || format!("run-{seed}"));
        let snapshot = tracker.snapshot();
        let current = snapshot.current.as_ref();
        trace.step(
            "CacheVisit",
            (area, seed, level),
            (
                changed,
                current.map_or(0, |m| m.generation),
                current.map_or("", |m| m.area_id.as_str()),
                current.map_or(0, |m| m.level),
                snapshot.stats.completed_runs,
            ),
        );
    };
    let count = if same_area { 65 } else { 1 };
    for seed in 1..=count {
        visit(&mut tracker, &mut trace, "MapA", seed, 80);
        let generation = tracker.active_run().unwrap();
        let ok = tracker.finish_active_generation(generation, now, true, recent);
        trace.step(
            "CacheFinish",
            generation,
            (
                ok,
                tracker.has_active(),
                tracker.session_stats().completed_runs,
            ),
        );
        if matches!(seed, 63 | 64) {
            visit(&mut tracker, &mut trace, "MapA", 1, 81);
        }
    }
    if same_area {
        for seed in 2..=65 {
            visit(&mut tracker, &mut trace, "MapA", seed, 80);
        }
        visit(&mut tracker, &mut trace, "MapA", 1, 80);
    } else {
        visit(&mut tracker, &mut trace, "MapB", 1, 80);
    }
    assert_eq!(tracker.take_run_changes().finished.len(), count as usize);
    trace
}

#[test]
fn log_campaign_map() {
    use Input::*;
    const A: Input = Area("A", "MapA", 1);
    const B: Input = Area("B", "MapB", 2);
    const C: Input = Area("C", "MapC", 3);
    const RESEEDED: Input = Area("A2", "MapA", 3);
    const U: Input = Unseeded("");
    const NA: Input = Name(1, "절벽");
    const NB: Input = Name(2, "점술");
    const NC: Input = Name(3, "해변");
    export(
        "log-campaign-map",
        [
            line_limit(),
            seed_cache("seed_cache_fifo", true),
            seed_cache("same_seed_other_area", false),
            maps(
                "end_tracking",
                "seeded",
                &[A, EndTracking, A, Finish, Drain],
            ),
            maps(
                "map_focus",
                "unseeded",
                &[
                    U,
                    Sample(false),
                    Sample(false),
                    Sample(true),
                    Sample(true),
                    Pause,
                    Sample(true),
                ],
            ),
            maps("seedless_reentry", "unseeded", &[U, Finish, U, Drain]),
            maps("seedless_before_finish", "unseeded", &[U, U, Finish, Drain]),
            maps(
                "malformed_seed_reentry",
                "unseeded",
                &[U, Finish, Unseeded(" with seed 42x"), Drain],
            ),
            maps("seeded_after_finish", "seeded", &[A, Finish, A, Drain]),
            maps("name_before_login", "names", &[A, NA, Login, B, NB, Drain]),
            maps("name_during_login", "names", &[A, Login, NA, B, NB, Drain]),
            maps("name_after_login", "names", &[A, Login, B, NA, NB, Drain]),
            maps("name_during_town", "names", &[A, Town, NA, B, NB, Drain]),
            maps("name_after_town", "names", &[A, Town, B, NA, NB, Drain]),
            maps(
                "name_after_third_map",
                "names",
                &[A, B, NA, C, NB, NC, Drain],
            ),
            maps("name_in_order", "names", &[A, NA, B, NB, C, NC, Drain]),
            maps("name_first_late", "names", &[A, B, NA, NB, C, NC, Drain]),
            maps("name_second_late", "names", &[A, NA, B, C, NB, NC, Drain]),
            maps("name_all_last", "names", &[A, B, C, NA, NB, NC, Drain]),
            maps(
                "name_in_town_order",
                "names",
                &[A, NA, Town, Name(0, "지구라트 피난처"), B, NB, Drain],
            ),
            maps(
                "stale_and_duplicate_finish",
                "seeded",
                &[A, Finish, B, FinishId(1), Finish, FinishId(2), Drain],
            ),
            rotation(),
            scan_retry(),
            split_scan("scan_after_cancel", "cancel", "same"),
            split_scan("scan_after_eof", "eof", "same"),
            split_scan("scan_after_error", "error", "same"),
            split_scan("scan_then_rotate", "", "rotate"),
            split_scan("scan_then_truncate", "", "truncate"),
            campaign("inactive", 0),
            campaign("advance", 1),
            campaign("finished", 3),
            maps("cached", "seeded", &[A, Finish, B, A, B, Finish, Drain]),
            maps("login", "seeded", &[A, Login, A, Finish, Drain]),
            maps("current_name", "names", &[A, NA, B, NB, Drain]),
            maps("late_name", "names", &[A, B, NA, NB, Drain]),
            maps("respawn", "respawn", &[A, Death, RESEEDED, Login, A, Drain]),
            maps(
                "sanctum",
                "sanctum",
                &[
                    Area("A", "SanctumRoom", 1),
                    Area("A2", "SanctumRoom", 2),
                    Finish,
                    Drain,
                ],
            ),
        ],
    );
}
