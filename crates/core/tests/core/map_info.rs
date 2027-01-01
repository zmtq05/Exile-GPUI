use std::collections::HashSet;

use exile_core::game::Game;
use exile_core::item_text::{ItemText, Rarity};
use exile_core::map_info::{
    MapInfoSettings, MapModOverrides, ModCategory, ModDanger, WaystoneRolls, build_dependent_rules,
    cycle_danger, default_danger, effective_danger, find_rule, parse_map, parse_waystone, rules,
};

fn map() -> ItemText {
    ItemText {
        class: "Map".into(),
        rarity: Some(Rarity::Rare),
        name: "견본 지도".into(),
        gem: None,
        base: None,
        unidentified: Some(false),
        required_level: None,
        item_level: Some(83),
        sockets: 0,
        map_reward: None,
        unique_modifier: false,
    }
}

#[test]
fn disabled_and_non_map_items_do_not_produce_reports() {
    let settings = MapInfoSettings {
        enabled: false,
        ..MapInfoSettings::default()
    };
    assert!(parse_map(&map(), "지도 등급: 16", &settings).is_none());
    let item = ItemText {
        class: "MapFragment".into(),
        ..map()
    };
    assert!(parse_map(&item, "지도 등급: 16", &MapInfoSettings::default()).is_none());
}

#[test]
fn parses_korean_map_properties_and_ignores_header_reminders_and_usage() {
    let clip = "아이템 종류: 지도
아이템 희귀도: 희귀
몬스터가 물리 피해의 18%를 반사
견본 지도
--------
지도 등급: 16
퀄리티: +20% (증가)
아이템 수량: +72% (augmented)
아이템 희귀도: -5%
몬스터 무리 규모: +24%
보상: 미등록 보상
--------
아이템 레벨: 83
--------
{ 접미어 속성 }
플레이어의 생명력 및 에너지 보호막 회복 속도 60% 감폭
플레이어의 재사용 대기시간 회복 속도 25% 감소
몬스터의 주문 피해 억제 확률 +60%
(원소 상태 이상 - 설명)
새로운 모드: 알 수 없는 효과
몬스터의 주문 피해 억제 확률 +60% (implicit)
--------
타락
--------
지도를 지도 장치에 넣어 지역으로 이동하십시오.
지도를 한 번만 사용할 수 있습니다.";
    for clip in [clip.to_owned(), clip.replace('\n', "\r\n")] {
        let report = parse_map(&map(), &clip, &MapInfoSettings::default()).unwrap();
        assert_eq!(report.title, "견본 지도");
        assert_eq!(report.tier, Some(16));
        assert_eq!(report.quantity, Some(72));
        assert_eq!(report.rarity, Some(-5));
        assert_eq!(report.pack_size, Some(24));
        assert_eq!(report.explicit_lines, 1);
        assert!(!report.unidentified);
        assert!(report.corrupted);
        assert_eq!(report.unknown_mods, ["새로운 모드: 알 수 없는 효과"]);
        assert!(report.is_uncertain());
        assert_eq!(
            report
                .mods
                .iter()
                .map(|modifier| modifier.id)
                .collect::<Vec<_>>(),
            ["less_recovery", "less_cdr", "monster_suppress"]
        );
        assert_eq!(report.mods[0].category.label(), "플레이어");
        assert_eq!(
            report.mods[0].raw_line,
            "플레이어의 생명력 및 에너지 보호막 회복 속도 60% 감폭"
        );
        assert_eq!(
            report.mods.iter().map(|m| m.danger).max(),
            Some(ModDanger::Critical)
        );
        assert_eq!(report.critical_count(), 1);
        assert_eq!(report.warn_count(), 1);
    }
}

#[test]
fn ascii_mod_punctuation_matches_in_english_and_mixed_lines() {
    for prefix in ["", "설명 "] {
        let clip = format!("{prefix}MONSTERS\u{b}reflect (+18.5%) of Phys'ical-Damage");
        let report = parse_map(&map(), &clip, &MapInfoSettings::default()).unwrap();
        assert_eq!(report.mods.len(), 1);
        assert_eq!(report.mods[0].id, "reflect_phys");
        assert_eq!(report.mods[0].raw_line, clip);
    }
}

#[test]
fn recognizes_overlapping_map_mods_on_the_same_line() {
    let both = "Area contains two Unique Bosses are Possessed";
    let clip = format!("{both}\nUnique Bosses are Possessed\nUnrecognized bonus");
    let report = parse_map(&map(), &clip, &MapInfoSettings::default()).unwrap();
    assert_eq!(
        report
            .mods
            .iter()
            .map(|modifier| (modifier.id, modifier.raw_line.as_str()))
            .collect::<Vec<_>>(),
        [
            (
                "boss_possessed",
                format!("{both}\nUnique Bosses are Possessed").as_str()
            ),
            ("boss_twinned", both)
        ]
    );
    assert_eq!(report.explicit_lines, 3);
    assert_eq!(report.unknown_mods, ["Unrecognized bonus"]);
}

#[test]
fn stash_notes_do_not_change_map_reports() {
    let item = map();
    let settings = MapInfoSettings::default();
    let clip = "Map Tier: 16\n--------\nItem Level: 83";
    let baseline = parse_map(&item, clip, &settings).unwrap();
    assert!(baseline.mods.is_empty());
    assert_eq!(baseline.unknown_mods.len(), 0);
    for note in [
        "메모: 몬스터가 원소 피해의 18%를 반사",
        "Note: Monsters reflect 18% of Elemental Damage",
        "메모: ~price 10 chaos",
    ] {
        let inline = format!("{clip}\n{note}");
        let block = format!(
            "{clip}\n--------\n{note}\nMonsters reflect 18% of Elemental Damage\nextra note text"
        );
        for clip in [inline, block] {
            assert_eq!(
                parse_map(&item, &clip, &settings).unwrap(),
                baseline,
                "{note}"
            );
        }
    }
}

