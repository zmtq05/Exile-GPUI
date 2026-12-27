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
            ("물리 DPS", "180"),
            ("원소 DPS", "67.5"),
            ("아이템 레벨", "84"),
        ]
    );
    assert!(lines(&stats, None)[0].emphasis);
}

#[test]
fn dps_keeps_one_decimal_rounding_before_dropping_zeros() {
    let clip = "활\n--------\n물리 피해: 9-9\n초당 공격 횟수: 1.25\n--------\n";
    assert_eq!(
        q20_shown(Game::Poe1, clip),
        owned(&[("물리 DPS", "11.2 (Q20 13.5)")])
    );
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
        [("DPS", "98"), ("원소 DPS", "91"), ("카오스 DPS", "7")]
    );
}

#[test]
fn poe2_weapon_dps_averages_min_or_max_damage() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;

    let ko = "창\n--------\n\
번개 피해: 1 또는 99 (augmented)\n초당 공격 횟수: 2.00\n--------\n";
    let stats = parse(ko, &pack).unwrap();
    assert_eq!(shown(&lines(&stats, None)), [("원소 DPS", "100")]);

    let en = "Spear\n--------\n\
Physical Damage: 10-20\nLightning Damage: 1 or 99\nAttacks per Second: 2.00\n--------\n";
    let stats = parse(en, &pack).unwrap();
    assert_eq!(
        shown(&lines(&stats, None)),
        [("DPS", "130"), ("물리 DPS", "30"), ("원소 DPS", "100")]
    );
}

#[test]
fn armour_lists_defences_and_skips_zero() {
    let clip = "아이템 종류: 방패\n아이템 희귀도: 마법\n강철 방패\n--------\n\
막기 확률: 26%\n방어도: 1,234 (augmented)\n회피: 0\n에너지 보호막: 80\n--------\n\
아이템 레벨: 70\n";
    let stats = parse(clip, &pack()).unwrap();
    let rows = lines(&stats, Some(70));
    assert_eq!(
        shown(&rows),
        [
            ("막기 확률", "26%"),
            ("방어도", "1234"),
            ("에너지 보호막", "80"),
            ("아이템 레벨", "70"),
        ]
    );
    assert_eq!(rows[1].q20.as_deref(), Some("1481"));
    assert_eq!(rows[2].q20.as_deref(), Some("96"));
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
    let rows = lines(&physical, None);
    assert_eq!(shown(&rows), [("물리 DPS", "30")]);
    assert_eq!(rows[0].q20.as_deref(), Some("36"));
    assert!(rows[0].emphasis);
    let chaos = parse(&clip("카오스 피해: 5-15"), &pack()).unwrap();
    let chaos = lines(&chaos, None);
    assert_eq!(shown(&chaos), [("카오스 DPS", "20")]);
    assert!(chaos[0].emphasis);
}

/// 카카오 PoE2 1.0에서 소유자가 `Ctrl+C`로 복사한 쇠뇌(요구치 미달).
const POE2_CROSSBOW: &str = include_str!("../fixtures/items/poe2-crossbow-unusable.txt");

fn poe2_pack_with_crossbow() -> DataPack {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    pack.names.item_classes.insert(
        "Crossbow".into(),
        NameEntry {
            en: "Crossbows".into(),
            ko: "쇠뇌".into(),
        },
    );
    pack
}

#[test]
fn unusable_item_banner_does_not_hide_the_properties() {
    let pack = poe2_pack_with_crossbow();
    let stats = parse(POE2_CROSSBOW, &pack).unwrap();
    assert_eq!(
        shown(&lines(&stats, Some(79))),
        [("물리 DPS", "176.4"), ("아이템 레벨", "79")]
    );
    let item = exile_core::item_text::parse(POE2_CROSSBOW, &pack).unwrap();
    assert_eq!(item.name, "최면의 중심부");
    assert_eq!(item.base.as_deref(), Some("트라투스 대포"));
    assert_eq!(item.item_level, Some(79));
}

#[test]
fn advanced_copy_mod_headers_give_kind_tier_and_plain_text() {
    use exile_core::item_info::{ModKind, mods};

    let mods = mods(POE2_CROSSBOW, false);
    let summary: Vec<_> = mods
        .iter()
        .map(|m| (m.kind, m.tier, m.crafted, m.desecrated, m.lines.join(" / ")))
        .collect();
    assert_eq!(
        summary,
        [
            (
                ModKind::Implicit,
                None,
                false,
                false,
                "탄약 장전 또는 발사 불가".to_owned()
            ),
            (
                ModKind::Prefix,
                Some(8),
                false,
                false,
                "물리 피해 43% 증가".to_owned()
            ),
            (
                ModKind::Prefix,
                Some(1),
                false,
                true,
                "유탄 스킬의 재사용 횟수 +1회".to_owned()
            ),
            (
                ModKind::Suffix,
                Some(3),
                false,
                false,
                "유탄 스킬의 재사용 대기시간 회복 속도 25% 증가".to_owned()
            ),
            (
                ModKind::Suffix,
                Some(1),
                false,
                false,
                "명중한 적 하나당 생명력 5 획득".to_owned()
            ),
            (
                ModKind::Suffix,
                Some(1),
                true,
                false,
                "모든 공격 스킬 레벨 +3".to_owned()
            ),
        ]
    );
    assert_eq!(mods[1].name.as_deref(), Some("무거운"));
}

