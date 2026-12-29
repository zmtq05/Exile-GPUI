use exile_core::permanent_bonuses::{RewardKind, match_reward};

#[test]
fn passive_points_can_stand_in_for_weapon_set_points_only() {
    use RewardKind::{ColdResistance, PassivePoint, Spirit, WeaponSetPoint};

    for kind in [WeaponSetPoint, PassivePoint] {
        assert_eq!(match_reward("G2_4_1", kind, 2).unwrap().id, "kabala");
    }
    assert!(match_reward("G2_4_1", Spirit, 2).is_none());
    assert!(match_reward("G1_2", PassivePoint, 10).is_none());
    assert_eq!(
        match_reward("G1_2", ColdResistance, 10).unwrap().id,
        "beira"
    );
}
