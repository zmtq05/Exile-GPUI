use std::time::{Duration, Instant};

use exile_core::{
    game::Game,
    timer::{CampaignClock, CampaignTimer, Split, TimerStatus, format_time},
};

/// Random samples on a whole-second grid. A sample in the foreground opens an interval that
/// the next sample closes. The clock counts a second of that interval when an input reported
/// since the foreground run began lies within the idle limit before it.
#[test]
fn campaign_clock_counts_exactly_the_seconds_covered_by_reported_input() {
    const IDLE_SECS: u64 = 10;
    let mut state = 0x9876_5432_1fed_cba9_u64;
    let mut next = |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    let start = Instant::now() + Duration::from_secs(1_000);
    for case in 0..20_000 {
        let mut clock = CampaignClock::default();
        clock.start();
        let (mut now, mut counted, mut expected) = (0, 0, 0);
        let mut run_inputs: Option<Vec<u64>> = None;
        for _ in 0..next(10) {
            let later = now + next(25);
            let foreground = next(3) != 0;
            let input = (next(4) != 0).then(|| later - next(30).min(later));
            if let Some(inputs) = &mut run_inputs {
                inputs.extend(input);
                expected += (now..later)
                    .filter(|&second| {
                        inputs
                            .iter()
                            .any(|&input| input <= second && second < input + IDLE_SECS)
                    })
                    .count() as u64;
            }
            counted += clock
                .sample(
                    start + Duration::from_secs(later),
                    foreground,
                    input.map(|input| Duration::from_secs(later - input)),
                )
                .as_secs();
            assert_eq!(counted, expected, "case {case}");
            run_inputs = match (foreground, run_inputs) {
                (false, _) => None,
                (true, Some(inputs)) => Some(inputs),
                (true, None) => Some(Vec::from_iter(input)),
            };
            now = later;
        }
    }
}

#[test]
fn campaign_clock_ignores_older_samples_without_rewinding_or_closing_the_interval() {
    let start = Instant::now();
    let sec = Duration::from_secs;
    for foreground in [true, false] {
        let mut clock = CampaignClock::default();
        clock.start();
        assert_eq!(clock.sample(start, true, Some(sec(0))), sec(0));
        assert_eq!(clock.sample(start + sec(4), true, None), sec(4));
        assert_eq!(clock.sample(start + sec(2), foreground, None), sec(0));
        assert_eq!(clock.sample(start + sec(5), true, None), sec(1));
    }
}

#[test]
fn campaign_clock_ignores_older_foreground_after_focus_loss() {
    let start = Instant::now();
    let sec = Duration::from_secs;
    let mut clock = CampaignClock::default();
    clock.start();
    assert_eq!(clock.sample(start, true, Some(sec(0))), sec(0));
    assert_eq!(clock.sample(start + sec(4), false, None), sec(4));
    assert_eq!(clock.sample(start + sec(2), true, Some(sec(0))), sec(0));
    assert_eq!(clock.sample(start + sec(5), true, Some(sec(0))), sec(0));
    assert_eq!(clock.sample(start + sec(6), true, None), sec(1));
}

#[test]
fn campaign_clock_counts_partial_idle_boundary_and_excludes_unfocused_time() {
    let start = Instant::now() + Duration::from_secs(60);
    let ms = Duration::from_millis;
    let mut clock = CampaignClock::default();
    assert_eq!(clock.sample(start, true, Some(ms(0))), Duration::ZERO);
    clock.start();
    let mut sample = |at, active, idle| clock.sample(start + ms(at), active, Some(ms(idle)));
    assert_eq!(sample(0, true, 9_500), ms(0));
    assert_eq!(sample(900, true, 10_400), ms(500));
    assert_eq!(sample(1_900, true, 200), ms(200));
    assert_eq!(sample(2_450, false, 750), ms(550));
    assert_eq!(sample(20_000, true, 0), ms(0));
    assert_eq!(sample(21_230, true, 700), ms(1_230));
    clock.stop();
    assert_eq!(clock.sample(start + ms(22_000), true, Some(ms(0))), ms(0));
}

