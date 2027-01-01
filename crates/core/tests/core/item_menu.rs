use std::{fs, path::Path, sync::LazyLock};

use exile_core::datapack::{BaseEntry, DataPack, NameEntry};
use exile_core::item_menu::{ItemMenu, PoedbPage, build, parse_legion, poedb_url, wiki_url};
use exile_core::item_text::parse;
use serde_json::{Value, json};

const MINI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/datapack-mini");
const MODS: &str = "PoEDB: 속성 부여";
const VAAL: &str = "PoEDB: 바알 속성 부여";
const CRAFT: &str = "Craft of Exile";

#[test]
fn item_urls_encode_dynamic_paths_and_fragments() {
    assert_eq!(
        wiki_url("Mjölner", None, None),
        "https://www.poewiki.net/wiki/Mj%C3%B6lner"
    );
    assert_eq!(
        wiki_url("Doryani's Prototype", None, None),
        "https://www.poewiki.net/wiki/Doryani%27s_Prototype"
    );
    assert_eq!(
        wiki_url("ignored", None, Some("Heist Job Tools#/?%")),
        "https://www.poewiki.net/wiki/Rogue's_equipment#Job_Tools%23%2F%3F%25"
    );
    assert_eq!(
        wiki_url("Jewels #/?%", Some("Runic Crown"), None),
        "https://www.poewiki.net/wiki/Runic_base_type#jewel_%23%2F%3F%25"
    );
    let base = BaseEntry {
        en: "Synthetic Gloves".into(),
        ko: "견본 장갑".into(),
        class: "Gloves".into(),
        armour: true,
        evasion: false,
        energy_shield: false,
    };
    assert_eq!(
        poedb_url("Mjölner #/?%", Some(&base), PoedbPage::Modifiers),
        "https://poedb.tw/kr/Mj%C3%B6lner_%23%2F%3F%25_str#ModifiersCalc"
    );
}

#[test]
fn legion_skips_invalid_lines_and_uses_the_first_ascii_number() {
    for invalid in ["카옴(군단)", "4294967296 카옴(군단) 99"] {
        assert_eq!(parse_legion(invalid), None);
        let clip = format!("{invalid}\n12345 카옴(군단) 99");
        let legion = parse_legion(&clip).unwrap();
        assert_eq!(
            (legion.jewel, legion.conqueror, legion.seed),
            (2, "Kaom", 12345)
        );
    }
}

static PACK: LazyLock<DataPack> = LazyLock::new(|| fixture(3));
static OLD: LazyLock<DataPack> = LazyLock::new(|| fixture(2));

fn fixture(version: u8) -> DataPack {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mini = Path::new(MINI);
    fs::create_dir_all(dir.join("game")).unwrap();
    fs::create_dir_all(dir.join("guide")).unwrap();
    for file in [
        "game/names.json",
        "game/gems.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
    ] {
        fs::copy(mini.join(file), dir.join(file)).unwrap();
    }
    if version == 2 {
        let file = dir.join("game/names.json");
        let mut names: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        names["ClientStrings"]
            .as_object_mut()
            .unwrap()
            .retain(|id, _| {
                matches!(
                    id.as_str(),
                    "ItemDisplayStringClass" | "ItemDisplayStringRarity"
                )
            });
        fs::write(&file, names.to_string()).unwrap();
    }
    let mut meta: Value =
        serde_json::from_slice(&fs::read(mini.join("meta.json")).unwrap()).unwrap();
    meta["format_version"] = version.into();
    fs::write(dir.join("meta.json"), meta.to_string()).unwrap();
    if version == 3 {
        let mut bases = serde_json::Map::new();
        for (class, en, ko) in [
            ("Gloves", "Clasped Mitts", "잠금 장갑"),
            ("Ring", "Unset Ring", "빈 홈 반지"),
            ("Boots", "Two-Toned Boots", "두 가지 색 장화"),
            ("Boots", "Runic Greaves", "룬 경갑"),
            ("Boots", "Runic Sabatons", "룬 발 덮개"),
            ("One Hand Axe", "Runic Hatchet", "룬 손도끼"),
            ("StackableCurrency", "Runic Astrolabe", "룬의 관측기"),
            ("HeistEquipmentTool", "Lockpick", "자물쇠 따개"),
            ("HeistObjective", "Urn of Farud", "파루드의 단지"),
            ("Jewel", "Cobalt Jewel", "푸른 주얼"),
            ("Jewel", "Large Cluster Jewel", "큰 군 주얼"),
            ("Jewel", "Medium Cluster Jewel", "중형 군 주얼"),
            ("Jewel", "Small Cluster Jewel", "소형 군 주얼"),
            ("Jewel", "Timeless Jewel", "무궁한 주얼"),
            ("Currency", "Clear Oil", "투명 성유"),
            ("Currency", "Clear oil", "소문자 성유"),
            ("Currency", "Deafening Essence of Woe", "비애의 정수"),
            ("Currency", "Test Scarab", "견본 갑충석"),
            ("Currency", "Test Catalyst", "견본 기폭제"),
            ("Currency", "Test Memory of Fire", "불의 기억"),
            ("Currency", "Potent Liquid Ire", "강력한 분노"),
            ("Currency", "Liquid Fear", "액체 공포"),
            ("Currency", "Currency Splinter", "화폐 파편"),
            (
                "MapFragment",
                "Offering to the Goddess",
                "여신에게 바치는 공물",
            ),
            ("Map", "Sample Chart", "견본 해도"),
            ("Map", "Doryani Map", "도리아니 지도"),
            ("Map", "Maple Map", "단풍 지도"),
            ("Map", "sample map", "소문자 지도"),
            ("MiscMapItem", "Inscribed Ultimatum", "새겨진 결전"),
            ("Amulet", "Lone Antler Talisman", "외뿔 부적"),
            ("AnimalCharm", "Lupine Charm", "늑대 부적"),
            ("DivinationCard", "The Sigil", "부적"),
            ("DivinationCard", "Prejudice", "편견"),
        ] {
            bases.insert(ko.to_owned(), json!({"class":class, "en":en, "ko":ko, "armour":class=="Gloves", "evasion":class=="Gloves", "energy_shield":false}));
        }
        // 같은 이름의 세 조합 중 회피·에너지 보호막만 데이터팩에 남은 경우다.
        bases["두 가지 색 장화"]["evasion"] = json!(true);
        bases["두 가지 색 장화"]["energy_shield"] = json!(true);
        let items = json!({"bases":bases, "uniques":[
            {"ko":"저주 장갑", "en":"Grasp"},
            {"ko":"마법사의 피", "en":"Mageblood"},
            {"ko":"보라나의 행진", "en":"Vorana's March"},
        ]});
        fs::write(dir.join("game/items.json"), items.to_string()).unwrap();
    }
    let mut pack = DataPack::load(dir, exile_core::game::Game::Poe1).unwrap();
    for (id, en, ko) in [
        ("Gloves", "Gloves", "장갑"),
        ("Boots", "Boots", "장화"),
        ("One Hand Axe", "One Hand Axes", "한손 도끼"),
        ("Jewel", "Jewels", "주얼"),
        ("StackableCurrency", "Stackable Currency", "중첩 가능 화폐"),
        ("HeistEquipmentTool", "Heist Tools", "강탈 도구"),
        ("HeistObjective", "Heist Targets", "강탈 대상"),
        ("MapFragment", "Map Fragments", "지도 조각"),
        ("MiscMapItem", "Misc Map Items", "기타 지도 아이템"),
        ("AnimalCharm", "Charms", "부적"),
        ("Corpses", "Corpses", "시체"),
    ] {
        pack.names.item_classes.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: ko.into(),
            },
        );
    }
    pack
}