#[test]
fn parses_defaults_and_reapplies_presets() {
    let settings = MapInfoSettings::default();
    let clip = "Item Class: Maps
Rarity: Rare
Specimen Map
--------
Map Tier: 12
Item Quantity: +31% (augmented)
Item Rarity: +20%
Monster Pack Size: +11%
--------
Item Level: 83
--------
MONSTERS REFLECT  +28 % OF   PHYSICAL DAMAGE
Players cannot Regenerate Life, Mana or Energy Shield
Monsters have +41% to Critical Strike Multiplier
Monsters have 300% increased Critical Strike Chance
Monsters reflect 8% of Elemental Damage
Area contains two Unique Bosses
--------
Travel to this Map by using it in a personal Map Device.
Maps can only be used once.";
    let mut report = parse_map(&map(), clip, &settings).unwrap();
    assert!(
        report
            .mods
            .iter()
            .all(|m| Some(m.danger) == default_danger(m.id))
    );
    let overrides = MapModOverrides::from([
        ("crit".into(), ModDanger::Critical),
        ("no_regen".into(), ModDanger::Warn),
        ("reflect_phys".into(), ModDanger::Safe),
    ]);
    report.apply_overrides_and_sort(&overrides);
    let once = report.clone();
    report.apply_overrides_and_sort(&overrides);
    assert_eq!(once, report);
    assert_eq!(
        (
            report.tier,
            report.quantity,
            report.rarity,
            report.pack_size
        ),
        (Some(12), Some(31), Some(20), Some(11))
    );
    assert_eq!(report.item_rarity, map().rarity);
    assert_eq!(report.explicit_lines, 6);
    assert_eq!(report.unknown_mods.len(), 0);
    assert!(!report.is_uncertain());
    assert_eq!(
        report
            .mods
            .iter()
            .map(|modifier| (modifier.id, modifier.danger))
            .collect::<Vec<_>>(),
        [
            ("reflect_ele", ModDanger::Critical),
            ("crit", ModDanger::Critical),
            ("no_regen", ModDanger::Warn),
            ("boss_twinned", ModDanger::Info),
            ("reflect_phys", ModDanger::Safe),
        ]
    );
    assert_eq!(
        report.mods[1].raw_line,
        "Monsters have +41% to Critical Strike Multiplier\nMonsters have 300% increased Critical Strike Chance"
    );
    assert_eq!(report.critical_count(), 2);
    assert_eq!(report.warn_count(), 1);

    let mut character = report.clone();
    character.apply_overrides_and_sort(&MapModOverrides::from([
        ("reflect_phys".into(), ModDanger::Critical),
        ("crit".into(), ModDanger::Safe),
        ("no_regen".into(), ModDanger::Warn),
    ]));
    assert_eq!(
        character
            .mods
            .iter()
            .map(|modifier| (modifier.id, modifier.danger))
            .collect::<Vec<_>>(),
        [
            ("reflect_ele", ModDanger::Critical),
            ("reflect_phys", ModDanger::Critical),
            ("no_regen", ModDanger::Warn),
            ("boss_twinned", ModDanger::Info),
            ("crit", ModDanger::Safe),
        ]
    );
    let safe = MapModOverrides::from([
        ("reflect_phys".into(), ModDanger::Critical),
        ("crit".into(), ModDanger::Safe),
        ("no_regen".into(), ModDanger::Safe),
    ]);
    character.apply_overrides_and_sort(&safe);
    let once = character.clone();
    character.apply_overrides_and_sort(&safe);
    assert_eq!(character, once);
    assert_eq!(character.mods[3].id, "no_regen");
    assert_eq!(character.warn_count(), 0);
    assert_eq!(character.critical_count(), 2);
    assert_eq!(character.info_count(), 1);
    assert_eq!(character.safe_count(), 2);
    character.apply_overrides_and_sort(&MapModOverrides::new());
    assert!(
        character
            .mods
            .iter()
            .all(|m| Some(m.danger) == default_danger(m.id))
    );
    assert_eq!(default_danger("not_a_rule"), None);
}

#[test]
fn danger_cycles_and_overrides_defaults() {
    use ModDanger::*;
    let rule = find_rule("crit").unwrap();
    assert_eq!(
        effective_danger(rule, &MapModOverrides::new()),
        rule.default_danger
    );
    for (a, b) in [
        (Safe, Info),
        (Info, Warn),
        (Warn, Critical),
        (Critical, Safe),
    ] {
        assert_eq!(cycle_danger(a), b);
        assert_eq!(
            effective_danger(rule, &MapModOverrides::from([(rule.id.into(), a)])),
            a
        );
    }
}

#[test]
fn similar_map_mods_keep_independent_danger_overrides() {
    use ModCategory::{Area, Monsters, Player};
    use ModDanger::*;
    let overrides = MapModOverrides::from([
        ("less_armour".into(), Safe),
        ("monster_always_ignite".into(), Safe),
        ("monster_charges".into(), Safe),
        ("monster_steal_charges".into(), Critical),
        ("rare_monsters".into(), Safe),
        ("area_hazards".into(), Safe),
    ]);
    for (ko, en, expected, overridden) in [
        (
            "플레이어의 방어도 30% 감폭",
            "Players have 30% less Armour",
            ("less_armour", "방어도 감폭", Player, Warn),
            Safe,
        ),
        (
            "플레이어의 방어력 30% 감폭",
            "Players have 30% less Defences",
            ("less_defences", "방어력 감폭", Player, Warn),
            Warn,
        ),
        (
            "모든 몬스터의 적중 피해가 항상 점화 유발",
            "All Monster Damage from Hits always Ignites",
            ("monster_always_ignite", "적중 시 항상 점화", Monsters, Warn),
            Safe,
        ),
        (
            "몬스터가 명중 시 20%의 확률로 점화, 동결, 감전 유발",
            "Monsters have a 20% chance to Ignite, Freeze and Shock on Hit",
            (
                "monster_ele_ailments",
                "명중 시 점화, 동결, 감전",
                Monsters,
                Warn,
            ),
            Warn,
        ),
        (
            "몬스터가 명중 시 인내 충전 획득",
            "Monsters gain an Endurance Charge on Hit",
            ("monster_charges", "몬스터 충전 획득", Monsters, Info),
            Safe,
        ),
        (
            "몬스터가 명중 시 권능, 격분, 인내 충전 강탈",
            "Monsters steal Power, Frenzy and Endurance charges on Hit",
            ("monster_steal_charges", "몬스터 충전 강탈", Monsters, Info),
            Critical,
        ),
        (
            "희귀 몬스터 수 20% 증가",
            "20% increased number of Rare Monsters",
            ("rare_monsters", "희귀 몬스터 강화", Monsters, Warn),
            Safe,
        ),
        (
            "희귀 몬스터가 폭발성 중심부 보유",
            "Rare Monsters have Volatile Cores",
            (
                "rare_volatile_cores",
                "희귀 몬스터 폭발성 중심부",
                Monsters,
                Warn,
            ),
            Warn,
        ),
        (
            "지역에 미궁 위해 요소 등장",
            "Area contains Labyrinth Hazards",
            ("area_hazards", "지역 위험 요소", Area, Warn),
            Safe,
        ),
        (
            "몬스터가 명중 시 탐욕스러운 덩굴 2개 유발",
            "Monsters inflict 2 Grasping Vines on Hit",
            (
                "monster_grasping_vines",
                "명중 시 탐욕스러운 덩굴",
                Monsters,
                Warn,
            ),
            Warn,
        ),
    ] {
        for clip in [ko, en] {
            let mut report = parse_map(&map(), clip, &MapInfoSettings::default()).unwrap();
            assert_eq!(report.mods.len(), 1, "{clip}");
            let m = &report.mods[0];
            assert_eq!((m.id, m.label, m.category, m.danger), expected, "{clip}");
            report.apply_overrides_and_sort(&overrides);
            assert_eq!(report.mods[0].danger, overridden, "{clip}");
        }
    }
}

