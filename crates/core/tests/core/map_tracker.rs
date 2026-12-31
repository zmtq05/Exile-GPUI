use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime},
};

use exile_core::{
    datapack::{AreaEntry, NameEntry, Names},
    log::LogEvent,
    map_tracker::{
        ActiveMapSnapshot, AreaKind, LeagueMechanic, MAP_RUNS_CSV_HEADER, MAX_MAP_NOTES,
        MAX_RECENT_RUNS, MapAreaStat, MapHistoryStats, MapNote, MapRunKey, MapRunRecord,
        MapSessionStats, MapTracker, MapTrackerSnapshot, MechanicStat, RunDay, apply_map_run_notes,
        classify_area, hides_act_guide, map_run_row, mechanic_stats, parse_all_map_runs_csv,
        parse_map_history_csv, run_stamp, run_time_label, sanitize_map_note,
    },
};

const MAP: &str = "Map가짜회랑";
const HIDEOUT: &str = "MapHideout가짜_Claimable";
const TOWN: &str = "Map가짜마을";
const SIDE: &str = "MapSideArea가짜";
const STAMP: &str = "2026-01-01T00:00:00Z";
const INPUT: Option<Duration> = Some(Duration::ZERO);

fn area(id: &str, seed: Option<u64>) -> LogEvent {
    LogEvent::AreaGenerated {
        level: 80,
        area: id.into(),
        seed,
    }
}

fn entered(name: &str) -> LogEvent {
    LogEvent::AreaEntered {
        name: name.to_owned(),
    }
}

fn death() -> LogEvent {
    LogEvent::PlayerDeath {
        character: "가짜인물".into(),
    }
}

fn log(tracker: &mut MapTracker, names: &Names, now: Instant, event: LogEvent) -> bool {
    tracker.on_log(&event, names, now, true, INPUT, || STAMP.to_owned())
}

fn add_area(names: &mut Names, id: &str, ko: &str, is_town: bool) {
    names.areas.insert(
        id.into(),
        AreaEntry {
            en: "Mock area".to_owned(),
            ko: ko.to_owned(),
            act: 0,
            is_town,
            level: None,
        },
    );
}

#[test]
fn map_events_and_tracker_agree_on_reentry_and_replacement() {
    use exile_core::map_events::{MapEventStep, MapEvents};
    use exile_core::settings::MapEventsSettings;
    let settings = MapEventsSettings {
        enabled: true,
        hideout: true,
        ..Default::default()
    };
    let mut names = Names::default();
    add_area(&mut names, TOWN, "마을", true);
    let now = Instant::now();
    for (seed, next, level, same) in [
        (Some(7), Some(7), 81, true),
        (Some(7), Some(8), 80, false),
        (Some(7), None, 80, false),
        (None, None, 80, true),
        (None, None, 81, false),
    ] {
        let mut tracker = MapTracker::new();
        let mut events = MapEvents::default();
        let map = "MapWorldsSummit";
        let first = area(map, seed);
        events.on_log(&first, &settings);
        log(&mut tracker, &names, now, first);
        let run = tracker.active_run().unwrap();
        let Some(MapEventStep::CheckHideoutLater(check)) =
            events.on_log(&LogEvent::HideoutSpawned, &settings)
        else {
            panic!("missing check")
        };
        for event in [
            area(TOWN, seed),
            area(HIDEOUT, seed),
            LogEvent::AreaGenerated {
                area: map.into(),
                level,
                seed: next,
            },
        ] {
            events.on_log(&event, &settings);
            log(&mut tracker, &names, now, event);
        }
        assert_eq!(tracker.active_run() == Some(run), same);
        assert_eq!(
            events.hideout_due(check).is_some(),
            same,
            "{seed:?} -> {next:?}, level {level}"
        );
    }
}

#[test]
fn maps_side_areas_and_hideouts_count_as_mapping() {
    for (kind, mapping) in [
        (AreaKind::Map, true),
        (AreaKind::Side, true),
        (AreaKind::Hideout, true),
        (AreaKind::Town, false),
        (AreaKind::Other, false),
    ] {
        assert_eq!(kind.is_mapping(), mapping, "{kind:?}");
    }
}

#[test]
fn classification_respects_precedence_and_run_location() {
    let mut names = Names::default();
    for id in [
        HIDEOUT,
        TOWN,
        "2_11_endgame_town_가짜",
        "G_Endgame_Town_가짜",
    ] {
        add_area(&mut names, id, "가짜마을", true);
    }

    for (id, outside, inside) in [
        (HIDEOUT, AreaKind::Hideout, AreaKind::Hideout),
        (TOWN, AreaKind::Town, AreaKind::Town),
        ("2_11_endgame_town_가짜", AreaKind::Town, AreaKind::Town),
        ("G_Endgame_Town_가짜", AreaKind::Town, AreaKind::Town),
        (SIDE, AreaKind::Other, AreaKind::Side),
        ("MapLeaguePortal", AreaKind::Other, AreaKind::Side),
        (MAP, AreaKind::Map, AreaKind::Map),
        ("가짜보조지역", AreaKind::Other, AreaKind::Side),
        ("HeistBunker1", AreaKind::Map, AreaKind::Map),
        ("SanctumFoyer_1_1", AreaKind::Hideout, AreaKind::Hideout),
        ("HeistHub", AreaKind::Hideout, AreaKind::Hideout),
        ("Menagerie_Hub", AreaKind::Hideout, AreaKind::Hideout),
        ("ExpeditionRottingTemple", AreaKind::Map, AreaKind::Map),
        ("MavenHub", AreaKind::Map, AreaKind::Map),
        ("Synthesis_Main", AreaKind::Map, AreaKind::Map),
        ("AtlasExilesBoss5", AreaKind::Map, AreaKind::Map),
        ("AbyssLeague", AreaKind::Other, AreaKind::Side),
        (
            "EndGame_Labyrinth_trials_spikes",
            AreaKind::Other,
            AreaKind::Side,
        ),
        ("1_1_1", AreaKind::Other, AreaKind::Side),
    ] {
        assert_eq!(
            classify_area(exile_core::game::Game::Poe1, &id.into(), &names, false),
            outside,
            "{id}"
        );
        assert_eq!(
            classify_area(exile_core::game::Game::Poe1, &id.into(), &names, true),
            inside,
            "{id}"
        );
    }
}

#[test]
fn act_guide_hides_in_maps_and_ascendancy_trials_only() {
    use exile_core::game::Game;

    let mut names = Names::default();
    add_area(&mut names, HIDEOUT, "가짜은신처", false);
    add_area(&mut names, TOWN, "가짜마을", true);
    for id in [
        "1_1_2",
        "Labyrinth_Airlock",
        "G2_13",
        "G3_10",
        "G3_10_Airlock",
        "G4_4_3",
        "Sanctum_1",
        "Abyss_Depths1",
    ] {
        add_area(&mut names, id, "가짜지역", false);
        names.areas.get_mut(&id.into()).unwrap().act = 1;
    }

    for (game, id, hidden) in [
        (Game::Poe1, HIDEOUT, Some(false)),
        (Game::Poe1, TOWN, Some(false)),
        (Game::Poe1, "1_1_2", Some(false)),
        (Game::Poe1, "Labyrinth_Airlock", Some(false)),
        (Game::Poe1, MAP, Some(true)),
        (Game::Poe1, SIDE, Some(true)),
        (Game::Poe1, "1_Labyrinth_boss_3", Some(true)),
        (Game::Poe1, "EndGame_Labyrinth_boss_3", Some(true)),
        (Game::Poe1, "EndGame_Labyrinth_trials_spikes", Some(true)),
        (Game::Poe1, "AbyssLeague", None),
        (Game::Poe2, "G2_13", Some(false)),
        (Game::Poe2, "G3_10_Airlock", Some(false)),
        (Game::Poe2, "G4_4_3", Some(false)),
        (Game::Poe2, "G_Endgame_Town", Some(false)),
        (Game::Poe2, MAP, Some(true)),
        (Game::Poe2, "Sanctum_1", Some(true)),
        (Game::Poe2, "Sanctum_4_Foyer_3", Some(true)),
        (Game::Poe2, "G3_10", Some(true)),
        (Game::Poe2, "Abyss_Depths1", None),
    ] {
        assert_eq!(hides_act_guide(game, &id.into(), &names), hidden, "{id}");
    }
}

#[test]
fn side_areas_and_portal_reentry_keep_the_same_run() {
    let mut names = Names::default();
    add_area(&mut names, MAP, "가짜데이터팩맵", false);
    add_area(&mut names, TOWN, "가짜마을", true);
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut tracker = MapTracker::new();

    assert!(log(&mut tracker, &names, start, area(MAP, Some(42))));
    assert!(tracker.snapshot().current.is_some());
    assert!(tracker.is_ticking());
    assert_eq!(tracker.snapshot().current.unwrap().name, "가짜데이터팩맵");
    assert!(log(&mut tracker, &names, start, entered(" 가짜로그맵 \t")));
    assert!(
        !tracker.on_log(&area(MAP, Some(42)), &names, start, true, INPUT, || {
            panic!("duplicate generation must not stamp a new run")
        })
    );
    assert!(log(&mut tracker, &names, start, death()));

    assert!(log(&mut tracker, &names, at(2_250), area(SIDE, Some(7))));
    assert!(tracker.is_ticking());
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 2);
    assert!(!log(
        &mut tracker,
        &names,
        at(2_250),
        entered("가짜자식지역")
    ));
    assert!(log(&mut tracker, &names, at(3_000), death()));
    assert!(log(&mut tracker, &names, at(4_000), area(MAP, Some(42))));
    assert_eq!(tracker.snapshot().current.unwrap().portals, 1);
    assert!(!log(
        &mut tracker,
        &names,
        at(4_000),
        entered("가짜다른이름")
    ));

    assert!(log(&mut tracker, &names, at(5_500), area(TOWN, None)));
    assert!(tracker.snapshot().current.is_some());
    assert!(!tracker.is_ticking());
    let outside = tracker.snapshot().current.unwrap();
    assert!(!outside.active);
    assert_eq!(outside.elapsed_secs, 5);
    assert!(!log(&mut tracker, &names, at(6_000), entered("가짜마을")));
    assert!(!log(&mut tracker, &names, at(6_000), death()));
    assert!(!log(&mut tracker, &names, at(20_000), area(SIDE, Some(7))));
    assert!(!tracker.sample(at(99_000), true, INPUT));

    assert!(tracker.on_log(
        &area(MAP, Some(42)),
        &names,
        at(100_000),
        true,
        INPUT,
        || { panic!("portal re-entry must keep the original stamp") }
    ));
    assert!(tracker.sample(at(100_500), true, INPUT));
    let snapshot = tracker.snapshot();
    assert_eq!(snapshot.stats, MapSessionStats::default());
    assert!(snapshot.recent_runs.is_empty());
    assert_eq!(
        snapshot.current,
        Some(ActiveMapSnapshot {
            generation: 1,
            area_id: MAP.to_owned(),
            name: "가짜로그맵".to_owned(),
            level: 80,
            elapsed_secs: 6,
            deaths: 2,
            portals: 2,
            mechanics: Vec::new(),
            active: true,
        })
    );
    assert!(log(&mut tracker, &names, at(101_500), area(HIDEOUT, None)));
    assert!(tracker.finish_active(at(200_000), true, INPUT));
    assert_eq!(
        tracker.snapshot().recent_runs,
        [MapRunRecord {
            started_at: STAMP.to_owned(),
            area_id: MAP.to_owned(),
            name: "가짜로그맵".to_owned(),
            level: 80,
            elapsed_secs: 7,
            deaths: 2,
            portals: 2,
            mechanics: Vec::new(),
            note: String::new(),
        }]
    );
}

