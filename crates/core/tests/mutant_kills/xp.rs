use exile_core::{
    game::Game,
    xp::{XpStatus, calculate_xp},
};

#[test]
fn a_higher_next_area_never_triggers_a_warning_with_a_zero_or_negative_gap() {
    for game in Game::ALL {
        for level in 1..=100 {
            for area in 1..=u32::from(u8::MAX) {
                if let Some(XpStatus::UnderleveledNextHigher { safezone_diff, .. }) =
                    calculate_xp(game, level, area, false, Some(area + 1))
                {
                    assert!(safezone_diff > 0, "{game:?} level={level} area={area}");
                }
            }
        }
    }
}
