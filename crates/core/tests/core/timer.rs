use std::time::{Duration, Instant};

use exile_core::{
    game::Game,
    timer::{CampaignClock, CampaignTimer, Split, TimerStatus, format_time},
};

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
fn campaign_poe2_does_not_skip_acts_and_exports_one_interlude() {
    let mut timer = CampaignTimer::default();
    assert_eq!(timer.enter_area(Game::Poe2, 2, false), Split::Unchanged);
    assert!(timer.start(|| "2026-01-01T00:00:00Z".into()));
    for act in [2, 3, 4, 6] {
        timer.elapse(Duration::from_secs(60));
        assert_eq!(timer.enter_area(Game::Poe2, 10, false), Split::Unchanged);
        assert_eq!(timer.enter_area(Game::Poe2, act, true), Split::Unchanged);
        assert_eq!(timer.enter_area(Game::Poe2, act, false), Split::Advanced);
    }
    timer.elapse(Duration::from_secs(3));
    assert_eq!(timer.enter_area(Game::Poe2, 6, false), Split::Unchanged);
    assert_eq!(timer.enter_area(Game::Poe2, 10, false), Split::Completed);
    assert_eq!(timer.enter_area(Game::Poe2, 10, false), Split::Unchanged);
    assert!(!timer.start(|| panic!("완료된 실행에 새 이름을 붙일 수 없다")));
    let display = timer.display(Game::Poe2, false);
    assert_eq!(
        (display.act, display.current, display.total),
        ("인터루드", 3, 243)
    );
    assert_eq!(display.status, TimerStatus::Completed);
    let csv = timer.csv(Game::Poe2).unwrap();
    assert_eq!(
        csv.header,
        "시작 시각(UTC),1막,2막,3막,4막,인터루드,총 시간\n"
    );
    assert_eq!(
        csv.row,
        "\"2026-01-01T00:00:00Z\",1:00,1:00,1:00,1:00,0:03,4:03\n"
    );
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