#[test]
fn excluding_side_time_keeps_nested_areas_deaths_reset_and_same_seed_reentry() {
    let names = Names::default();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    for disable_inside in [false, true] {
        let mut tracker = MapTracker::new();
        tracker.set_track_side_areas(disable_inside);
        log(&mut tracker, &names, at(0), area(MAP, Some(1)));
        log(&mut tracker, &names, at(5), area(SIDE, None));
        if disable_inside {
            tracker.set_track_side_areas(false);
        }

        log(&mut tracker, &names, at(15), area("MapLeaguePortal", None));
        assert!(tracker.is_ticking());
        assert!(log(&mut tracker, &names, at(20), death()));
        let side = tracker.snapshot().current.unwrap();
        assert!(side.active);
        assert_eq!(side.deaths, 1);
        assert_eq!(side.elapsed_secs, 5);
        tracker.reset_session(at(25), true, INPUT);
        assert_eq!(tracker.snapshot().current, Some(side));
        assert!(tracker.take_run_changes().finished.is_empty());

        log(&mut tracker, &names, at(30), area(MAP, Some(1)));
        assert!(tracker.sample(at(32), true, INPUT));
        let returned = tracker.snapshot().current.unwrap();
        assert!(returned.active);
        assert_eq!(returned.portals, 1);
        assert_eq!(returned.deaths, 1);
        assert_eq!(returned.elapsed_secs, 7);
    }
}

#[test]
fn toggling_side_time_inside_a_side_area_resumes_and_stops_the_clock() {
    let names = Names::default();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let mut tracker = MapTracker::new();
    tracker.set_track_side_areas(false);
    log(&mut tracker, &names, at(0), area(MAP, Some(1)));
    log(&mut tracker, &names, at(5), area(SIDE, None));
    assert!(!tracker.sample(at(10), true, INPUT));
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 5);

    tracker.set_track_side_areas(true);
    assert!(!tracker.sample(at(15), true, INPUT));
    tracker.set_track_side_areas(true);
    assert!(tracker.sample(at(17), true, INPUT));
    assert!(log(
        &mut tracker,
        &names,
        at(18),
        area("MapLeaguePortal", None)
    ));
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 8);

    tracker.set_track_side_areas(false);
    assert!(!tracker.sample(at(25), true, INPUT));
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 8);
    log(&mut tracker, &names, at(30), area(MAP, Some(1)));
    assert!(tracker.sample(at(32), true, INPUT));
    let returned = tracker.snapshot().current.unwrap();
    assert_eq!(returned.portals, 1);
    assert_eq!(returned.elapsed_secs, 10);
}

#[test]
fn entering_a_side_area_before_localization_preserves_the_fallback() {
    let names = Names::default();
    let mut tracker = MapTracker::default();
    let now = Instant::now();
    for event in [
        death(),
        entered("가짜미추적지역"),
        area(SIDE, None),
        area(HIDEOUT, None),
        LogEvent::LevelUp {
            character: "가짜인물".to_owned(),
            level: 2,
        },
        LogEvent::WebRoot {
            patch: "0.0.0".to_owned(),
        },
    ] {
        assert!(!log(&mut tracker, &names, now, event));
    }
    assert!(!tracker.finish_active(now, true, INPUT));
    assert_eq!(tracker.snapshot(), MapTrackerSnapshot::default());

    assert!(log(&mut tracker, &names, now, area(MAP, None)));
    assert!(!log(&mut tracker, &names, now, area("가짜보조지역", None)));
    assert!(!log(&mut tracker, &names, now, entered("가짜자식지역")));
    assert_eq!(tracker.snapshot().current.unwrap().name, MAP);

    assert!(!log(&mut tracker, &names, now, area(MAP, None)));
    assert!(!log(&mut tracker, &names, now, entered("가짜지역이름")));
    assert_eq!(tracker.snapshot().current.unwrap().name, MAP);
}

#[test]
fn reentry_after_a_missing_first_name_preserves_the_fallback() {
    let mut names = Names::default();
    add_area(&mut names, MAP, "가짜데이터팩맵", false);
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    assert!(log(&mut tracker, &names, now, area(MAP, Some(42))));
    assert!(log(&mut tracker, &names, now, area(HIDEOUT, None)));
    assert!(log(&mut tracker, &names, now, area(MAP, Some(42))));
    assert!(!log(&mut tracker, &names, now, entered("가짜덮어쓰기")));
    assert_eq!(tracker.snapshot().current.unwrap().name, "가짜데이터팩맵");
}

#[test]
fn manually_completed_seeded_map_ignores_reentry_even_after_a_different_instance() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();

    assert!(log(&mut tracker, &names, now, area(MAP, Some(41))));
    let generation = tracker.snapshot().current.unwrap().generation;
    assert!(tracker.finish_active_generation(generation, now, true, INPUT));
    assert_eq!(tracker.take_run_changes().finished.len(), 1);

    log(&mut tracker, &names, now, area(HIDEOUT, None));
    tracker.reset_session(now, true, INPUT);
    assert!(!log(&mut tracker, &names, now, area(MAP, Some(41))));
    assert!(tracker.snapshot().current.is_none());
    assert!(!tracker.is_ticking());
    assert_eq!(tracker.snapshot().stats.completed_runs, 0);
    assert!(tracker.take_run_changes().finished.is_empty());

    assert!(log(&mut tracker, &names, now, area(MAP, Some(42))));
    assert!(tracker.is_ticking());
    assert_ne!(tracker.snapshot().current.unwrap().generation, generation);
    assert!(tracker.take_run_changes().finished.is_empty());
    let newer = tracker.snapshot().current.unwrap().generation;
    assert!(log(&mut tracker, &names, now, area(MAP, Some(41))));
    assert_eq!(tracker.snapshot().current.unwrap().generation, newer);
    assert!(tracker.finish_active_generation(newer, now, true, INPUT));
    for seed in [41, 42] {
        assert!(!log(&mut tracker, &names, now, area(MAP, Some(seed))));
        assert!(tracker.snapshot().current.is_none());
    }
}

#[test]
fn leaving_a_map_settles_once_and_clears_its_pending_name() {
    let mut names = Names::default();
    add_area(&mut names, TOWN, "마을", true);
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    for exit in [
        area(TOWN, None),
        area("G1_2", None),
        area(MAP, Some(1)),
        LogEvent::LoginServerConnected,
    ] {
        let mut tracker = MapTracker::for_game(exile_core::game::Game::Poe2);
        assert!(log(&mut tracker, &names, start, area(MAP, Some(1))));
        assert!(log(&mut tracker, &names, start, entered("첫 판")));
        let first = tracker.active_run().unwrap();
        assert!(tracker.finish_active_generation(first, start, true, INPUT));
        assert!(log(&mut tracker, &names, start, area(MAP, Some(2))));
        assert!(log(&mut tracker, &names, at(2), exit.clone()));
        assert!(!log(&mut tracker, &names, at(4), exit));
        assert!(!log(&mut tracker, &names, at(5), entered("늦은 이름")));
        let run = tracker.snapshot().current.unwrap();
        assert!(!run.active);
        assert_eq!(run.name, MAP);
        assert_eq!(run.elapsed_secs, 2);
        assert!(log(&mut tracker, &names, at(6), area(MAP, Some(2))));
        assert!(tracker.sample(at(7), true, INPUT));
        assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 3);
    }
}

#[test]
fn visiting_a_finished_seed_excludes_its_time_and_deaths_from_the_retained_run() {
    let names = league_names();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    assert!(log(&mut tracker, &names, start, area(MAP, Some(41))));
    let first = tracker.snapshot().current.unwrap().generation;
    assert!(tracker.finish_active_generation(first, start, true, INPUT));
    assert!(log(&mut tracker, &names, at(1), area(MAP, Some(42))));
    let second = tracker.snapshot().current.unwrap().generation;

    assert!(log(&mut tracker, &names, at(3), area(MAP, Some(41))));
    assert!(!tracker.is_ticking());
    assert!(!tracker.sample(at(5), true, INPUT));
    assert!(!log(&mut tracker, &names, at(5), death()));
    assert!(!log(
        &mut tracker,
        &names,
        at(5),
        dialogue("Fixture Hunter")
    ));
    assert!(log(&mut tracker, &names, at(7), area(MAP, Some(42))));
    assert!(tracker.sample(at(8), true, INPUT));
    let run = tracker.snapshot().current.unwrap();
    assert_eq!(
        (run.generation, run.elapsed_secs, run.deaths),
        (second, 3, 0)
    );
    assert!(run.mechanics.is_empty());
}

