use exile_core::tree::points::finish_level;

/// 기대값은 PoB `EstimatePlayerProgress`의 막 표를 손으로 계산한 값이다.
#[test]
fn finish_level_subtracts_quest_points_received_by_that_act() {
    for (points, bandit_points, level) in [
        (0, 0, 1),
        (11, 0, 12),
        (13, 0, 12),
        (14, 0, 13),
        (40, 0, 35),
        (40, 1, 34),
        (115, 1, 92),
        (123, 1, 100),
        (500, 0, 100),
    ] {
        assert_eq!(finish_level(points, bandit_points), level, "{points}점");
    }
}
