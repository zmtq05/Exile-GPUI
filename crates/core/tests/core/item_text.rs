use std::fs;
use std::path::Path;

use exile_core::datapack::{Choice, DataPack, GemKind, NameEntry, Offer};
use exile_core::game::Game;
use exile_core::ids::{GemId, ItemClassId};
use exile_core::item_text::{GemItem, ItemText, NotParsed, Rarity, parse};

const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";
const ADDED_FIRE: &str = "Metadata/Items/Gems/SupportGemAddedFireDamage";
const MINI_PACK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/datapack-mini");

fn pack() -> DataPack {
    DataPack::load(Path::new(MINI_PACK), Game::Poe1).unwrap()
}

#[test]
fn anoint_clipboard_uses_pack_base_names_and_stack_labels() {
    use exile_core::anoints::clipboard_stock;

    let mut pack = pack_with_bases();
    pack.names.client_strings.insert(
        "ItemDisplayStackSize".into(),
        NameEntry {
            en: "Stack Size".into(),
            ko: "합성 수량: {0}/{1}".into(),
        },
    );
    assert_eq!(
        clipboard_stock(
            "희귀도: 화폐\n합성 오일\n--------\n합성 수량: 1,234/10",
            &pack
        ),
        Some((0, Some(1234)))
    );
    assert_eq!(
        clipboard_stock("Black Oil\n--------\nStack Size: 12/10", &pack),
        Some((9, Some(12)))
    );
    assert_eq!(clipboard_stock("Golden Oil", &pack), Some((12, None)));
    assert_eq!(clipboard_stock("Gold Ring", &pack), None);
    let names = exile_core::anoints::tier_names(&pack, Game::Poe1);
    assert_eq!(names[0], "합성 오일");
    assert_eq!(names[1], "Sepia", "unnamed tiers keep the English word");
    let names = exile_core::anoints::tier_names(&pack, Game::Poe2);
    assert_eq!(
        names[0], "진노",
        "the emotion is the last word of the base name"
    );
    assert_eq!(names[4], "선망");
    assert_eq!(names[12], "경멸", "endgame emotions follow the regular ten");
    assert_eq!(names[1], "Guilt", "unnamed tiers keep the English word");
    pack.meta.game = Game::Poe2;
    assert_eq!(
        clipboard_stock("합성 감정\n--------\n중첩 크기: 10/10", &pack),
        Some((0, Some(10)))
    );
    assert_eq!(
        clipboard_stock("Distilled Contempt", &pack),
        Some((12, None))
    );
    assert_eq!(clipboard_stock("합성 오일", &pack), None);
}

#[test]
fn tier_names_keep_the_first_id_per_game_and_follow_catalog_edits() {
    use exile_core::anoints::tier_names;

    let mut pack = pack_with_bases();
    let mut first = pack.items.bases["ClearOil"].clone();
    first.ko = "  ".into();
    pack.items
        .bases
        .insert("BeforeClearOil".into(), first.clone());
    first.en = "clear Oil".into();
    first.ko = "다른 대소문자".into();
    pack.items.bases.insert("A".into(), first.clone());
    first.ko.clear();
    pack.items.bases.insert("DistilledEmotion1".into(), first);
    assert_eq!(tier_names(&pack, Game::Poe1)[0], "Clear");
    assert_eq!(tier_names(&pack, Game::Poe2)[0], "Ire");

    pack.items.bases.get_mut("BeforeClearOil").unwrap().ko = "  새 성유  ".into();
    pack.items.bases.get_mut("DistilledEmotion1").unwrap().ko = "  액체 분노  ".into();
    assert_eq!(tier_names(&pack, Game::Poe2)[0], "분노");
    assert_eq!(tier_names(&pack, Game::Poe1)[0], "새 성유");
}

#[test]
fn notable_titles_use_pack_names_and_keep_the_english_name() {
    use exile_core::anoints::notable_title;

    let pack = pack_with_bases();
    assert_eq!(notable_title("Acrimony", &pack), "신랄함 (Acrimony)");
    assert_eq!(notable_title("Adamant", &pack), "Adamant");
}

#[test]
fn poe2_emotion_clipboard_resolves_base_ids_and_liquid_names() {
    use exile_core::anoints::clipboard_stock;

    let mut pack = pack_with_bases();
    pack.meta.game = Game::Poe2;
    for (id, en, ko, tier, amount) in [
        (
            "DistilledEmotion1",
            "Diluted Liquid Ire",
            "희석된 액체 진노",
            0,
            4,
        ),
        ("DistilledEmotion5", "Liquid Envy", "액체 선망", 4, 7),
        (
            "EndgameDistilledEmotion3",
            "Potent Liquid Contempt",
            "위력적인 액체 경멸",
            12,
            9,
        ),
    ] {
        for name in [
            format!("Metadata/Items/Currency/{id}"),
            en.into(),
            ko.into(),
        ] {
            let clip = format!("{name}\n--------\n중첩 개수: {amount}/10");
            assert_eq!(
                clipboard_stock(&clip, &pack),
                Some((tier, Some(amount))),
                "{name}"
            );
        }
    }
    assert_eq!(clipboard_stock("Renamed Emotion", &pack), Some((0, None)));
    assert_eq!(
        clipboard_stock("Concentrated Liquid Fear", &pack),
        Some((7, None))
    );
    assert_eq!(
        clipboard_stock("Distilled Contempt", &pack),
        Some((12, None))
    );
    assert_eq!(clipboard_stock("DistilledEmotionTimeLost1", &pack), None);
}