#[test]
fn mod_headers_in_english_and_negative_ranges() {
    use exile_core::item_info::{ModKind, mods};

    let clip = "Item Class: Waystones\nRarity: Rare\nX\nWaystone (Tier 15)\n--------\n\
{ Suffix Modifier \"of Exposure\" (Tier: 2) }\n\
Players have -6(-8--6)% to all maximum Resistances\n\
{ Crafted Prefix Modifier \"Upgraded\" (Tier: 1) — Life }\n\
+80(70-89) to maximum Life\n\
{ Unique Modifier }\n\
Adds 1(1-2) to 3(3-4) Fire Damage\n";
    let mods = mods(clip, false);
    assert_eq!(mods.len(), 3);
    assert_eq!((mods[0].kind, mods[0].tier), (ModKind::Suffix, Some(2)));
    assert_eq!(
        mods[0].lines,
        ["Players have -6% to all maximum Resistances"]
    );
    assert!(mods[1].crafted && mods[1].kind == ModKind::Prefix);
    assert_eq!(mods[1].lines, ["+80 to maximum Life"]);
    assert_eq!(mods[2].kind, ModKind::Other);
    assert_eq!(mods[2].lines, ["Adds 1 to 3 Fire Damage"]);
}

fn q20_shown(game: Game, clip: &str) -> Vec<(String, String)> {
    let mut pack = pack();
    pack.meta.game = game;
    lines(&parse(clip, &pack).unwrap(), None)
        .into_iter()
        .map(|line| (line.label.clone(), line.value_text()))
        .collect()
}

fn owned(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|&(label, value)| (label.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn poe1_defences_without_quality_show_the_value_at_20_quality() {
    let clip = "방패\n--------\n막기 확률: 26%\n방어도: 1,234 (augmented)\n회피: 100\n\
에너지 보호막: 80\n수호: 50\n--------\n아이템 레벨: 70\n";
    assert_eq!(
        q20_shown(Game::Poe1, clip),
        owned(&[
            ("막기 확률", "26%"),
            ("방어도", "1234 (Q20 1481)"),
            ("회피", "100 (Q20 120)"),
            ("에너지 보호막", "80 (Q20 96)"),
            ("수호", "50 (Q20 60)"),
        ])
    );
}

#[test]
fn poe1_quality_below_20_is_divided_out_before_scaling() {
    let clip = "Boots\n--------\nQuality: +10% (augmented)\nArmour: 110 (augmented)\n--------\n";
    assert_eq!(
        q20_shown(Game::Poe1, clip),
        owned(&[("방어도", "110 (Q20 120)")])
    );
}

#[test]
fn poe1_quality_of_20_or_more_keeps_only_the_shown_value() {
    for quality in [20, 28] {
        let clip =
            format!("장화\n--------\n퀄리티: +{quality}% (augmented)\n방어도: 120\n--------\n");
        assert_eq!(q20_shown(Game::Poe1, &clip), owned(&[("방어도", "120")]));
    }
}

#[test]
fn poe1_q20_scales_physical_dps_but_not_elemental_chaos_or_total() {
    let clip = "도끼\n--------\n물리 피해: 80-160\n원소 피해: 10-20\n카오스 피해: 5-15\n\
초당 공격 횟수: 1.50\n--------\n";
    assert_eq!(
        q20_shown(Game::Poe1, clip),
        owned(&[
            ("DPS", "217.5"),
            ("물리 DPS", "180 (Q20 216)"),
            ("원소 DPS", "22.5"),
            ("카오스 DPS", "15"),
        ])
    );
    let physical_only = "활\n--------\n물리 피해: 10-20\n초당 공격 횟수: 2.00\n--------\n";
    assert_eq!(
        q20_shown(Game::Poe1, physical_only),
        owned(&[("물리 DPS", "30 (Q20 36)")])
    );
    let elemental_only = "활\n--------\n원소 피해: 10-20\n초당 공격 횟수: 2.00\n--------\n";
    assert_eq!(
        q20_shown(Game::Poe1, elemental_only),
        owned(&[("원소 DPS", "30")])
    );
}

#[test]
fn poe2_items_have_no_q20_value() {
    let clip = "Boots\n--------\nQuality: +10%\nArmour: 110\n--------\n";
    assert_eq!(q20_shown(Game::Poe2, clip), owned(&[("방어도", "110")]));
}

/// 하베스트 인챈트처럼 퀄리티의 효과를 바꾸는 줄이 있으면 표시값에 퀄리티가 반영됐는지 알 수 없다.
#[test]
fn poe1_items_whose_quality_works_differently_have_no_q20_value() {
    for clip in [
        "Plate\n--------\nQuality: +10%\nArmour: 110\n--------\n\
Quality does not increase Defences (enchant)\nGrants +1 to Maximum Life per 2% Quality (enchant)\n",
        "갑옷\n--------\n방어도: 110\n--------\n퀄리티가 방어력을 증가시키지 않음 (enchant)\n",
        "Plate\n--------\nQuality (Defence Modifiers): +10%\nArmour: 110\n--------\n",
        "Plate\n--------\nQuality: ?\nArmour: 110\n--------\n",
    ] {
        assert_eq!(
            q20_shown(Game::Poe1, clip),
            owned(&[("방어도", "110")]),
            "{clip}"
        );
    }
}