#[test]
fn recognizes_reduced_leech_cap_as_a_player_warning() {
    for clip in [
        "흡수로 인한 플레이어의 초당 총 생명력, 마나, 에너지 보호막 회복량 최대치 (50—60)% 감소",
        "플레이어의 흡수당 총 회복량 최대치 50% 감소",
        "Players have 50% reduced Maximum total Life, Mana and Energy Shield Recovery per second from Leech",
        "Players have 50% reduced Maximum total Life Recovery per second from Leech",
    ] {
        let report = parse_map(&map(), clip, &MapInfoSettings::default()).unwrap();
        assert!(!report.is_uncertain(), "{clip}");
        assert_eq!(report.mods.len(), 1, "{clip}");
        assert_eq!(report.mods[0].id, "less_leech_cap");
        assert_eq!(report.mods[0].category, ModCategory::Player);
        assert_eq!(report.mods[0].danger, ModDanger::Warn);
    }
}

#[test]
fn profane_withered_on_hit_is_a_monster_warning() {
    for clip in [
        "몬스터가 물리 피해의 23(21-25)%를 추가 카오스 피해로 획득\n몬스터가 명중 시 2초 동안 위축 유발",
        "Monsters gain 23% of their Physical Damage as Extra Chaos Damage\nMonsters Inflict Withered for 2 seconds on Hit",
    ] {
        let report = parse_map(&map(), clip, &MapInfoSettings::default()).unwrap();
        assert!(
            report.unknown_mods.is_empty(),
            "{clip}: {:?}",
            report.unknown_mods
        );
        let withered = report
            .mods
            .iter()
            .find(|modifier| modifier.id == "withered")
            .expect(clip);
        assert_eq!(withered.category, ModCategory::Monsters);
        assert_eq!(withered.danger, ModDanger::Warn);
    }
}

#[test]
fn every_regular_poe1_map_mod_line_is_recognized() {
    let settings = MapInfoSettings::default();
    let unknown: Vec<_> = include_str!("../fixtures/poe1-map-mod-lines.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter(|line| {
            let report = parse_map(&map(), line, &settings).unwrap();
            !report.unknown_mods.is_empty()
        })
        .collect();
    assert!(unknown.is_empty(), "{unknown:#?}");
}

#[test]
fn every_distinct_line_of_a_rule_is_kept() {
    for (clip, id, kept) in [
        (
            "몬스터의 카오스 저항 +25%\n몬스터의 원소 저항 +40%",
            "monster_res",
            "몬스터의 카오스 저항 +25%\n몬스터의 원소 저항 +40%",
        ),
        (
            "몬스터가 86%의 추가 물리 피해를 화염 속성으로 가함\n몬스터가 물리 피해의 23(21-25)%를 추가 카오스 피해로 획득",
            "extra_dmg",
            "몬스터가 86%의 추가 물리 피해를 화염 속성으로 가함\n몬스터가 물리 피해의 23(21-25)%를 추가 카오스 피해로 획득",
        ),
        (
            "+25% Monster Chaos Resistance\n+40% Monster Elemental Resistances\n+25% Monster Chaos Resistance",
            "monster_res",
            "+25% Monster Chaos Resistance\n+40% Monster Elemental Resistances",
        ),
    ] {
        let report = parse_map(&map(), clip, &MapInfoSettings::default()).unwrap();
        let modifier = report.mods.iter().find(|m| m.id == id).expect(clip);
        assert_eq!(modifier.raw_line, kept);
    }
}

#[test]
fn unique_monster_shrine_buff_is_not_a_rare_monster_mod() {
    for line in [
        "고유 몬스터가 무작위 성소 버프 1개 보유",
        "Unique Monsters have a random Shrine Buff",
    ] {
        let report = parse_map(&map(), line, &MapInfoSettings::default()).unwrap();
        assert_eq!(
            report.mods.iter().map(|m| m.id).collect::<Vec<_>>(),
            ["unique_shrine_buff"],
            "{line}"
        );
    }
}

#[test]
fn valdo_map_reward_does_not_trigger_an_unknown_danger_warning() {
    for (label, reward, modifier) in [
        ("보상", "마법사의 피", "몬스터가 물리 피해의 18%를 반사"),
        (
            "Reward",
            "Mageblood",
            "Monsters reflect 18% of Physical Damage",
        ),
    ] {
        let item = ItemText {
            map_reward: Some(reward.into()),
            ..map()
        };
        let clip = format!("{label}: {reward}\n--------\n{modifier}");
        let report = parse_map(&item, &clip, &MapInfoSettings::default()).unwrap();
        assert!(
            !report.is_uncertain(),
            "보상 때문에 위험도 미확인 경고가 뜸: {reward}"
        );
        assert_eq!(report.explicit_lines, 1, "피해 반사만 속성으로 세어야 함");
        assert_eq!(
            report.critical_count(),
            1,
            "피해 반사는 치명으로 표시해야 함"
        );
    }
}