#[test]
fn delayed_name_for_previous_generation_does_not_fill_new_map() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    for seed in [41, 42] {
        let line = format!("[fixture] Generating level 80 area \"{MAP}\" with seed {seed}");
        assert!(log(
            &mut tracker,
            &names,
            now,
            exile_core::log::parse_line(&line).unwrap()
        ));
    }
    for name in ["Fixture A", "Fixture B"] {
        let line = format!("[fixture] : {name}에 진입했습니다.");
        assert!(!log(
            &mut tracker,
            &names,
            now,
            exile_core::log::parse_line(&line).unwrap()
        ));
        assert_eq!(tracker.snapshot().current.unwrap().name, MAP);
    }
    assert!(log(&mut tracker, &names, now, area(MAP, Some(43))));
    assert!(log(&mut tracker, &names, now, entered("Fixture C")));
}

#[test]
fn reset_in_hideout_remembers_the_seed_of_the_run_it_finishes() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();

    assert!(log(&mut tracker, &names, now, area(MAP, Some(41))));
    log(&mut tracker, &names, now, area(HIDEOUT, None));
    tracker.reset_session(now, true, INPUT);
    assert_eq!(tracker.take_run_changes().finished.len(), 1);

    assert!(!log(&mut tracker, &names, now, area(MAP, Some(41))));
    assert!(tracker.snapshot().current.is_none());
    assert!(tracker.take_run_changes().finished.is_empty());
    assert!(log(&mut tracker, &names, now, area(MAP, None)));
    assert!(tracker.snapshot().current.is_some());
}

#[test]
fn seedless_maps_split_when_the_level_changes_but_reentry_keeps_the_run() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    log(&mut tracker, &names, at(0), area(MAP, None));
    let first = tracker.snapshot().current.unwrap().generation;
    assert!(tracker.add_note(MapNote::parse("1#첫 지도").unwrap()));
    log(&mut tracker, &names, at(1), death());
    log(&mut tracker, &names, at(3), area(HIDEOUT, None));
    log(&mut tracker, &names, at(20), area(MAP, None));
    let reentry = tracker.snapshot().current.unwrap();
    assert_eq!((reentry.generation, reentry.portals), (first, 2));
    log(&mut tracker, &names, at(23), area(HIDEOUT, None));

    let line = format!("[fixture] Generating level 79 area \"{MAP}\" with seed unavailable");
    let next = exile_core::log::parse_line(&line).unwrap();
    assert!(log(&mut tracker, &names, at(40), next));
    let current = tracker.snapshot().current.unwrap();
    assert_ne!(current.generation, first);
    assert_eq!((current.level, current.portals, current.deaths), (79, 1, 0));
    assert!(
        tracker.snapshot().notes.is_empty(),
        "1# 메모는 한 판 뒤 사라진다"
    );

    assert!(tracker.finish_active(at(42), true, INPUT));
    let snapshot = tracker.snapshot();
    assert_eq!(snapshot.stats.completed_runs, 2);
    assert_eq!(snapshot.stats.total_secs, 8);
    let previous = &snapshot.recent_runs[1];
    assert_eq!((previous.level, previous.elapsed_secs), (80, 6));
    assert_eq!((previous.portals, previous.deaths), (2, 1));
    assert_eq!(previous.note, "첫 지도");
    let csv: String = tracker
        .take_run_changes()
        .finished
        .into_iter()
        .map(|run| map_run_row(&run))
        .collect();
    assert_eq!(parse_all_map_runs_csv(&csv), snapshot.recent_runs);
}

#[test]
fn sanctum_rooms_share_one_run_until_the_floor_changes() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    assert!(tracker.add_note(MapNote::parse("1#첫 층").unwrap()));
    log(&mut tracker, &names, start, area("SanctumCellar", Some(11)));
    let first = tracker.snapshot().current.unwrap().generation;
    log(&mut tracker, &names, at(3), area("SanctumCellar", Some(12)));
    let room = tracker.snapshot();
    assert_eq!(room.stats.completed_runs, 0);
    assert_eq!(room.current.unwrap().generation, first);
    assert_eq!(room.notes[0].runs_left, Some(1));
    assert!(tracker.take_run_changes().finished.is_empty());

    log(&mut tracker, &names, at(8), area("SanctumVaults", Some(12)));
    let next = tracker.snapshot();
    assert_eq!(next.current.unwrap().area_id, "SanctumVaults");
    assert_eq!(next.stats.completed_runs, 1);
    assert!(next.notes.is_empty());
    let finished = tracker.take_run_changes().finished;
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].area_id, "SanctumCellar");
    assert_eq!((finished[0].elapsed_secs, finished[0].portals), (8, 1));
    assert_eq!(finished[0].note, "첫 층");
}

#[test]
fn sanctum_reentry_after_the_foyer_requires_the_last_room_seed() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    let room = |seed| area("SanctumCellar", Some(seed));

    log(&mut tracker, &names, now, room(11));
    let first = tracker.snapshot().current.unwrap().generation;
    log(&mut tracker, &names, now, room(12));
    log(&mut tracker, &names, now, area("SanctumFoyer_1_1", None));
    log(&mut tracker, &names, now, room(12));
    let reentry = tracker.snapshot().current.unwrap();
    assert_eq!((reentry.generation, reentry.portals), (first, 2));

    log(&mut tracker, &names, now, area("SanctumFoyer_1_1", None));
    log(&mut tracker, &names, now, room(13));
    assert_ne!(tracker.snapshot().current.unwrap().generation, first);
    assert_eq!(tracker.take_run_changes().finished.len(), 1);
}

#[test]
fn poe2_respawn_with_a_new_seed_keeps_the_run_and_notes() {
    let names = Names::default();
    let mut tracker = MapTracker::for_game(exile_core::game::Game::Poe2);
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let map = |seed| area("MapAugury", Some(seed));

    tracker.add_note(MapNote::parse("2#보스").unwrap());
    log(&mut tracker, &names, start, map(101));
    let first = tracker.snapshot().current.unwrap().generation;
    log(&mut tracker, &names, at(2), death());
    log(&mut tracker, &names, at(5), map(102));

    let snapshot = tracker.snapshot();
    let run = snapshot.current.unwrap();
    assert_eq!(run.generation, first);
    assert_eq!((run.elapsed_secs, run.deaths, run.portals), (5, 1, 1));
    assert_eq!(snapshot.stats.completed_runs, 0);
    assert_eq!(snapshot.notes[0].runs_left, Some(2));
    assert!(tracker.take_run_changes().finished.is_empty());

    log(&mut tracker, &names, at(6), map(102));
    assert_eq!(tracker.snapshot().current.unwrap().generation, first);
    log(&mut tracker, &names, at(7), map(103));
    assert_ne!(tracker.snapshot().current.unwrap().generation, first);
}

#[test]
fn a_new_seed_still_splits_runs_without_a_direct_poe2_map_respawn() {
    use exile_core::game::Game;
    let names = Names::default();
    let now = Instant::now();
    let start = |game| {
        let mut tracker = MapTracker::for_game(game);
        log(&mut tracker, &names, now, area(MAP, Some(1)));
        tracker
    };
    let check_split = |mut tracker: MapTracker| {
        log(&mut tracker, &names, now, area(MAP, Some(2)));
        assert_eq!(tracker.snapshot().stats.completed_runs, 1);
        assert_eq!(tracker.take_run_changes().finished[0].deaths, 1);
    };

    let mut poe1 = start(Game::Poe1);
    log(&mut poe1, &names, now, death());
    check_split(poe1);

    let mut side = start(Game::Poe2);
    log(&mut side, &names, now, area(SIDE, None));
    log(&mut side, &names, now, death());
    check_split(side);

    for via in [Some("HideoutCanal"), Some(SIDE), None] {
        let mut tracker = start(Game::Poe2);
        log(&mut tracker, &names, now, death());
        if let Some(id) = via {
            log(&mut tracker, &names, now, area(id, None));
        } else {
            tracker.on_log_paused(now, true, INPUT);
        }
        check_split(tracker);
    }
}

#[test]
fn changing_the_seed_or_area_finalizes_the_previous_run() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let other_map = "Map가짜두번째";

    assert!(log(&mut tracker, &names, start, area(MAP, None)));
    assert!(log(&mut tracker, &names, at(1), death()));
    assert!(log(&mut tracker, &names, at(3), area(MAP, Some(42))));
    let second = tracker.snapshot().current.unwrap();
    assert_eq!(
        (second.elapsed_secs, second.deaths, second.portals),
        (0, 0, 1)
    );
    assert!(log(&mut tracker, &names, at(7), area(other_map, Some(42))));
    assert!(tracker.finish_active(at(11), true, INPUT));
    assert!(!tracker.finish_active(at(12), true, INPUT));
    assert!(tracker.snapshot().current.is_none());
    assert!(!tracker.is_ticking());
    assert!(!tracker.sample(at(13), true, INPUT));

    let snapshot = tracker.snapshot();
    assert_eq!(
        snapshot.stats,
        MapSessionStats {
            completed_runs: 3,
            total_secs: 11,
            avg_secs: 3,
            total_deaths: 1,
            total_portals: 3,
        }
    );
    let recent: Vec<_> = snapshot
        .recent_runs
        .iter()
        .map(|run| (run.area_id.as_str(), run.elapsed_secs, run.deaths))
        .collect();
    assert_eq!(recent, [(other_map, 4, 0), (MAP, 4, 0), (MAP, 3, 1)]);
}

#[test]
fn timing_stops_at_the_idle_limit_and_resumes_in_foreground() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    assert!(log(&mut tracker, &names, start, area(MAP, None)));
    assert!(!tracker.sample(start + Duration::from_millis(750), true, None));
    assert!(tracker.sample(at(4), true, Some(Duration::from_secs(4))));
    assert!(tracker.sample(at(15), true, Some(Duration::from_secs(15))));
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 10);
    assert!(!tracker.sample(at(17), false, None));
    assert!(!tracker.sample(at(25), false, INPUT));
    assert!(!tracker.sample(at(30), true, INPUT));
    assert!(tracker.on_log(
        &area(HIDEOUT, None),
        &names,
        at(32),
        false,
        Some(Duration::from_secs(2)),
        || unreachable!(),
    ));
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 12);
}