#[test]
fn campaign_poe2_finishes_six_acts_on_entering_endgame() {
    let mut timer = CampaignTimer::default();
    timer.elapse(Duration::from_secs(60));
    assert_eq!(timer.display(Game::Poe2, false).total, 0);
    assert_eq!(timer.enter_area(Game::Poe2, 2, false), Split::Unchanged);
    assert!(timer.start(|| "2026-01-01T00:00:00Z".into()));
    for act in 2..=6 {
        timer.elapse(Duration::from_secs(60));
        assert_eq!(timer.enter_area(Game::Poe2, 10, false), Split::Unchanged);
        assert_eq!(timer.enter_area(Game::Poe2, act, true), Split::Unchanged);
        assert_eq!(timer.enter_area(Game::Poe2, act, false), Split::Advanced);
    }
    timer.elapse(Duration::from_secs(3));
    assert_eq!(timer.enter_area(Game::Poe2, 6, false), Split::Unchanged);
    assert_eq!(timer.enter_area(Game::Poe2, 10, false), Split::Completed);
    timer.elapse(Duration::from_secs(60));
    assert_eq!(timer.enter_area(Game::Poe2, 10, false), Split::Unchanged);
    assert!(!timer.start(|| panic!("완료된 실행에 새 이름을 붙일 수 없다")));
    let display = timer.display(Game::Poe2, false);
    assert_eq!(
        (display.act, display.current, display.total),
        ("6막", 3, 303)
    );
    assert_eq!(display.status, TimerStatus::Completed);
    let csv = timer.csv(Game::Poe2).unwrap();
    assert_eq!(
        csv.header,
        "시작 시각(UTC),1막,2막,3막,4막,5막,6막,총 시간\n"
    );
    assert_eq!(
        csv.row,
        "\"2026-01-01T00:00:00Z\",1:00,1:00,1:00,1:00,1:00,0:03,5:03\n"
    );
}

#[test]
fn saved_poe2_act_index_uses_the_current_act_order() {
    let mut timer: CampaignTimer = serde_json::from_value(serde_json::json!({
        "started_at": "2026-01-01T00:00:00Z",
        "splits": vec![serde_json::json!({ "secs": 10, "nanos": 0 }); 4],
        "act_index": 4,
        "current": { "secs": 5, "nanos": 0 },
        "completed": false
    }))
    .unwrap();
    assert_eq!(timer.display(Game::Poe2, false).act, "5막");
    assert_eq!(timer.enter_area(Game::Poe2, 6, false), Split::Advanced);
    assert_eq!(timer.last_split(Game::Poe2), Some(("5막", 45)));
}

#[test]
fn campaign_poe1_requires_epilogue_after_act_ten() {
    let mut timer = CampaignTimer::default();
    timer.start(|| "2026-01-01T00:00:00Z".into());
    for act in 2..=10 {
        assert_eq!(timer.enter_area(Game::Poe1, act, false), Split::Advanced);
    }
    timer.elapse(Duration::from_secs(3_601));
    assert_eq!(timer.enter_area(Game::Poe1, 11, false), Split::Completed);
    let display = timer.display(Game::Poe1, false);
    assert_eq!(display.act, "10막");
    assert_eq!(format_time(display.total).to_string(), "1:00:01");
}