#[test]
fn valdo_void_on_death_is_critical() {
    for (header, reward, modifier) in [
        (
            "보상",
            "마법사의 피",
            "지역에서 사망하는 플레이어가 공허로 보내짐",
        ),
        (
            "Reward",
            "Mageblood",
            "Players who Die in area are sent to the Void",
        ),
    ] {
        let item = ItemText {
            map_reward: Some(reward.into()),
            ..map()
        };
        let clip = format!("{header}: {reward}\n--------\n{modifier}");
        let report = parse_map(&item, &clip, &MapInfoSettings::default()).unwrap();
        assert_eq!(report.explicit_lines, 1, "{clip}");
        assert!(report.unknown_mods.is_empty(), "{clip}");
        assert_eq!(report.mods.len(), 1, "{clip}");
        let m = &report.mods[0];
        assert_eq!((m.id, m.label), ("void_on_death", "사망 시 공허로 이동"));
        assert_eq!(m.category, ModCategory::Player);
        assert_eq!(m.danger, ModDanger::Critical);
    }
}

#[test]
fn t17_reward_lines_are_not_unknown_mods() {
    for line in [
        "지역에서 발견하는 화폐 47% 증폭",
        "지역에서 발견하는 실낱 35% 증폭",
        "40% more Maps found in Area",
    ] {
        let report = parse_map(&map(), line, &MapInfoSettings::default()).unwrap();
        assert!(report.unknown_mods.is_empty(), "{line}");
        assert!(report.mods.is_empty(), "{line}");
    }
}

#[test]
fn korean_330_usage_is_ignored_and_atlas_drops_are_distinct() {
    let settings = MapInfoSettings::default();
    let clip = "지도 등급: 16
아틀라스 획득물: +45%
아이템 수량: +72%
--------
전용 지도 장치에서 이 아이템을 사용해 이 등급 이하의 지도 안으로 이동할 수 있습니다. 한 번만 사용할 수 있습니다.";
    let report = parse_map(&map(), clip, &settings).unwrap();
    assert_eq!(report.unknown_mods.len(), 0);
    assert!(report.mods.is_empty());
    assert_eq!(report.atlas_loot, Some(45));
    assert_eq!(report.quantity, Some(72));

    let report = parse_map(&map(), "Atlas Drops: +30%", &settings).unwrap();
    assert_eq!(report.atlas_loot, Some(30));
    assert_eq!(report.quantity, None);
}

#[test]
fn matches_localized_aura_and_flat_reflection_wording() {
    let settings = MapInfoSettings::default();
    for clip in [
        "플레이어가 비-저주 오라 스킬로 받는 효과 (60—80)% 감소\n희귀 몬스터가 물리 가시를 보유하고 800 의 물리 피해 반사",
        "Players have 60% reduced Effect of Non-Curse Auras from Skills\nRare Monsters have Physical Thorns reflecting 800 Physical Damage",
    ] {
        let report = parse_map(&map(), clip, &settings).unwrap();
        assert_eq!(report.unknown_mods.len(), 0);
        assert_eq!(
            report
                .mods
                .iter()
                .map(|modifier| modifier.id)
                .collect::<Vec<_>>(),
            ["reflect_phys", "less_aura"]
        );
    }
}

#[test]
fn unidentified_maps_and_invalid_properties_are_reported_without_guessing() {
    let settings = MapInfoSettings::default();
    for clip in [
        "Map Tier: -1\nItem Quantity: +\nUnidentified\nCorrupted",
        "지도 등급: 등급 없음\n아이템 수량: 오버플로\n미확인\n타락",
    ] {
        let report = parse_map(&map(), clip, &settings).unwrap();
        assert_eq!((report.tier, report.quantity), (None, None));
        assert!(report.unidentified);
        assert!(report.is_uncertain());
        assert!(report.corrupted);
        assert!(report.mods.is_empty());
        assert_eq!(report.unknown_mods.len(), 0);
    }
    let item = ItemText {
        unidentified: Some(true),
        ..map()
    };
    assert!(parse_map(&item, "", &settings).unwrap().is_uncertain());
}

#[test]
fn unique_map_flavor_block_does_not_count_as_mods() {
    let item = ItemText {
        rarity: Some(Rarity::Unique),
        ..map()
    };
    let clip = "Map Tier: 16
--------
Area has patches of Chilled Ground
Unknown area modifier
--------
The danger lies deep in the ice.
Monsters reflect 40% of Elemental Damage
--------
Corrupted
--------
Travel to a Map by using this in a personal Map Device.";
    let report = parse_map(&item, clip, &MapInfoSettings::default()).unwrap();
    assert_eq!(report.mods.len(), 1);
    assert_eq!(report.mods[0].id, "ground_effects");
    assert_eq!(report.unknown_mods, ["Unknown area modifier"]);
    assert!(report.corrupted);
    let with_notes = clip.replace(
        "Corrupted",
        "메모: 판매\n미확인\n--------\nCorrupted\nNote: sale",
    );
    assert_eq!(
        parse_map(&item, &with_notes, &MapInfoSettings::default()).unwrap(),
        report
    );
}

#[test]
fn every_rule_is_unique_and_matches_in_both_languages() {
    let rules = rules(Game::Poe1);
    assert!(rules.len() >= 25);
    let mut ids = HashSet::new();
    let settings = MapInfoSettings::default();
    for rule in rules {
        assert!(ids.insert(rule.id), "{}", rule.id);
        for english in [true, false] {
            let patterns = rule
                .patterns
                .iter()
                .filter(|pattern| pattern.is_ascii() == english);
            let mut count = 0;
            for pattern in patterns {
                let line = pattern.replace('#', "137");
                let report = parse_map(&map(), &line, &settings).unwrap();
                assert!(
                    report
                        .mods
                        .iter()
                        .any(|modifier| modifier.id == rule.id
                            && modifier.danger == rule.default_danger),
                    "{}: {line}",
                    rule.id
                );
                count += 1;
            }
            assert!(count > 0, "{}: english={english}", rule.id);
        }
    }
    assert_eq!(ModCategory::Monsters.label(), "몬스터");
    assert_eq!(ModCategory::Bosses.label(), "보스");
    assert_eq!(ModCategory::Area.label(), "지역");
}