#[test]
fn reset_in_hideout_finalizes_the_paused_run_and_preserves_pending_escaped_csv() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    assert!(log(&mut tracker, &names, start, area(MAP, None)));
    assert!(!log(&mut tracker, &names, start, entered(MAP)));
    assert!(tracker.on_log(
        &area("Map가짜,\"ID\r\n끝", None),
        &names,
        at(1),
        true,
        INPUT,
        || "가짜,\"시각\r\n끝".to_owned(),
    ));
    assert!(log(
        &mut tracker,
        &names,
        at(1),
        entered("가짜,\"이름\r\n끝")
    ));
    assert!(log(&mut tracker, &names, at(2), death()));
    assert!(log(&mut tracker, &names, at(3), area(HIDEOUT, None)));

    let history = tracker.snapshot().history;
    tracker.reset_session(at(4), true, INPUT);
    let reset = tracker.snapshot();
    assert_eq!(reset.history.total().runs, history.total().runs + 1);
    assert_eq!(
        reset,
        MapTrackerSnapshot {
            history: reset.history.clone(),
            ..Default::default()
        }
    );
    assert!(tracker.snapshot().current.is_none());
    assert!(!tracker.is_ticking());
    let csv = tracker.take_run_changes().finished;
    assert_eq!(csv.len(), 2);
    assert_eq!(
        MAP_RUNS_CSV_HEADER,
        "시작 시각(한국),지역 ID,지역 이름,지역 레벨,소요 시간(초),사망,포털,콘텐츠,메모\n"
    );
    assert_eq!(
        map_run_row(&csv[0]),
        format!("\"{STAMP}\",\"{MAP}\",\"{MAP}\",80,1,0,1,\"\",\"\"\n")
    );
    assert_eq!(
        map_run_row(&csv[1]),
        "\"가짜,\"\"시각  끝\",\"Map가짜,\"\"ID  끝\",\"가짜,\"\"이름  끝\",80,2,1,1,\"\",\"\"\n"
    );
    assert!(tracker.take_run_changes().finished.is_empty());
}

#[test]
fn reset_inside_a_map_keeps_the_run_through_death_and_side_area() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    log(&mut tracker, &names, at(0), area(MAP, Some(1)));
    log(&mut tracker, &names, at(1), area(MAP, Some(2)));
    assert_eq!(tracker.take_run_changes().finished.len(), 1);
    assert_eq!(tracker.snapshot().stats.completed_runs, 1);
    assert_eq!(tracker.snapshot().recent_runs.len(), 1);
    assert!(tracker.sample(at(2), true, INPUT));

    let MapTrackerSnapshot {
        current, history, ..
    } = tracker.snapshot();
    tracker.reset_session(at(3), true, INPUT);
    assert_eq!(
        tracker.snapshot(),
        MapTrackerSnapshot {
            current,
            history,
            ..Default::default()
        }
    );
    assert!(tracker.is_ticking());
    assert!(tracker.take_run_changes().finished.is_empty());
    assert!(log(&mut tracker, &names, at(4), death()));
    assert!(log(&mut tracker, &names, at(5), area(SIDE, None)));
    assert!(log(&mut tracker, &names, at(6), area(MAP, Some(2))));
    assert!(log(&mut tracker, &names, at(7), area(MAP, Some(3))));

    let csv = tracker.take_run_changes().finished;
    assert_eq!(csv.len(), 1);
    assert_eq!(
        map_run_row(&csv[0]),
        format!("\"{STAMP}\",\"{MAP}\",\"{MAP}\",80,6,1,1,\"\",\"\"\n")
    );
    assert_eq!(tracker.snapshot().stats.completed_runs, 1);
}

#[test]
fn login_stops_map_time_until_reentry_into_the_same_run() {
    let names = Names::default();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let line = "[INFO Client 1] Connected to test.login.invalid in 5ms.";

    for game in exile_core::game::Game::ALL {
        let mut tracker = MapTracker::for_game(game);
        log(&mut tracker, &names, start, area(MAP, Some(42)));
        if let Some(event) = exile_core::log::parse_line(line) {
            log(&mut tracker, &names, at(2), event);
        }
        tracker.sample(at(7), true, INPUT);
        let outside = tracker.snapshot().current.unwrap();
        assert_eq!(outside.elapsed_secs, 2);
        assert!(!outside.active);

        log(&mut tracker, &names, at(8), area(MAP, Some(42)));
        tracker.sample(at(9), true, INPUT);
        let resumed = tracker.snapshot().current.unwrap();
        assert_eq!(resumed.generation, outside.generation);
        assert_eq!((resumed.elapsed_secs, resumed.portals), (3, 2));
    }
}

#[test]
fn log_pause_stops_clock_deaths_and_naming_until_a_fresh_area() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    assert!(log(&mut tracker, &names, start, area(MAP, Some(42))));
    assert!(tracker.on_log_paused(at(2), true, INPUT));
    assert!(!tracker.is_ticking());
    assert!(!tracker.on_log_paused(at(3), true, INPUT));
    assert!(!tracker.sample(at(4), true, INPUT));
    assert!(!log(&mut tracker, &names, at(5), death()));
    assert!(!log(&mut tracker, &names, at(5), entered("가짜뒤늦은이름")));
    let paused = tracker.snapshot().current.unwrap();
    assert_eq!(
        (paused.name.as_str(), paused.elapsed_secs, paused.deaths),
        (MAP, 2, 0)
    );

    assert!(log(&mut tracker, &names, at(6), area(MAP, Some(42))));
    assert!(log(&mut tracker, &names, at(7), death()));
    assert!(tracker.sample(at(9), true, INPUT));
    let resumed = tracker.snapshot().current.unwrap();
    assert_eq!((resumed.elapsed_secs, resumed.deaths), (5, 1));
}

#[test]
fn csv_protects_formula_prefixes_and_keeps_snapshot_names_literal() {
    for name in ["=cmd|test", "+SUM(1,2)", "-1+1", "@SUM", " \t=1+1"] {
        let mut names = Names::default();
        add_area(&mut names, MAP, name, false);
        let mut tracker = MapTracker::new();
        let now = Instant::now();
        log(&mut tracker, &names, now, area(MAP, None));
        assert_eq!(tracker.snapshot().current.unwrap().name, name);
        assert!(tracker.finish_active(now, true, INPUT));
        assert_eq!(tracker.snapshot().recent_runs[0].name, name);
        let csv = tracker.take_run_changes().finished;
        assert_eq!(
            map_run_row(&csv[0]),
            format!("\"{STAMP}\",\"{MAP}\",\"'{name}\",80,0,0,1,\"\",\"\"\n")
        );
    }
}

#[test]
fn observation_times_bound_foreground_intervals_across_an_area_change() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);

    log(&mut tracker, &names, at(0), area(MAP, Some(1)));
    assert!(tracker.sample(at(2), false, INPUT));
    assert!(!tracker.sample(at(8), true, INPUT));
    log(&mut tracker, &names, at(11), area(MAP, Some(2)));
    assert_eq!(tracker.snapshot().recent_runs[0].elapsed_secs, 5);
    assert!(tracker.sample(at(15), false, INPUT));
    assert_eq!(tracker.snapshot().current.unwrap().elapsed_secs, 4);
}

#[test]
fn recent_runs_are_bounded_without_truncating_stats_or_csv() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    assert_eq!(MAX_RECENT_RUNS, 50);
    for number in 0..52 {
        let id = format!("Map가짜{number}");
        assert!(log(&mut tracker, &names, now, area(&id, None)));
    }
    assert!(tracker.finish_active(now, true, INPUT));

    let snapshot = tracker.snapshot();
    assert_eq!(snapshot.stats.completed_runs, 52);
    assert_eq!(snapshot.stats.total_portals, 52);
    assert_eq!(snapshot.recent_runs.len(), MAX_RECENT_RUNS);
    for (run, number) in snapshot.recent_runs.iter().zip((2..52).rev()) {
        assert_eq!(run.area_id, format!("Map가짜{number}"));
    }
    assert_eq!(tracker.take_run_changes().finished.len(), 52);
}

#[test]
fn finished_csv_round_trips_with_bom_quotes_and_formula_guards() {
    let mut names = Names::default();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let first_id = "MapSyntheticFirst";
    let second_id = "MapSyntheticSecond";
    let first_name = "MapSynthetic, \"가짜\"";
    let second_name = " \t=MapSynthetic";
    add_area(&mut names, first_id, first_name, false);
    add_area(&mut names, second_id, second_name, false);

    assert!(log(&mut tracker, &names, start, area(first_id, None)));
    assert!(log(&mut tracker, &names, start, death()));
    assert!(tracker.on_log(
        &area(second_id, None),
        &names,
        start + Duration::from_secs(2),
        true,
        INPUT,
        || "@MapSyntheticStamp".to_owned(),
    ));
    assert!(tracker.finish_active(start + Duration::from_secs(5), true, INPUT));

    let mut csv = format!("\u{feff}{MAP_RUNS_CSV_HEADER}");
    for finished in tracker.take_run_changes().finished {
        csv.push_str(&map_run_row(&finished));
    }
    let runs = parse_all_map_runs_csv(&csv);
    assert_eq!(runs, tracker.snapshot().recent_runs);
    assert_eq!(runs[0].name, second_name);
    assert_eq!(runs[1].name, first_name);
}

#[test]
fn csv_keeps_a_leading_apostrophe_before_a_formula_character() {
    let now = Instant::now();
    for name in ["'=MapSynthetic", "' =MapSynthetic", "''@MapSynthetic"] {
        let mut names = Names::default();
        add_area(&mut names, MAP, name, false);
        let mut tracker = MapTracker::new();
        log(&mut tracker, &names, now, area(MAP, None));
        assert!(tracker.finish_active(now, true, INPUT));
        let row = map_run_row(&tracker.take_run_changes().finished[0]);
        let runs = parse_all_map_runs_csv(&row);
        assert_eq!(runs.len(), 1, "{row}");
        assert_eq!(runs[0].name, name, "{row}");
    }
}

#[test]
fn csv_skips_truncated_and_malformed_rows() {
    let csv = concat!(
        "MapSyntheticCut\",80,10,0,1\r\n",
        "\r\n",
        "stamp,MapSyntheticShort,Name,80,10,0\r\n",
        "stamp,MapSyntheticExtra,Name,80,10,0,1,\r\n",
        "stamp,MapSyntheticBadQuote,\"Name\"extra,80,10,0,1,,\r\n",
        "stamp,MapSyntheticUnclosed,\"Name,80,10,0,1\r\n",
        "stamp,MapSyntheticBadLevel,Name,bad,10,0,1,,\r\n",
        "stamp,MapSyntheticBadElapsed,Name,80,bad,0,1,,\r\n",
        "stamp,MapSyntheticBadDeaths,Name,80,10,bad,1,,\r\n",
        "stamp,MapSyntheticBadPortals,Name,80,10,0,bad,,\r\n",
        "stamp,'\t+MapSyntheticId,'MapSyntheticName,\"80\",10,0,1,,"
    );
    assert_eq!(
        parse_all_map_runs_csv(csv),
        [MapRunRecord {
            started_at: "stamp".to_owned(),
            area_id: "\t+MapSyntheticId".to_owned(),
            name: "'MapSyntheticName".to_owned(),
            level: 80,
            elapsed_secs: 10,
            deaths: 0,
            portals: 1,
            mechanics: Vec::new(),
            note: String::new(),
        }]
    );
}