#[test]
fn poe1_legacy_pack_parses_korean_stack_count() {
    let mut pack = pack_with_bases();
    for key in ["ItemDisplayStackSize", "ItemDisplayStackSizeValue"] {
        pack.names.client_strings.remove(key);
    }
    assert_eq!(
        exile_core::anoints::clipboard_stock("합성 오일\n--------\n중첩 개수: 7/10", &pack),
        Some((0, Some(7)))
    );
}

fn pack_with_bases() -> DataPack {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("guide")).unwrap();
    fs::create_dir(temp.path().join("game")).unwrap();
    let mini = Path::new(MINI_PACK);
    for file in [
        "game/names.json",
        "game/gems.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
    ] {
        fs::copy(mini.join(file), temp.path().join(file)).unwrap();
    }
    let mut meta: serde_json::Value =
        serde_json::from_slice(&fs::read(mini.join("meta.json")).unwrap()).unwrap();
    meta["format_version"] = 3.into();
    fs::write(temp.path().join("meta.json"), meta.to_string()).unwrap();
    fs::write(
        temp.path().join("game/items.json"),
        r#"{
            "bases": {
                "ClearOil": {
                    "en": "Clear Oil", "ko": "합성 오일", "class": "Currency",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "DistilledIre": {
                    "en": "Distilled Ire", "ko": "합성 감정", "class": "Currency",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "Metadata/Items/Currency/DistilledEmotion1": {
                    "en": "Renamed Emotion", "ko": "희석된 액체 진노", "class": "StackableCurrency",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "Metadata/Items/Currency/DistilledEmotion5": {
                    "en": "Liquid Envy", "ko": "액체 선망", "class": "StackableCurrency",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "Metadata/Items/Currency/EndgameDistilledEmotion3": {
                    "en": "Potent Liquid Contempt", "ko": "위력적인 액체 경멸", "class": "StackableCurrency",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "GoldRing": {
                    "en": "Gold Ring", "ko": "금반지", "class": "Ring",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "IronRing": {
                    "en": "Iron Ring", "ko": "철제 반지", "class": "Ring",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "Ring": {
                    "en": "Ring", "ko": "반지", "class": "Ring",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "Trinket": {
                    "en": "Trinket", "ko": "장신구", "class": "Amulet",
                    "armour": false, "evasion": false, "energy_shield": false
                }
            },
            "uniques": []
        }"#,
    )
    .unwrap();
    fs::write(
        temp.path().join("game/passives.json"),
        r#"{"Acrimony": "신랄함"}"#,
    )
    .unwrap();
    DataPack::load(temp.path(), Game::Poe1).unwrap()
}

fn for_each_newline(clip: &str, pack: &DataPack, check: impl Fn(ItemText)) {
    check(parse(clip, pack).unwrap());
    check(parse(&clip.replace('\n', "\r\n"), pack).unwrap());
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
fn gem_lookups_follow_an_in_place_translation_change() {
    use exile_core::pob::gems;

    let mut pack = pack();
    let id = GemId::from(FIREBALL);
    let clip = fx("gem_active.txt");
    assert_eq!(gems::resolve("Fireball", &pack), Some(id.clone()));
    assert_eq!(
        parse(&clip, &pack).unwrap().gem,
        Some(GemItem::Cut(Some(id.clone())))
    );

    let name = pack.names.gems.get_mut(&id).unwrap();
    name.en = "Synthetic Fire Support".into();
    name.ko = "합성 화염 보조".into();
    assert_eq!(gems::resolve("Fireball", &pack), None);
    assert_eq!(gems::resolve("Synthetic Fire", &pack), Some(id.clone()));
    assert_eq!(
        gems::resolve("Synthetic Fire Support", &pack),
        Some(id.clone())
    );
    assert_eq!(parse(&clip, &pack).unwrap().gem, Some(GemItem::Cut(None)));
    let updated = clip.replace("화염구", "합성 화염 보조");
    assert_eq!(
        parse(&updated, &pack).unwrap().gem,
        Some(GemItem::Cut(Some(id)))
    );
}

#[test]
fn item_lookups_follow_renamed_bases_and_reordered_uniques() {
    let mut pack = pack_with_bases();
    assert_eq!(pack.base_by_ko("금반지").unwrap().en, "Gold Ring");
    pack.items.bases.get_mut("GoldRing").unwrap().ko = "황금 가락지".into();
    assert!(pack.base_by_ko("금반지").is_none());
    assert_eq!(pack.base_by_ko("황금 가락지").unwrap().en, "Gold Ring");
    let class = ItemClassId::from("Ring");
    assert_eq!(
        pack.longest_base_in("강한 황금 가락지", &class).unwrap().en,
        "Gold Ring"
    );
    pack.items.uniques = vec![
        NameEntry {
            en: "First".into(),
            ko: "첫째".into(),
        },
        NameEntry {
            en: "Second".into(),
            ko: "둘째".into(),
        },
    ];
    assert_eq!(pack.unique_en("첫째"), Some("First"));
    pack.items.uniques.swap(0, 1);
    assert_eq!(pack.unique_en("첫째"), Some("First"));
    assert_eq!(pack.unique_en("둘째"), Some("Second"));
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
        assert_eq!(item.rarity, Some(Rarity::Gem));
        assert_eq!(item.name, name);
        assert_eq!(item.gem, Some(GemItem::Cut(Some(GemId::from(id)))));
    }
}

#[test]
fn non_gem_item_has_no_gem() {
    let pack = pack();
    let clip = fx("currency.txt").replace("합성 교환권", "화염구");
    let item = parse(&clip, &pack).unwrap();
    assert_eq!(item.class.as_str(), "Currency");
    assert_eq!(item.rarity, Some(Rarity::Currency));
    assert_eq!(item.name, "화염구");
    assert_eq!(item.gem, None);
}

#[test]
fn not_an_item_is_not_item() {
    let pack = pack();
    for file in ["english_gem.txt", "chat.txt"] {
        assert_eq!(parse(&fx(file), &pack), Err(NotParsed::NotItem), "{file}");
    }
    assert_eq!(parse("", &pack), Err(NotParsed::NotItem));
}

#[test]
fn unknown_gem_name_keeps_class_but_no_id() {
    let clip = fx("gem_active.txt").replace("화염구", "합성 젬 이름");
    let item = parse(&clip, &pack()).unwrap();
    assert_eq!(item.class.as_str(), "Active Skill Gem");
    assert_eq!(item.name, "합성 젬 이름");
    assert_eq!(item.gem, Some(GemItem::Cut(None)));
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
    let cut_gem = |id: &str| Some(GemItem::Cut(Some(id.into())));
    assert_eq!(resolve(&pack), cut_gem("Synthetic/ZQuest"));
    pack.gems
        .get_mut(&GemId::from("Synthetic/BVendor"))
        .unwrap()
        .required_level = 20;
    assert_eq!(resolve(&pack), cut_gem("Synthetic/BVendor"));
    pack.vendor = None;
    assert_eq!(resolve(&pack), cut_gem("Synthetic/ZQuest"));
    pack.quest_rewards.offers.clear();
    assert_eq!(resolve(&pack), cut_gem("Synthetic/AUnobtainable"));
}

#[test]
fn missing_header_label_in_pack_is_not_item_not_panic() {
    let clip = fx("gem_active.txt");
    let mut pack = pack();
    for key in ["ItemDisplayStringClass", "ItemDisplayStringRarity"] {
        let name = pack.names.client_strings.remove(key).unwrap();
        assert_eq!(parse(&clip, &pack), Err(NotParsed::NotItem), "{key}");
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
    assert_eq!(
        parse(&clip, &pack).unwrap().gem,
        Some(GemItem::Cut(Some(FIREBALL.into())))
    );
}

#[test]
fn incomplete_first_block_is_not_item() {
    let clip = "아이템 종류: 스킬 젬\n--------\n아이템 희귀도: 젬\n화염구";
    assert_eq!(parse(clip, &pack()), Err(NotParsed::NotItem));
}

#[test]
fn item_header_with_unknown_class_or_no_name_is_unresolved() {
    let pack = pack();
    for clip in [
        "아이템 종류: 합성 분류\n아이템 희귀도: 젬\n화염구\n--------",
        "아이템 종류: 스킬 젬\n아이템 희귀도: 젬\n--------\n화염구",
    ] {
        assert_eq!(parse(clip, &pack), Err(NotParsed::Unresolved), "{clip}");
    }
}

#[test]
fn same_gem_name_respects_the_copied_role() {
    let mut pack = poe2_pack();
    pack.vendor = None;
    pack.quest_rewards.offers.clear();
    pack.gems
        .get_mut(&GemId::from(FIREBALL))
        .unwrap()
        .required_level = 1;
    pack.gems
        .get_mut(&GemId::from(ADDED_FIRE))
        .unwrap()
        .required_level = 2;
    for id in [FIREBALL, ADDED_FIRE] {
        pack.names.gems.get_mut(&GemId::from(id)).unwrap().ko = "공통 젬".into();
    }
    for game in [Game::Poe1, Game::Poe2] {
        pack.meta.game = game;
        for (class, id) in [("스킬 젬", FIREBALL), ("보조 젬", ADDED_FIRE)] {
            let clip = poe2_clip(&pack, Some(class), "ItemDisplayStringGem", "공통 젬");
            assert_eq!(
                parse(&clip, &pack).unwrap().gem,
                Some(GemItem::Cut(Some(id.into())))
            );
        }
    }
    let clip = poe2_clip(&pack, None, "ItemDisplayStringGem", "공통 젬");
    assert_eq!(
        parse(&clip, &pack).unwrap().gem,
        Some(GemItem::Cut(Some(FIREBALL.into())))
    );
}

#[test]
fn same_class_label_uses_the_matching_base() {
    let mut pack = pack_with_bases();
    let label = pack.names.item_classes[&ItemClassId::from("Ring")].clone();
    pack.names.item_classes.insert("RingKey".into(), label);
    pack.items.bases.get_mut("IronRing").unwrap().class = "RingKey".into();
    for (rarity, name, expected) in [
        ("일반", "철제 반지", "RingKey"),
        ("희귀", "가상 명칭\n결합된 철제 반지", "RingKey"),
        ("마법", "강인한 철제 반지", "RingKey"),
        ("일반", "금반지", "Ring"),
        ("일반", "미등록", "Ring"),
    ] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: {rarity}\n{name}\n--------");
        let item = parse(&clip, &pack).unwrap();
        assert_eq!(item.class.as_str(), expected, "{name}");
        if expected == "RingKey" {
            assert_eq!(item.base.as_deref(), Some("철제 반지"));
        }
    }
}

#[test]
fn synthesised_prefix_inside_a_registered_base_survives() {
    let mut pack = pack_with_bases();
    pack.items.bases.get_mut("IronRing").unwrap().ko = "결합된 철제 반지".into();
    for (rarity, name) in [
        ("일반", "결합된 철제 반지"),
        ("일반", "상급 결합된 철제 반지"),
        ("희귀", "가상 명칭\n결합된 철제 반지"),
    ] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: {rarity}\n{name}\n--------");
        assert_eq!(
            parse(&clip, &pack).unwrap().base.as_deref(),
            Some("결합된 철제 반지")
        );
    }
}

#[test]
fn quality_prefix_inside_a_registered_currency_name_survives() {
    let mut pack = pack_with_bases();
    pack.items.bases.get_mut("ClearOil").unwrap().ko = "상급 합성 오일".into();
    for rarity in ["일반", "화폐"] {
        let clip = format!("아이템 종류: 화폐\n아이템 희귀도: {rarity}\n상급 합성 오일\n--------");
        let item = parse(&clip, &pack).unwrap();
        assert_eq!(item.name, "상급 합성 오일");
        assert_eq!(item.base.as_deref(), Some("상급 합성 오일"));
    }
}

#[test]
fn superior_prefix_removed_from_name() {
    let pack = pack();
    let clip = "아이템 종류: 스킬 젬\n아이템 희귀도: 젬\n상급 화염구\n--------";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.name, "화염구");
        assert_eq!(item.gem, Some(GemItem::Cut(Some(FIREBALL.into()))));
    });
}

#[test]
fn rare_reads_base_from_fourth_line() {
    let pack = pack();
    let clip = "아이템 종류: 반지\n아이템 희귀도: 희귀\n결합된 어둠의 손길\n결합된 상급 철제 반지\n--------";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.name, "어둠의 손길");
        assert_eq!(item.base.as_deref(), Some("상급 철제 반지"));
    });
}