fn menu_in(pack: &DataPack, class: &str, rarity: &str, header: &str, props: &str) -> ItemMenu {
    let clip =
        format!("아이템 종류: {class}\n아이템 희귀도: {rarity}\n{header}\n--------\n{props}");
    build(&parse(&clip, pack).unwrap(), &clip, pack)
}
fn menu(class: &str, rarity: &str, header: &str, props: &str) -> ItemMenu {
    menu_in(&PACK, class, rarity, header, props)
}
#[test]
fn essence_notes_only_suggest_upgrading_below_the_highest_tier() {
    let shrieking = menu("화폐", "화폐", "Shrieking Essence of Hatred", "");
    assert_eq!(shrieking.notes[0], "에센스 등급 6/7");
    assert_eq!(shrieking.notes[1], "타락 시 등급 상승 또는 종류 변경 가능");

    let deafening = menu("화폐", "화폐", "Deafening Essence of Hatred", "");
    assert_eq!(
        deafening.notes,
        [
            "에센스 등급 7/7",
            "타락 시 종류 변경 가능",
            "특수 에센스로는 변환되지 않습니다."
        ]
    );

    let dread = menu("화폐", "화폐", "Deafening Essence of Dread", "");
    assert_eq!(dread.notes[1], "몬스터 타락 시 특수 에센스로 변환 가능");
}

#[test]
fn essence_notes_preserve_links_and_resolve_special_names_by_english() {
    use exile_core::{datapack::BaseEntry, game::Game, item_menu::build_with_options};

    let mut pack = fixture(3);
    for (id, english, korean) in [
        ("a", "Shrieking Essence of Dread", "공포"),
        ("b", "Essence of Horror", "공포"),
        ("c", "Essence of Hysteria", "견본 히스테리"),
    ] {
        pack.items.bases.insert(
            id.into(),
            BaseEntry {
                en: english.into(),
                ko: korean.into(),
                class: "Currency".into(),
                armour: false,
                evasion: false,
                energy_shield: false,
            },
        );
    }
    for family in ["Misery", "Envy", "Dread", "Scorn"] {
        let clip = format!(
            "아이템 종류: 화폐\n아이템 희귀도: 화폐\nShrieking Essence of {family}\n--------"
        );
        let item = parse(&clip, &pack).unwrap();
        let menu = build(&item, &clip, &pack);
        assert_eq!(
            menu.notes[2..],
            [
                "견본 히스테리",
                "Essence of Insanity",
                "공포",
                "Essence of Delirium"
            ]
        );
        let disabled = build_with_options(&item, &clip, &pack, false);
        assert!(disabled.notes.is_empty());
        assert_eq!(disabled.entries, menu.entries);
    }
    let ordinary = menu_in(&pack, "화폐", "화폐", "비애의 정수", "");
    assert_eq!(ordinary.notes[0], "에센스 등급 7/7");
    assert!(!ordinary.entries.is_empty());
    for (name, expected) in [
        ("Essence of Horror", 1),
        ("Remnant of Corruption", 2),
        ("Silver Flask", 0),
    ] {
        assert_eq!(
            menu_in(&pack, "화폐", "화폐", name, "").notes.len(),
            expected
        );
    }
    pack.meta.game = Game::Poe2;
    assert!(
        menu_in(&pack, "화폐", "화폐", "비애의 정수", "")
            .notes
            .is_empty()
    );
}

fn labels(menu: &ItemMenu) -> Vec<&str> {
    menu.entries
        .iter()
        .map(|entry| entry.label.as_str())
        .collect()
}
fn link(menu: &ItemMenu, label: &str, url: &str, copy: Option<&str>) {
    let entry = menu
        .entries
        .iter()
        .find(|e| e.label == label)
        .unwrap_or_else(|| panic!("{label} not in {:?}", labels(menu)));
    assert_eq!(entry.urls, [url]);
    assert_eq!(entry.clipboard_after.as_deref(), copy);
}

fn check_duplicate_base_class(mut pack: DataPack, name: &str) {
    let header = format!("고통 손아귀\n{name}");
    let expected = menu_in(&pack, "장갑", "희귀", &header, "아이템 레벨: 81");
    assert!(labels(&expected).contains(&format!("위키(영문): {name}").as_str()));
    let mut other = pack.items.bases[name].clone();
    other.en = "Synthetic Ring".into();
    other.class = "Ring".into();
    pack.items.bases.insert(format!("{name}2"), other);
    for (rarity, text) in [("희귀", header), ("마법", format!("날렵한 {name}"))] {
        let menu = menu_in(&pack, "장갑", rarity, &text, "아이템 레벨: 81");
        assert_eq!(menu, expected, "{rarity}");
    }
}

#[test]
fn poe1_glove_menu_ignores_a_ring_with_the_same_name() {
    check_duplicate_base_class(PACK.clone(), "잠금 장갑");
}

#[test]
fn poe2_glove_menu_ignores_a_ring_with_the_same_name() {
    check_duplicate_base_class(POE2.clone(), "뭉툭한 장갑");
}

#[test]
fn poe1_essence_table_and_notes_use_the_copied_class() {
    let mut pack = PACK.clone();
    let mut other = pack.items.bases["비애의 정수"].clone();
    other.class = "Ring".into();
    other.en = "Synthetic Ring".into();
    pack.items.bases.insert("비애의 정수2".into(), other);
    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\n비애의 정수\n--------";
    let item = parse(clip, &pack).unwrap();
    assert!(exile_core::essence::poe1_table(&item, &pack).is_some());
    assert_eq!(
        build(&item, clip, &pack).notes,
        build(&item, clip, &PACK).notes
    );
    assert!(
        menu_in(&pack, "반지", "일반", "비애의 정수", "")
            .notes
            .is_empty()
    );
}

#[test]
fn rare_armour_evasion_gloves() {
    let m = menu("장갑", "희귀", "이름 없는 손\n잠금 장갑", "아이템 레벨: 84");
    assert_eq!(
        labels(&m),
        ["위키(영문): 잠금 장갑", "위키(영문): 장갑", MODS, CRAFT]
    );
    link(
        &m,
        "위키(영문): 잠금 장갑",
        "https://www.poewiki.net/wiki/Clasped_Mitts",
        None,
    );
    link(
        &m,
        MODS,
        "https://poedb.tw/kr/Gloves_str_dex#ModifiersCalc",
        Some("84"),
    );
    link(&m, CRAFT, "https://www.craftofexile.com/?game=poe1", None);
}
#[test]
fn body_armour_wiki_special_case() {
    link(
        &menu("갑옷", "마법", "알 수 없는 갑옷", ""),
        "위키(영문): 갑옷",
        "https://www.poewiki.net/wiki/Body_armour",
        None,
    );
}
#[test]
fn unique_with_defence_vaal_poedb() {
    let m = menu("장갑", "고유", "저주 장갑\n잠금 장갑", "아이템 레벨: 70");
    assert_eq!(labels(&m), ["위키(영문): 저주 장갑", VAAL]);
    link(
        &m,
        "위키(영문): 저주 장갑",
        "https://www.poewiki.net/wiki/Grasp",
        None,
    );
    link(
        &m,
        VAAL,
        "https://poedb.tw/kr/Gloves_str_dex#VaalOrbCorruptedImplicit",
        Some("70"),
    );
    assert_eq!(
        labels(&menu("장갑", "고유", "미등록 고유\n잠금 장갑", "")),
        [VAAL]
    );
}
#[test]
fn ward_only_unique_links_vaal_implicits_and_copies_level() {
    let m = menu(
        "장화",
        "고유",
        "보라나의 행진\n룬 발 덮개",
        "수호: 110\n--------\n아이템 레벨: 84",
    );
    link(
        &m,
        VAAL,
        "https://poedb.tw/kr/Runic_Sabatons#VaalOrbCorruptedImplicit",
        Some("84"),
    );
    let axe = menu("한손 도끼", "고유", "견본 고유\n룬 손도끼", "");
    assert!(!labels(&axe).contains(&VAAL));
}
#[test]
fn unidentified_unique_no_name_wiki() {
    assert_eq!(
        labels(&menu("장갑", "고유", "저주 장갑\n잠금 장갑", "미확인")),
        [VAAL]
    );
}
#[test]
fn foulborn_unique_uses_original_unique_name() {
    let m = menu("장갑", "고유", "삿된 저주 장갑\n잠금 장갑", "");
    assert_eq!(labels(&m), ["위키(영문): 저주 장갑", VAAL]);
    link(
        &m,
        "위키(영문): 저주 장갑",
        "https://www.poewiki.net/wiki/Grasp",
        None,
    );
    let mut pack = PACK.clone();
    pack.names.client_strings.remove("MutatedUniqueName");
    assert_eq!(
        labels(&menu_in(
            &pack,
            "장갑",
            "고유",
            "삿된 저주 장갑\n잠금 장갑",
            ""
        )),
        [VAAL]
    );
}
#[test]
fn two_toned_boots_use_copied_defences_for_poedb() {
    for (props, page) in [
        ("방어도: 80\n회피: 90", "Boots_str_dex"),
        ("방어도: 80\n에너지 보호막: 18", "Boots_str_int"),
        ("회피: 90\n에너지 보호막: 18", "Boots_dex_int"),
    ] {
        link(
            &menu("장화", "일반", "두 가지 색 장화", props),
            MODS,
            &format!("https://poedb.tw/kr/{page}#ModifiersCalc"),
            None,
        );
    }
}
#[test]
fn unusable_rare_two_toned_boots_override_packed_defences() {
    let m = menu(
        "장화",
        "희귀",
        "아이템 착용 불가. 아이템 효과 미적용\n--------\n견본 걸음\n두 가지 색 장화",
        "방어도: 120 (augmented)\n회피: 90\n--------\n아이템 레벨: 84",
    );
    link(
        &m,
        MODS,
        "https://poedb.tw/kr/Boots_str_dex#ModifiersCalc",
        Some("84"),
    );
}
#[test]
fn runic_astrolabe_links_to_its_own_wiki_page() {
    link(
        &menu("중첩 가능 화폐", "화폐", "룬의 관측기", ""),
        "위키(영문): 룬의 관측기",
        "https://www.poewiki.net/wiki/Runic_Astrolabe",
        None,
    );
}
#[test]
fn runic_hatchet_opens_axe_modifiers() {
    link(
        &menu("한손 도끼", "일반", "룬 손도끼", ""),
        MODS,
        "https://poedb.tw/kr/One_Hand_Axes#ModifiersCalc",
        None,
    );
}