#[test]
fn csv_history_keeps_the_newest_fifty_valid_rows() {
    let mut csv = String::new();
    for number in 0..MAX_RECENT_RUNS + 2 {
        csv.push_str(&format!("stamp,MapSynthetic{number},Name,80,10,0,1,,\n"));
    }
    csv.push_str("stamp,MapSyntheticBad,Name,80,10,0,invalid,,\n");

    let mut tracker = MapTracker::new();
    assert!(tracker.seed_history(parse_all_map_runs_csv(&csv), MapHistoryStats::default()));
    let runs = tracker.snapshot().recent_runs;
    assert_eq!(runs.len(), MAX_RECENT_RUNS);
    for (run, number) in runs.iter().zip((2..MAX_RECENT_RUNS + 2).rev()) {
        assert_eq!(run.area_id, format!("MapSynthetic{number}"));
    }
}

#[test]
fn history_seeds_recent_runs_without_affecting_session_stats() {
    let mut tracker = MapTracker::new();
    let mut history = parse_all_map_runs_csv("stamp,MapSyntheticSaved,Name,80,10,2,3,,");
    history.resize(MAX_RECENT_RUNS + 2, history[0].clone());

    let mut empty = MapTracker::new();
    assert!(!empty.seed_history(Vec::new(), MapHistoryStats::default()));
    assert!(empty.history_seeded());
    assert!(!empty.seed_history(
        history.clone(),
        MapHistoryStats::from_oldest_first(&history)
    ));
    assert!(tracker.seed_history(history.clone(), MapHistoryStats::default()));
    let seeded = tracker.snapshot();
    assert_eq!(seeded.recent_runs, history[..MAX_RECENT_RUNS]);
    assert_eq!(seeded.stats, MapSessionStats::default());
    assert!(tracker.take_run_changes().finished.is_empty());
    assert!(!tracker.seed_history(history, MapHistoryStats::default()));
    assert_eq!(tracker.snapshot(), seeded);
}

#[test]
fn late_history_follows_runs_finished_while_loading_but_not_a_reset_session() {
    let mut tracker = MapTracker::new();
    let history = parse_all_map_runs_csv("stamp,MapSyntheticSaved,Name,80,10,2,3,,");
    let now = Instant::now();
    let names = Names::default();
    assert!(log(
        &mut tracker,
        &names,
        now,
        area("MapSyntheticLive", None)
    ));
    assert!(tracker.finish_active(now, true, INPUT));
    let live = tracker.snapshot();
    assert!(tracker.seed_history(history.clone(), MapHistoryStats::default()));
    let seeded = tracker.snapshot();
    assert_eq!(seeded.recent_runs[0], live.recent_runs[0]);
    assert_eq!(seeded.recent_runs[1..], history[..]);
    assert_eq!(seeded.stats, live.stats);
    assert!(!tracker.seed_history(history.clone(), MapHistoryStats::default()));

    let mut reset_before_load = MapTracker::new();
    reset_before_load.reset_session(now, true, INPUT);
    let saved = MapHistoryStats::from_oldest_first(&history);
    assert!(reset_before_load.seed_history(history, saved.clone()));
    assert_eq!(
        reset_before_load.snapshot(),
        MapTrackerSnapshot {
            history: saved,
            ..Default::default()
        }
    );
}

#[test]
fn poe2_atlas_town_maps_and_side_areas_are_distinct() {
    use exile_core::{game::Game, map_tracker::estimated_waystone_tier};
    let names = Names::default();
    for (id, kind) in [
        ("G_Endgame_Town", AreaKind::Town),
        ("MapAugury", AreaKind::Map),
        ("MapHideoutCanalClaimable", AreaKind::Map),
        ("HideoutCanal", AreaKind::Hideout),
        ("Abyss_Depths1", AreaKind::Side),
        ("Abyss_Boss1", AreaKind::Side),
        ("Abyss_Hub", AreaKind::Hideout),
        ("BreachDomain_01", AreaKind::Map),
        ("RitualLeagueBoss", AreaKind::Map),
        ("ExpeditionLogBook_Atoll", AreaKind::Map),
        ("ExpeditionSubArea_Kalguur_Act1", AreaKind::Side),
        ("G4_1_1", AreaKind::Other),
    ] {
        assert_eq!(classify_area(Game::Poe2, &id.into(), &names, true), kind);
    }
    assert_eq!(estimated_waystone_tier(65), Some(1));
    assert_eq!(estimated_waystone_tier(80), Some(16));
    assert_eq!(estimated_waystone_tier(64), None);
}

fn league_names() -> Names {
    let mut names = Names::default();
    add_area(&mut names, TOWN, "견본 마을", true);
    for (id, en, ko) in [
        (
            "Metadata/NPC/League/Bestiary/Einhar",
            "Fixture Hunter",
            "견본 사냥꾼",
        ),
        (
            "Metadata/NPC/League/Betrayal/BetrayalNinjaCop",
            "Fixture Jun",
            "견본 준",
        ),
        (
            "Metadata/NPC/League/Incursion/TreasureHunter",
            "Fixture Alva",
            "견본 알바",
        ),
        (
            "Metadata/Monsters/LeagueBetrayal/BetrayalGravicius",
            "Fixture Agent",
            "",
        ),
        (
            "Metadata/NPC/League/Harvest/HarvestNPCGardenTutorial",
            "Fixture Gardner",
            "",
        ),
        ("Metadata/NPC/Epilogue/Maven", "Fixture Witness", ""),
        ("Metadata/NPC/Unknown", "Fixture Unknown", ""),
    ] {
        names.npcs.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: ko.into(),
            },
        );
    }
    names
}

fn dialogue(speaker: &str) -> LogEvent {
    LogEvent::NpcDialogue {
        speaker: speaker.into(),
    }
}

#[test]
fn league_mechanics_require_exact_known_names_in_an_ordinary_map() {
    use LeagueMechanic::*;
    let names = league_names();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    assert!(!log(&mut tracker, &names, now, dialogue("Fixture Hunter")));
    for area_id in [
        "MapAffliction",
        "MapHEIST",
        "MapSanctum",
        "MapPrimordialBoss",
        "MapBlight",
        "MapExpedition",
        "MapHarvestLeagueBoss",
        "MapMaven",
    ] {
        assert!(log(&mut tracker, &names, now, area(area_id, Some(42))));
        assert!(!log(&mut tracker, &names, now, dialogue("Fixture Hunter")));
    }
    assert!(log(&mut tracker, &names, now, area(MAP, Some(42))));
    for speaker in [
        "Fixture Hunter Extra",
        "fixture hunter",
        "Fixture Unknown",
        "",
        "견본 사냥",
    ] {
        assert!(!log(&mut tracker, &names, now, dialogue(speaker)));
    }
    for speaker in ["견본 사냥꾼", "Fixture Agent", "The Raven"] {
        assert!(log(&mut tracker, &names, now, dialogue(speaker)));
    }
    for speaker in ["Fixture Hunter", "Strange Voice"] {
        assert!(!log(&mut tracker, &names, now, dialogue(speaker)));
    }
    log(&mut tracker, &names, now, area(SIDE, None));
    assert!(!log(&mut tracker, &names, now, dialogue("Fixture Witness")));
    assert_eq!(
        tracker.snapshot().current.unwrap().mechanics,
        vec![Bestiary, Betrayal, Delirium]
    );
}

#[test]
fn league_area_dialogue_only_counts_in_ordinary_maps() {
    let names = league_names();
    let now = Instant::now();
    for (id, speakers, mechanic) in [
        (
            "BetrayalSafeHouseFortress",
            ["Fixture Jun", "견본 준"],
            LeagueMechanic::Betrayal,
        ),
        (
            "Incursion_Temple10",
            ["Fixture Alva", "견본 알바"],
            LeagueMechanic::Incursion,
        ),
        (
            "BestiaryLeague_TigerBoss",
            ["Fixture Hunter", "견본 사냥꾼"],
            LeagueMechanic::Bestiary,
        ),
    ] {
        for speaker in speakers {
            let mut tracker = MapTracker::new();
            log(&mut tracker, &names, now, area(id, Some(1)));
            log(&mut tracker, &names, now, dialogue(speaker));
            assert!(tracker.snapshot().current.unwrap().mechanics.is_empty());
            assert_eq!(tracker.portal_key_pressed(), None);
            assert!(tracker.finish_active(now, true, INPUT));
            let runs = tracker.take_run_changes().finished;
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].area_id, id);
            assert!(mechanic_stats(&runs).is_empty());

            log(&mut tracker, &names, now, area(MAP, Some(2)));
            log(&mut tracker, &names, now, dialogue(speaker));
            assert_eq!(tracker.snapshot().current.unwrap().mechanics, [mechanic]);
        }
    }
}

#[test]
fn bestiary_boss_run_does_not_skew_bestiary_encounter_stats() {
    let names = league_names();
    let mut tracker = MapTracker::new();
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    for (id, now) in [(MAP, at(0)), ("BestiaryLeague_TigerBoss", at(4))] {
        log(&mut tracker, &names, now, area(id, None));
        log(&mut tracker, &names, now, dialogue("견본 사냥꾼"));
    }
    tracker.finish_active(at(12), true, INPUT);

    let snapshot = tracker.snapshot();
    assert_eq!(
        snapshot.stats.completed_runs, 2,
        "야수 보스전도 한 판으로 기록한다"
    );
    assert_eq!(
        mechanic_stats(&snapshot.recent_runs),
        [MechanicStat {
            mechanic: LeagueMechanic::Bestiary,
            runs: 1,
            avg_secs: 4,
        }],
        "야수 콘텐츠 횟수와 평균 시간에는 일반 지도만 포함한다"
    );
}

