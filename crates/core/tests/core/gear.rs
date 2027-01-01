use std::path::Path;

use exile_core::datapack::{DataPack, NameEntry};
use exile_core::game::Game;
use exile_core::gear::{Change, Comparison, GearSlot, GearView, SavedGear, view};
use exile_core::item_text;

const MINI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/datapack-mini");

fn pack(game: Game) -> DataPack {
    let mut pack = DataPack::load(Path::new(MINI), Game::Poe1).unwrap();
    pack.meta.game = game;
    for (id, ko) in [
        ("Helmet", "투구"),
        ("Bow", "활"),
        ("Quiver", "화살통"),
        ("Shield", "방패"),
        ("TowerShield", "거대 방패"),
        ("One Hand Axe", "한손 도끼"),
        ("Two Hand Axe", "양손 도끼"),
        ("Crossbow", "쇠뇌"),
        ("Jewel", "주얼"),
    ] {
        pack.names.item_classes.insert(
            id.into(),
            NameEntry {
                en: id.into(),
                ko: ko.into(),
            },
        );
    }
    pack
}

fn rare(class: &str, name: &str, properties: &str, mods: &str) -> String {
    format!(
        "아이템 종류: {class}\n아이템 희귀도: 희귀\n{name}\n견본 베이스\n--------\n{properties}\n\
--------\n아이템 레벨: 80\n--------\n{mods}"
    )
}

fn look(clip: &str, pack: &DataPack, gear: &SavedGear) -> Option<GearView> {
    let item = item_text::parse(clip, pack).unwrap();
    view(&item, clip, pack, gear)
}

fn press(clip: &str, index: usize, pack: &DataPack, gear: &mut SavedGear) {
    let view = look(clip, pack, gear).unwrap();
    assert!(view.edits()[index].clone().apply(gear));
}

fn comparison(clip: &str, pack: &DataPack, gear: &SavedGear) -> Option<Comparison> {
    match look(clip, pack, gear) {
        Some(GearView::Other { comparison, .. }) => comparison,
        other => panic!("{other:?}"),
    }
}

fn rows(comparison: &Comparison) -> Vec<(&str, Vec<&str>)> {
    comparison
        .rows
        .iter()
        .map(|row| {
            let values = row.values.iter().map(|value| value.text.as_str());
            (row.label, values.collect())
        })
        .collect()
}

fn worn(comparison: &Comparison) -> Vec<(Option<&str>, &str)> {
    comparison
        .worn
        .iter()
        .map(|worn| (worn.side, worn.name.as_str()))
        .collect()
}

fn slots(gear: &SavedGear) -> Vec<GearSlot> {
    gear.keys().copied().collect()
}

#[test]
fn poe1_helmet_adds_hybrid_resistances_attributes_and_defences() {
    let pack = pack(Game::Poe1);
    let mut gear = SavedGear::new();
    let old = rare(
        "투구",
        "공포 이마",
        "방어도: 365 (augmented)",
        "{ 접두어 속성 부여 \"견본\" (등급: 6) — 생명력 }\n생명력 최대치 +55(50-59)\n\
{ 접미어 속성 부여 \"- 견본\" (등급: 4) }\n화염 저항 +30(30-35)%\n\
{ 접미어 속성 부여 \"- 견본\" (등급: 5) }\n지능 +24(23-27)",
    );
    assert_eq!(comparison(&old, &pack, &gear), None, "nothing saved yet");
    press(&old, 0, &pack, &mut gear);
    let new = rare(
        "투구",
        "심판 왕관",
        "방어도: 1,412 (augmented)",
        "모든 능력치 +5 (implicit)\n--------\n\
{ 접두어 속성 부여 \"견본\" (등급: 4) — 생명력 }\n생명력 최대치 +80(80-89)\n\
{ 대가의 제작 접미어 속성 부여 \"- 제작\" (단계: 2) }\n번개 및 카오스 저항 +15(13-16)%\n\
{ 접미어 속성 부여 \"- 견본\" (등급: 6) }\n모든 원소 저항 +6(6-8)%",
    );
    let comparison = comparison(&new, &pack, &gear).unwrap();
    assert_eq!(worn(&comparison), [(None, "공포 이마")]);
    assert!(comparison.columns.is_empty());
    assert_eq!(
        rows(&comparison),
        [
            ("생명력", vec!["+25"]),
            ("화염 저항", vec!["-24%"]),
            ("냉기 저항", vec!["+6%"]),
            ("번개 저항", vec!["+21%"]),
            ("카오스 저항", vec!["+15%"]),
            ("힘", vec!["+5"]),
            ("민첩", vec!["+5"]),
            ("지능", vec!["-19"]),
            ("방어도", vec!["+1047"]),
        ]
    );
    assert_eq!(comparison.rows[0].values[0].change, Change::Better);
    assert_eq!(comparison.rows[1].values[0].change, Change::Worse);
}