#[test]
fn normal_uses_name_as_base() {
    let pack = pack();
    for name in ["상급 결합된 철제 반지", "결합된 상급 철제 반지"] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: 일반\n{name}\n--------");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.name, "철제 반지");
            assert_eq!(item.base.as_deref(), Some("철제 반지"));
        });
    }

    let clip = "아이템 종류: 반지\n아이템 희귀도: 일반\n특출난 철제 반지\n--------";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.name, "특출난 철제 반지");
        assert_eq!(item.base.as_deref(), Some("특출난 철제 반지"));
    });
}

#[test]
fn unidentified_uses_name_as_base() {
    let pack = pack();
    let clip = "아이템 종류: 반지\n아이템 희귀도: 고유\n철제 반지\n--------\n미확인";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.base.as_deref(), Some("철제 반지"));
    });
}

#[test]
fn magic_base_longest_match() {
    let pack = pack_with_bases();
    let clip = "아이템 종류: 반지\n아이템 희귀도: 마법\n강인한 금반지와 철제 반지\n--------";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.base.as_deref(), Some("철제 반지"));
    });
}

#[test]
fn magic_without_known_base_has_none() {
    let pack = pack_with_bases();
    let clip = "아이템 종류: 반지\n아이템 희귀도: 마법\n강인한 장신구\n--------";
    for_each_newline(clip, &pack, |item| assert!(item.base.is_none()));
}