#[test]
fn untracked_mechanics_are_skipped_while_others_are_still_recorded() {
    use LeagueMechanic::*;
    let names = league_names();
    let mut tracker = MapTracker::default();
    let now = Instant::now();
    assert!(log(&mut tracker, &names, now, area(MAP, Some(42))));
    tracker.set_untracked_mechanics(vec![Bestiary]);
    assert!(!log(&mut tracker, &names, now, dialogue("Fixture Hunter")));
    assert!(log(&mut tracker, &names, now, dialogue("Fixture Agent")));
    tracker.set_untracked_mechanics(Vec::new());
    assert!(log(&mut tracker, &names, now, dialogue("Fixture Hunter")));
    tracker.set_untracked_mechanics(vec![Bestiary, Betrayal]);
    assert_eq!(
        tracker.snapshot().current.unwrap().mechanics,
        vec![Betrayal, Bestiary],
        "끈 콘텐츠도 이미 기록한 것은 남는다"
    );
}

#[test]
fn league_mechanic_ids_round_trip() {
    for mechanic in LeagueMechanic::ALL {
        assert_eq!(LeagueMechanic::from_id(mechanic.id()), Some(mechanic));
    }
    assert_eq!(LeagueMechanic::from_id("Blight"), None);
}

#[test]
fn disabling_a_mechanic_before_the_first_reminder_preserves_only_its_record() {
    use LeagueMechanic::*;
    let names = league_names();
    let mut tracker = MapTracker::default();
    let now = Instant::now();
    log(&mut tracker, &names, now, area(MAP, Some(42)));
    log(&mut tracker, &names, now, dialogue("Fixture Hunter"));
    tracker.set_untracked_mechanics(vec![Bestiary]);
    assert_eq!(
        tracker.snapshot().current.unwrap().mechanics,
        vec![Bestiary]
    );
    assert_eq!(tracker.portal_key_pressed(), None);

    log(&mut tracker, &names, now, dialogue("Fixture Agent"));
    assert_eq!(tracker.portal_key_pressed(), Some(vec![Betrayal]));
    assert_eq!(tracker.portal_key_pressed(), None);
}

#[test]
fn a_new_mechanic_triggers_a_reminder_even_when_the_visible_count_stays_the_same() {
    use LeagueMechanic::*;
    let names = league_names();
    let mut tracker = MapTracker::default();
    let now = Instant::now();
    log(&mut tracker, &names, now, area(MAP, Some(42)));
    log(&mut tracker, &names, now, dialogue("Fixture Hunter"));
    assert_eq!(tracker.portal_key_pressed(), Some(vec![Bestiary]));

    tracker.set_untracked_mechanics(vec![Bestiary]);
    log(&mut tracker, &names, now, dialogue("Fixture Agent"));
    assert_eq!(tracker.portal_key_pressed(), Some(vec![Betrayal]));
    assert_eq!(tracker.portal_key_pressed(), None);
}

#[test]
fn portal_reminders_belong_to_each_run_even_after_returning_to_the_same_area() {
    let mut tracker = MapTracker::new();
    let names = league_names();
    let now = Instant::now();
    let mut first = None;
    for id in [MAP, "MapSyntheticOther", MAP] {
        log(&mut tracker, &names, now, area(id, None));
        let generation = tracker.snapshot().current.unwrap().generation;
        if let Some(old) = first {
            assert!(!tracker.finish_active_generation(old, now, true, INPUT));
        } else {
            first = Some(generation);
        }
        log(&mut tracker, &names, now, dialogue("Fixture Hunter"));
        assert_eq!(
            tracker.portal_key_pressed(),
            Some(vec![LeagueMechanic::Bestiary])
        );
        log(&mut tracker, &names, now, dialogue("Fixture Witness"));
        assert_eq!(tracker.portal_key_pressed(), None);
    }
}

#[test]
fn portal_key_reminds_inside_the_map_and_again_only_for_new_mechanics() {
    use LeagueMechanic::*;
    let names = league_names();
    let hideout = "HideoutSynthetic";
    let mut tracker = MapTracker::for_game(exile_core::game::Game::Poe2);
    let now = Instant::now();
    assert_eq!(tracker.portal_key_pressed(), None, "맵 밖");

    log(&mut tracker, &names, now, area(MAP, Some(1)));
    assert_eq!(tracker.portal_key_pressed(), None, "감지한 콘텐츠 없음");
    for speaker in ["Fixture Witness", "Fixture Gardner", "Strange Voice"] {
        log(&mut tracker, &names, now, dialogue(speaker));
    }
    assert_eq!(
        tracker.portal_key_pressed(),
        None,
        "메이븐·수확·환영은 리마인더에서 뺀다"
    );
    log(&mut tracker, &names, now, dialogue("Fixture Hunter"));
    assert_eq!(tracker.portal_key_pressed(), Some(vec![Bestiary]));
    assert_eq!(tracker.portal_key_pressed(), None, "같은 목록은 한 번만");

    log(&mut tracker, &names, now, dialogue("Fixture Agent"));
    tracker.set_track_side_areas(false);
    log(&mut tracker, &names, now, area(SIDE, None));
    assert_eq!(
        tracker.portal_key_pressed(),
        Some(vec![Bestiary, Betrayal]),
        "새 콘텐츠가 늘면 곁가지 지역에서도 다시 알린다"
    );

    log(&mut tracker, &names, now, area(hideout, None));
    log(&mut tracker, &names, now, dialogue("Fixture Agent"));
    assert_eq!(
        tracker.portal_key_pressed(),
        None,
        "은신처에서는 알리지 않는다"
    );
    log(&mut tracker, &names, now, area(MAP, Some(1)));
    assert_eq!(
        tracker.portal_key_pressed(),
        None,
        "같은 판에 다시 들어와도 같은 목록"
    );

    log(&mut tracker, &names, now, area(MAP, Some(2)));
    log(&mut tracker, &names, now, dialogue("Fixture Hunter"));
    assert_eq!(
        tracker.portal_key_pressed(),
        Some(vec![Bestiary]),
        "새 판은 처음부터 다시 알린다"
    );
    log(&mut tracker, &names, now, area(TOWN, None));
    assert!(tracker.finish_active(now, true, INPUT));
    assert_eq!(tracker.portal_key_pressed(), None, "완료한 판");
}

#[test]
fn map_notes_are_single_line_and_round_trip_mixed_csv() {
    assert_eq!(sanitize_map_note(" \r\n  견본\t메모  \r\n건너뜀"), None);
    assert_eq!(
        sanitize_map_note("  견본\t메모  \r\n건너뜀").as_deref(),
        Some("견본메모")
    );
    assert_eq!(sanitize_map_note(&"한".repeat(121)), Some("한".repeat(120)));
    assert_eq!(sanitize_map_note(" \r\n\t"), None);
    assert_eq!(sanitize_map_note("\0"), None);

    let names = league_names();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    log(&mut tracker, &names, now, area(MAP, Some(1)));
    log(&mut tracker, &names, now, dialogue("Fixture Agent"));
    log(&mut tracker, &names, now, dialogue("Fixture Hunter"));
    let note = "=견본, \"메모\"";
    assert!(tracker.add_note(MapNote::parse(&format!("1#{note}\n무시")).unwrap()));
    assert!(tracker.finish_active(now, true, INPUT));
    let row = map_run_row(&tracker.take_run_changes().finished[0]);
    assert!(row.ends_with("\"배신, 야수\",\"'=견본, \"\"메모\"\"\"\n"));
    let csv = format!(
        "{MAP_RUNS_CSV_HEADER}stamp,MapLegacy,Name,80,10,0,1\n\
        stamp,MapEight,Name,80,10,0,1,extra\n{row}stamp,MapTen,Name,80,10,0,1,extra,note,extra\n"
    );
    let rows = parse_all_map_runs_csv(&csv);
    assert_eq!(rows[..1], tracker.snapshot().recent_runs);
    let [_, seven] = rows.as_slice() else {
        panic!("8열과 10열은 버리고 7열과 9열만 읽는다: {rows:?}");
    };
    assert_eq!((seven.area_id.as_str(), seven.portals), ("MapLegacy", 1));
    assert!(seven.mechanics.is_empty() && seven.note.is_empty());
    assert_eq!(parse_map_history_csv(&csv).1.areas.len(), 2);

    for (idx, quoted_note) in ["=1+1", "'=1+1", "''=1+1", "'일반 메모"]
        .into_iter()
        .enumerate()
    {
        log(&mut tracker, &names, now, area(MAP, Some(10 + idx as u64)));
        assert!(tracker.add_note(MapNote {
            text: quoted_note.into(),
            runs_left: Some(1),
        }));
        assert!(tracker.finish_active(now, true, INPUT));
        let csv = map_run_row(&tracker.take_run_changes().finished[0]);
        let parsed = parse_all_map_runs_csv(&csv);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].note, quoted_note, "note={quoted_note:?}");
    }
}

#[test]
fn map_note_tags_count_runs_from_one_to_ninety_nine() {
    let tagged = |text: &str, runs| MapNote {
        text: text.into(),
        runs_left: runs,
    };
    assert_eq!(MapNote::parse("3#보스"), Some(tagged("보스", Some(3))));
    assert_eq!(
        MapNote::parse(" 2# 영웅 \n둘째"),
        Some(tagged("영웅", Some(2)))
    );
    assert_eq!(MapNote::parse("99#a"), Some(tagged("a", Some(99))));
    for plain in [
        "0#보스",
        "100#보스",
        "+2#보스",
        "2 #보스",
        "a#보스",
        "#보스",
        "3#",
        "3#  ",
        "보스 3#x",
    ] {
        assert_eq!(
            MapNote::parse(plain),
            Some(tagged(plain.trim(), None)),
            "{plain:?}"
        );
    }
    assert_eq!(MapNote::parse(" \t"), None);
}

#[test]
fn counted_notes_keep_the_full_body_before_deduplication() {
    let mut tracker = MapTracker::new();
    let prefix = "가".repeat(118);
    let entry = format!("{prefix}입장");
    let exit = format!("{prefix}퇴장");
    for (runs, text) in [(1, &entry), (2, &exit)] {
        assert!(tracker.add_note(MapNote::parse(&format!("{runs}#{text}")).unwrap()));
    }
    let note = |text: &str, runs_left| MapNote {
        text: text.to_owned(),
        runs_left,
    };
    assert_eq!(
        tracker.notes(),
        [note(&entry, Some(1)), note(&exit, Some(2))]
    );

    for raw in [
        format!("99#{entry}"),
        format!(" 9\t9# {entry}초\r\n무시"),
        format!("99#  {entry}"),
        format!("0099# {entry}"),
    ] {
        assert_eq!(
            MapNote::parse(&raw),
            Some(note(&entry, Some(99))),
            "{raw:?}"
        );
    }
    assert_eq!(
        MapNote::parse(&format!("0#{entry}")),
        Some(note(&format!("0#{prefix}"), None))
    );
}