#[test]
fn runic_base_poedb_and_wiki() {
    let m = menu("장화", "일반", "룬 경갑", "");
    link(
        &m,
        MODS,
        "https://poedb.tw/kr/Runic_Sabatons#ModifiersCalc",
        None,
    );
    link(
        &m,
        "위키(영문): 룬 장화",
        "https://www.poewiki.net/wiki/Runic_base_type#Boots",
        None,
    );
    link(
        &m,
        "위키(영문): 룬 경갑",
        "https://www.poewiki.net/wiki/Runic_base_type#Runic_Greaves",
        None,
    );
}
#[test]
fn runic_unique_links_its_own_wiki_article() {
    link(
        &menu("장화", "고유", "보라나의 행진\n룬 발 덮개", ""),
        "위키(영문): 보라나의 행진",
        "https://www.poewiki.net/wiki/Vorana%27s_March",
        None,
    );
}
#[test]
fn special_base_uses_base_page() {
    link(
        &menu("반지", "일반", "빈 홈 반지", ""),
        MODS,
        "https://poedb.tw/kr/Unset_Ring#ModifiersCalc",
        None,
    );
    let mut base = BaseEntry {
        en: String::new(),
        ko: String::new(),
        class: "Sample".into(),
        armour: true,
        evasion: true,
        energy_shield: true,
    };
    for (class, en, page) in [
        ("Utility Flasks", "IRON Flask", "IRON_Flask"),
        ("Rings", "Bone Ring", "Bone_Ring"),
        ("Wands", "Convoking Wand", "Convoking_Wand"),
        ("Shields", "Bone Spirit Shield", "Bone_Spirit_Shield"),
        ("Utility Flasks", "Silver Flask", "Silver_Flask"),
        ("Helmets", "Runic Helm", "Runic_Crown"),
        ("Gloves", "Runic Mitts", "Runic_Gauntlets"),
        ("Gloves", "runic mitts", "Gloves_str_dex_int"),
    ] {
        base.en = en.into();
        assert_eq!(
            poedb_url(class, Some(&base), PoedbPage::Modifiers),
            format!("https://poedb.tw/kr/{page}#ModifiersCalc")
        );
    }
    assert_eq!(
        wiki_url("Gloves", Some("runic mitts"), None),
        "https://www.poewiki.net/wiki/Runic_base_type#Gloves"
    );
    assert_eq!(
        wiki_url("ABYSS JEWELS", None, None),
        "https://www.poewiki.net/wiki/ABYSS_jewel"
    );
}
#[test]
fn jewel_class_uses_base_page() {
    let m = menu("주얼", "일반", "푸른 주얼", "");
    link(
        &m,
        MODS,
        "https://poedb.tw/kr/Cobalt_Jewel#ModifiersCalc",
        None,
    );
    link(
        &m,
        "위키(영문): 주얼",
        "https://www.poewiki.net/wiki/jewel",
        None,
    );
}
#[test]
fn heist_objective_has_its_own_wiki_and_no_modifiers() {
    let m = menu("강탈 대상", "일반", "파루드의 단지", "");
    link(
        &m,
        "위키(영문): 파루드의 단지",
        "https://www.poewiki.net/wiki/Urn_of_Farud",
        None,
    );
    link(
        &m,
        "위키(영문): 강탈 대상",
        "https://www.poewiki.net/wiki/Heist_Targets",
        None,
    );
    assert!(!labels(&m).contains(&MODS));
}
#[test]
fn heist_rogue_equipment_wiki() {
    let m = menu("강탈 도구", "일반", "자물쇠 따개", "");
    for label in ["위키(영문): 자물쇠 따개", "위키(영문): 강탈 도구"] {
        link(
            &m,
            label,
            "https://www.poewiki.net/wiki/Rogue's_equipment#Tools",
            None,
        );
    }
    link(&m, MODS, "https://poedb.tw/kr/Lockpick#ModifiersCalc", None);
}
#[test]
fn large_cluster_entries_and_calc() {
    let m = menu("주얼", "일반", "큰 군 주얼", "아이템 레벨: 81");
    assert_eq!(
        labels(&m),
        [
            "위키(영문): 큰 군 주얼",
            "위키(영문): 스킬 군 주얼",
            CRAFT,
            "PoEDB: 스킬 군 주얼 전체",
            "PoEDB: 큰 군 주얼",
            "군 주얼 계산기"
        ]
    );
    link(
        &m,
        "PoEDB: 스킬 군 주얼 전체",
        "https://poedb.tw/kr/Cluster_Jewel#EnchantmentModifiers",
        Some("81"),
    );
    link(
        &m,
        "PoEDB: 큰 군 주얼",
        "https://poedb.tw/kr/Large_Cluster_Jewel#EnchantmentModifiers",
        Some("81"),
    );
    link(&m, "군 주얼 계산기", "https://clusters.poetools.dev/", None);
}
#[test]
fn medium_cluster_no_calc() {
    for (ko, size) in [("중형 군 주얼", "Medium"), ("소형 군 주얼", "Small")] {
        let m = menu("주얼", "일반", ko, "");
        assert!(!labels(&m).contains(&"군 주얼 계산기"));
        link(
            &m,
            &format!("PoEDB: {ko}"),
            &format!("https://poedb.tw/kr/{size}_Cluster_Jewel#EnchantmentModifiers"),
            None,
        );
    }
}
#[test]
fn original_db_subclasses() {
    for (class, ko, label, db) in [
        (
            "목걸이",
            "외뿔 부적",
            "위키(영문): 부적 (목걸이)",
            "Talismans",
        ),
        (
            "부적",
            "늑대 부적",
            "위키(영문): 부적 (주얼)",
            "Lupine_Charm",
        ),
    ] {
        let m = menu(class, "일반", ko, "");
        assert!(labels(&m).contains(&label));
        link(
            &m,
            MODS,
            &format!("https://poedb.tw/kr/{db}#ModifiersCalc"),
            None,
        );
    }
}
#[test]
fn oil_blight_helper() {
    let m = menu("화폐", "화폐", "투명 성유", "");
    assert_eq!(
        labels(&m),
        [
            "위키(영문): 투명 성유",
            "위키(영문): 성유",
            "raelys' blight-helper"
        ]
    );
    link(
        &m,
        "raelys' blight-helper",
        "https://blight.raelys.com/",
        None,
    );
    assert_eq!(
        labels(&menu("화폐", "화폐", "소문자 성유", "")),
        ["위키(영문): 소문자 성유"]
    );
}
#[test]
fn poe1_liquid_emotion_names_get_no_emotion_class_wiki() {
    // 액체 감정은 PoE2에만 있어 PoE1 메뉴는 이름 위키만 연다.
    for ko in ["강력한 분노", "액체 공포"] {
        let m = menu("화폐", "화폐", ko, "");
        assert_eq!(labels(&m), [format!("위키(영문): {ko}")]);
    }
}
#[test]
fn special_currency_class_names() {
    for (ko, target, name) in [
        ("비애의 정수", "Essence", "에센스"),
        ("견본 갑충석", "Scarab", "갑충석"),
        ("견본 기폭제", "Catalyst", "기폭제"),
        ("불의 기억", "Memory", "기억"),
    ] {
        let m = menu("화폐", "화폐", ko, "");
        link(
            &m,
            &format!("위키(영문): {name}"),
            &format!("https://www.poewiki.net/wiki/{}", target.replace(' ', "_")),
            None,
        );
    }
}
#[test]
fn normal_corpse_has_class_wiki_without_crafting_links() {
    let menu = menu("시체", "일반", "견본 시체", "아이템 레벨: 80");
    link(
        &menu,
        "위키(영문): 시체",
        "https://www.poewiki.net/wiki/Corpse_item",
        None,
    );
    // 라벨이 바뀌어도 잡도록 주소로 본다: 위키 종류 문서 하나만 있어야 한다.
    let urls: Vec<&str> = menu
        .entries
        .iter()
        .flat_map(|entry| entry.urls.iter().map(String::as_str))
        .collect();
    assert_eq!(urls, ["https://www.poewiki.net/wiki/Corpse_item"]);
}

