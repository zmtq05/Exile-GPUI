use exile_core::{
    game::Game,
    xp::{XpStatus, calculate_xp},
};

#[test]
fn xp_rejects_unknown_levels_even_in_safe_areas() {
    assert_eq!(calculate_xp(Game::Poe1, 0, 10, false, None), None);
    assert_eq!(calculate_xp(Game::Poe2, 10, 0, true, None), None);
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
            calculate_xp(Game::Poe1, level, area, false, None)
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
            calculate_xp(Game::Poe2, 32, area, false, None)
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
            calculate_xp(game, 99, 1, true, Some(100))
                .unwrap()
                .to_string(),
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

#[test]
fn next_higher_warning_needs_an_above_safezone_penalty_and_a_higher_next_area() {
    let status = |game, area, next| calculate_xp(game, 10, area, false, next).unwrap();
    // Level 10 has a safe zone of 3 below and above, so area 20 is 7 levels too high.
    assert_eq!(
        status(Game::Poe1, 20, Some(21)),
        XpStatus::UnderleveledNextHigher {
            multiplier_pct: 3,
            safezone_diff: 7,
        }
    );
    assert_eq!(status(Game::Poe1, 20, Some(21)).to_string(), "3% (+7)");
    for next in [None, Some(20), Some(19)] {
        assert!(matches!(
            status(Game::Poe1, 20, next),
            XpStatus::Penalty { .. }
        ));
    }
    // Overleveled and safe results keep their colors even when the next area is higher.
    assert!(matches!(
        status(Game::Poe1, 1, Some(60)),
        XpStatus::Penalty { .. }
    ));
    assert!(matches!(
        status(Game::Poe1, 12, Some(60)),
        XpStatus::Safe { .. }
    ));
    assert!(matches!(
        calculate_xp(Game::Poe1, 10, 20, true, Some(60)).unwrap(),
        XpStatus::Safe { .. }
    ));
    assert!(matches!(
        status(Game::Poe2, 20, Some(21)),
        XpStatus::UnderleveledNextHigher { .. }
    ));
    // PoE1 compares raw area levels, not the scaled level used for the penalty above 70.
    assert!(matches!(
        calculate_xp(Game::Poe1, 60, 80, false, Some(81)).unwrap(),
        XpStatus::UnderleveledNextHigher { .. }
    ));
}
