use std::time::{Duration, Instant};

use exile_core::{
    datapack::Names,
    game::Game,
    log::LogEvent,
    map_tracker::{AreaKind, MapTracker, classify_area, sanitize_run_note},
};

#[test]
fn a_run_note_fits_eight_full_length_notes_but_not_a_ninth() {
    let notes = (1..=9)
        .map(|n| format!("{n}{}", "가".repeat(119)))
        .collect::<Vec<_>>();
    let full = notes[..8].join("; ");
    assert_eq!(sanitize_run_note(&full), full);

    let overflow = notes.join("; ");
    let saved = sanitize_run_note(&overflow);
    assert!(saved.starts_with(&full));
    assert!(saved.len() < overflow.len());
}

#[test]
fn history_headings_follow_the_korean_date_across_a_year_boundary() {
    use exile_core::map_tracker::RunDay;

    let now = "2027-01-01T00:05:00+09:00"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .into();
    for (stamp, heading) in [
        ("2026-12-31T15:00:00Z", "오늘"),
        ("2026-12-31T14:59:59Z", "어제"),
        ("2026-12-30T14:59:59Z", "이전"),
    ] {
        assert_eq!(RunDay::of(stamp, now).label(), heading);
    }
}

#[test]
fn abyss_rooms_are_side_areas_only_during_a_run() {
    let names = Names::default();
    for id in ["Abyss_Depths1", "Abyss_Boss1"] {
        let area = id.into();
        assert_eq!(
            classify_area(Game::Poe2, &area, &names, false),
            AreaKind::Other
        );
        assert_eq!(
            classify_area(Game::Poe2, &area, &names, true),
            AreaKind::Side
        );
    }
}

#[test]
fn reading_history_caps_the_recent_list_but_counts_older_maps_in_totals() {
    use exile_core::map_tracker::parse_map_history_csv;
    use std::fmt::Write;

    let mut csv = String::from("first,MapA,Older,80,15,1,1,,\n");
    for i in 1..=50 {
        writeln!(csv, "run{i},MapB,Newer,81,10,0,1,,").unwrap();
    }
    let (recent, history) = parse_map_history_csv(&csv);
    assert_eq!(recent.len(), 50);
    assert_eq!(recent.first().unwrap().started_at, "run50");
    assert_eq!(recent.last().unwrap().started_at, "run1");
    let total = history.total();
    assert_eq!(total.runs, 51);
    assert_eq!(total.total_secs, 515);
    assert_eq!(total.deaths, 1);
}

#[test]
fn one_run_with_deaths_in_eight_rounds_up_to_thirteen_percent() {
    use exile_core::map_tracker::MapAreaStat;

    let stats = MapAreaStat {
        runs: 8,
        deaths: 3,
        runs_with_deaths: 1,
        ..MapAreaStat::default()
    };
    assert_eq!(stats.death_rate_percent(), 13);
}

fn area(id: &str, level: u32, seed: Option<u64>) -> LogEvent {
    LogEvent::AreaGenerated {
        area: id.into(),
        level,
        seed,
    }
}

fn send(tracker: &mut MapTracker, now: Instant, event: LogEvent) -> bool {
    tracker.on_log(
        &event,
        &Names::default(),
        now,
        true,
        Some(Duration::ZERO),
        || "2026-01-01T00:00:00Z".into(),
    )
}

#[test]
fn a_poe2_respawn_can_reseed_only_with_two_seeded_maps_at_the_same_level() {
    let now = Instant::now();
    for (before, after, level, continued) in [
        (Some(1), Some(2), 80, true),
        (Some(1), Some(2), 81, false),
        (None, Some(2), 80, false),
        (Some(1), None, 80, false),
    ] {
        let mut tracker = MapTracker::for_game(Game::Poe2);
        send(&mut tracker, now, area("MapAugury", 80, before));
        let original = tracker.active_run().unwrap();
        send(
            &mut tracker,
            now,
            LogEvent::PlayerDeath {
                character: "Fixture".into(),
            },
        );
        send(&mut tracker, now, area("MapAugury", level, after));
        let current = tracker.snapshot().current.unwrap();
        assert_eq!(
            current.generation == original,
            continued,
            "{before:?} → {after:?}, {level}"
        );
        assert_eq!(current.deaths, u32::from(continued));
        let finished = tracker.take_run_changes().finished;
        if continued {
            assert!(finished.is_empty());
        } else {
            assert_eq!(finished.len(), 1);
            assert_eq!(finished[0].deaths, 1);
        }
    }
}