#[test]
fn goddess_offering_poelab() {
    link(
        &menu("지도 조각", "일반", "여신에게 바치는 공물", ""),
        "poelab.com",
        "https://www.poelab.com/",
        None,
    );
}
#[test]
fn sockets_chromatic() {
    let m = menu("장갑", "희귀", "손\n잠금 장갑", "홈: R-G B");
    assert_eq!(labels(&m).last(), Some(&"색채 계산기"));
    link(
        &m,
        "색채 계산기",
        "https://siveran.github.io/calc.html",
        None,
    );
    assert_eq!(
        labels(&menu("장갑", "희귀", "손\n잠금 장갑", "홈: R-G B\n미확인")),
        ["위키(영문): 잠금 장갑", "위키(영문): 장갑", MODS]
    );
}
#[test]
fn timeless_jewel_vilsol() {
    let m = menu(
        "주얼",
        "고유",
        "견본 고유\n무궁한 주얼",
        "고유 속성 부여\n2 부가 속성\n카옴 (90)\n12345 카옴(군단) 99\n카디로(7)",
    );
    link(
        &m,
        "무궁한 주얼 계산기",
        "https://vilsol.github.io/timeless-jewels/tree?jewel=2&conqueror=Kaom&seed=12345&mode=seed",
        None,
    );
    for (jewel, ko, en) in [
        (1, "아후아나", "Ahuana"),
        (1, "도리아니", "Doryani"),
        (1, "지바콰", "Xibaqua"),
        (2, "아코야", "Akoya"),
        (2, "카옴", "Kaom"),
        (2, "라키아타", "Rakiata"),
        (3, "아세나스", "Asenath"),
        (3, "발바라", "Balbala"),
        (3, "나시마", "Nasima"),
        (4, "아배리우스", "Avarius"),
        (4, "도미누스", "Dominus"),
        (4, "막사리우스", "Maxarius"),
        (5, "카디로", "Cadiro"),
        (5, "카스피로", "Caspiro"),
        (5, "빅타리오", "Victario"),
    ] {
        let result = parse_legion(&format!("{ko}(808)")).unwrap();
        assert_eq!(
            (result.jewel, result.conqueror, result.seed),
            (jewel, en, 808)
        );
    }
}
#[test]
fn ordinary_timeless_jewel_links_calculator() {
    for (modifier, query) in [
        (
            "아이템 레벨: 84\n--------\n카옴 휘하 전사 12345명에게 지휘권 행사",
            "jewel=2&conqueror=Kaom&seed=12345",
        ),
        (
            "지바콰의 이름으로 희생된 456명의 피로 적셔짐",
            "jewel=1&conqueror=Xibaqua&seed=456",
        ),
        (
            "발바라의 아카라에 속한 데카라 789명의 봉사 상징",
            "jewel=3&conqueror=Balbala&seed=789",
        ),
        (
            "고위 템플러 막사리우스가 개종시킨 새로운 신도 3000명을 찬미하기 위해 조각됨",
            "jewel=4&conqueror=Maxarius&seed=3000",
        ),
        (
            "카디로를 기념하기 위해 제작한 주화 80000개",
            "jewel=5&conqueror=Cadiro&seed=80000",
        ),
        (
            "{ 고유 속성 부여 }\n아코야 휘하 전사 15000명에게 지휘권 행사",
            "jewel=2&conqueror=Akoya&seed=15000",
        ),
    ] {
        let m = menu("주얼", "고유", "견본 고유\n무궁한 주얼", modifier);
        link(
            &m,
            "무궁한 주얼 계산기",
            &format!("https://vilsol.github.io/timeless-jewels/tree?{query}&mode=seed"),
            None,
        );
    }
}
#[test]
fn timeless_jewel_unparsable_no_entry() {
    for props in [
        "미확인\n카옴 휘하 전사 12345명에게 지휘권 행사",
        "카디로 휘하 전사 12345명에게 지휘권 행사",
        "카옴 휘하 전사 12345명",
        "카옴 휘하 전사 +12345명에게 지휘권 행사",
        "고유 속성 부여\n카옴(군단)\n123",
        "고유 속성 부여\n카옴 (11)",
        "카옴(12)",
        "미확인\n고유 속성 부여\n카옴(12)",
        "고유 속성 부여\n카옴(4294967296)",
    ] {
        assert!(
            menu("주얼", "고유", "견본 고유\n무궁한 주얼", props)
                .entries
                .is_empty()
        );
    }
}
#[test]
fn map_reward_wiki_only() {
    let m = menu(
        "지도",
        "일반",
        "견본 해도",
        "보상: 반짝이 빈 홈 반지\n홈: B-B",
    );
    assert_eq!(labels(&m), ["위키(영문): 빈 홈 반지"]);
    link(
        &m,
        "위키(영문): 빈 홈 반지",
        "https://www.poewiki.net/wiki/Unset_Ring",
        None,
    );
    assert!(
        menu("지도", "일반", "견본 해도", "보상: 등록되지 않은 보상")
            .entries
            .is_empty()
    );
    for name in ["도리아니 지도", "단풍 지도", "소문자 지도"] {
        let m = menu("지도", "일반", name, "보상: 빈 홈 반지");
        assert!(labels(&m).contains(&"위키(영문): 지도"));
        assert!(!labels(&m).contains(&"위키(영문): 빈 홈 반지"));
    }
}
#[test]
fn foil_unique_map_reward_single_wiki() {
    let m = menu("지도", "일반", "견본 해도", "보상: 반짝이 마법사의 피");
    assert_eq!(labels(&m), ["위키(영문): 마법사의 피"]);
    link(
        &m,
        "위키(영문): 마법사의 피",
        "https://www.poewiki.net/wiki/Mageblood",
        None,
    );
}
#[test]
fn inscribed_ultimatum_kakao_330() {
    let clip = "아이템 종류: 기타 지도 아이템\n아이템 희귀도: 화폐\n새겨진 결전\n--------\n도전: 두름돌 안에 서기\n지역 레벨: 81\n필요한 대가: 편견 x4개\n보상: 소모되는 점술 카드 2배";
    let item = parse(clip, &PACK).unwrap();
    assert_eq!(item.base.as_deref(), Some("새겨진 결전"));
    assert_eq!(item.class.as_str(), "MiscMapItem");
    let m = build(&item, clip, &PACK);
    assert_eq!(labels(&m), ["위키(영문): 새겨진 결전", "위키(영문): 편견"]);
    link(
        &m,
        "위키(영문): 새겨진 결전",
        "https://www.poewiki.net/wiki/Inscribed_Ultimatum",
        None,
    );
    link(
        &m,
        "위키(영문): 편견",
        "https://www.poewiki.net/wiki/Prejudice",
        None,
    );
}