#[test]
fn conditional_maximum_and_minion_mods_are_not_gear_stats() {
    let pack = pack(Game::Poe1);
    let mut gear = SavedGear::new();
    let plain = rare("목걸이", "빈 목걸이", "퀄리티: +20%", "마나 최대치 +40");
    press(&plain, 0, &pack, &mut gear);
    let other = rare(
        "목걸이",
        "조건 목걸이",
        "요구사항:\n레벨: 60\n힘: 155",
        "최대 생명력 8% 증가\n화염 저항 최대치 +3%\n모든 저항 최대치 +1%\n\
소환수의 모든 원소 저항 +12%\n퀄리티 2%당 번개 저항 +1% (enchant)\n\
토템이 있는 동안 화염 저항 +20%\n민첩 10당 생명력 +2",
    );
    assert!(comparison(&other, &pack, &gear).unwrap().rows.is_empty());
}

#[test]
fn flat_defences_count_on_jewellery_but_not_twice_on_armour() {
    let pack = pack(Game::Poe1);
    let mods = "방어도 +90\n회피 +80(80-100)\n에너지 보호막 최대치 +45(41-45)";
    for (class, properties, shown) in [
        (
            "허리띠",
            "퀄리티: +0%",
            &[("방어도", "+90"), ("회피", "+80"), ("에너지 보호막", "+45")][..],
        ),
        (
            "투구",
            "방어도: 200\n에너지 보호막: 60",
            &[("방어도", "+200"), ("에너지 보호막", "+60")],
        ),
    ] {
        let mut gear = SavedGear::new();
        let plain = rare(class, "빈 장비", "퀄리티: +0%", "마나 최대치 +40");
        press(&plain, 0, &pack, &mut gear);
        let comparison = comparison(&rare(class, "새 장비", properties, mods), &pack, &gear);
        let expected: Vec<_> = shown.iter().map(|&(stat, v)| (stat, vec![v])).collect();
        assert_eq!(rows(&comparison.unwrap()), expected, "{class}");
    }
}

#[test]
fn rings_compare_with_both_hands_in_two_columns() {
    let pack = pack(Game::Poe2);
    let mut gear = SavedGear::new();
    let left = rare(
        "반지",
        "폭풍 고리",
        "퀄리티: +0%",
        "생명력 최대치 +40\n화염 및 냉기 저항 +28%",
    );
    let right = rare(
        "반지",
        "재앙 손아귀",
        "퀄리티: +0%",
        "생명력 최대치 +70\n힘 및 지능 +30",
    );
    let new = rare(
        "반지",
        "혼돈 고리",
        "퀄리티: +0%",
        "생명력 최대치 +62\n냉기 저항 +28%\n카오스 저항 -5%",
    );
    press(&left, 0, &pack, &mut gear);
    assert_eq!(
        worn(&comparison(&new, &pack, &gear).unwrap()),
        [(Some("왼쪽"), "폭풍 고리")]
    );
    press(&right, 1, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::LeftRing, GearSlot::RightRing]);
    let comparison = comparison(&new, &pack, &gear).unwrap();
    assert_eq!(comparison.columns, ["왼쪽", "오른쪽"]);
    assert_eq!(
        worn(&comparison),
        [(Some("왼쪽"), "폭풍 고리"), (Some("오른쪽"), "재앙 손아귀")]
    );
    assert_eq!(
        rows(&comparison),
        [
            ("생명력", vec!["+22", "-8"]),
            ("화염 저항", vec!["-28%", "0"]),
            ("냉기 저항", vec!["0", "+28%"]),
            ("카오스 저항", vec!["-5%", "-5%"]),
            ("힘", vec!["0", "-30"]),
            ("지능", vec!["0", "-30"]),
        ]
    );
}

#[test]
fn saved_item_is_recognized_replaced_and_cleared() {
    let pack = pack(Game::Poe2);
    let mut gear = SavedGear::new();
    let crossbow =
        include_str!("../fixtures/items/poe2-crossbow-unusable.txt").replace("\r\n", "\n");
    press(&crossbow, 0, &pack, &mut gear);
    let usable = crossbow
        .replace("아이템 착용 불가. 아이템 효과 미적용\n--------\n", "")
        .replace(" (unmet)", "")
        .replace('\n', "\r\n");
    let note = format!("{usable}\r\n--------\r\n메모: ~price 1 exalted");
    for same in [usable.as_str(), &note] {
        let Some(GearView::Saved { clear }) = look(same, &pack, &gear) else {
            panic!("{same}");
        };
        assert!(!clear.is_save());
    }
    let other = crossbow.replace("민첩 +12 (rune)", "민첩 +20 (rune)");
    assert_eq!(
        rows(&comparison(&other, &pack, &gear).unwrap()),
        [("민첩", vec!["+8"])]
    );
    press(&other, 0, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::LeftHand]);
    press(&other, 0, &pack, &mut gear);
    assert!(gear.is_empty());
}

