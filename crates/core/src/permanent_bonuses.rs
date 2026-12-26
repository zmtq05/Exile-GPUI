#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardKind {
    ColdResistance,
    WeaponSetPoint,
    Spirit,
    MaximumLife,
    CharmSlot,
    CharmCharges,
    CharmDuration,
    LightningResistance,
    StunThreshold,
    AilmentThreshold,
    ManaRegeneration,
    FireResistance,
    LifeFlaskRecovery,
    ManaFlaskRecovery,
    MaximumMana,
    PassivePoint,
    ElementalResistance,
    Armour,
    FlaskRecovery,
    Strength,
    Dexterity,
    Intelligence,
}

pub struct Bonus {
    pub id: &'static str,
    pub act: u8,
    /// Where the bonus comes from: a quest reward, boss, or item.
    pub source: &'static str,
    pub effect: &'static str,
    pub exclusive_group: Option<&'static str>,
    areas: &'static [&'static str],
    kinds: &'static [RewardKind],
    delta: u32,
}

use RewardKind::*;

/// Maximum number of bonuses that can be checked simultaneously in `bonuses`,
/// counting each mutually exclusive group once.
pub fn selectable_count(bonuses: &[Bonus]) -> usize {
    let mut groups = std::collections::BTreeSet::new();
    bonuses
        .iter()
        .filter(|b| b.exclusive_group.is_none_or(|group| groups.insert(group)))
        .count()
}

pub fn max_selectable_count() -> usize {
    selectable_count(BONUSES)
}