fn ultimatum(props: &str) -> ItemMenu {
    menu("기타 지도 아이템", "화폐", "새겨진 결전", props)
}

#[test]
fn inscribed_ultimatum_pairs_specific_items() {
    let m = ultimatum("필요한 대가: 저주 장갑 X10개\n보상: 마법사의 피 x4");
    assert_eq!(
        labels(&m),
        [
            "위키(영문): 새겨진 결전",
            "위키(영문): 저주 장갑 / 마법사의 피"
        ]
    );
    assert_eq!(
        m.entries[1].urls,
        [
            "https://www.poewiki.net/wiki/Grasp",
            "https://www.poewiki.net/wiki/Mageblood"
        ]
    );
    assert_eq!(m.entries[1].clipboard_after, None);
}

#[test]
fn inscribed_ultimatum_currency_doubling_skips_both_items() {
    for props in [
        "필요한 대가: 편견 x4개\n보상: 소모되는 화폐 2배",
        "Requires Sacrifice: Prejudice x4\nReward: Double sacrificed Currency",
    ] {
        assert_eq!(labels(&ultimatum(props)), ["위키(영문): 새겨진 결전"]);
    }
}

#[test]
fn inscribed_ultimatum_unknown_sacrifice_keeps_reward() {
    let m = ultimatum("필요한 대가: 알 수 없는 물건\n보상: 마법사의 피");
    assert_eq!(
        labels(&m),
        ["위키(영문): 새겨진 결전", "위키(영문): 마법사의 피"]
    );
    link(
        &m,
        "위키(영문): 마법사의 피",
        "https://www.poewiki.net/wiki/Mageblood",
        None,
    );
}

#[test]
fn inscribed_ultimatum_english_reward_uses_pack_spelling() {
    let m = ultimatum("Requires Sacrifice: Unknown\nREWARD: mageblood x10");
    assert_eq!(
        labels(&m),
        ["위키(영문): 새겨진 결전", "위키(영문): mageblood"]
    );
    link(
        &m,
        "위키(영문): mageblood",
        "https://www.poewiki.net/wiki/Mageblood",
        None,
    );
}

#[test]
fn inscribed_ultimatum_deduplicates_by_wiki_target() {
    let m = ultimatum("REQUIRES SACRIFICE: Prejudice X4\r\nREWARD: 편견");
    assert_eq!(
        labels(&m),
        ["위키(영문): 새겨진 결전", "위키(영문): Prejudice"]
    );
    link(
        &m,
        "위키(영문): Prejudice",
        "https://www.poewiki.net/wiki/Prejudice",
        None,
    );
}

#[test]
fn inscribed_ultimatum_without_sacrifice_keeps_general_entries() {
    let m = ultimatum("");
    assert_eq!(
        labels(&m),
        ["위키(영문): 새겨진 결전", "위키(영문): 기타 지도 아이템"]
    );
    assert!(
        m.entries
            .iter()
            .all(|e| e.clipboard_after.is_none() && e.urls.len() == 1)
    );
}
#[test]
fn currency_gets_no_poedb() {
    assert_eq!(
        labels(&menu("화폐", "화폐", "화폐 파편", "")),
        ["위키(영문): 화폐 파편"]
    );
}
#[test]
fn name_inference_ignores_other_class_base() {
    let m = menu("목걸이", "마법", "강인한 곰 부적", "");
    assert_eq!(labels(&m), ["위키(영문): 목걸이", MODS, CRAFT]);
    let urls: Vec<_> = m.entries.iter().flat_map(|e| &e.urls).collect();
    assert_eq!(
        urls,
        [
            "https://www.poewiki.net/wiki/Amulets",
            "https://poedb.tw/kr/Amulets#ModifiersCalc",
            "https://www.craftofexile.com/?game=poe1",
        ]
    );
}
#[test]
fn format2_old_labels_hide_rarity_and_identified_entries() {
    for (class, rarity, header) in [
        ("장갑", "희귀", "손\n잠금 장갑"),
        ("장갑", "고유", "저주 장갑\n잠금 장갑"),
        ("주얼", "일반", "큰 군 주얼"),
    ] {
        let m = menu_in(&OLD, class, rarity, header, "아이템 레벨: 84\n홈: R-G");
        assert!(m.entries.is_empty(), "{rarity} {header}: {:?}", labels(&m));
    }
}
#[test]
fn unknown_rarity_hides_rarity_entries() {
    let mut pack = PACK.clone();
    pack.names.client_strings.remove("ItemDisplayStringUnique");
    let m = menu_in(
        &pack,
        "장갑",
        "고유",
        "저주 장갑\n잠금 장갑",
        "아이템 레벨: 70",
    );
    assert!(m.entries.is_empty(), "{:?}", labels(&m));
    assert_eq!(
        labels(&menu_in(&pack, "장갑", "희귀", "손\n잠금 장갑", "")),
        ["위키(영문): 잠금 장갑", "위키(영문): 장갑", MODS, CRAFT]
    );
}
#[test]
fn unknown_identified_hides_identified_only_entries() {
    let mut pack = PACK.clone();
    pack.names.client_strings.remove("ItemPopupUnidentified");
    assert_eq!(
        labels(&menu_in(
            &pack,
            "장갑",
            "희귀",
            "손\n잠금 장갑",
            "홈: R-G B"
        )),
        ["위키(영문): 잠금 장갑", "위키(영문): 장갑", MODS]
    );
    assert_eq!(
        labels(&menu_in(&pack, "장갑", "고유", "저주 장갑\n잠금 장갑", "")),
        [VAAL]
    );
    let timeless = menu_in(
        &pack,
        "주얼",
        "고유",
        "견본 고유\n무궁한 주얼",
        "고유 속성 부여\n2 부가 속성\n카옴 (90)\n12345 카옴(군단) 99\n카디로(7)",
    );
    assert!(timeless.entries.is_empty(), "{:?}", labels(&timeless));
}
#[test]
fn korean_name_unmapped_hides_entry() {
    assert!(menu("화폐", "화폐", "미등록 화폐", "").entries.is_empty());
}

const POE2_MODS: &str = "PoE2DB: 속성 부여";
const POE2_VAAL: &str = "PoE2DB: 바알 타락 인챈트";