#[test]
fn magic_base_only_from_same_class() {
    let pack = pack_with_bases();
    for name in ["강인한 장신구", "장신구"] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: 마법\n{name}\n--------");
        for_each_newline(&clip, &pack, |item| assert!(item.base.is_none(), "{name}"));
    }
}

#[test]
fn item_level_and_sockets() {
    let pack = pack();
    for (class, sockets) in [("갑옷", 4), ("반지", 0), ("허리띠", 0), ("목걸이", 0)] {
        let clip = format!(
            "아이템 종류: {class}\n아이템 희귀도: 일반\n견본\n--------\n홈: R-G-B G\n--------\n아이템 레벨: 83"
        );
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.item_level, Some(83));
            assert_eq!(item.sockets, sockets, "{class}");
        });
    }
    let clip = "아이템 종류: 갑옷\n아이템 희귀도: 일반\n견본\n--------\n다른 라벨: W-A-S\n아이템 레벨: 알 수 없음";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.item_level, None);
        assert_eq!(item.sockets, 0);
    });
}

#[test]
fn sockets_use_the_first_valid_line_with_a_known_label() {
    let pack = pack();
    let header = "아이템 종류: 갑옷\n아이템 희귀도: 일반\n견본\n--------";
    for (lines, sockets) in [
        ("Sockets: W-A-S", 3),
        ("홈: R-G\nSockets: W-A-S", 2),
        ("Sockets: R--G\n홈: B", 1),
        ("추가 홈: R-G\nExtra Sockets: B", 0),
    ] {
        let clip = format!("{header}\n{lines}");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.sockets, sockets, "{lines}")
        });
    }
}

