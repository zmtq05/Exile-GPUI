use std::fs;
use std::path::Path;

use exile_core::datapack::{Choice, DataPack, NameEntry, Offer};
use exile_core::ids::GemId;
use exile_core::item_text::parse;

const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";
const ADDED_FIRE: &str = "Metadata/Items/Gems/SupportGemAddedFireDamage";

fn pack() -> DataPack {
    DataPack::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"))
        .unwrap()
}

fn fx(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/item_text")
            .join(name),
    )
    .unwrap()
}

#[test]
fn active_and_support_gems_resolve_to_id() {
    let pack = pack();
    for (file, class, name, id) in [
        ("gem_active.txt", "Active Skill Gem", "화염구", FIREBALL),
        (
            "gem_support.txt",
            "Support Skill Gem",
            "화염 피해 추가 보조",
            ADDED_FIRE,
        ),
    ] {
        let item = parse(&fx(file), &pack).unwrap();
        assert_eq!(item.class.as_str(), class);
        assert_eq!(item.rarity, "젬");
        assert_eq!(item.name, name);
        assert_eq!(item.gem, Some(GemId::from(id)));
    }
}

#[test]
fn crlf_is_same_as_lf() {
    let pack = pack();
    let lf = fx("gem_active.txt").replace("\r\n", "\n");
    let crlf = fx("gem_crlf.txt");
    assert_eq!(crlf, lf.replace('\n', "\r\n"));
    let expected = parse(&lf, &pack).unwrap();
    assert_eq!(parse(&crlf, &pack), Some(expected));
}

#[test]
fn non_gem_item_has_no_gem() {
    let pack = pack();
    // 이름이 젬과 같아도 종류가 화폐면 젬으로 해석하지 않는다.
    let clip = fx("currency.txt").replace("합성 교환권", "화염구");
    let item = parse(&clip, &pack).unwrap();
    assert_eq!(item.class.as_str(), "Currency");
    assert_eq!(item.rarity, "화폐");
    assert_eq!(item.name, "화염구");
    assert_eq!(item.gem, None);
}

#[test]
fn not_an_item_is_none() {
    let pack = pack();
    for file in ["english_gem.txt", "chat.txt"] {
        assert!(parse(&fx(file), &pack).is_none(), "{file}");
    }
    assert!(parse("", &pack).is_none());
}

#[test]
fn unknown_gem_name_keeps_class_but_no_id() {
    let clip = fx("gem_active.txt").replace("화염구", "합성 젬 이름");
    let item = parse(&clip, &pack()).unwrap();
    assert_eq!(item.class.as_str(), "Active Skill Gem");
    assert_eq!(item.name, "합성 젬 이름");
    assert_eq!(item.gem, None);
}

#[test]
fn duplicate_korean_name_prefers_obtainable_then_level_then_id() {
    let mut pack = pack();
    let clip = fx("gem_active.txt").replace("화염구", "합성 젬 이름");
    let mut entry = pack.gems[&GemId::from(FIREBALL)].clone();
    for (id, level) in [
        ("Synthetic/AUnobtainable", 1),
        ("Synthetic/BVendor", 30),
        ("Synthetic/ZQuest", 20),
    ] {
        // 한국어 이름으로만 후보를 골라야 한다.
        pack.names.gems.insert(
            id.into(),
            NameEntry {
                en: id.into(),
                ko: "합성 젬 이름".into(),
            },
        );
        entry.required_level = level;
        pack.gems.insert(id.into(), entry.clone());
    }
    pack.quest_rewards.offers.insert(
        "synthetic".into(),
        Offer {
            quest: "synthetic".into(),
            npcs: vec![],
            choices: vec![Choice {
                gem: "Synthetic/ZQuest".into(),
                classes: vec![],
            }],
        },
    );
    let vendor = pack.vendor.as_mut().unwrap();
    let mut reward = vendor.rewards[0].clone();
    reward.gem = "Synthetic/BVendor".into();
    vendor.rewards.push(reward);

    let resolve = |pack: &DataPack| parse(&clip, pack).unwrap().gem;
    assert_eq!(resolve(&pack), Some("Synthetic/ZQuest".into()));
    pack.gems
        .get_mut(&GemId::from("Synthetic/BVendor"))
        .unwrap()
        .required_level = 20;
    assert_eq!(resolve(&pack), Some("Synthetic/BVendor".into()));
    pack.vendor = None;
    assert_eq!(resolve(&pack), Some("Synthetic/ZQuest".into()));
    pack.quest_rewards.offers.clear();
    assert_eq!(resolve(&pack), Some("Synthetic/AUnobtainable".into()));
}

#[test]
fn missing_client_string_in_pack_is_none_not_panic() {
    let clip = fx("gem_active.txt");
    let mut pack = pack();
    for key in ["ItemDisplayStringClass", "ItemDisplayStringRarity"] {
        let name = pack.names.client_strings.remove(key).unwrap();
        assert!(parse(&clip, &pack).is_none(), "{key}");
        pack.names.client_strings.insert(key.into(), name);
    }
}

#[test]
fn header_labels_come_from_the_pack() {
    let clip = fx("gem_active.txt").replace("아이템 종류", "합성 분류");
    let mut pack = pack();
    pack.names
        .client_strings
        .get_mut("ItemDisplayStringClass")
        .unwrap()
        .ko = "합성 분류".into();
    assert_eq!(parse(&clip, &pack).unwrap().gem, Some(FIREBALL.into()));
}

#[test]
fn unrecognized_class_or_incomplete_first_block_is_none() {
    let pack = pack();
    for clip in [
        "아이템 종류: 합성 분류\n아이템 희귀도: 젬\n화염구\n--------",
        "아이템 종류: 스킬 젬\n--------\n아이템 희귀도: 젬\n화염구",
        "아이템 종류: 스킬 젬\n아이템 희귀도: 젬\n--------\n화염구",
    ] {
        assert!(parse(clip, &pack).is_none());
    }
}