static POE2: LazyLock<DataPack> = LazyLock::new(|| {
    let mut pack = fixture(3);
    pack.meta.game = exile_core::game::Game::Poe2;
    for (id, en, ko) in [
        ("Crossbow", "Crossbows", "쇠뇌"),
        ("Staff", "Staves", "지팡이"),
        ("TowerShield", "Tower Shields", "거대 방패"),
        ("SoulCore", "Augment", "증강물"),
        ("LifeFlask", "Life Flasks", "생명력 플라스크"),
    ] {
        pack.names.item_classes.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: ko.into(),
            },
        );
    }
    let mut bases = serde_json::Map::new();
    for (class, en, ko, armour, energy_shield) in [
        ("Body Armour", "Sample Armour", "비겁자 방어구", true, false),
        (
            "Body Armour",
            "Runemastered Grasping Mail",
            "룬숙련 탐욕스러운 사슬옷",
            true,
            false,
        ),
        ("Crossbow", "Trarthan Cannon", "트라투스 대포", false, false),
        ("Crossbow", "Sample Crossbow", "견본 쇠뇌", false, false),
        ("Jewel", "Ruby", "루비", false, false),
        ("Gloves", "Stocky Mitts", "뭉툭한 장갑", true, false),
        ("Gloves", "Silk Gloves", "비단 장갑", false, true),
        (
            "TowerShield",
            "Painted Tower Shield",
            "도색된 거대 방패",
            true,
            false,
        ),
        ("SoulCore", "Iron Rune", "철 룬", false, false),
        (
            "SoulCore",
            "Greater Storm Rune",
            "상위 폭풍 룬",
            false,
            false,
        ),
        (
            "SoulCore",
            "Soul Core of Tacati",
            "타카티의 영혼핵",
            false,
            false,
        ),
        ("SoulCore", "Idol of Uldurn", "울두른의 우상", false, false),
        (
            "Currency",
            "Omen of Sinistral Exaltation",
            "좌측 찬미의 징조",
            false,
            false,
        ),
        (
            "Currency",
            "Lesser Essence of the Body",
            "하위 몸의 에센스",
            false,
            false,
        ),
        ("Currency", "Verisium", "베리시움", false, false),
        (
            "Currency",
            "Exceptional Verisium",
            "특출난 베리시움",
            false,
            false,
        ),
        ("Currency", "Exalted Orb", "엑잘티드 오브", false, false),
        (
            "LifeFlask",
            "Lesser Life Flask",
            "하급 생명력 플라스크",
            false,
            false,
        ),
    ] {
        bases.insert(
            ko.to_owned(),
            json!({"class":class, "en":en, "ko":ko, "armour":armour, "evasion":false, "energy_shield":energy_shield}),
        );
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for file in ["game/names.json", "game/gems.json", "meta.json"] {
        fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
    }
    fs::write(
        dir.join("game/names.json"),
        serde_json::to_vec(&pack.names).unwrap(),
    )
    .unwrap();
    for file in ["game/gems.json", "game/regex_ko.json"] {
        fs::copy(Path::new(MINI).join(file), dir.join(file)).unwrap();
    }
    let mut meta: Value =
        serde_json::from_slice(&fs::read(Path::new(MINI).join("meta.json")).unwrap()).unwrap();
    meta["format_version"] = 3.into();
    meta["game"] = "poe2".into();
    // 화폐 설명을 지우기 전에 설치한 팩에는 `game/currency.json`이 목록에 남아 있다.
    let notes =
        json!({"좌측 찬미의 징조": "이 아이템이 소지품에서 활성화되어 있을 때"}).to_string();
    meta["files"]["game/currency.json"] =
        format!("sha256:{}", exile_core_file_hash(notes.as_bytes())).into();
    fs::write(dir.join("game/currency.json"), notes).unwrap();
    fs::write(dir.join("meta.json"), meta.to_string()).unwrap();
    let items = json!({"bases":bases, "uniques":[{"ko":"화가의 하인", "en":"Painter's Servant"}]});
    fs::write(dir.join("game/items.json"), items.to_string()).unwrap();
    DataPack::load(dir, exile_core::game::Game::Poe2).unwrap()
});

fn exile_core_file_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn poe2_menu(class: &str, rarity: &str, header: &str, props: &str) -> ItemMenu {
    menu_in(&POE2, class, rarity, header, props)
}

#[test]
fn kakao_poe2_tiered_unidentified_staff_uses_the_single_name_as_base() {
    let clip = "아이템 종류: 지팡이
아이템 희귀도: 희귀
차임벨 지팡이
--------
요구 사항: 46 지능
--------
아이템 레벨: 80
--------
스킬 부여: 18레벨 힘의 부적
--------
미확인 (2등급)";
    let item = parse(clip, &POE2).unwrap();
    assert_eq!(
        (item.unidentified, item.base.as_deref()),
        (Some(true), Some("차임벨 지팡이"))
    );
    assert_eq!(item.item_level, Some(80));
    for other in ["Unidentified (Tier 2)", "미확인 (3등급)"] {
        let item = parse(&clip.replace("미확인 (2등급)", other), &POE2).unwrap();
        assert_eq!(item.unidentified, Some(true));
    }
    for other in ["미확인 보상", "미확인 (2등급) 아이템", "미확인 ("] {
        let item = parse(&clip.replace("미확인 (2등급)", other), &POE2).unwrap();
        assert_eq!(item.unidentified, Some(false));
    }
}

#[test]
fn kakao_poe2_magic_and_unique_names() {
    for (class, rarity, name, base) in [
        (
            "갑옷",
            "마법",
            "공격자의 비겁자 방어구 - 번개",
            "비겁자 방어구",
        ),
        (
            "허리띠",
            "고유",
            "어둠에 대한 경외\n섬세한 허리띠",
            "섬세한 허리띠",
        ),
    ] {
        let clip = format!(
            "아이템 종류: {class}\n아이템 희귀도: {rarity}\n{name}\n--------\n아이템 레벨: 80"
        );
        let item = parse(&clip, &POE2).unwrap();
        assert_eq!(item.name, name.lines().next().unwrap());
        assert_eq!(item.base.as_deref(), Some(base));
    }
}

#[test]
fn poe2_equal_physical_dps_rounds_identically() {
    for props in [
        "물리 피해: 60-115\n초당 공격 횟수: 1.30",
        "물리 피해: 62-120\n초당 공격 횟수: 1.25",
    ] {
        let menu = poe2_menu("쇠뇌", "일반", "견본 쇠뇌", props);
        let stat = &menu.stats[0];
        assert_eq!(
            (stat.label.as_str(), stat.value.as_str()),
            ("물리 DPS", "113.8")
        );
    }
}

#[test]
fn poe2_menu_links_ignore_ascii_case_in_class_names() {
    let mut pack = POE2.clone();
    for class in pack.names.item_classes.values_mut() {
        class.en.make_ascii_lowercase();
    }
    for (class, rarity, name) in [
        ("장갑", "일반", "특출난 비단 장갑"),
        ("증강물", "화폐", "상급 철 룬"),
    ] {
        assert_eq!(
            menu_in(&pack, class, rarity, name, ""),
            poe2_menu(class, rarity, name, "")
        );
    }
}

#[test]
fn poe2_exceptional_normal_gloves_keep_all_base_links() {
    let plain = poe2_menu("장갑", "일반", "비단 장갑", "아이템 레벨: 81");
    assert_eq!(labels(&plain).len(), 4);
    assert_eq!(
        poe2_menu("장갑", "일반", "특출난 비단 장갑", "아이템 레벨: 81"),
        plain
    );
}

#[test]
fn poe2_exceptional_names_require_an_unambiguous_base_in_the_same_class() {
    for (class, name) in [
        ("화폐", "특출난 베리시움"),
        ("장갑", "특출난 미등록 장갑"),
        ("장갑", "특출난 베리시움"),
    ] {
        let clip = format!("아이템 종류: {class}\n아이템 희귀도: 일반\n{name}\n--------");
        assert_eq!(parse(&clip, &POE2).unwrap().base.as_deref(), Some(name));
    }
}

#[test]
fn poe2_rare_gloves_link_wiki_poe2db_attributes_and_craft_of_exile() {
    let m = poe2_menu(
        "장갑",
        "희귀",
        "고통 손아귀\n뭉툭한 장갑",
        "아이템 레벨: 81",
    );
    assert_eq!(
        labels(&m),
        [
            "위키(영문): 뭉툭한 장갑",
            "위키(영문): 장갑",
            POE2_MODS,
            CRAFT
        ]
    );
    link(
        &m,
        "위키(영문): 뭉툭한 장갑",
        "https://www.poe2wiki.net/wiki/Stocky_Mitts",
        None,
    );
    link(
        &m,
        "위키(영문): 장갑",
        "https://www.poe2wiki.net/wiki/Gloves",
        None,
    );
    link(
        &m,
        POE2_MODS,
        "https://poe2db.tw/kr/Gloves_str#ModifiersCalc",
        Some("81"),
    );
    link(&m, CRAFT, "https://www.craftofexile.com/?game=poe2", None);

    let unidentified = poe2_menu(
        "장갑",
        "희귀",
        "비단 장갑",
        "아이템 레벨: 60\n--------\n미확인",
    );
    assert_eq!(
        labels(&unidentified),
        ["위키(영문): 비단 장갑", "위키(영문): 장갑", POE2_MODS]
    );
    link(
        &unidentified,
        POE2_MODS,
        "https://poe2db.tw/kr/Gloves_int#ModifiersCalc",
        Some("60"),
    );
}