#[test]
fn best_run_reads_the_fastest_finished_row_back_from_the_csv() {
    let mut timer = CampaignTimer::default();
    timer.start(|| "2026-01-01T00:00:00Z, \"quoted\"".into());
    assert_eq!(timer.last_split(Game::Poe2), None);
    for (act, seconds) in [(2, 60), (3, 70), (4, 80), (5, 90), (6, 100), (10, 3_600)] {
        timer.elapse(Duration::from_secs(seconds));
        timer.enter_area(Game::Poe2, act, false);
        if act == 2 {
            assert_eq!(timer.last_split(Game::Poe2), Some(("1막", 60)));
        }
    }
    assert_eq!(timer.last_split(Game::Poe2), Some(("6막", 4_000)));
    let csv = timer.csv(Game::Poe2).unwrap();
    let slower = "\"slower\",2:00,1:00,1:00,1:00,1:00,1:05:00,1:11:00\n";
    let other_layout = "\"poe1\",0:01,0:01,0:01\n";
    let broken = "\"broken\",1:00,x,1:00,1:00,1:00,1:00,0:30\n";
    let file = format!(
        "\u{FEFF}{}{slower}{}{other_layout}{broken}",
        csv.header, csv.row
    );
    assert_eq!(
        exile_core::timer::best_run(&file, Game::Poe2),
        Some(vec![60, 130, 210, 300, 400, 4_000])
    );
    assert_eq!(exile_core::timer::best_run(&csv.header, Game::Poe2), None);
    assert_eq!(exile_core::timer::best_run(&file, Game::Poe1), None);
}

#[test]
fn campaign_csv_requires_colons_even_when_an_alarm_accepts_spaces_or_minutes() {
    for value in ["1", "1 00", "1:00", "1:00:00", "1::00", "+1:00", "1:2:3:4"] {
        let csv = format!("header\nstart,{value},0:00,0:00,0:00,0:00,0:00,1:00:00\n");
        assert_eq!(
            exile_core::timer::best_run(&csv, Game::Poe2).is_some(),
            matches!(value, "1:00" | "1:00:00"),
            "{value}"
        );
    }
}

#[test]
fn best_run_selects_only_rows_for_the_requested_act_count() {
    let csv = concat!(
        "시작 시각(UTC),1막,2막,3막,4막,5막,6막,총 시간\n",
        "\"ten, \"\"quoted\"\"\",0:01,0:02,0:03,0:04,0:05,0:06,0:22,0:03,0:04,0:05,0:55\n",
        "six,0:10,0:10,0:10,0:10,0:10,0:10,1:00\n",
    );
    assert_eq!(
        exile_core::timer::best_run(csv, Game::Poe2),
        Some(vec![10, 20, 30, 40, 50, 60])
    );
    assert_eq!(
        exile_core::timer::best_run(csv, Game::Poe1),
        Some(vec![1, 3, 6, 10, 15, 21, 43, 46, 50, 55])
    );
}

#[test]
fn best_run_reads_multiline_timestamps_as_one_field() {
    for (game, steps) in [
        (Game::Poe1, &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11][..]),
        (Game::Poe2, &[2, 3, 4, 5, 6, 10][..]),
    ] {
        for newline in ["\n", "\r\n"] {
            let mut timer = CampaignTimer::default();
            let fake_row = format!("not-a-run{}", ",0:00".repeat(steps.len() + 1));
            timer.start(|| format!("first, \"quoted\"{newline}{fake_row}{newline}last"));
            for &step in steps {
                timer.elapse(Duration::from_secs(1));
                timer.enter_area(game, step, false);
            }
            let csv = timer.csv(game).unwrap();
            let file = format!("{}{}", csv.header, csv.row);
            assert_eq!(
                exile_core::timer::best_run(&file, game),
                Some(timer.cumulative_splits())
            );
        }
    }
}

#[test]
fn best_run_recovers_the_next_row_after_a_malformed_start_field() {
    for malformed in ["\"unclosed", "\"closed\"junk,0:00", "bad\"quote,0:00"] {
        for start in [
            "plain",
            "\"\"",
            "\"next, \"\"quoted\"\"\"",
            "\",leading comma\"",
            "\"\"\",after quote\"",
            "\",line\nend\"",
        ] {
            let file = format!("header\n{malformed}\n{start},0:01,0:01,0:01,0:01,0:01,0:01,0:06\n");
            assert_eq!(
                exile_core::timer::best_run(&file, Game::Poe2),
                Some(vec![1, 2, 3, 4, 5, 6]),
                "{malformed:?} before {start:?}"
            );
        }
    }
}