pub const BONUSES: &[Bonus] = &[
    Bonus {
        id: "beira",
        act: 1,
        source: "베이라",
        effect: "냉기 저항 +10%",
        exclusive_group: None,
        areas: &["G1_2"],
        kinds: &[ColdResistance],
        delta: 10,
    },
    Bonus {
        id: "crowbell",
        act: 1,
        source: "까마귀종",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G1_11"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "gembloom",
        act: 1,
        source: "안개의 왕",
        effect: "정신력 +30",
        exclusive_group: None,
        areas: &["G1_12"],
        kinds: &[Spirit],
        delta: 30,
    },
    Bonus {
        id: "lute",
        act: 1,
        source: "잃어버린 류트",
        effect: "무기 세트 포인트 +2 (수동)",
        exclusive_group: None,
        // 농지에서는 류트만 얻고, 야영지에서는 어느 특화의 서를 썼는지 알 수 없다.
        areas: &[],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "candlemass",
        act: 1,
        source: "칸들매스",
        effect: "최대 생명력 +20",
        exclusive_group: None,
        areas: &["G1_15"],
        kinds: &[MaximumLife],
        delta: 20,
    },
    Bonus {
        id: "kabala",
        act: 2,
        source: "카발라",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G2_4_1"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "charm-slot",
        act: 2,
        source: "혈족 유물",
        effect: "호신부 슬롯 +1",
        exclusive_group: None,
        areas: &["G2_6"],
        kinds: &[CharmSlot],
        delta: 1,
    },
    Bonus {
        id: "charm-charges",
        act: 2,
        source: "혈족 유물",
        effect: "호신부 충전량 +30%",
        exclusive_group: Some("ancient-vows"),
        areas: &["G2_6"],
        kinds: &[CharmCharges],
        delta: 30,
    },
    Bonus {
        id: "charm-duration",
        act: 2,
        source: "혈족 유물",
        effect: "호신부 지속시간 +30%",
        exclusive_group: Some("ancient-vows"),
        areas: &["G2_6"],
        kinds: &[CharmDuration],
        delta: 30,
    },
    Bonus {
        id: "last-letter",
        act: 2,
        source: "마지막 편지",
        effect: "무기 세트 포인트 +2 (수동)",
        exclusive_group: None,
        // 편지는 마을에 가져다준다. 데샤르에서 쓴 책은 이 보상이 아니다.
        areas: &[],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "garukhan",
        act: 2,
        source: "가루칸의 자매들",
        effect: "번개 저항 +10%",
        exclusive_group: None,
        areas: &["G2_9_2"],
        kinds: &[LightningResistance],
        delta: 10,
    },
    Bonus {
        id: "silverfist",
        act: 3,
        source: "은빛주먹",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G3_3"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "venom-stun",
        act: 3,
        source: "독액 영약",
        effect: "기절 한계치 +25%",
        exclusive_group: Some("venom-draught"),
        areas: &["G3_town"],
        kinds: &[StunThreshold],
        delta: 25,
    },
    Bonus {
        id: "venom-ailment",
        act: 3,
        source: "독액 영약",
        effect: "원소 상태 이상 한계치 +30%",
        exclusive_group: Some("venom-draught"),
        areas: &["G3_town"],
        kinds: &[AilmentThreshold],
        delta: 30,
    },
    Bonus {
        id: "venom-mana",
        act: 3,
        source: "독액 영약",
        effect: "마나 재생 속도 +25%",
        exclusive_group: Some("venom-draught"),
        areas: &["G3_town"],
        kinds: &[ManaRegeneration],
        delta: 25,
    },
    Bonus {
        id: "blackjaw",
        act: 3,
        source: "블랙조",
        effect: "화염 저항 +10%",
        exclusive_group: None,
        areas: &["G3_6_1", "G3_town"],
        kinds: &[FireResistance],
        delta: 10,
    },
    Bonus {
        id: "ignagduk",
        act: 3,
        source: "이그나그둑",
        effect: "정신력 +30",
        exclusive_group: None,
        areas: &["G3_7", "G3_town"],
        kinds: &[Spirit],
        delta: 30,
    },
    Bonus {
        id: "heart",
        act: 3,
        source: "희생의 심장",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G3_16"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "dark-mists",
        act: 4,
        source: "어두운 안개",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G4_2_2"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "justice-life",
        act: 4,
        source: "정의의 여신",
        effect: "생명력 플라스크 회복량 +30%",
        exclusive_group: Some("justice"),
        areas: &["G4_5_1"],
        kinds: &[LifeFlaskRecovery],
        delta: 30,
    },
    Bonus {
        id: "justice-mana",
        act: 4,
        source: "정의의 여신",
        effect: "마나 플라스크 회복량 +30%",
        exclusive_group: Some("justice"),
        areas: &["G4_5_1"],
        kinds: &[ManaFlaskRecovery],
        delta: 30,
    },
    Bonus {
        id: "navali",
        act: 4,
        source: "나발리의 휴식처",
        effect: "최대 마나 +5%",
        exclusive_group: None,
        areas: &["G4_4_1"],
        kinds: &[MaximumMana],
        delta: 5,
    },
    Bonus {
        id: "tawhoa",
        act: 4,
        source: "타호아 문신",
        effect: "민첩 +5 또는 번개 저항 +5%",
        exclusive_group: None,
        areas: &["G4_4_2"],
        kinds: &[LightningResistance, Dexterity],
        delta: 5,
    },
    Bonus {
        id: "tasalio",
        act: 4,
        source: "타살리오 문신",
        effect: "지능 +5 또는 냉기 저항 +5%",
        exclusive_group: None,
        areas: &["G4_4_2"],
        kinds: &[ColdResistance, Intelligence],
        delta: 5,
    },
    Bonus {
        id: "ngamahu",
        act: 4,
        source: "나마후 문신",
        effect: "힘 +5 또는 화염 저항 +5%",
        exclusive_group: None,
        areas: &["G4_4_2"],
        kinds: &[FireResistance, Strength],
        delta: 5,
    },
    Bonus {
        id: "shark-fin",
        act: 4,
        source: "상어 지느러미",
        effect: "카옴 또는 라키아타의 가르침 (수동)",
        exclusive_group: None,
        areas: &[],
        kinds: &[],
        delta: 0,
    },
    Bonus {
        id: "hinekora",
        act: 4,
        source: "히네코라의 문신",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G4_4_2", "G4_4_3"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "mysterious-vial",
        act: 5,
        source: "수수께끼의 시약",
        effect: "최대 생명력 +5%",
        exclusive_group: None,
        areas: &["G5_3_1", "G5_town"],
        kinds: &[MaximumLife],
        delta: 5,
    },
    Bonus {
        id: "thrax",
        act: 5,
        source: "트락스",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G5_6", "G5_town"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "gemcrust-skull",
        act: 5,
        source: "젬껍질 해골",
        effect: "정신력 +40",
        exclusive_group: None,
        areas: &["G5_8_2", "G5_town"],
        kinds: &[Spirit],
        delta: 40,
    },
    Bonus {
        id: "armando",
        act: 5,
        source: "아르만도",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G5_4", "G5_town"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "oriana",
        act: 6,
        source: "오리아나",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G6_5"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
    Bonus {
        id: "doryani",
        act: 6,
        source: "도리아니",
        effect: "무기 세트 포인트 +2",
        exclusive_group: None,
        areas: &["G_Endgame_Town"],
        kinds: &[WeaponSetPoint],
        delta: 2,
    },
];

pub fn match_reward(area: &str, kind: RewardKind, delta: u32) -> Option<&'static Bonus> {
    let mut matches = BONUSES.iter().filter(|bonus| {
        bonus.areas.contains(&area)
            && bonus.delta == delta
            && (bonus.kinds.contains(&kind)
                || (kind == PassivePoint && bonus.kinds.contains(&WeaponSetPoint)))
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectable_totals_count_each_choice_once() {
        assert_eq!(max_selectable_count(), 29);
        assert_eq!(
            BONUSES
                .chunk_by(|a, b| a.act == b.act)
                .map(selectable_count)
                .sum::<usize>(),
            29
        );
    }

    #[test]
    fn bonuses_without_a_log_area_are_labeled_manual() {
        for bonus in BONUSES.iter().filter(|bonus| bonus.areas.is_empty()) {
            assert!(bonus.effect.ends_with("(수동)"), "{}", bonus.source);
        }
    }

    #[test]
    fn a_book_used_in_deshar_does_not_grant_the_last_letter() {
        assert!(match_reward("G2_8", WeaponSetPoint, 2).is_none());
        assert_eq!(
            match_reward("G2_4_1", WeaponSetPoint, 2).unwrap().id,
            "kabala"
        );
    }

    #[test]
    fn rewards_require_the_correct_zone_and_amount() {
        assert_eq!(match_reward("G1_12", Spirit, 30).unwrap().id, "gembloom");
        assert_eq!(match_reward("G3_7", Spirit, 30).unwrap().id, "ignagduk");
        assert!(match_reward("G1_12", Spirit, 40).is_none());
        assert_eq!(
            match_reward("G3_town", FireResistance, 10).unwrap().id,
            "blackjaw"
        );
        assert_eq!(
            match_reward("G5_town", MaximumLife, 5).unwrap().id,
            "mysterious-vial"
        );
        assert_eq!(
            match_reward("G5_town", Spirit, 40).unwrap().id,
            "gemcrust-skull"
        );
        assert_eq!(match_reward("G5_6", WeaponSetPoint, 2).unwrap().id, "thrax");
        // 트락스의 특화의 서는 은신처에서 받고 아르만도 것도 은신처에서 쓸 수 있어 구분하지 않는다.
        assert!(match_reward("G5_town", WeaponSetPoint, 2).is_none());
        assert!(match_reward("G5_town", PassivePoint, 2).is_none());
        assert_eq!(
            match_reward("G_Endgame_Town", PassivePoint, 2).unwrap().id,
            "doryani"
        );
        assert!(match_reward("G4_1_1", LightningResistance, 10).is_none());
    }

    #[test]
    fn bonuses_are_listed_in_act_order_so_settings_can_group_them() {
        assert!(BONUSES.is_sorted_by_key(|bonus| bonus.act));
    }
}
