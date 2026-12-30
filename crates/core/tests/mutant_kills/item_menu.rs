use exile_core::{
    datapack::{BaseEntry, DataPack, NameEntry},
    game::Game,
    item_menu::{PoedbPage, build, poedb_url, wiki_url},
    item_text::{ItemText, Rarity},
};

use super::mini_pack;

#[test]
fn wiki_keeps_the_prefix_and_suffix_around_a_mixed_case_jewel_class() {
    assert_eq!(
        wiki_url("Rare JEWELS #1", None, None),
        "https://www.poewiki.net/wiki/Rare_jewel_%231"
    );
}

fn sample(game: Game, class: &str, ko: &str, en: &str) -> (DataPack, ItemText) {
    let mut pack = mini_pack();
    pack.meta.game = game;
    pack.names.item_classes.insert(
        class.into(),
        NameEntry {
            en: class.into(),
            ko: class.into(),
        },
    );
    pack.items.bases.insert(
        "sample".into(),
        BaseEntry {
            class: class.into(),
            en: en.into(),
            ko: ko.into(),
            armour: false,
            evasion: false,
            energy_shield: false,
        },
    );
    let item = ItemText {
        class: class.into(),
        rarity: Some(Rarity::Normal),
        name: ko.into(),
        base: Some(ko.into()),
        gem: None,
        unidentified: Some(false),
        required_level: None,
        item_level: Some(78),
        sockets: 0,
        map_reward: None,
        unique_modifier: false,
    };
    (pack, item)
}

fn links(pack: &DataPack, item: &ItemText) -> Vec<String> {
    build(item, "", pack)
        .entries
        .into_iter()
        .flat_map(|entry| entry.urls)
        .collect()
}

#[test]
fn all_clusters_has_a_landing_page_even_without_a_known_jewel_size() {
    assert_eq!(
        poedb_url("Jewels", None, PoedbPage::AllClusters),
        "https://poedb.tw/kr/Cluster_Jewel#EnchantmentModifiers"
    );
}

#[test]
fn a_charm_name_alone_does_not_reclassify_an_amulet() {
    let (pack, item) = sample(Game::Poe1, "Amulets", "늑대 부적", "Lupine Charm");
    assert!(
        links(&pack, &item)
            .iter()
            .any(|url| url.ends_with("/wiki/Amulets"))
    );
}

#[test]
fn poe2_class_links_use_the_singular_wiki_article() {
    for (class, base, article) in [
        ("Mana Flasks", "Lesser Mana Flask", "Mana_flask"),
        ("Jewels", "Ruby", "Jewel"),
    ] {
        let (pack, item) = sample(Game::Poe2, class, "견본", base);
        assert!(links(&pack, &item).contains(&format!("https://www.poe2wiki.net/wiki/{article}")));
    }
}

#[test]
fn a_soul_core_needs_both_words_in_the_same_name() {
    let (mut pack, mut item) = sample(Game::Poe2, "Augment", "영혼 룬", "Soul Rune");
    item.rarity = Some(Rarity::Currency);
    assert!(
        links(&pack, &item)
            .iter()
            .any(|url| url.ends_with("/wiki/Rune"))
    );

    pack.items.bases.clear();
    item.name = "알 수 없는 핵".into();
    item.base = Some(item.name.clone());
    assert_eq!(links(&pack, &item), ["https://poe2db.tw/kr/Augment"]);
}

#[test]
fn copied_energy_shield_selects_the_intelligence_page_and_vaal_enchants() {
    let (pack, mut item) = sample(
        Game::Poe2,
        "Body Armours",
        "탐욕스러운 사슬옷",
        "Runemastered Grasping Mail",
    );
    let clip = "--------\n에너지 보호막: 192\n--------";
    let menu = build(&item, clip, &pack);
    assert!(
        menu.entries
            .iter()
            .any(|entry| entry.urls == ["https://poe2db.tw/kr/Body_Armours_int#ModifiersCalc"])
    );
    item.rarity = Some(Rarity::Unique);
    item.name = "고유 갑옷".into();
    let unique = build(&item, clip, &pack);
    let vaal = unique
        .entries
        .iter()
        .find(|entry| entry.label == "PoE2DB: 바알 타락 인챈트")
        .unwrap();
    assert!(vaal.urls[0].contains("/Body_Armours_int#"));
    assert_eq!(vaal.clipboard_after.as_deref(), Some("78"));
}

#[test]
fn poe2_currency_can_link_by_name_while_a_rare_item_needs_its_base() {
    let (pack, mut item) = sample(Game::Poe2, "Currency", "엑잘티드 오브", "Exalted Orb");
    item.rarity = Some(Rarity::Currency);
    item.base = None;
    assert_eq!(
        links(&pack, &item),
        ["https://www.poe2wiki.net/wiki/Exalted_Orb"]
    );

    let (pack, mut item) = sample(Game::Poe2, "Rings", "철제 반지", "Iron Ring");
    item.rarity = Some(Rarity::Rare);
    item.base = None;
    assert_eq!(
        links(&pack, &item),
        [
            "https://www.poe2wiki.net/wiki/Rings",
            "https://poe2db.tw/kr/Rings#ModifiersCalc"
        ]
    );
}

#[test]
fn poe1_splinters_keep_the_name_link_when_the_base_is_missing() {
    for (ko, en, article) in [
        (
            "균열 파편",
            "Breach Splinter",
            Some("https://www.poewiki.net/wiki/Breach_Splinter"),
        ),
        ("카오스 오브", "Chaos Orb", None),
    ] {
        let (pack, mut item) = sample(Game::Poe1, "Currency", ko, en);
        item.base = None;
        item.rarity = Some(Rarity::Currency);
        let urls = links(&pack, &item);
        assert_eq!(urls.first().map(String::as_str), article);
    }
}

#[test]
fn pure_evasion_boots_offer_the_dexterity_vaal_page_in_poe1() {
    let (mut pack, mut item) = sample(Game::Poe1, "Boots", "슬링크 장화", "Slink Boots");
    pack.items.bases.get_mut("sample").unwrap().evasion = true;
    item.rarity = Some(Rarity::Unique);
    item.name = "고유 장화".into();
    assert_eq!(
        links(&pack, &item),
        ["https://poedb.tw/kr/Boots_dex#VaalOrbCorruptedImplicit"]
    );
}