#[test]
fn best_run_keeps_the_next_record_even_if_a_later_timestamp_starts_with_a_time() {
    let csv = concat!(
        "header\n\"unclosed\n",
        "\"\",0:01,0:01,0:01,0:01,0:01,0:01,0:06\n",
        "\",0:10\nnote\",0:02,0:02,0:02,0:02,0:02,0:02,0:12\n",
    );
    assert_eq!(
        exile_core::timer::best_run(csv, Game::Poe2),
        Some(vec![1, 2, 3, 4, 5, 6])
    );
}

#[test]
fn best_run_skips_the_entire_multiline_record_for_another_layout() {
    let csv = concat!(
        "header\n\"old\n",
        "not-a-run,0:00,0:00,0:00,0:00,0:00,0:00,0:00\n",
        "end\",0:02,0:03,0:05\n",
    );
    assert_eq!(exile_core::timer::best_run(csv, Game::Poe2), None);
}

#[test]
fn completed_act_time_matches_csv_when_fractional_seconds_carry_over() {
    let game = Game::Poe2;
    let mut timer = CampaignTimer::default();
    timer.start(|| "synthetic".into());
    for act in [2, 3, 4, 5] {
        timer.elapse(Duration::from_secs(600));
        timer.enter_area(game, act, false);
    }
    timer.elapse(Duration::from_millis(600_800));
    timer.enter_area(game, 6, false);
    timer.elapse(Duration::from_millis(600_400));
    assert_eq!(timer.display(game, true).current, 600);

    assert_eq!(timer.enter_area(game, 10, false), Split::Completed);
    let display = timer.display(game, false);
    assert_eq!(display.total, 3601);
    assert!(timer.csv(game).unwrap().row.ends_with(",10:01,1:00:01\n"));
    assert_eq!(display.current, 601);
}

#[test]
fn fractional_act_times_agree_in_hud_splits_and_reloaded_campaign_csv() {
    let game = Game::Poe2;
    let mut timer = CampaignTimer::default();
    timer.start(|| "synthetic".into());
    let mut clock = CampaignClock::default();
    let mut now = Instant::now();
    let active = Some(Duration::ZERO);
    clock.start();
    assert!(clock.sample(now, true, active).is_zero());
    for (act, expected) in [(2, 1), (3, 3), (4, 4), (5, 6), (6, 8), (10, 9)] {
        now += Duration::from_millis(1_600);
        timer.elapse(clock.sample(now, true, active));
        if act == 4 {
            clock.stop();
            timer = serde_json::from_slice(&serde_json::to_vec(&timer).unwrap()).unwrap();
            now += Duration::from_secs(30);
            assert!(clock.sample(now, true, active).is_zero());
            clock.start();
            assert!(clock.sample(now, true, active).is_zero());
        }
        timer.enter_area(game, act, false);
        assert_eq!(timer.display(game, false).total, expected);
        assert_eq!(timer.last_split(game).unwrap().1, expected);
    }
    let csv = timer.csv(game).unwrap();
    assert_eq!(
        csv.row,
        "\"synthetic\",0:01,0:02,0:01,0:02,0:02,0:01,0:09\n"
    );
    assert_eq!(
        exile_core::timer::best_run(&format!("{}{}", csv.header, csv.row), game),
        Some(vec![1, 3, 4, 6, 8, 9])
    );
}

#[test]
fn old_campaign_csv_uses_the_recorded_total_for_the_final_split() {
    let csv = concat!(
        "시작 시각(UTC),1막,2막,3막,4막,5막,6막,총 시간\n",
        "\"inconsistent\",0:05,0:01,0:01,0:01,0:01,0:01,0:02\n",
        "\"synthetic\",0:01,0:01,0:01,0:01,0:01,0:01,0:09\n",
    );
    assert_eq!(
        exile_core::timer::best_run(csv, Game::Poe2),
        Some(vec![1, 2, 3, 4, 5, 9])
    );
}