#[test]
fn advanced_mod_kind_ignores_names_and_tags() {
    use exile_core::item_info::{ModKind, mods};

    let settings = MapInfoSettings::default();
    for (header, kind) in [
        (r#"{ Prefix Modifier "Implicit" }"#, ModKind::Prefix),
        ("{ Prefix Modifier — Implicit }", ModKind::Prefix),
        (r#"{ Crafted Suffix Modifier "Prefix" }"#, ModKind::Suffix),
        (r#"{ 접미어 속성 부여 "고정" — 접두어 }"#, ModKind::Suffix),
        (r#"{ Unique Modifier "Implicit" }"#, ModKind::Other),
        (r#"{ iMpLiCiT Modifier "Prefix" }"#, ModKind::Implicit),
        (r#"{ 고정 속성 부여 "접미어" }"#, ModKind::Implicit),
    ] {
        let clip = format!("{header}\nMonsters have increased Life\nMonsters deal extra Damage");
        assert_eq!(mods(&clip, false)[0].kind, kind, "{header}");
        let map = parse_map(&map(), &clip, &settings).unwrap();
        let stone = parse_waystone(&waystone(), &clip, &settings).unwrap();
        let explicit = usize::from(kind != ModKind::Implicit);
        assert_eq!(map.explicit_lines, explicit, "{header}");
        assert_eq!(stone.explicit_lines, explicit, "{header}");
    }
}

#[test]
fn explicit_lines_excludes_mirrored_status_and_advanced_implicit_headers() {
    let settings = MapInfoSettings::default();
    let clip = "Map Tier: 16
--------
{ Implicit Modifier — Area }
Area contains extra shrines
--------
{ Prefix Modifier \"Synthetic\" }
Monsters reflect 18% of Elemental Damage
--------
Mirrored";
    let report = parse_map(&map(), clip, &settings).unwrap();
    assert_eq!(report.explicit_lines, 1);
    assert_eq!(report.mods.len(), 1);
    assert_eq!(report.mods[0].id, "reflect_ele");
    assert!(
        !report.unknown_mods.iter().any(|line| line == "Mirrored"),
        "Mirrored status should not be treated as an unknown mod: {:?}",
        report.unknown_mods
    );

    let ko_clip = "지도 등급: 16
--------
{ 고정 속성 — 지역 }
지역에 추가 성소 존재
--------
{ 접두어 속성 }
몬스터가 원소 피해의 18%를 반사
--------
복제됨";
    let ko_report = parse_map(&map(), ko_clip, &settings).unwrap();
    assert_eq!(ko_report.explicit_lines, 1);
    assert!(!ko_report.unknown_mods.iter().any(|line| line == "복제됨"));
}

#[test]
fn recognizes_330_area_content_mods_and_skips_rare_only_and_delirium_reward_lines() {
    let settings = MapInfoSettings::default();
    let clip = "Map Tier: 16
--------
{ Rare-only Prefix Modifier \"Synthetic\" }
Area contains a buried Pandemonium Sentinel
--------
{ Rare-only Suffix Modifier \"of Synthetic\" }
Area contains a buried Apex Sentinel
Area contains a buried Stalker Sentinel
Area contains a Mirage
Area contains the Viridian Wildwood
Area contains an Evocator of Beidat
Area contains an Evocator of K'Tash
Area contains an Evocator of Ghorr
Area contains a Mirror of Delirium
Delirium Reward Type: Currency";
    let report = parse_map(&map(), clip, &settings).unwrap();
    assert!(report.unknown_mods.is_empty(), "{:?}", report.unknown_mods);
    assert_eq!(report.explicit_lines, 2);
    let ids: Vec<_> = report.mods.iter().map(|modifier| modifier.id).collect();
    assert_eq!(
        ids,
        [
            "area_pandemonium_sentinel",
            "area_apex_sentinel",
            "area_stalker_sentinel",
            "area_mirage",
            "area_wildwood",
            "area_beidat_evocator",
            "area_ktash_evocator",
            "area_ghorr_evocator",
            "area_delirium_mirror",
        ]
    );
    assert!(report.mods.iter().all(|modifier| {
        modifier.category == ModCategory::Area && modifier.danger == ModDanger::Info
    }));
}

#[test]
fn korean_330_area_content_mods_need_the_area_sentence_frame() {
    let settings = MapInfoSettings::default();
    let ids = |clip: &str| {
        let report = parse_map(&map(), clip, &settings).unwrap();
        report
            .mods
            .iter()
            .map(|modifier| modifier.id)
            .collect::<Vec<_>>()
    };
    let positive = "지도 등급: 16
--------
{ 희귀 전용 접두어 속성 }
지역에 묻힌 대혼란 파수꾼 등장
지역에 묻힌 거물 파수꾼 등장
지역에 묻힌 추적자 파수꾼 등장
지역에 취록의 야생림 존재
지역에 환영의 거울 존재";
    assert_eq!(
        ids(positive),
        [
            "area_pandemonium_sentinel",
            "area_apex_sentinel",
            "area_stalker_sentinel",
            "area_wildwood",
            "area_delirium_mirror",
        ]
    );
    let negative = "지도 등급: 16
--------
{ 접두어 속성 }
대혼란 파수꾼 사용
거물 파수꾼의 강화 효과 20% 증가
추적자 파수꾼 사용 횟수 제한: 1
취록의 야생림 보상 증가
환영의 거울에서 나온 몬스터의 피해 30% 증가";
    let matched = ids(negative);
    assert!(
        !matched.iter().any(|id| id.starts_with("area_")),
        "{matched:?}"
    );
}

fn waystone() -> ItemText {
    ItemText {
        name: "견본 경로석".into(),
        base: Some("경로석 (15등급)".into()),
        item_level: Some(79),
        ..map()
    }
}

// [미검증] 카카오 1.0 `Ctrl+C` 표본이 아니라 게임 표 ClientStrings의 머리말 이름과
// poe2db kr 경로석 모드 문구로 만든 글이다.
const WAYSTONE_CLIP: &str = "아이템 종류: 경로석
아이템 희귀도: 희귀
견본 경로석
경로석 (15등급)
--------
몬스터 레벨: 79
부활 횟수: 3
아이템 희귀도: +41% (augmented)
무리 규모: +16% (augmented)
몬스터 희귀도: +46% (augmented)
몬스터 효율: +29% (augmented)
경로석 출현 확률: +170% (augmented)
--------
아이템 레벨: 79
--------
몬스터가 피해의 22%를 추가 화염 피해로 줌
지역에서 발견하는 경로석 15% 증폭
플레이어 저항 최대치 -8%
지역이 시간의 사슬 저주에 걸림
새로운 경로석 속성
--------
타락
--------
지도 장치에서 사용하면 지도 안으로 이동할 수 있습니다. 경로석은 한 번만 사용할 수 있습니다.";

#[test]
fn parses_korean_waystone_header_and_mods() {
    for clip in [
        WAYSTONE_CLIP.to_owned(),
        WAYSTONE_CLIP.replace('\n', "\r\n"),
    ] {
        let report = parse_waystone(&waystone(), &clip, &MapInfoSettings::default()).unwrap();
        assert_eq!(report.title, "견본 경로석");
        assert_eq!(report.tier, Some(15));
        assert_eq!(report.quantity, None);
        assert_eq!(report.rarity, Some(41));
        assert_eq!(report.pack_size, Some(16));
        assert_eq!(
            report.waystone,
            Some(WaystoneRolls {
                monster_rarity: Some(46),
                monster_effectiveness: Some(29),
                waystone_chance: Some(170),
                revives: Some(3),
            })
        );
        assert!(report.corrupted);
        assert_eq!(report.explicit_lines, 4);
        assert_eq!(report.unknown_mods, ["새로운 경로석 속성"]);
        assert_eq!(
            report
                .mods
                .iter()
                .map(|modifier| modifier.id)
                .collect::<Vec<_>>(),
            ["poe2_max_res", "poe2_temp_chains", "poe2_extra_dmg",]
        );
    }
}

#[test]
fn parses_english_waystone_header() {
    let clip = "Item Class: Waystones
Rarity: Magic
Waystone (Tier 15)
--------
Waystone Tier: 15
Revives Available: 0
Item Rarity: +14% (augmented)
Pack Size: +9% (augmented)
Waystone Drop Chance: +25% (augmented)
--------
Item Level: 79
--------
Players are periodically Cursed with Enfeeble
25% increased Waystones found in Area
--------
Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once.";
    let report = parse_waystone(&waystone(), clip, &MapInfoSettings::default()).unwrap();
    assert_eq!(report.tier, Some(15));
    assert_eq!(report.rarity, Some(14));
    assert_eq!(report.pack_size, Some(9));
    let rolls = report.waystone.unwrap();
    assert_eq!(rolls.waystone_chance, Some(25));
    assert_eq!(rolls.revives, Some(0));
    assert_eq!(rolls.monster_rarity, None);
    assert!(report.unknown_mods.is_empty());
    assert_eq!(report.explicit_lines, 1);
    assert_eq!(report.mods[0].id, "poe2_enfeeble");
}

#[test]
fn poe1_maps_have_no_waystone_rolls_and_ignore_poe2_rules() {
    let report = parse_map(
        &map(),
        "플레이어 저항 최대치 -8%\n지역에서 발견하는 경로석 15% 증폭",
        &MapInfoSettings::default(),
    )
    .unwrap();
    assert_eq!(report.waystone, None);
    assert!(report.mods.is_empty());
    assert_eq!(report.unknown_mods.len(), 2);
}

#[test]
fn every_poe2_rule_matches_and_ids_differ_from_poe1() {
    let mut ids: HashSet<_> = rules(Game::Poe1).iter().map(|rule| rule.id).collect();
    let settings = MapInfoSettings::default();
    for rule in rules(Game::Poe2) {
        assert!(ids.insert(rule.id), "{}", rule.id);
        assert!(rule.id.starts_with("poe2_"), "{}", rule.id);
        assert_eq!(find_rule(rule.id), Some(rule));
        for english in [true, false] {
            let mut count = 0;
            for pattern in rule
                .patterns
                .iter()
                .filter(|pattern| pattern.is_ascii() == english)
            {
                let line = pattern.replace('#', "137");
                let report = parse_waystone(&waystone(), &line, &settings).unwrap();
                assert!(
                    report.mods.iter().any(|modifier| modifier.id == rule.id),
                    "{}: {line}",
                    rule.id
                );
                count += 1;
            }
            assert!(count > 0, "{}: english={english}", rule.id);
        }
    }
}

#[test]
fn poe2_less_curse_is_a_monster_modifier() {
    let line = "몬스터에게 적용되는 저주 효과 45% 감폭";
    let report = parse_waystone(&waystone(), line, &MapInfoSettings::default()).unwrap();
    assert_eq!(report.mods.len(), 1);
    assert_eq!(report.mods[0].id, "poe2_less_curse");
    assert_eq!(report.mods[0].category, ModCategory::Monsters);
}

#[test]
fn poe2_mod_lines_from_poe2db_do_not_cross_match() {
    // 서로 비슷한 문구가 다른 규칙에 걸리지 않는지 본다.
    for (line, id) in [
        ("몬스터 피해 12% 증가", "poe2_monster_damage"),
        ("몬스터 피해가 12%의 원소 저항 관통", "poe2_ele_pen"),
        ("몬스터의 원소 저항 +30%", "poe2_monster_res"),
        ("몬스터의 원소 상태 이상 적용 90% 증가", "poe2_ele_ailment"),
        (
            "몬스터가 최대 생명력의 20%를 추가 에너지 보호막 최대치로 획득",
            "poe2_extra_es",
        ),
        ("몬스터의 생명력 22% 증폭", "poe2_monster_life"),
        ("희귀 몬스터가 속성 부여 1개 추가 보유", "poe2_rare_mods"),
    ] {
        let report = parse_waystone(&waystone(), line, &MapInfoSettings::default()).unwrap();
        assert_eq!(
            report
                .mods
                .iter()
                .map(|modifier| modifier.id)
                .collect::<Vec<_>>(),
            [id],
            "{line}"
        );
    }
}

#[test]
fn waystone_reward_lines_are_not_unknown_mods() {
    for line in [
        "지역에서 발견하는 경로석 15% 증폭",
        "이 지역에서 발견하는 아이템의 희귀도 14% 증폭",
        "무리 규모 8% 증폭",
        "몬스터의 효율 16% 증폭",
        "마법 및 희귀 몬스터 25% 증폭",
        "희귀 몬스터 25% 증가",
        "희귀 몬스터가 몬스터 속성을 보유할 확률 23% 증폭",
    ] {
        let report = parse_waystone(&waystone(), line, &MapInfoSettings::default()).unwrap();
        assert!(report.mods.is_empty(), "{line}");
        assert!(report.unknown_mods.is_empty(), "{line}");
        assert_eq!(report.explicit_lines, 0, "{line}");
    }
}

// 카카오 1.0 한국어 고급 복사 표본(소유자, 2026-12-17). 등급 줄이 없고 등급은 기본 유형 이름에만 있다.
const KAKAO_WAYSTONE_ADVANCED: &str = "아이템 종류: 경로석
아이템 희귀도: 희귀
훼손된 탐험
경로석 (15등급)
--------
몬스터 레벨: 79
부활 횟수: 0 (augmented)
아이템 희귀도: +13% (augmented)
무리 규모: +34% (augmented)
몬스터 효율: +15% (augmented)
경로석 출현 확률: +95% (augmented)
--------
아이템 레벨: 81
--------
{ 접두어 속성 부여 \"파멸적인\" (등급: 1) }
몬스터의 치명타 명중 확률 233(200-240)% 증가
몬스터의 치명타 피해 보너스 +23(21-25)%
{ 접두어 속성 부여 \"천둥 같은\" (등급: 1) }
몬스터가 피해의 18(15-19)%를 추가 번개 피해로 줌
{ 접두어 속성 부여 \"정확한\" (등급: 1) }
몬스터의 정확도 30(30-40)% 증가
{ 접미어 속성 부여 \"- 화염\" (등급: 1) }
지역에 점화 지대 존재
{ 접미어 속성 부여 \"- 완충\" (등급: 1) }
몬스터가 최대 생명력의 24(12-25)%를 추가 에너지 보호막 최대치로 획득
{ 접미어 속성 부여 \"- 노출\" (등급: 1) }
플레이어 저항 최대치 -6(-8--6)%
--------
지도 장치에서 사용하면 지도 안으로 이동할 수 있습니다. 경로석은 한 번만 사용할 수 있습니다.
--------
타락";

#[test]
fn kakao_advanced_copy_waystone_sample() {
    let item = ItemText {
        name: "훼손된 탐험".into(),
        item_level: Some(81),
        ..waystone()
    };
    let report =
        parse_waystone(&item, KAKAO_WAYSTONE_ADVANCED, &MapInfoSettings::default()).unwrap();
    assert_eq!(report.title, "훼손된 탐험");
    assert_eq!(report.tier, Some(15));
    assert_eq!(report.rarity, Some(13));
    assert_eq!(report.pack_size, Some(34));
    assert_eq!(
        report.waystone,
        Some(WaystoneRolls {
            monster_rarity: None,
            monster_effectiveness: Some(15),
            waystone_chance: Some(95),
            revives: Some(0),
        })
    );
    assert!(report.corrupted);
    assert_eq!(report.explicit_lines, 6, "모드 수를 센다");
    assert!(report.unknown_mods.is_empty());
    let crit = report.mods.iter().find(|m| m.id == "poe2_crit").unwrap();
    assert_eq!(
        crit.raw_line,
        "몬스터의 치명타 명중 확률 233(200-240)% 증가\n몬스터의 치명타 피해 보너스 +23(21-25)%"
    );
    assert_eq!(
        report
            .mods
            .iter()
            .map(|modifier| modifier.id)
            .collect::<Vec<_>>(),
        [
            "poe2_max_res",
            "poe2_extra_dmg",
            "poe2_crit",
            "poe2_extra_es",
            "poe2_accuracy",
            "poe2_ground"
        ]
    );
}

#[test]
fn build_dependent_rules_name_existing_rules_of_their_game() {
    let ids = |game| {
        build_dependent_rules(game)
            .map(|rule| rule.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(Game::Poe1),
        [
            "reflect_phys",
            "reflect_ele",
            "no_regen",
            "no_leech",
            "hexproof"
        ]
    );
    assert_eq!(
        ids(Game::Poe2),
        ["poe2_less_cdr", "poe2_flask_charges", "poe2_less_curse"]
    );
}

#[test]
fn kakao_330_map_counts_affixes_and_keeps_all_effects() {
    let clip = r#"아이템 종류: 지도
아이템 희귀도: 희귀
천공인 샛길
지도 (8등급)
--------
아틀라스 획득물: +81% (augmented)
아이템 희귀도: +104% (augmented)
몬스터 무리 규모: +31% (augmented)
실낱 더 많음: +35% (augmented)
--------
아이템 레벨: 75
--------
몬스터 레벨: 75
--------
{ 고정 속성 부여 }
지역이 태초자의 기억의 영향을 받음 — 변경이 불가능한 값
--------
{ 접두어 속성 부여 "쾌속의" (등급: 1) }
몬스터의 이동 속도 26(25-30)% 증가
몬스터의 공격 속도 35(35-45)% 증가
몬스터의 시전 속도 35(35-45)% 증가
{ 접두어 속성 부여 "불타는" — 피해, 물리, 원소, 화염 }
몬스터가 104(90-110)%의 추가 물리 피해를 화염 속성으로 가함
{ 접두어 속성 부여 "반사된" — 피해, 원소 }
희귀 몬스터가 원소 가시를 보유하고 1500의 원소 피해 반사
{ 접미어 속성 부여 "- 독액" (등급: 1) }
몬스터의 공격 명중 시 중독 — 변경이 불가능한 값
("중독"은 지속 카오스 피해를 가하며, 피해량은 해당 스킬의 기본 물리 및 카오스 피해에 의해 결정됩니다. 중독은 다회 적용될 시에 중첩됩니다.)
몬스터의 모든 명중 피해가 중독 유발 가능
몬스터의 중독 지속시간 100% 증가
{ 접미어 속성 부여 "- 절연" — 원소, 화염, 냉기, 번개, 상태 이상 }
몬스터가 70%의 확률로 원소 상태 이상 긴급회피
(원소 상태 이상 - 점화, 그을림, 냉각, 동결, 허약, 감전, 활력 감소)
{ 접미어 속성 부여 "- 덧없음" (등급: 1) }
플레이어에게 적용되는 버프가 100% 더 빠르게 만료됨
--------
전용 지도 장치에서 이 아이템을 사용해 이 등급 이하의 지도 안으로 이동할 수 있습니다. 한 번만 사용할 수 있습니다."#;
    let item = ItemText {
        class: "MapKey".into(),
        name: "천공인 샛길".into(),
        base: Some("지도 (8등급)".into()),
        item_level: Some(75),
        ..map()
    };
    let report = parse_map(&item, clip, &MapInfoSettings::default()).unwrap();
    assert_eq!((report.tier, report.atlas_loot), (Some(8), Some(81)));
    assert_eq!(report.explicit_lines, 6, "{:?}", report.unknown_mods);
    assert!(report.unknown_mods.is_empty(), "{:?}", report.unknown_mods);
    let poison = report.mods.iter().find(|m| m.id == "poison_bleed").unwrap();
    assert_eq!(
        poison.raw_line,
        "몬스터의 공격 명중 시 중독\n몬스터의 모든 명중 피해가 중독 유발 가능\n몬스터의 중독 지속시간 100% 증가"
    );
}

#[test]
fn kakao_threads_are_properties_and_implicit_dangers_still_match() {
    let clip = "More Threads: +35% (augmented)
--------
{ Implicit Modifier }
Area is influenced by The Originator's Memory — Unscalable Value
Area contains unknown implicit hazard
Monsters reflect 18% of Elemental Damage — Unscalable Value
--------
Unknown explicit effect
Unknown effect (enchant)";
    let report = parse_map(&map(), clip, &MapInfoSettings::default()).unwrap();
    assert_eq!(
        report.unknown_mods,
        [
            "Area contains unknown implicit hazard",
            "Unknown explicit effect",
            "Unknown effect (enchant)",
        ]
    );
    assert_eq!(report.explicit_lines, 1);
    assert_eq!(report.mods[0].id, "reflect_ele");
    assert_eq!(
        report.mods[0].raw_line,
        "Monsters reflect 18% of Elemental Damage"
    );
}

#[test]
fn kakao_tiered_unidentified_waystone_is_a_status() {
    for status in ["미확인 (2등급)", "Unidentified (Tier 2)"] {
        let report = parse_waystone(&waystone(), status, &MapInfoSettings::default()).unwrap();
        assert!(report.unidentified, "{status}");
        assert_eq!(report.explicit_lines, 0);
        assert!(report.unknown_mods.is_empty());
    }
}

/// 3.30 지도는 등급 줄이 없고 기본 유형 이름에 등급이 있다.
#[test]
fn parses_poe1_map_keys_with_the_tier_in_the_base_name() {
    let item = ItemText {
        class: "MapKey".into(),
        base: Some("지도 (16등급)".into()),
        ..map()
    };
    let clip = "아이템 종류: 지도
아이템 희귀도: 희귀
견본 지도
지도 (16등급)
--------
아틀라스 획득물: +65% (augmented)
아이템 희귀도: +39% (augmented)
몬스터 무리 규모: +25% (augmented)
--------
아이템 레벨: 85
--------
몬스터 레벨: 83
--------
{ 접두어 속성 부여 \"적대자의\" (등급: 1) }
희귀 몬스터 수 27(20-30)% 증가
{ 접두어 속성 부여 \"이중\" (등급: 1) }
지역에 고유 보스 2마리 등장 — 변경이 불가능한 값
{ 접두어 속성 부여 \"기어가는\" (등급: 1) }
지역에 바다 마녀 및 유충 서식 — 변경이 불가능한 값
{ 접두어 속성 부여 \"사술 수호의\" (등급: 1) — 시전, 저주 }
몬스터에게 걸리는 저주 효과 40% 감폭
{ 접미어 속성 부여 \"- 인내\" (등급: 1) }
몬스터가 명중 시 인내 충전 획득
{ 접미어 속성 부여 \"- 혈맹\" (등급: 1) }
마법 몬스터 23(20-30)% 증가
{ 접미어 속성 부여 \"- 강인함\" (등급: 1) — 피해, 치명타 }
몬스터가 치명타로 받는 추가 피해 38(36-40)% 감소
--------
전용 지도 장치에서 이 아이템을 사용해 이 등급 이하의 지도 안으로 이동할 수 있습니다. 한 번만 사용할 수 있습니다.";
    for clip in [clip.to_owned(), clip.replace('\n', "\r\n")] {
        let report = parse_map(&item, &clip, &MapInfoSettings::default()).unwrap();
        assert_eq!(report.tier, Some(16));
        assert_eq!(report.atlas_loot, Some(65));
        assert_eq!(report.rarity, Some(39));
        assert_eq!(report.pack_size, Some(25));
        assert_eq!(report.explicit_lines, 7);
        let mut ids: Vec<_> = report.mods.iter().map(|modifier| modifier.id).collect();
        ids.sort_unstable();
        assert_eq!(
            ids,
            [
                "boss_twinned",
                "magic_monsters",
                "monster_charges",
                "monster_crit_res",
                "monster_habitat",
                "monster_less_curse",
                "rare_monsters",
            ]
        );
        assert!(report.unknown_mods.is_empty(), "{:?}", report.unknown_mods);
    }
}