#[test]
fn a_deleted_note_returns_to_its_place_unless_it_would_repeat_another() {
    let mut tracker = MapTracker::new();
    let note = |raw: &str| MapNote::parse(raw).unwrap();
    for raw in ["하나", "3#둘", "셋"] {
        assert!(tracker.add_note(note(raw)));
    }
    let before = tracker.notes().to_vec();
    assert!(tracker.remove_note("둘"));
    assert!(tracker.insert_note(1, note("3#둘")));
    assert_eq!(tracker.notes(), before);
    assert!(!tracker.insert_note(0, note("둘")), "same text");
    assert_eq!(tracker.notes(), before);

    while tracker.notes().len() < exile_core::map_tracker::MAX_MAP_NOTES {
        assert!(tracker.add_note(note(&format!("메모 {}", tracker.notes().len()))));
    }
    assert!(!tracker.insert_note(0, note("넘침")));
}

#[test]
fn clear_notes_requires_the_same_revision_but_ignores_ticks_and_rejected_edits() {
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    log(&mut tracker, &Names::default(), now, area(MAP, None));
    let note = MapNote::parse("fixture").unwrap();
    assert!(tracker.add_note(note.clone()));
    let first = tracker.snapshot();
    assert!(tracker.remove_note(&note.text));
    assert!(tracker.insert_note(0, note.clone()));
    assert_eq!(tracker.notes(), first.notes);
    assert!(!tracker.clear_notes_if_unchanged(first.notes_revision, &first.notes));

    let fresh = tracker.snapshot();
    assert!(!tracker.add_note(note.clone()));
    assert!(!tracker.insert_note(0, note));
    assert!(!tracker.remove_note("missing"));
    assert!(tracker.sample(now + Duration::from_secs(1), true, INPUT));
    assert!(tracker.clear_notes_if_unchanged(fresh.notes_revision, &fresh.notes));
    let empty = tracker.snapshot();
    assert_ne!(empty.notes_revision, fresh.notes_revision);
    assert!(!tracker.clear_notes_if_unchanged(empty.notes_revision, &[]));
}

#[test]
fn notes_apply_to_every_run_until_removed_or_their_runs_run_out() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    assert!(tracker.add_note(MapNote::parse("키락 모드").unwrap()));
    assert!(tracker.add_note(MapNote::parse("2#보스").unwrap()));
    assert!(
        !tracker.add_note(MapNote::parse("2#보스").unwrap()),
        "같은 메모"
    );
    assert!(
        tracker.add_note(MapNote::parse("1#보스").unwrap()),
        "남은 판만 바꾼다"
    );
    assert!(tracker.add_note(MapNote::parse("2#드롭").unwrap()));

    let mut run = |seed| {
        log(&mut tracker, &names, now, area(MAP, Some(seed)));
        assert!(tracker.finish_active(now, true, INPUT));
        tracker.snapshot().recent_runs[0].note.clone()
    };
    assert_eq!(run(1), "키락 모드; 보스; 드롭");
    assert_eq!(run(2), "키락 모드; 드롭");
    assert_eq!(run(3), "키락 모드");
    assert_eq!(
        tracker.snapshot().notes,
        [MapNote {
            text: "키락 모드".into(),
            runs_left: None,
        }]
    );
    assert!(!tracker.remove_note("없음"));
    assert!(tracker.remove_note("키락 모드"));
    log(&mut tracker, &names, now, area(MAP, Some(4)));
    assert!(tracker.finish_active(now, true, INPUT));
    assert_eq!(tracker.snapshot().recent_runs[0].note, "");

    for idx in 0..MAX_MAP_NOTES {
        assert!(tracker.add_note(MapNote::parse(&idx.to_string()).unwrap()));
    }
    assert!(!tracker.add_note(MapNote::parse("가득").unwrap()));
}

#[test]
fn restored_notes_keep_the_limits_of_typed_notes() {
    let note = |text: &str, runs_left| MapNote {
        text: text.into(),
        runs_left,
    };
    let mut tracker = MapTracker::new();
    tracker.restore_notes(&[
        note("키락 모드", None),
        note("보스", Some(99)),
        note("끝난 메모", Some(0)),
        note("너무 많음", Some(100)),
        note(" \n둘째 줄", None),
        note("보스", Some(3)),
    ]);
    assert_eq!(
        tracker.notes(),
        [note("키락 모드", None), note("보스", Some(3))]
    );
    let many: Vec<_> = (0..20).map(|idx| note(&idx.to_string(), None)).collect();
    tracker.restore_notes(&many);
    assert_eq!(tracker.notes().len(), MAX_MAP_NOTES);
}

#[test]
fn editing_a_run_note_rewrites_its_pending_row_or_queues_a_file_edit() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    let mut stamp = 0;
    let mut run = |tracker: &mut MapTracker, seed| {
        stamp += 1;
        let started = format!("2026-01-01T00:00:0{stamp}Z");
        tracker.on_log(&area(MAP, Some(seed)), &names, now, true, INPUT, || {
            started.clone()
        });
        assert!(tracker.finish_active(now, true, INPUT));
        started
    };
    let written = run(&mut tracker, 1);
    let file = format!(
        "\u{feff}{MAP_RUNS_CSV_HEADER}{}",
        map_run_row(&tracker.take_run_changes().finished[0])
    );
    let pending = run(&mut tracker, 2);

    assert!(!tracker.edit_run_note("없음", MAP, "x"));
    assert!(tracker.edit_run_note(&pending, MAP, "고친 메모\n무시"));
    assert!(!tracker.edit_run_note(&pending, MAP, "고친 메모"));
    let changes = tracker.take_run_changes();
    assert_eq!(changes.finished[0].note, "고친 메모");
    assert!(changes.notes.is_empty(), "아직 쓰지 않은 행");

    assert!(tracker.edit_run_note(&written, MAP, "임시 메모"));
    assert!(tracker.edit_run_note(&written, MAP, "=파일 메모"));
    assert_eq!(tracker.snapshot().recent_runs[1].note, "=파일 메모");
    let mut edits = tracker.take_run_changes().notes;
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[&MapRunKey {
            started_at: written,
            area_id: MAP.into()
        }],
        "=파일 메모"
    );
    let edited = apply_map_run_notes(file.as_bytes(), &mut edits).unwrap();
    let edited = String::from_utf8(edited).unwrap();
    assert!(edited.starts_with('\u{feff}'));
    assert_eq!(parse_all_map_runs_csv(&edited)[0].note, "=파일 메모");
    assert_eq!(edited.lines().count(), file.lines().count());

    let crlf = format!("{}\r\nnext,MapX,X,80,1,0,1,,", file.trim_end());
    let edited = apply_map_run_notes(crlf.as_bytes(), &mut edits).unwrap();
    let edited = String::from_utf8(edited).unwrap();
    assert!(edited.contains("메모\"\r\nnext,") && edited.ends_with(",1,,"));
    assert_eq!(apply_map_run_notes(b"", &mut edits), None);
    assert!(edits.is_empty());
}

#[test]
fn run_notes_distinguish_areas_with_the_same_start_time() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    for id in [MAP, "MapOther"] {
        log(&mut tracker, &names, now, area(id, Some(1)));
        assert!(tracker.finish_active(now, true, INPUT));
    }
    assert!(tracker.edit_run_note(STAMP, MAP, "첫 판"));
    let changes = tracker.take_run_changes();
    assert_eq!(changes.finished[0].note, "첫 판");
    assert!(changes.finished[1].note.is_empty());
    let csv: String = changes.finished.iter().map(map_run_row).collect();
    assert!(tracker.edit_run_note(STAMP, "MapOther", "둘째 판"));
    let mut edits = tracker.take_run_changes().notes;
    let edited = apply_map_run_notes(csv.as_bytes(), &mut edits).unwrap();
    let runs = parse_all_map_runs_csv(std::str::from_utf8(&edited).unwrap());
    assert_eq!(runs[0].note, "둘째 판");
    assert_eq!(runs[1].note, "첫 판");
}

#[test]
fn run_note_edits_keep_long_joined_notes_and_refuse_ambiguous_runs() {
    let names = Names::default();
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    for text in ["가".repeat(75), "나".repeat(75)] {
        assert!(tracker.add_note(MapNote::parse(&text).unwrap()));
    }
    for seed in [1, 2] {
        log(&mut tracker, &names, now, area(MAP, Some(seed)));
        assert!(tracker.finish_active(now, true, INPUT));
    }
    let joined = tracker.snapshot().recent_runs[0].note.clone();
    assert_eq!(joined.chars().count(), 152);
    tracker.take_run_changes();
    assert!(
        !tracker.edit_run_note(STAMP, MAP, &joined),
        "같은 시각·지역 두 판"
    );
    assert!(tracker.take_run_changes().notes.is_empty());

    let mut single = MapTracker::new();
    log(&mut single, &names, now, area(MAP, Some(1)));
    assert!(single.finish_active(now, true, INPUT));
    single.take_run_changes();
    let long = format!("{joined} 추가");
    assert!(single.edit_run_note(STAMP, MAP, &long));
    assert!(
        !single.edit_run_note(STAMP, MAP, &long),
        "그대로면 쓰지 않는다"
    );
    assert_eq!(single.snapshot().recent_runs[0].note, long);
}

fn note_key(stamp: &str) -> MapRunKey {
    MapRunKey {
        started_at: stamp.to_owned(),
        area_id: "MapX".into(),
    }
}