#[test]
fn sockets_require_the_entire_value_to_match() {
    let pack = pack();
    let header = "아이템 종류: 갑옷\n아이템 희귀도: 일반\n견본\n--------";
    for value in ["BIS", "WTS", " R", "R ", "R--G", "R  G", "R- G", "R-"] {
        for (prefix, sockets) in [("", 0), ("홈: R-G B W\n", 4)] {
            let clip = format!("{header}\n{prefix}Sockets: {value}");
            for_each_newline(&clip, &pack, |item| {
                assert_eq!(item.sockets, sockets, "{value:?}")
            });
        }
    }
}

#[test]
fn unidentified_flag() {
    let mut pack = pack();
    for (line, expected) in [("미확인", true), ("상태: 미확인", false), ("", false)] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: 고유\n견본\n--------\n{line}");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.unidentified, Some(expected))
        });
    }
    pack.names.client_strings.remove("ItemPopupUnidentified");
    for line in ["미확인", ""] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: 고유\n견본\n--------\n{line}");
        for_each_newline(&clip, &pack, |item| assert_eq!(item.unidentified, None));
    }
}

#[test]
fn stash_notes_do_not_change_item_fields_or_map_status() {
    use exile_core::map_info::{MapInfoSettings, parse_map};

    let pack = pack();
    let settings = MapInfoSettings::default();
    let header = "아이템 종류: 지도\n아이템 희귀도: 희귀\n견본 지도\n--------";
    let baseline = parse(header, &pack).unwrap();
    let report = parse_map(&baseline, header, &settings).unwrap();
    for note in ["메모:", "nOtE:"] {
        let clip = format!(
            "{header}\n  \n  {note} ~price 1 chaos\n미확인\n타락\n홈: R-G\n아이템 레벨: 99\n보상: 가짜\n요구사항: 레벨 50\n{{ 고유 속성 부여 }}"
        );
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item, baseline);
            assert_eq!(parse_map(&item, &clip, &settings).unwrap(), report);
        });
        let clip = format!(
            "{clip}\n--------\n아이템 레벨: 83\n{note} 고유 속성 부여\n미확인\n홈: B\n보상: 희생의 조각"
        );
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.unidentified, Some(true));
            assert_eq!(item.item_level, Some(83));
            assert_eq!(item.sockets, 1);
            assert_eq!(item.map_reward.as_deref(), Some("희생의 조각"));
            assert!(!item.unique_modifier);
        });
    }
}

#[test]
fn map_reward_strips_foil() {
    let pack = pack();
    for reward in ["반짝이 희생의 조각", "희생의 조각"] {
        let clip = format!(
            "아이템 종류: 지도\n아이템 희귀도: 고유\n견본 지도\n--------\n보상: {reward}\n다른 줄: 견본"
        );
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.map_reward.as_deref(), Some("희생의 조각"));
        });
    }
}

#[test]
fn unique_modifier_flag() {
    let pack = pack();
    for (line, expected) in [("{ 고유 속성 부여 }", true), ("일반 속성 부여", false)] {
        let clip =
            format!("아이템 종류: 반지\n아이템 희귀도: 고유\n견본\n철제 반지\n--------\n{line}");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.unique_modifier, expected)
        });
    }
}

#[test]
fn rarity_values_from_client_strings() {
    let mut pack = pack();
    for (suffix, display, expected) in [
        ("Normal", "일반", Rarity::Normal),
        ("Magic", "마법", Rarity::Magic),
        ("Rare", "희귀", Rarity::Rare),
        ("Unique", "고유", Rarity::Unique),
        ("Currency", "화폐", Rarity::Currency),
        ("Gem", "젬", Rarity::Gem),
    ] {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: {display}\n견본\n--------");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.rarity, Some(expected.clone()))
        });
        let new_display = format!("견본 {display}");
        pack.names
            .client_strings
            .get_mut(&format!("ItemDisplayString{suffix}"))
            .unwrap()
            .ko
            .clone_from(&new_display);
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: {new_display}\n견본\n--------");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.rarity, Some(expected.clone()))
        });
    }
    let clip = "아이템 종류: 반지\n아이템 희귀도: 찾을 수 없는 희귀도\n견본\n--------";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(
            item.rarity,
            Some(Rarity::Other("찾을 수 없는 희귀도".into()))
        );
    });
}

