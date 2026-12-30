use exile_core::{
    game::Game,
    timer::{CampaignTimer, Split, best_run, is_campaign_act, runs_filename},
};

#[test]
fn a_campaign_completes_only_after_leaving_its_last_act() {
    for (game, last, finish) in [(Game::Poe1, 10, 11), (Game::Poe2, 6, 10)] {
        assert!(!is_campaign_act(game, 0));
        assert!(is_campaign_act(game, last));
        assert!(!is_campaign_act(game, last + 1));
        assert!(!is_campaign_act(game, finish));

        let mut timer = CampaignTimer::default();
        assert!(!timer.is_completed());
        timer.start(|| "2026-01-01T00:00:00Z".into());
        for act in 2..=last {
            assert_eq!(timer.enter_area(game, act, false), Split::Advanced);
        }
        assert!(!timer.is_completed());
        assert_eq!(timer.enter_area(game, finish, false), Split::Completed);
        assert!(timer.is_completed());
    }
}

#[test]
fn campaign_records_use_the_documented_game_specific_csv_files() {
    assert_eq!(runs_filename(Game::Poe1), "campaign-runs.csv");
    assert_eq!(runs_filename(Game::Poe2), "campaign-runs-1.0.csv");
}

#[test]
fn a_signed_time_component_cannot_win_the_campaign_record() {
    let csv = concat!(
        "start,1,2,3,4,5,6,total\n",
        "invalid,0:+1,0:01,0:01,0:01,0:01,0:01,0:06\n",
        "valid,0:02,0:02,0:02,0:02,0:02,0:02,0:12\n",
    );
    assert_eq!(best_run(csv, Game::Poe2), Some(vec![2, 4, 6, 8, 10, 12]));
}

#[test]
fn a_broken_timestamp_does_not_hide_the_fastest_run_at_end_of_file() {
    let csv = concat!(
        "start,1,2,3,4,5,6,total\n",
        "first,0:02,0:02,0:02,0:02,0:02,0:02,0:12\n",
        "\"unfinished\n",
        "\"two,\nlines\",0:01,0:01,0:01,0:01,0:01,0:01,0:06",
    );
    assert_eq!(best_run(csv, Game::Poe2), Some(vec![1, 2, 3, 4, 5, 6]));
}