#[test]
fn poe2_only_trarthan_cannon_links_its_own_crossbow_modifiers() {
    let clip = include_str!("../fixtures/items/poe2-crossbow-unusable.txt");
    let item = parse(clip, &POE2).unwrap();
    link(
        &build(&item, clip, &POE2),
        POE2_MODS,
        "https://poe2db.tw/kr/Trarthan_Cannon#ModifiersCalc",
        Some("79"),
    );
    link(
        &poe2_menu("쇠뇌", "일반", "견본 쇠뇌", ""),
        POE2_MODS,
        "https://poe2db.tw/kr/Crossbows#ModifiersCalc",
        None,
    );
}

#[test]
fn poe2_jewels_link_base_modifiers_when_known() {
    for (name, page) in [("루비", "Ruby"), ("미등록 주얼", "Jewels")] {
        link(
            &poe2_menu("주얼", "일반", name, ""),
            POE2_MODS,
            &format!("https://poe2db.tw/kr/{page}#ModifiersCalc"),
            None,
        );
    }
}

#[test]
fn poe2_magic_name_resolves_base_and_split_class_without_base_skips_poe2db() {
    let m = poe2_menu("장갑", "마법", "날렵한 비단 장갑", "");
    assert_eq!(
        labels(&m),
        [
            "위키(영문): 비단 장갑",
            "위키(영문): 장갑",
            POE2_MODS,
            CRAFT
        ]
    );
    let unknown = poe2_menu("장갑", "마법", "알 수 없는 장갑", "");
    assert_eq!(labels(&unknown), ["위키(영문): 장갑"]);
}

#[test]
fn poe2_class_wiki_pages_follow_poe2wiki_titles() {
    let shield = poe2_menu("거대 방패", "일반", "도색된 거대 방패", "아이템 레벨: 12");
    link(
        &shield,
        "위키(영문): 거대 방패",
        "https://www.poe2wiki.net/wiki/Shield",
        None,
    );
    link(
        &shield,
        POE2_MODS,
        "https://poe2db.tw/kr/Tower_Shields#ModifiersCalc",
        Some("12"),
    );
    link(
        &poe2_menu("생명력 플라스크", "일반", "하급 생명력 플라스크", ""),
        "위키(영문): 생명력 플라스크",
        "https://www.poe2wiki.net/wiki/Life_flask",
        None,
    );
    for (id, en, page) in [
        ("One Hand Sword", "One Hand Swords", "Sword"),
        ("Two Hand Axe", "Two Hand Axes", "Axe"),
    ] {
        let mut pack = POE2.clone();
        pack.names.item_classes.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: "시험 무기".into(),
            },
        );
        link(
            &menu_in(&pack, "시험 무기", "마법", "알 수 없는 무기", ""),
            "위키(영문): 시험 무기",
            &format!("https://www.poe2wiki.net/wiki/{page}"),
            None,
        );
    }
    link(
        &poe2_menu("갑옷", "마법", "알 수 없는 갑옷", ""),
        "위키(영문): 갑옷",
        "https://www.poe2wiki.net/wiki/Body_armour",
        None,
    );
}

#[test]
fn poe2_unique_links_name_and_vaal_enchant_for_defence_bases() {
    let m = poe2_menu(
        "장갑",
        "고유",
        "화가의 하인\n뭉툭한 장갑",
        "아이템 레벨: 70",
    );
    assert_eq!(labels(&m), ["위키(영문): 화가의 하인", POE2_VAAL]);
    link(
        &m,
        "위키(영문): 화가의 하인",
        "https://www.poe2wiki.net/wiki/Painter%27s_Servant",
        None,
    );
    link(
        &m,
        POE2_VAAL,
        "https://poe2db.tw/kr/Gloves_str#%EB%B0%94%EC%95%8C%EC%98%A4%EB%B8%8C%ED%83%80%EB%9D%BD%EC%9D%B8%EC%B1%88%ED%8A%B8",
        Some("70"),
    );
    assert_eq!(
        labels(&poe2_menu(
            "장갑",
            "고유",
            "화가의 하인\n뭉툭한 장갑",
            "미확인"
        )),
        [POE2_VAAL]
    );
    let fallback = poe2_menu("반지", "고유", "미등록 고유\n빈 홈 반지", "");
    assert_eq!(labels(&fallback), ["PoE2DB: 반지"]);
}

#[test]
fn poe2_augments_link_rune_soul_core_and_idol_pages() {
    for (name, label, page) in [
        ("철 룬", "위키(영문): 룬", "Rune"),
        ("타카티의 영혼핵", "위키(영문): 영혼핵", "Soul_core"),
        ("울두른의 우상", "위키(영문): 우상", "Idol"),
    ] {
        let m = poe2_menu("증강물", "화폐", name, "");
        assert_eq!(labels(&m)[1], label, "{name}");
        link(
            &m,
            label,
            &format!("https://www.poe2wiki.net/wiki/{page}"),
            None,
        );
    }
    link(
        &poe2_menu("증강물", "화폐", "철 룬", ""),
        "위키(영문): 철 룬",
        "https://www.poe2wiki.net/wiki/Iron_Rune",
        None,
    );
}

#[test]
fn poe2_augment_keeps_tier_prefix_even_when_it_matches_quality() {
    let clip = "아이템 종류: 증강물\r\n아이템 희귀도: 화폐\r\n상위 폭풍 룬\r\n--------";
    let item = parse(clip, &POE2).unwrap();
    assert_eq!(item.name, "상위 폭풍 룬");
    assert_eq!(item.base.as_deref(), Some("상위 폭풍 룬"));
    let m = build(&item, clip, &POE2);
    assert_eq!(labels(&m), ["위키(영문): 상위 폭풍 룬", "위키(영문): 룬"]);
    link(
        &m,
        "위키(영문): 상위 폭풍 룬",
        "https://www.poe2wiki.net/wiki/Greater_Storm_Rune",
        None,
    );
    assert_eq!(
        poe2_menu("장갑", "일반", "상급 비단 장갑", ""),
        poe2_menu("장갑", "일반", "비단 장갑", "")
    );
}

#[test]
fn poe2_augment_unknown_bases_use_only_the_matching_family() {
    for (name, label, page) in [
        ("상위 영감 룬", "위키(영문): 룬", "Rune"),
        ("잔티피의 영혼 핵", "위키(영문): 영혼핵", "Soul_core"),
        ("올빼미 우상", "위키(영문): 우상", "Idol"),
        ("지콰니의 영혼 핵", "위키(영문): 영혼핵", "Soul_core"),
        ("견본 영혼핵", "위키(영문): 영혼핵", "Soul_core"),
        ("멧돼지 우상", "위키(영문): 우상", "Idol"),
        ("견본 철 룬", "위키(영문): 룬", "Rune"),
        ("상급 철 룬", "위키(영문): 룬", "Rune"),
    ] {
        let m = poe2_menu("증강물", "화폐", name, "아이템 레벨: 70");
        assert_eq!(labels(&m), [label], "{name}");
        link(
            &m,
            label,
            &format!("https://www.poe2wiki.net/wiki/{page}"),
            None,
        );
    }
}

#[test]
fn poe2_augment_unknown_family_keeps_the_class_page() {
    for name in ["새 증강물", "다룬", "철 룬 조각", "우상화", "비단 장갑"] {
        let m = poe2_menu("증강물", "일반", name, "");
        assert_eq!(labels(&m), ["PoE2DB: 증강물"], "{name}");
        link(&m, "PoE2DB: 증강물", "https://poe2db.tw/kr/Augment", None);
    }
}

#[test]
fn poe2_armour_with_shared_name_uses_copied_defences() {
    for (props, suffix) in [
        ("회피: 384", "dex"),
        ("방어도: 384", "str"),
        ("방어도: 100\n회피: 80\n에너지 보호막: 40", "str_dex_int"),
        ("막기 확률: 20%", "str"),
        ("", "str"),
    ] {
        let menu = poe2_menu("갑옷", "일반", "룬숙련 탐욕스러운 사슬옷", props);
        link(
            &menu,
            POE2_MODS,
            &format!("https://poe2db.tw/kr/Body_Armours_{suffix}#ModifiersCalc"),
            None,
        );
    }
}

