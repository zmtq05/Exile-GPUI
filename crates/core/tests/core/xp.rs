use exile_core::{
    game::Game,
    xp::{XpStatus, calculate_xp},
};

#[test]
fn xp_rejects_unknown_levels_even_in_safe_areas() {
    assert_eq!(calculate_xp(Game::Poe1, 0, 10, false), None);
    assert_eq!(calculate_xp(Game::Poe2, 10, 0, true), None);
}

#[test]
fn poe1_xp_scales_high_areas_and_applies_only_levels_95_through_99_penalty() {
    for (level, area, expected) in [
        (1, 1, "1 | 1 | 4"),
        (66, 74, "59 | 74 | 73"),
        (72, 83, "65 | 83 | 79"),
        (94, 86, "20% (-8)"),
        (95, 86, "13% (-9)"),
        (96, 86, "11% (-9)"),
        (97, 86, "7% (-10)"),
        (98, 86, "5% (-11)"),
        (99, 86, "3% (-12)"),
        (100, 86, "5% (-13)"),
        (100, 1, "1% (-90)"),
    ] {
        assert_eq!(
            calculate_xp(Game::Poe1, level, area, false)
                .unwrap()
                .to_string(),
            expected
        );
    }
}

#[test]
fn poe2_xp_penalizes_any_overlevel_and_has_a_one_sided_safezone() {
    for (area, expected) in [
        (31, "97% (-1)"),
        (32, "32 | 32 | 37"),
        (37, "32 | 37 | 37"),
        (38, "97% (+1)"),
    ] {
        assert_eq!(
            calculate_xp(Game::Poe2, 32, area, false)
                .unwrap()
                .to_string(),
            expected
        );
    }
}

#[test]
fn safe_areas_use_character_level_and_penalty_without_diff_omits_parentheses() {
    for (game, expected) in [(Game::Poe1, "90 | 99 | 108"), (Game::Poe2, "99 | 99 | 108")] {
        assert_eq!(
            calculate_xp(game, 99, 1, true).unwrap().to_string(),
            expected
        );
    }
    assert_eq!(
        XpStatus::Penalty {
            multiplier_pct: 85,
            safezone_diff: 0
        }
        .to_string(),
        "85%"
    );
}