fn axe(class: &str, name: &str, damage: &str, mods: &str) -> String {
    let properties = format!("물리 피해: {damage}\n초당 공격 횟수: 1.50");
    rare(class, name, &properties, mods)
}

#[test]
fn two_hander_replaces_weapon_and_shield_together() {
    let pack = pack(Game::Poe1);
    let mut gear = SavedGear::new();
    let axe_one = axe("한손 도끼", "명예의 도끼", "80-120", "힘 +10");
    let shield = rare(
        "방패",
        "강철 방패",
        "막기 확률: 26%\n방어도: 318",
        "생명력 최대치 +38\n냉기 저항 +30%",
    );
    press(&axe_one, 0, &pack, &mut gear);
    press(&shield, 0, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::LeftHand, GearSlot::RightHand]);

    let two_hander = axe("양손 도끼", "재앙 이빨", "150-250", "힘 +28");
    let both = comparison(&two_hander, &pack, &gear).unwrap();
    assert_eq!(
        worn(&both),
        [(Some("왼쪽"), "명예의 도끼"), (Some("오른쪽"), "강철 방패")]
    );
    assert!(both.columns.is_empty());
    assert_eq!(
        rows(&both),
        [
            ("DPS", vec!["+150"]),
            ("생명력", vec!["-38"]),
            ("냉기 저항", vec!["-30%"]),
            ("힘", vec!["+18"]),
            ("막기 확률", vec!["-26%"]),
            ("방어도", vec!["-318"]),
        ]
    );
    let other_axe = axe("한손 도끼", "새 도끼", "90-130", "힘 +10");
    let single = comparison(&other_axe, &pack, &gear).unwrap();
    assert_eq!(worn(&single), [(Some("왼쪽"), "명예의 도끼")]);
    assert_eq!(rows(&single), [("DPS", vec!["+15"])]);

    press(&two_hander, 0, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::LeftHand], "the shield comes off");
    let one = comparison(&other_axe, &pack, &gear).unwrap();
    assert_eq!(worn(&one), [(None, "재앙 이빨")]);
    assert_eq!(comparison(&shield, &pack, &gear), None);
    press(&shield, 0, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::RightHand]);
}

#[test]
fn two_one_handers_average_their_dps_against_a_two_hander() {
    let pack = pack(Game::Poe1);
    let mut gear = SavedGear::new();
    press(
        &axe("한손 도끼", "왼 도끼", "80-120", "힘 +10"),
        0,
        &pack,
        &mut gear,
    );
    press(
        &axe("한손 도끼", "오른 도끼", "180-220", "힘 +5"),
        1,
        &pack,
        &mut gear,
    );
    let both = comparison(&axe("양손 도끼", "큰 도끼", "200-400", ""), &pack, &gear).unwrap();
    assert_eq!(rows(&both), [("DPS", vec!["+225"]), ("힘", vec!["-15"])]);
}

#[test]
fn bow_and_quiver_stay_together() {
    let pack = pack(Game::Poe1);
    let mut gear = SavedGear::new();
    let quiver = rare("화살통", "첫 화살통", "퀄리티: +0%", "생명력 최대치 +50");
    press(
        &axe("활", "첫 활", "80-120", "민첩 +10"),
        0,
        &pack,
        &mut gear,
    );
    press(&quiver, 0, &pack, &mut gear);
    let bow = axe("활", "새 활", "80-120", "민첩 +30");
    let same_hand = comparison(&bow, &pack, &gear).unwrap();
    assert_eq!(worn(&same_hand), [(None, "첫 활")]);
    assert_eq!(rows(&same_hand), [("민첩", vec!["+20"])]);
    press(&bow, 0, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::LeftHand, GearSlot::RightHand]);

    let one_hander = axe("한손 도끼", "도끼", "80-120", "");
    let replaced = comparison(&one_hander, &pack, &gear).unwrap();
    assert_eq!(
        rows(&replaced),
        [("생명력", vec!["-50"]), ("민첩", vec!["-30"])]
    );
    press(&one_hander, 0, &pack, &mut gear);
    assert_eq!(slots(&gear), [GearSlot::LeftHand], "the quiver comes off");
}

#[test]
fn unidentified_and_slotless_items_cannot_be_saved() {
    let pack = pack(Game::Poe1);
    let gear = SavedGear::new();
    let unidentified = rare("투구", "투구", "방어도: 10", "미확인");
    assert_eq!(look(&unidentified, &pack, &gear), None);
    let jewel = rare("주얼", "주얼", "한도: 1", "생명력 최대치 +10");
    assert_eq!(look(&jewel, &pack, &gear), None);
}

#[test]
fn unreadable_save_is_skipped() {
    let pack = pack(Game::Poe1);
    let gear = SavedGear::from([(GearSlot::Helmet, "깨진 글".to_owned())]);
    let helmet = rare("투구", "투구", "방어도: 10", "생명력 최대치 +10");
    assert_eq!(comparison(&helmet, &pack, &gear), None);
}