#[test]
fn poe2_missing_currency_does_not_link_a_shorter_name() {
    let menu = poe2_menu("화폐", "화폐", "완벽한 엑잘티드 오브", "");
    assert_eq!(labels(&menu), ["PoE2DB: 화폐"]);
    link(&menu, "PoE2DB: 화폐", "https://poe2db.tw/kr/Currency", None);
}

#[test]
fn poe2_other_classes_keep_localized_class_page() {
    let m = poe2_menu("화폐", "화폐", "알 수 없는 화폐", "");
    assert_eq!(
        m.entries,
        [exile_core::item_menu::MenuEntry {
            label: "PoE2DB: 화폐".into(),
            urls: vec!["https://poe2db.tw/kr/Currency".into()],
            clipboard_after: None,
        }]
    );
}

#[test]
fn poe2_essence_notes_show_tier_action_and_slot_effects() {
    use exile_core::item_menu::build_with_options;

    let lesser = poe2_menu("화폐", "화폐", "하위 육신의 에센스", "");
    assert_eq!(
        lesser.notes,
        [
            "에센스 등급: 하위",
            "마법 아이템을 희귀로 올리며 아래 속성 1개를 확정으로 붙입니다.",
            "방어구 또는 허리띠: 생명력 최대치 +(30—39)",
            "장신구: 생명력 최대치 +(20—29)",
        ]
    );
    assert!(!lesser.entries.is_empty());
    for (name, label) in [
        ("육신의 에센스", "에센스 등급: 일반"),
        ("상위 육신의 에센스", "에센스 등급: 상위"),
        ("완벽한 육신의 에센스", "에센스 등급: 완벽"),
        ("발작의 에센스", "특수 에센스"),
        ("균열의 에센스", "특수 에센스"),
        ("룬 합금", "합금"),
    ] {
        let notes = poe2_menu("화폐", "화폐", name, "").notes;
        assert_eq!(notes.first().map(String::as_str), Some(label), "{name}");
        assert!(notes.len() > 2, "{name}");
    }
    assert!(
        poe2_menu("화폐", "화폐", "완벽한 육신의 에센스", "").notes[1].starts_with("희귀 아이템의")
    );
    assert!(
        poe2_menu("화폐", "화폐", "알 수 없는 화폐", "")
            .notes
            .is_empty()
    );

    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\n하위 육신의 에센스\n--------\n";
    let item = parse(clip, &POE2).unwrap();
    let disabled = build_with_options(&item, clip, &POE2, false);
    assert!(disabled.notes.is_empty());
    assert_eq!(disabled.entries, lesser.entries);
}

#[test]
fn poe2_currency_links_its_wiki_page_without_the_game_description() {
    use exile_core::item_menu::build_with_options;

    let omen = poe2_menu("화폐", "화폐", "좌측 찬미의 징조", "");
    link(
        &omen,
        "위키(영문): 좌측 찬미의 징조",
        "https://www.poe2wiki.net/wiki/Omen_of_Sinistral_Exaltation",
        None,
    );
    // 팩에 예전 설명 파일이 남아 있어도 팩은 읽히고 설명은 보이지 않는다.
    assert!(omen.notes.is_empty(), "{:?}", omen.notes);
    let orb = poe2_menu("화폐", "화폐", "엑잘티드 오브", "");
    assert_eq!(labels(&orb), ["위키(영문): 엑잘티드 오브"]);
    assert!(orb.notes.is_empty());

    let essence = poe2_menu("화폐", "화폐", "하위 몸의 에센스", "");
    assert_eq!(essence.notes[0], "에센스 등급: 하위");
    assert_eq!(
        essence.notes[2],
        "방어구 또는 허리띠: 생명력 최대치 +(30—39)"
    );

    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\n좌측 찬미의 징조\n--------\n";
    let item = parse(clip, &POE2).unwrap();
    let disabled = build_with_options(&item, clip, &POE2, false);
    assert!(disabled.notes.is_empty());
    assert_eq!(disabled.entries, omen.entries);
}

#[test]
fn stash_notes_cannot_add_modifiers_to_the_item_menu() {
    let props = "{ 고유 속성 부여 }\n생명력 +10\n메모: 판매 중\n--------\nnOtE: 판매 중\n{ 고유 속성 부여 }\n생명력 +99";
    let menu = poe2_menu("장갑", "고유", "견본 장갑\n비단 장갑", props);
    assert_eq!(menu.mods.len(), 1);
    assert_eq!(menu.mods[0].lines, ["생명력 +10"]);
}

#[test]
fn poe2_unique_rolls_follow_each_range_in_copy_order() {
    let props = "{ 고유 속성 부여 }\n냉기 피해 4(4-8)~12(6-12) 추가\n\
저항 -6(-8--5)%\n{ Unique Modifier }\n+0.85(0.70-1.00) seconds\n--------\nOutside 2(1-3)";
    let m = menu_in(&POE2, "장갑", "고유", "견본 장갑\n비단 장갑", props);
    assert_eq!(m.mods.len(), 2);
    assert_eq!(
        m.mods[0].lines,
        [
            "냉기 피해 4~12 추가",
            "4 (4~8), 범위 내 위치 0%",
            "12 (6~12), 범위 내 위치 100%",
            "저항 -6%",
            "-6 (-8~-5), 범위 내 위치 67%",
        ]
    );
    assert_eq!(
        m.mods[1].lines,
        ["+0.85 seconds", "+0.85 (0.70~1.00), 범위 내 위치 50%",]
    );
}

#[test]
fn unique_rolls_do_not_grade_missing_fixed_or_invalid_ranges() {
    let props = "{ Unique Modifier }\nFixed 4(4-4), reversed 7(9-5), outside 2(5-8)\n\
Plain +20 (augmented); partial 3(2-), spaced 5 (4-6)\n\
Text 1,050(1,000-1,100) and malformed 1,50(0-100)";
    let m = menu_in(&POE2, "장갑", "고유", "견본 장갑\n비단 장갑", props);
    assert_eq!(
        m.mods[0].lines,
        [
            "Fixed 4(4-4), reversed 7(9-5), outside 2(5-8)",
            "Plain +20 (augmented); partial 3(2-), spaced 5 (4-6)",
            "Text 1,050 and malformed 1,50(0-100)",
            "1,050 (1,000~1,100), 범위 내 위치 50%",
        ]
    );
}

#[test]
fn unique_rolls_distinguish_a_damage_separator_from_a_negative_sign() {
    let props = "{ Unique Modifier }\nAdds 6(3–7)-11(10~14) cold damage\nUnrecognised 1e2(0-9), 4.5.6(0-9), 5(3(1-5)-9)";
    let m = menu_in(&POE2, "장갑", "고유", "견본 장갑\n비단 장갑", props);
    assert_eq!(
        m.mods[0].lines,
        [
            "Adds 6-11 cold damage",
            "6 (3~7), 범위 내 위치 75%",
            "11 (10~14), 범위 내 위치 25%",
            "Unrecognised 1e2(0-9), 4.5.6(0-9), 5(3(1-5)-9)",
        ]
    );
}

#[test]
fn unique_roll_positions_round_copied_decimals_without_binary_float_error() {
    let p = "{ Unique Modifier }\nTime 2.01(2.00-2.08) seconds";
    let m = menu_in(&POE2, "장갑", "고유", "견본 장갑\n비단 장갑", p);
    assert_eq!(
        m.mods[0].lines,
        ["Time 2.01 seconds", "2.01 (2.00~2.08), 범위 내 위치 13%"]
    );
}

#[test]
fn unique_roll_positions_are_limited_to_poe2_unique_rarity() {
    let props = "{ Unique Modifier }\nAdds 4(3-6) to 8(7-9) Damage";
    let mut unknown = POE2.clone();
    unknown
        .names
        .client_strings
        .remove("ItemDisplayStringUnique");
    for (pack, rarity) in [
        (&*POE2, "희귀"),
        (&*PACK, "고유"),
        (&*PACK, "희귀"),
        (&unknown, "고유"),
    ] {
        let m = menu_in(pack, "장갑", rarity, "견본 장갑\n비단 장갑", props);
        assert_eq!(m.mods[0].lines, ["Adds 4 to 8 Damage"]);
    }
}
