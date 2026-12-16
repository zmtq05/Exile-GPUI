use std::path::Path;

use exile_core::datapack::{DataPack, NameEntry};
use exile_core::game::Game;
use exile_core::item_info::{DamageRange, StatLine, lines, parse, strip_markup};

const MINI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/datapack-mini");

fn pack() -> DataPack {
    DataPack::load(Path::new(MINI), Game::Poe1).unwrap()
}

fn shown(lines: &[StatLine]) -> Vec<(&str, &str)> {
    lines
        .iter()
        .map(|line| (line.label.as_str(), line.value.as_str()))
        .collect()
}

const POE1_WEAPON: &str = "아이템 종류: 한손 도끼\n\
아이템 희귀도: 희귀\n\
재앙 이빨\n\
수염 도끼\n\
--------\n\
한손 도끼\n\
퀄리티: +20% (augmented)\n\
물리 피해: 80-160 (augmented)\n\
원소 피해: 10-20 (augmented), 3-57 (augmented)\n\
치명타 확률: 5.00%\n\
초당 공격 횟수: 1.50 (augmented)\n\
무기 범위: 1.1미터\n\
--------\n\
요구사항:\n\
레벨: 64\n\
--------\n\
아이템 레벨: 84\n\
--------\n\
물리 피해 120% 증가\n\
원소 피해: 30% 증가\n\
에너지 보호막: 999\n";

#[test]
fn poe1_weapon_dps_sums_every_damage_range() {
    let stats = parse(POE1_WEAPON, &pack()).unwrap();
    assert_eq!(stats.quality, Some(20));
    assert_eq!(
        stats.physical,
        Some(DamageRange {
            min: 80.,
            max: 160.
        })
    );
    assert_eq!(
        stats.elemental.len(),
        2,
        "mod lines stay out of the properties"
    );
    assert_eq!(stats.critical_chance, Some(5.));
    assert_eq!(stats.attacks_per_second, Some(1.5));
    assert_eq!(
        shown(&lines(&stats, Some(84))),
        [
            ("DPS", "247.5"),
            ("물리 DPS", "180.0"),
            ("원소 DPS", "67.5"),
            ("아이템 레벨", "84"),
        ]
    );
    assert!(lines(&stats, None)[0].emphasis);
}

#[test]
fn poe2_weapon_reads_split_elements_and_marked_up_pack_labels() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    pack.names.client_strings.insert(
        "ItemDisplayWeaponCriticalStrikeChance".into(),
        NameEntry {
            en: "[Critical|Critical Hit] Chance".into(),
            ko: "[Critical|치명 명중] 확률".into(),
        },
    );
    let clip = "Item Class: Quarterstaves\r\n\
Rarity: Rare\r\n\
Doom Song\r\n\
Expert Long Quarterstaff\r\n\
--------\r\n\
Quarterstaff\r\n\
화염 피해: 10-20\r\n\
번개 피해: 1-99 (augmented)\r\n\
카오스 피해: 5-5\r\n\
치명 명중 확률: 11.50%\r\n\
초당 공격 횟수: 1.40\r\n\
--------\r\n";
    let stats = parse(clip, &pack).unwrap();
    assert_eq!(stats.elemental.len(), 2);
    assert_eq!(
        stats.critical_chance,
        Some(11.5),
        "pack label wins over markup"
    );
    assert_eq!(
        shown(&lines(&stats, None)),
        [("DPS", "98.0"), ("원소 DPS", "91.0"), ("카오스 DPS", "7.0")]
    );
}

#[test]
fn armour_lists_defences_and_skips_zero() {
    let clip = "아이템 종류: 방패\n아이템 희귀도: 마법\n강철 방패\n--------\n\
막기 확률: 26%\n방어도: 1,234 (augmented)\n회피: 0\n에너지 보호막: 80\n--------\n\
아이템 레벨: 70\n";
    let stats = parse(clip, &pack()).unwrap();
    assert_eq!(
        shown(&lines(&stats, Some(70))),
        [
            ("막기 확률", "26%"),
            ("방어도", "1234"),
            ("에너지 보호막", "80"),
            ("아이템 레벨", "70"),
        ]
    );
}

#[test]
fn items_without_combat_properties_have_no_stats() {
    let flask = "아이템 종류: 생명력 플라스크\n아이템 희귀도: 일반\n신성한 생명력 플라스크\n--------\n\
퀄리티: +20%\n3.00초 동안 2400 생명력 회복\n--------\n";
    assert_eq!(parse(flask, &pack()), None);
    assert_eq!(parse("그냥 글자", &pack()), None);
}

#[test]
fn markup_keeps_the_shown_text() {
    assert_eq!(strip_markup("[Physical|물리] 피해"), "물리 피해");
    assert_eq!(strip_markup("[Armour]"), "Armour");
    assert_eq!(strip_markup("a [b"), "a [b");
}

#[test]
fn single_damage_type_names_the_total_row() {
    let clip = |damage: &str| {
        format!(
            "아이템 종류: 활\n아이템 희귀도: 일반\n뼈 활\n--------\n{damage}\n초당 공격 횟수: 2.00\n--------\n"
        )
    };
    let physical = parse(&clip("물리 피해: 10-20"), &pack()).unwrap();
    assert_eq!(shown(&lines(&physical, None)), [("물리 DPS", "30.0")]);
    let chaos = parse(&clip("카오스 피해: 5-15"), &pack()).unwrap();
    let chaos = lines(&chaos, None);
    assert_eq!(shown(&chaos), [("카오스 DPS", "20.0")]);
    assert!(chaos[0].emphasis);
}