#[test]
fn rarity_unknown_without_every_value_label() {
    let mut pack = pack();
    pack.names.client_strings.remove("ItemDisplayStringUnique");
    let rarity = |display: &str| {
        let clip = format!("아이템 종류: 반지\n아이템 희귀도: {display}\n견본\n--------");
        parse(&clip, &pack).unwrap().rarity
    };
    assert_eq!(rarity("희귀"), Some(Rarity::Rare));
    assert_eq!(rarity("고유"), None);
}

#[test]
fn missing_optional_client_strings_preserve_the_item() {
    let mut pack = pack();
    pack.names.client_strings.retain(|id, _| {
        matches!(
            id.as_str(),
            "ItemDisplayStringClass" | "ItemDisplayStringRarity"
        )
    });
    let clip = "아이템 종류: 지도\n아이템 희귀도: 고유\n상급 견본 지도\n결합된 일반 지도\n--------\n미확인\n아이템 레벨: 83\n보상: 반짝이 견본\n{ 고유 속성 부여 }";
    for_each_newline(clip, &pack, |item| {
        assert_eq!(item.rarity, None);
        assert_eq!(item.name, "상급 견본 지도");
        assert_eq!(item.base.as_deref(), Some("결합된 일반 지도"));
        assert_eq!(item.unidentified, None);
        assert_eq!(item.item_level, None);
        assert_eq!(item.map_reward, None);
        assert!(!item.unique_modifier);
    });
}

fn poe2_pack() -> DataPack {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    pack
}

fn poe2_clip(pack: &DataPack, class_line: Option<&str>, rarity_id: &str, name: &str) -> String {
    let strings = &pack.names.client_strings;
    let class = class_line.map_or(String::new(), |class| {
        format!("{}: {class}\n", strings["ItemDisplayStringClass"].ko)
    });
    format!(
        "{class}{}: {}\n{name}\n--------\n레벨: 5",
        strings["ItemDisplayStringRarity"].ko, strings[rarity_id].ko,
    )
}

#[test]
fn required_level_stays_inside_the_requirements_section() {
    let header = "아이템 종류: 반지\n아이템 희귀도: 일반\n견본\n--------\n";
    for (pack, body, expected) in [
        (
            pack(),
            "레벨: 3\n--------\n요구사항:\n레벨: 20 (미충족)\n--------\n아이템 레벨: 83",
            Some(20),
        ),
        (
            poe2_pack(),
            "요구 사항: 민첩 12, 레벨 24 (미충족)\n--------",
            Some(24),
        ),
        (
            poe2_pack(),
            "Requirements: Level 30 (unmet), 12 Dexterity",
            Some(30),
        ),
        (
            pack(),
            "요구사항:\n힘: 12\n--------\n레벨: 99\n아이템 레벨: 83",
            None,
        ),
    ] {
        let clip = format!("{header}{body}");
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.required_level, expected)
        });
    }
    let mut pack = pack();
    for (key, ko) in [
        ("ItemPopupRequirements", "합성 조건: {0}"),
        ("Level", "합성 레벨"),
        ("ItemRequirementsLabel", "합성 요구: {0}"),
    ] {
        pack.names.client_strings.insert(
            key.into(),
            NameEntry {
                en: String::new(),
                ko: ko.into(),
            },
        );
    }
    for requirements in [
        "합성 조건:\n합성 레벨: 27 (미충족)",
        "합성 요구 합성 레벨 27 (미충족)",
    ] {
        let clip = format!("{header}{requirements}");
        assert_eq!(parse(&clip, &pack).unwrap().required_level, Some(27));
    }
}

#[test]
fn poe2_cut_gem_requires_localized_gem_rarity() {
    let pack = poe2_pack();
    let class = &pack.names.item_classes[&ItemClassId::from("Support Skill Gem")].ko;
    let name = &pack.names.gems[&GemId::from(ADDED_FIRE)].ko;
    let clip = poe2_clip(&pack, Some(class), "ItemDisplayStringGem", name);
    for_each_newline(&clip, &pack, |item| {
        assert_eq!(item.gem, Some(GemItem::Cut(Some(ADDED_FIRE.into()))));
    });
    let currency = poe2_clip(&pack, Some(class), "ItemDisplayStringCurrency", name);
    assert_eq!(parse(&currency, &pack).unwrap().gem, None);
}