#[test]
fn note_batch_changes_only_unique_rows_and_keeps_only_those_for_retry() {
    let file = format!(
        "\u{feff}{MAP_RUNS_CSV_HEADER}\
         a,MapX,X,80,10,0,1,\"미래 콘텐츠, 배신\",\"옛 메모\"\n\
         legacy,MapX,X,80,10,0,1\r\n\
         dup,MapX,X,80,10,0,1,,\n\
         dup,MapX,X,80,11,0,1,,\n\
         b,MapX,X,80,12,0,1,,"
    );
    let mut notes = HashMap::from([
        (note_key("b"), "=긴, \"메모\"".into()),
        (note_key("legacy"), "추가".into()),
        (note_key("missing"), "아직 없음".into()),
        (note_key("a"), "새 메모".into()),
        (note_key("dup"), "중복".into()),
    ]);
    let edited = apply_map_run_notes(file.as_bytes(), &mut notes).unwrap();
    let edited = String::from_utf8(edited).unwrap();
    assert_eq!(
        edited,
        file.replace("옛 메모", "새 메모")
            .replace("10,0,1\r\n", "10,0,1,\"\",\"추가\"\r\n")
            + "\"'=긴, \"\"메모\"\"\""
    );
    let reread = parse_all_map_runs_csv(&edited);
    assert!(
        reread
            .iter()
            .any(|run| run.started_at == "legacy" && run.note == "추가")
    );
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[&note_key("legacy")], "추가");
    assert_eq!(notes[&note_key("a")], "새 메모");
    assert_eq!(notes[&note_key("b")], "=긴, \"메모\"");
}

#[test]
fn headerless_csv_edits_the_first_row_with_its_bom_and_line_endings_intact() {
    for stamp in ["first", "\"first\""] {
        let row = format!("\u{feff}{stamp},MapX,X,80,10,0,1,,");
        let rest = "\r\nlast,MapY,Y,81,20,0,1,,";
        let text = format!("{row}{rest}");
        let mut edits = HashMap::from([(note_key("first"), "새 메모".into())]);
        assert_eq!(parse_all_map_runs_csv(&text)[1].started_at, "first");
        assert_eq!(
            apply_map_run_notes(text.as_bytes(), &mut edits),
            Some(format!("{row}\"새 메모\"{rest}").into_bytes())
        );
    }
}

#[test]
fn a_duplicate_hidden_by_a_bom_must_not_redirect_a_note_to_the_other_row() {
    let text = "\u{feff}\"a\",MapX,X,80,10,0,1,,\na,MapX,X,80,20,0,1,,";
    let mut edits = HashMap::from([(note_key("a"), "새 메모".into())]);
    assert_eq!(parse_all_map_runs_csv(text).len(), 2);
    assert_eq!(apply_map_run_notes(text.as_bytes(), &mut edits), None);
    assert!(edits.is_empty());
}

#[test]
fn a_damaged_duplicate_must_not_redirect_a_note_to_the_valid_row() {
    let csv = b"a,MapX,\xec,80,10,0,1,,\na,MapX,X,80,20,0,1,,old";
    let mut edits = HashMap::from([(note_key("a"), "새 메모".into())]);
    assert_eq!(apply_map_run_notes(csv, &mut edits), None);
    assert!(edits.is_empty());
}

fn run_with(elapsed_secs: u64, mechanics: &[LeagueMechanic]) -> MapRunRecord {
    MapRunRecord {
        started_at: STAMP.into(),
        area_id: MAP.into(),
        name: "가짜 회랑".into(),
        level: 80,
        elapsed_secs,
        deaths: 0,
        portals: 0,
        mechanics: mechanics.to_vec(),
        note: String::new(),
    }
}

#[test]
fn mechanic_stats_count_runs_and_average_time_most_frequent_first() {
    use LeagueMechanic::{Blight, Delirium, Expedition};
    let runs = [
        run_with(100, &[Blight]),
        run_with(300, &[Expedition, Blight]),
        run_with(200, &[]),
        run_with(500, &[Expedition]),
        run_with(61, &[Delirium, Expedition]),
    ];
    assert_eq!(
        mechanic_stats(&runs),
        [
            MechanicStat {
                mechanic: Expedition,
                runs: 3,
                avg_secs: 287
            },
            MechanicStat {
                mechanic: Blight,
                runs: 2,
                avg_secs: 200
            },
            MechanicStat {
                mechanic: Delirium,
                runs: 1,
                avg_secs: 61
            },
        ]
    );
    assert!(mechanic_stats(&[run_with(10, &[])]).is_empty());
    assert!(mechanic_stats(&[]).is_empty());
}

#[test]
fn history_stats_group_every_saved_run_by_map() {
    let mut csv = String::new();
    for number in 0..MAX_RECENT_RUNS + 10 {
        csv.push_str(&format!(
            "stamp,MapSyntheticA,옛 이름,80,{},0,1,,\n",
            100 + number
        ));
    }
    csv.push_str("stamp,MapSyntheticB,견본 B,81,0,2,1,,\n");
    csv.push_str("stamp,MapSyntheticB,견본 B,81,90,0,1,,\n");
    csv.push_str("stamp,MapSyntheticB,견본 B,81,60,1,1,,\n");
    csv.push_str("stamp,MapSyntheticA,새 이름,80,50,3,1,,\n");

    let runs = parse_all_map_runs_csv(&csv);
    assert_eq!(runs.len(), MAX_RECENT_RUNS + 14);
    let stats = MapHistoryStats::from_oldest_first(runs.iter().rev());
    let [a, b] = stats.areas.as_slice() else {
        panic!("two maps expected: {stats:?}");
    };
    let a_total: u64 = (0..MAX_RECENT_RUNS as u64 + 10)
        .map(|n| 100 + n)
        .sum::<u64>()
        + 50;
    assert_eq!(
        *a,
        MapAreaStat {
            area_id: "MapSyntheticA".into(),
            name: "새 이름".into(),
            runs: MAX_RECENT_RUNS as u32 + 11,
            total_secs: a_total,
            best_secs: Some(50),
            deaths: 3,
            runs_with_deaths: 1,
        }
    );
    assert_eq!(b.runs, 3);
    assert_eq!(b.avg_secs(), 50);
    assert_eq!(b.best_secs, Some(60));
    assert_eq!(b.deaths, 3);
    assert_eq!(b.death_rate_percent(), 67);

    let total = stats.total();
    assert_eq!(total.runs, a.runs + 3);
    assert_eq!(total.deaths, 6);
    assert_eq!(total.runs_with_deaths, 3);
    assert_eq!(total.best_secs, Some(50));
    assert_eq!(MapHistoryStats::default().total().death_rate_percent(), 0);
    assert_eq!(MapHistoryStats::default().total().avg_secs(), 0);
}

#[test]
fn saved_history_stats_merge_with_runs_finished_before_loading() {
    let names = Names::default();
    let now = Instant::now();
    let mut tracker = MapTracker::new();
    assert!(log(
        &mut tracker,
        &names,
        now,
        area("MapSyntheticLive", None)
    ));
    assert!(tracker.finish_active(now, true, INPUT));
    assert_eq!(tracker.snapshot().history.areas.len(), 1);

    let saved = MapHistoryStats::from_oldest_first(
        parse_all_map_runs_csv(
            "stamp,MapSyntheticLive,옛 이름,80,30,1,1,,\nstamp,MapSyntheticSaved,저장,80,40,0,1,,\n",
        )
        .iter()
        .rev(),
    );
    assert!(tracker.seed_history(Vec::new(), saved.clone()));
    assert!(!tracker.seed_history(Vec::new(), saved));
    let history = tracker.snapshot().history;
    let live = &history.areas[0];
    assert_eq!(live.area_id, "MapSyntheticLive");
    assert_eq!(live.name, "MapSyntheticLive");
    assert_eq!(live.runs, 2);
    assert_eq!(live.runs_with_deaths, 1);
    assert_eq!(live.best_secs, Some(30));
    assert_eq!(history.areas[1].area_id, "MapSyntheticSaved");

    tracker.reset_session(now, true, INPUT);
    assert_eq!(tracker.snapshot().history, history);
    assert!(log(
        &mut tracker,
        &names,
        now,
        area("MapSyntheticSaved", None)
    ));
    assert!(tracker.finish_active(now, true, INPUT));
    assert_eq!(tracker.snapshot().history.areas[1].runs, 2);
}

#[test]
fn discarding_the_active_run_keeps_finished_runs_and_writes_nothing() {
    let mut names = Names::default();
    add_area(&mut names, MAP, "가짜데이터팩맵", false);
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let mut tracker = MapTracker::new();

    assert!(log(&mut tracker, &names, at(0), area(MAP, Some(1))));
    assert!(tracker.can_seed_history());
    assert!(log(&mut tracker, &names, at(60), area(MAP, Some(2))));
    assert!(!tracker.can_seed_history());
    let finished = tracker.take_run_changes().finished;
    assert_eq!(finished.len(), 1);
    let before = tracker.snapshot();
    assert!(before.current.is_some());

    assert!(tracker.discard_active());
    assert!(!tracker.has_active());
    assert!(!tracker.is_ticking());
    assert!(!tracker.discard_active());
    let after = tracker.snapshot();
    assert!(after.current.is_none());
    assert_eq!(after.recent_runs, before.recent_runs);
    assert_eq!(after.stats, before.stats);
    assert!(!tracker.finish_active(at(120), true, INPUT));
    assert!(tracker.take_run_changes().finished.is_empty());
}

#[test]
fn run_times_are_korean_and_grouped_by_the_korean_date() {
    let at = |stamp: &str| -> SystemTime { stamp.parse::<jiff::Timestamp>().unwrap().into() };
    assert_eq!(
        run_stamp(at("2026-12-31T15:00:05.9Z")),
        "2027-01-01T00:00:05+09:00"
    );
    // 이전 버전이 UTC로 쓴 행도 한국 시각으로 보인다.
    for stamp in ["2026-12-19T13:31:05Z", "2026-12-19T22:31:05+09:00"] {
        assert_eq!(run_time_label(stamp).as_deref(), Some("12/19 22:31"));
    }
    assert_eq!(run_time_label("stamp"), None);

    let now = at("2027-01-01T00:10:00+09:00");
    for (stamp, day) in [
        ("2027-01-01T00:00:00+09:00", RunDay::Today),
        ("2026-12-31T23:59:59+09:00", RunDay::Yesterday),
        ("2026-12-31T00:00:00+09:00", RunDay::Yesterday),
        ("2026-12-30T23:59:59+09:00", RunDay::Earlier),
        ("2026-12-31T15:00:00Z", RunDay::Today),
        ("stamp", RunDay::Earlier),
    ] {
        assert_eq!(RunDay::of(stamp, now), day, "{stamp}");
    }
}
