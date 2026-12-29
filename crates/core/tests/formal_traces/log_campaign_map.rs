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
    map_tracker::MapTracker,
    timer::{CampaignTimer, Split},
};

use super::{Trace, export};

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
    Name(u8),
    Login,
    Death,
    Finish,
    FinishId(u64),
    EndTracking,
    Unseeded,
    Sample(bool),
    Pause,
    Drain,
}

fn maps(name: &'static str, lane: &str, inputs: &[Input]) -> Trace {
    let mut trace = choose(name, lane);
    let game = if lane == "respawn" {
        Game::Poe2
    } else {
        Game::Poe1
    };
    let mut tracker = MapTracker::for_game(game);
    let names = Names::default();
    let mut now = Instant::now();
    let recent = Some(Duration::ZERO);
    for input in inputs {
        let (op, arg, line) = match input {
            Input::Area(key, id, seed) => (
                "Generate",
                *key,
                format!("Generating level 80 area \"{id}\" with seed {seed}"),
            ),
            Input::Unseeded => ("Generate", "U", "Generating level 80 area \"MapA\"".into()),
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
            Input::Name(origin) => (
                "EnterName",
                if *origin == 1 { "first" } else { "second" },
                format!(": 방{origin}에 진입했습니다."),
            ),
            Input::Login => ("ConnectLogin", "", "Connected to test.login.invalid".into()),
            Input::Death => ("DieInMap", "", ": 가짜 님이 사망했습니다.".into()),
            Input::EndTracking => {
                let ok = tracker.finish_active(now, true, recent);
                trace.step(
                    "EndTracking",
                    "",
                    (
                        ok,
                        tracker.has_active(),
                        tracker.session_stats().completed_runs,
                    ),
                );
                continue;
            }
            Input::Finish | Input::FinishId(_) => {
                let generation = if let Input::FinishId(id) = input {
                    *id
                } else {
                    tracker.active_run().unwrap()
                };
                let ok = tracker.finish_active_generation(generation, now, true, recent);
                trace.step(
                    "FinishMap",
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
        let event = parse_line(&format!("[synthetic] {line}")).unwrap();
        if matches!(input, Input::Unseeded) {
            assert!(matches!(event, LogEvent::AreaGenerated { seed: None, .. }));
        }
        if let Input::Area(_, id, seed) = input {
            assert_eq!(
                event,
                LogEvent::AreaGenerated {
                    area: (*id).into(),
                    level: 80,
                    seed: Some(*seed)
                }
            );
        }
        tracker.on_log(&event, &names, now, true, recent, || "synthetic".into());
        let snapshot = tracker.snapshot();
        let current = snapshot.current.unwrap();
        if matches!(input, Input::Death) {
            assert_eq!(current.deaths, 1);
        }
        let origin = match current.name.as_str() {
            "방1" => 1,
            "방2" => 2,
            _ => {
                assert_eq!(current.name, current.area_id);
                0
            }
        };
        trace.step(
            op,
            arg,
            (
                current.generation,
                current.area_id,
                current.active,
                origin,
                snapshot.stats.completed_runs,
            ),
        );
    }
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
    const RESEEDED: Input = Area("A2", "MapA", 3);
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
                    Unseeded,
                    Sample(false),
                    Sample(false),
                    Sample(true),
                    Sample(true),
                    Pause,
                    Sample(true),
                ],
            ),
            maps(
                "seedless_reentry",
                "unseeded",
                &[Unseeded, Finish, Unseeded, Drain],
            ),
            maps("name_after_login", "names", &[A, Login, B, Name(1), Drain]),
            maps(
                "name_after_third_map",
                "names",
                &[A, B, Name(1), Area("C", "MapC", 3), Name(2), Drain],
            ),
            maps(
                "stale_and_duplicate_finish",
                "seeded",
                &[A, Finish, B, FinishId(1), Finish, FinishId(2), Drain],
            ),
            rotation(),
            scan_retry(),
            campaign("inactive", 0),
            campaign("advance", 1),
            campaign("finished", 3),
            maps("cached", "seeded", &[A, Finish, B, A, B, Finish, Drain]),
            maps("login", "seeded", &[A, Login, A, Finish, Drain]),
            maps("current_name", "names", &[A, Name(1), B, Name(2), Drain]),
            maps("late_name", "names", &[A, B, Name(1), Drain]),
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