#[test]
fn timer_runtime_saturates_current_and_completed_csv() {
    let game = Game::Poe2;
    let mut timer = CampaignTimer::default();
    timer.start(|| "synthetic".into());
    for (step, act) in [2, 3, 4, 5, 6, 10].into_iter().enumerate() {
        timer.elapse(Duration::MAX);
        timer.elapse(Duration::from_nanos(1));
        assert_eq!(timer.display(game, true).current, u64::MAX, "step={step}");
        timer.enter_area(game, act, false);
        assert_eq!(timer.display(game, true).total, u64::MAX, "step={step}");
    }
    let csv = timer.csv(game).unwrap();
    assert_eq!(
        csv.row.trim_end().rsplit(',').next().unwrap(),
        format_time(u64::MAX).to_string()
    );
}

#[test]
fn seeded_campaigns_match_integer_clock_and_act_model() {
    let start = Instant::now();
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        for (game, acts, labels) in [
            (
                Game::Poe1,
                &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11][..],
                &[
                    "1막", "2막", "3막", "4막", "5막", "6막", "7막", "8막", "9막", "10막",
                ][..],
            ),
            (
                Game::Poe2,
                &[1, 2, 3, 4, 5, 6, 10],
                &["1막", "2막", "3막", "4막", "5막", "6막"],
            ),
        ] {
            let mut rng = seed;
            let mut clock = CampaignClock::default();
            let mut timer = CampaignTimer::default();
            let mut elapsed_by_act = vec![0; labels.len()];
            let (mut now, mut index) = (0, 0);
            let (mut started, mut running, mut completed) = (false, false, false);
            for step in 0..acts.len() * 32 {
                let context = format!("seed={seed:#x} step={step} game={game:?}");
                let random = super::xorshift64(&mut rng);
                let op = match step % 32 {
                    0 => 2,
                    1 | 3 => 0,
                    2 => 1,
                    31 => 3,
                    _ => (random % 4) as usize,
                };
                match op {
                    0 => {
                        assert_eq!(timer.start(|| "synthetic".into()), !completed, "{context}");
                        if !completed && !running {
                            started = true;
                            running = true;
                            clock.start();
                            assert_eq!(
                                clock.sample(
                                    start + Duration::from_secs(now),
                                    true,
                                    Some(Duration::ZERO)
                                ),
                                Duration::ZERO,
                                "{context}"
                            );
                        }
                    }
                    1 => {
                        clock.stop();
                        running = false;
                    }
                    2 => {
                        let interval = 1 + (random % 7);
                        now += interval;
                        let expected = if running { interval } else { 0 };
                        let elapsed = clock.sample(
                            start + Duration::from_secs(now),
                            true,
                            Some(Duration::ZERO),
                        );
                        assert_eq!(elapsed, Duration::from_secs(expected), "{context}");
                        timer.elapse(elapsed);
                        elapsed_by_act[index] += expected;
                    }
                    _ => {
                        let (act, hideout) = if step % 32 == 31 {
                            (acts[(index + 1).min(acts.len() - 1)], false)
                        } else {
                            (1 + (random % 11) as u8, random & 16 != 0)
                        };
                        let expected =
                            if started && !completed && !hideout && act == acts[index + 1] {
                                if index + 1 == labels.len() {
                                    completed = true;
                                    clock.stop();
                                    running = false;
                                    Split::Completed
                                } else {
                                    index += 1;
                                    Split::Advanced
                                }
                            } else {
                                Split::Unchanged
                            };
                        assert_eq!(timer.enter_area(game, act, hideout), expected, "{context}");
                    }
                }
                let display = timer.display(game, clock.running());
                let status = if completed {
                    TimerStatus::Completed
                } else if running {
                    TimerStatus::Running
                } else {
                    TimerStatus::Stopped
                };
                assert_eq!(
                    (display.act, display.current, display.total, display.status),
                    (
                        labels[index],
                        elapsed_by_act[index],
                        elapsed_by_act.iter().sum(),
                        status
                    ),
                    "{context}"
                );
            }
            assert!(
                completed,
                "seed={seed:#x} step={} game={game:?}",
                acts.len() * 32
            );
        }
    }
}