#[test]
fn poe2_uncut_gems_use_localized_item_classes_instead_of_title_suffixes() {
    let mut pack = poe2_pack();
    for (id, en, ko, kind, name, level) in [
        (
            "UncutSkillGemStackable",
            "Uncut Skill Gems",
            "합성 미가공 스킬 종류",
            GemKind::Skill,
            "미가공 스킬 젬 (3레벨)",
            3,
        ),
        (
            "UncutSupportGemStackable",
            "Uncut Support Gems",
            "합성 미가공 보조 종류",
            GemKind::Support,
            "미가공 보조 젬 (2레벨)",
            2,
        ),
        (
            "UncutReservationGemStackable",
            "Uncut Spirit Gems",
            "합성 미가공 정신력 종류",
            GemKind::Spirit,
            "미가공 정신력 젬 (5레벨)",
            5,
        ),
    ] {
        pack.names.item_classes.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: ko.into(),
            },
        );
        let gem = poe2_clip(&pack, Some(ko), "ItemDisplayStringGem", name);
        let gem = gem.strip_suffix("\n레벨: 5").unwrap();
        assert_eq!(
            parse(gem, &pack).unwrap().gem,
            Some(GemItem::Uncut {
                kind,
                level: Some(level)
            })
        );
        pack.meta.game = Game::Poe1;
        assert_eq!(parse(gem, &pack).unwrap().gem, None);
        pack.meta.game = Game::Poe2;
        let clip = poe2_clip(&pack, Some(ko), "ItemDisplayStringCurrency", name);
        let clip = clip.strip_suffix("\n레벨: 5").unwrap();
        for_each_newline(clip, &pack, |item| {
            assert_eq!(item.name, name);
            assert_eq!(item.rarity, Some(Rarity::Currency));
            assert_eq!(
                item.gem,
                Some(GemItem::Uncut {
                    kind,
                    level: Some(level)
                })
            );
        });
        let clip = poe2_clip(
            &pack,
            Some(ko),
            "ItemDisplayStringCurrency",
            "합성 미가공 젬",
        );
        let clip = clip.trim_end_matches("\n레벨: 5");
        assert_eq!(
            parse(clip, &pack).unwrap().gem,
            Some(GemItem::Uncut { kind, level: None })
        );
        let clip = format!(
            "{clip}
--------
레벨: 7"
        );
        assert_eq!(
            parse(&clip, &pack).unwrap().gem,
            Some(GemItem::Uncut {
                kind,
                level: Some(7)
            })
        );
    }
    let currency = &pack.names.item_classes[&ItemClassId::from("Currency")].ko;
    let ordinary = poe2_clip(
        &pack,
        Some(currency),
        "ItemDisplayStringCurrency",
        "합성 미가공 젬",
    );
    assert_eq!(parse(&ordinary, &pack).unwrap().gem, None);
}

#[test]
fn poe2_meta_gem_with_blank_class_is_resolved_from_its_name() {
    let pack = poe2_pack();
    let name = &pack.names.gems[&GemId::from(FIREBALL)].ko;
    for class_line in [Some(""), None] {
        let clip = poe2_clip(&pack, class_line, "ItemDisplayStringGem", name);
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(item.class.as_str(), "");
            assert_eq!(item.gem, Some(GemItem::Cut(Some(FIREBALL.into()))));
        });
    }
    let unknown = poe2_clip(&pack, None, "ItemDisplayStringGem", "합성 미확인 젬");
    assert_eq!(
        parse(&unknown, &pack).unwrap().gem,
        Some(GemItem::Cut(None))
    );
    let normal = poe2_clip(&pack, None, "ItemDisplayStringNormal", name);
    assert_eq!(parse(&normal, &pack), Err(NotParsed::NotItem));
}

#[test]
fn poe1_still_requires_a_class_line() {
    let pack = pack();
    let clip = poe2_clip(&pack, None, "ItemDisplayStringGem", "화염구");
    assert_eq!(parse(&clip, &pack), Err(NotParsed::NotItem));
}

#[test]
fn uncut_rank_prefers_explicit_labels_then_title_and_skips_requirements() {
    let mut pack = poe2_pack();
    let ko = "합성 원석 종류";
    pack.names.item_classes.insert(
        "UncutSkillGemStackable".into(),
        NameEntry {
            en: "Synthetic class".into(),
            ko: ko.into(),
        },
    );
    for (name, lines, expected) in [
        ("합성 원석 (3레벨)", "레벨: 2", Some(3)),
        ("합성 원석 (3레벨)", "젬 레벨: 9", Some(9)),
        ("합성 원석 (3레벨)", "Note: sale\nGem Level: 9", Some(3)),
        ("합성 원석 (3레벨)", "티어: 2", Some(2)),
        ("합성 원석 (0레벨)", "", None),
        (
            "합성 원석 (레벨 8)",
            "레벨: 2\n--------\n요구 사항:\n레벨: 35",
            Some(8),
        ),
        (
            "합성 원석 (레벨 8)",
            "레벨: 2\n--------\n요구 사항: 레벨 35\n레벨: 35\n--------\n젬 레벨: 9",
            Some(9),
        ),
        (
            "합성 원석",
            "Requirements:\nLevel: 35\n--------\nTier: 3",
            Some(3),
        ),
        ("합성 원석", "요구 사항:\n레벨: 35", None),
        (
            "합성 원석",
            "레벨: 6\n--------\nRequirements:\nLevel: 35",
            Some(6),
        ),
    ] {
        let clip = poe2_clip(&pack, Some(ko), "ItemDisplayStringCurrency", name);
        let clip = format!("{}{lines}", clip.strip_suffix("레벨: 5").unwrap());
        for_each_newline(&clip, &pack, |item| {
            assert_eq!(
                item.gem,
                Some(GemItem::Uncut {
                    kind: GemKind::Skill,
                    level: expected
                })
            );
        });
    }
}