#[test]
fn every_note_change_invalidates_the_previous_clear_confirmation() {
    use exile_core::map_tracker::MapNote;

    let mut tracker = MapTracker::new();
    let mut revision = tracker.snapshot().notes_revision;
    let mut check_change = |tracker: &mut MapTracker| {
        let current = tracker.snapshot();
        assert!(current.notes_revision > revision);
        assert!(!tracker.clear_notes_if_unchanged(revision, &current.notes));
        revision = current.notes_revision;
    };
    assert!(tracker.add_note(MapNote::parse("boss").unwrap()));
    check_change(&mut tracker);
    let counted = MapNote::parse("2#boss").unwrap();
    assert!(tracker.add_note(counted.clone()));
    check_change(&mut tracker);
    assert!(tracker.remove_note("boss"));
    check_change(&mut tracker);
    assert!(tracker.insert_note(0, counted.clone()));
    check_change(&mut tracker);

    let now = Instant::now();
    send(&mut tracker, now, area("MapFirst", 80, Some(1)));
    assert!(tracker.finish_active(now, true, Some(Duration::ZERO)));
    check_change(&mut tracker);

    let current = tracker.snapshot();
    assert_eq!(current.notes[0].runs_left, Some(1));
    assert!(!tracker.clear_notes_if_unchanged(current.notes_revision, &[counted]));
    assert!(tracker.clear_notes_if_unchanged(current.notes_revision, &current.notes));
    check_change(&mut tracker);
}

#[test]
fn a_pending_run_in_a_different_map_cannot_take_a_saved_runs_note() {
    use exile_core::map_tracker::MapRunKey;

    let mut tracker = MapTracker::new();
    let now = Instant::now();
    send(&mut tracker, now, area("MapFirst", 80, Some(1)));
    send(&mut tracker, now, area("MapSecond", 80, Some(2)));
    let written = tracker.take_run_changes().finished.remove(0);
    assert!(tracker.finish_active(now, true, Some(Duration::ZERO)));

    assert!(tracker.edit_run_note(&written.started_at, "MapFirst", "수정"));
    let changes = tracker.take_run_changes();
    assert_eq!(changes.finished[0].started_at, written.started_at);
    assert_eq!(changes.finished[0].area_id, "MapSecond");
    assert!(changes.finished[0].note.is_empty());
    let key = MapRunKey {
        started_at: written.started_at,
        area_id: "MapFirst".into(),
    };
    assert_eq!(changes.notes[&key], "수정");
}

#[test]
fn an_active_or_completed_run_keeps_the_tracker_nonempty() {
    let mut tracker = MapTracker::new();
    let now = Instant::now();
    assert!(tracker.is_empty());
    assert!(!tracker.has_active());

    send(&mut tracker, now, area("MapFirst", 80, Some(1)));
    assert!(!tracker.is_empty());
    assert!(tracker.has_active());
    assert!(tracker.discard_active());
    assert!(tracker.is_empty());

    send(&mut tracker, now, area("MapSecond", 80, Some(2)));
    assert!(tracker.finish_active(now, true, Some(Duration::ZERO)));
    assert!(!tracker.has_active());
    assert!(!tracker.is_empty());
    assert_eq!(tracker.session_stats().completed_runs, 1);

    tracker.reset_session(now, true, Some(Duration::ZERO));
    assert_eq!(tracker.session_stats().completed_runs, 0);
    assert!(!tracker.is_empty());
}