#[test]
fn an_ambiguous_localized_enchant_does_not_guess_a_recipe() {
    use exile_core::anoints::{AnointDatabase, anointed_amulet};
    let mut pack = pack_with_bases();
    pack.meta.game = Game::Poe2;
    for name in ["Retaliation", "Reprisal"] {
        pack.passive_names.insert(name.into(), "보복".into());
    }
    let db = AnointDatabase::parse(
        Game::Poe2,
        r#"{"amulets":[
        {"name":"Reprisal","oils":[1,7,7],"stats":[]},
        {"name":"Retaliation","oils":[1,8,9],"stats":[]}
    ],"rings":[]}"#,
    )
    .unwrap();
    let recipes = |line| {
        let clip = format!(
            "아이템 종류: 목걸이\n아이템 희귀도: 희귀\n파멸 부적\n장신구\n--------\n{line} (enchant)"
        );
        anointed_amulet(&parse(&clip, &pack).unwrap(), &clip, &pack, &db)
    };
    assert_eq!(recipes("Allocates Retaliation")[0].oils, [1, 8, 9]);
    assert!(recipes("보복 할당").is_empty());
}

#[test]
fn anointed_amulets_resolve_the_notable_recipe_from_the_enchant_line() {
    use exile_core::anoints::{AnointDatabase, anoint_notes, anointed_amulet};

    let mut pack = pack_with_bases();
    pack.passive_names
        .insert("Whispers of Doom".into(), "멸망의 속삭임".into());
    pack.passive_names.insert("Doom".into(), "멸망".into());
    let db = AnointDatabase::parse(
        Game::Poe1,
        r#"{
        "amulets":[
            {"name":"Doom","oils":[2,2,2],"stats":[]},
            {"name":"Whispers of Doom","oils":[13,13,1],"stats":[]},
            {"name":"Acrimony","oils":[1,2,1],"stats":[]}
        ],
        "rings":[]
    }"#,
    )
    .unwrap();
    let amulet = |enchant: &str| {
        format!(
            "아이템 종류: 목걸이\n아이템 희귀도: 희귀\n파멸 부적\n장신구\n--------\n아이템 레벨: 84\n--------\n{enchant}\n--------\n최대 생명력 +40"
        )
    };
    let recipe = |clip: &str| {
        let item = parse(clip, &pack).unwrap();
        let found = anointed_amulet(&item, clip, &pack, &db);
        assert!(found.len() <= 1, "one enchant line");
        found.first().map(|recipe| recipe.name.clone().unwrap())
    };

    for (enchant, notable) in [
        ("멸망의 속삭임 할당 (enchant)", Some("Whispers of Doom")),
        ("멸망 할당 (enchant)", Some("Doom")),
        (
            "Allocates Whispers of Doom (enchant)",
            Some("Whispers of Doom"),
        ),
        ("신랄함 할당 (인챈트)", Some("Acrimony")),
        ("멸망의 속삭임 할당", None),
        ("깊은 멸망 할당 (enchant)", None),
        ("최대 생명력 +40 (enchant)", None),
    ] {
        let clip = amulet(enchant);
        assert_eq!(recipe(&clip).as_deref(), notable, "{enchant}");
        assert_eq!(
            recipe(&clip.replace('\n', "\r\n")).as_deref(),
            notable,
            "{enchant} (CRLF)"
        );
    }

    let ring = amulet("멸망 할당 (enchant)").replace("목걸이", "반지");
    assert_eq!(recipe(&ring), None, "only amulets take notable anoints");

    let clip = amulet("멸망의 속삭임 할당 (enchant)");
    let item = parse(&clip, &pack).unwrap();
    let whispers = anointed_amulet(&item, &clip, &pack, &db);
    assert_eq!(
        anoint_notes(&whispers, &pack),
        ["성유: Golden, Golden, 합성 오일"],
        "oil order follows the recipe and unnamed tiers keep the English word"
    );

    // 노터블을 여러 개 부여하는 고유 목걸이는 줄마다 노터블 이름을 붙여 모두 보인다.
    let clip = amulet(
        "멸망의 속삭임 할당 (enchant)\nAllocates Acrimony (enchant)\n멸망 할당 (enchant)\n멸망 할당 (enchant)",
    );
    let item = parse(&clip, &pack).unwrap();
    let several = anointed_amulet(&item, &clip, &pack, &db);
    assert_eq!(
        anoint_notes(&several, &pack),
        [
            "멸망의 속삭임: Golden, Golden, 합성 오일",
            "신랄함: 합성 오일, Sepia, 합성 오일",
            "멸망: Sepia, Sepia, Sepia",
        ],
        "line order, client names, and a repeated line shows once"
    );
}

#[test]
fn poe2_anoint_note_names_emotions() {
    use exile_core::anoints::{AnointDatabase, anoint_notes};

    let mut pack = pack_with_bases();
    pack.meta.game = Game::Poe2;
    let db = AnointDatabase::parse(
        Game::Poe2,
        r#"{"amulets":[{"name":"Ward","oils":[1,5,13],"stats":[]}],"rings":[]}"#,
    )
    .unwrap();
    assert_eq!(
        anoint_notes(&[&db.amulets[0]], &pack),
        ["감정: 진노, 선망, 경멸"]
    );
    assert!(anoint_notes(&[], &pack).is_empty());
}
