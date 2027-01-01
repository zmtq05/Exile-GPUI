//! Link menu for a parsed item. URL paths use English pack data.

use std::fmt::Write;
use std::sync::LazyLock;

use percent_encoding::utf8_percent_encode;
use regex::Regex;

use crate::datapack::{BaseEntry, DataPack};
use crate::game::Game;
use crate::item_info::{self, ItemMod, StatLine};
pub use crate::item_text::POE2_AUGMENT_CLASS;
use crate::item_text::{ItemText, Rarity, is_poe2_augment_class};
use crate::url_encoding::ENCODE_SET;

/// `_classes` in Exile-UI 16503's PoE1 base database (not all game item classes).
pub const EQUIPMENT_CLASSES: [&str; 39] = [
    "Amulets",
    "Talismans",
    "One Hand Axes",
    "Two Hand Axes",
    "Belts",
    "Body Armours",
    "Boots",
    "Bows",
    "Claws",
    "Daggers",
    "Rune Daggers",
    "Life Flasks",
    "Mana Flasks",
    "Hybrid Flasks",
    "Utility Flasks",
    "Gloves",
    "Grafts",
    "Helmets",
    "Jewels",
    "Abyss Jewels",
    "Cluster Jewels",
    "Charm Jewels",
    "One Hand Maces",
    "Sceptres",
    "Two Hand Maces",
    "Quivers",
    "Rings",
    "Shields",
    "Staves",
    "Warstaves",
    "One Hand Swords",
    "Thrusting One Hand Swords",
    "Two Hand Swords",
    "Tinctures",
    "Wands",
    "Heist Gear",
    "Heist Tools",
    "Heist Cloaks",
    "Heist Brooches",
];

/// PoE2 장비 종류(`ItemClasses` 영어 이름)와 PoE2DB 속성 부여 페이지가 방어 속성별로 나뉘는지 여부.
/// Exile-UI `vars.omnikey.poedb`를 따르되, 1.0에서 나뉜 방패 종류를 PoE2DB 이름으로 넣었다.
pub const POE2_EQUIPMENT_CLASSES: [(&str, bool); 35] = [
    ("Claws", false),
    ("Daggers", false),
    ("Wands", false),
    ("One Hand Swords", false),
    ("One Hand Axes", false),
    ("One Hand Maces", false),
    ("Sceptres", false),
    ("Spears", false),
    ("Flails", false),
    ("Bows", false),
    ("Staves", false),
    ("Two Hand Swords", false),
    ("Two Hand Axes", false),
    ("Two Hand Maces", false),
    ("Quarterstaves", false),
    ("Crossbows", false),
    ("Traps", false),
    ("Talismans", false),
    ("Amulets", false),
    ("Rings", false),
    ("Belts", false),
    ("Gloves", true),
    ("Boots", true),
    ("Body Armours", true),
    ("Helmets", true),
    ("Quivers", false),
    ("Foci", false),
    ("Tower Shields", false),
    ("Targes", false),
    ("Crest Shields", false),
    ("Bucklers", false),
    ("Jewels", false),
    ("Life Flasks", false),
    ("Mana Flasks", false),
    ("Charms", false),
];

pub fn poe2_equipment_class(class_en: &str) -> Option<(&'static str, bool)> {
    POE2_EQUIPMENT_CLASSES
        .iter()
        .copied()
        .find(|(name, _)| class_en.eq_ignore_ascii_case(name))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemMenu {
    /// 무기 DPS·방어 수치 같은 아이템 정보 요약.
    pub stats: Vec<StatLine>,
    /// 고급 복사 글의 속성 부여(티어 색 표시용).
    pub mods: Vec<ItemMod>,
    pub entries: Vec<MenuEntry>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: String,
    pub urls: Vec<String>,
    /// Copy only after opening the URLs successfully.
    pub clipboard_after: Option<String>,
}

impl ItemMenu {
    fn add(&mut self, label: impl Into<String>, url: impl Into<String>, level: Option<u32>) {
        self.entries.push(MenuEntry {
            label: label.into(),
            urls: vec![url.into()],
            clipboard_after: level.map(|n| n.to_string()),
        });
    }

    /// `target`은 영어 위키 문서 이름, `name`은 메뉴에 보일 카카오 이름이다.
    fn wiki(
        &mut self,
        target: &str,
        name: &str,
        base: Option<&str>,
        class: Option<&str>,
        runic_label: bool,
    ) {
        let label = if runic_label {
            format!("{WIKI}룬 {name}")
        } else {
            format!("{WIKI}{name}")
        };
        self.add(label, wiki_url(target, base, class), None);
    }
}

/// 위키 항목의 앞머리. 위키 문서는 영어판이라 그 점을 함께 적는다.
const WIKI: &str = "위키(영문): ";

/// PoE1 위키 종류 문서의 카카오 이름. 데이터 팩의 아이템 종류 이름을 먼저 쓰고, 아이템 종류가
/// 아닌 묶음은 poedb.tw/kr의 아이템 이름(`대형 스킬 군 주얼`, `연마의 기폭제` 등)에서 확인한
/// 낱말을 쓴다. 둘 다 없으면 영어 문서 이름을 그대로 보인다.
fn poe1_class_name<'a>(pack: &'a DataPack, target: &'a str) -> &'a str {
    let class = match target {
        "Cluster Jewels" => return "스킬 군 주얼",
        // PoE1은 탈리스만(목걸이)과 동물 부적(주얼)이 둘 다 `부적`이라 종류를 덧붙여 나눈다.
        "Talismans" => return "부적 (목걸이)",
        "Charm Jewels" => return "부적 (주얼)",
        "Essence" => return "에센스",
        "Scarab" => return "갑충석",
        "Catalyst" => return "기폭제",
        "Oil" => return "성유",
        "Memory" => return "기억",
        "Corpse item" => "Corpses",
        other => other,
    };
    pack.names
        .item_classes
        .values()
        .find(|entry| entry.en.eq_ignore_ascii_case(class) && !entry.ko.trim().is_empty())
        .map_or(target, |entry| entry.ko.trim())
}

fn find_ci(text: &str, needle: &str) -> Option<usize> {
    text.as_bytes()
        .windows(needle.len())
        .position(|s| s.eq_ignore_ascii_case(needle.as_bytes()))
}
fn contains_ci(text: &str, needle: &str) -> bool {
    find_ci(text, needle).is_some()
}

fn push_replaced_ci(out: &mut String, mut text: &str, needle: &str, replacement: &str) {
    while let Some(pos) = find_ci(text, needle) {
        out.push_str(&text[..pos]);
        out.push_str(replacement);
        text = &text[pos + needle.len()..];
    }
    out.push_str(text);
}

fn push_url_component(url: &mut String, value: &str) {
    for (index, part) in value.split(' ').enumerate() {
        if index != 0 {
            url.push('_');
        }
        url.extend(utf8_percent_encode(part, ENCODE_SET));
    }
}

pub fn wiki_url(target: &str, base_en: Option<&str>, class_en: Option<&str>) -> String {
    const WIKI: &str = "https://www.poewiki.net/wiki/";
    let mut url = String::with_capacity(WIKI.len() + target.len() + 20);
    url.push_str(WIKI);
    if let Some(class) = class_en.filter(|c| contains_ci(c, "heist ")) {
        url.push_str("Rogue's_equipment#");
        let mut fragment = String::with_capacity(class.len());
        push_replaced_ci(&mut fragment, class, "heist ", "");
        push_url_component(&mut url, &fragment);
    } else if target.eq_ignore_ascii_case("body armours")
        || target.eq_ignore_ascii_case("body_armours")
    {
        url.push_str("Body_armour");
    } else {
        if base_en.is_some_and(|b| contains_ci(b, "Runic ")) {
            url.push_str("Runic_base_type#");
        }
        let mut name = String::with_capacity(target.len());
        push_replaced_ci(&mut name, target, "Jewels", "jewel");
        push_url_component(&mut url, &name);
    }
    url
}

fn cluster_size(base: &str) -> &'static str {
    if contains_ci(base, "small") {
        "Small"
    } else if contains_ci(base, "medium") {
        "Medium"
    } else {
        "Large"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoedbPage {
    Modifiers,
    VaalImplicits,
    AllClusters,
}

pub fn poedb_url(class_en: &str, base: Option<&BaseEntry>, page: PoedbPage) -> String {
    const ROOT: &str = "https://poedb.tw/kr/";
    let name = base.map_or("", |b| b.en.as_str());
    let mut url = String::with_capacity(ROOT.len() + class_en.len().max(name.len()) + 35);
    url.push_str(ROOT);
    if page == PoedbPage::AllClusters || contains_ci(name, "Cluster Jewel") {
        if page != PoedbPage::AllClusters {
            url.push_str(cluster_size(name));
            url.push('_');
        }
        url.push_str("Cluster_Jewel");
    } else if name.contains("Runic ")
        && ["Helmets", "Gloves", "Boots"]
            .iter()
            .any(|c| class_en.eq_ignore_ascii_case(c))
    {
        url.push_str(if class_en.eq_ignore_ascii_case("boots") {
            "Runic_Sabatons"
        } else if class_en.eq_ignore_ascii_case("helmets") {
            "Runic_Crown"
        } else {
            "Runic_Gauntlets"
        });
    } else {
        let use_base = [
            "Unset Ring",
            "Iron Flask",
            "Bone Ring",
            "Convoking Wand",
            "Bone Spirit Shield",
            "Silver Flask",
        ]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
            || requires_base_page(class_en);
        let mut path = String::from(if use_base { name } else { class_en });
        if !use_base && let Some(b) = base {
            if b.armour {
                path.push_str("_str");
            }
            if b.evasion {
                path.push_str("_dex");
            }
            if b.energy_shield {
                path.push_str("_int");
            }
        }
        push_url_component(&mut url, &path);
    }
    let anchor = if page == PoedbPage::VaalImplicits {
        "#VaalOrbCorruptedImplicit"
    } else if contains_ci(&url[ROOT.len()..], "cluster_jewel") {
        "#EnchantmentModifiers"
    } else {
        "#ModifiersCalc"
    };
    url.push_str(anchor);
    url
}

fn requires_base_page(class: &str) -> bool {
    contains_ci(class, "jewels") || contains_ci(class, "heist")
}

fn menu_class<'a>(class: &'a str, base: Option<&str>) -> &'a str {
    match base {
        Some(b) if class.eq_ignore_ascii_case("Jewels") && contains_ci(b, "Cluster Jewel") => {
            "Cluster Jewels"
        }
        Some(b) if class.eq_ignore_ascii_case("Amulets") && b.ends_with(" Talisman") => "Talismans",
        Some("Lupine Charm" | "Corvine Charm" | "Ursine Charm")
            if class.eq_ignore_ascii_case("Charms") =>
        {
            "Charm Jewels"
        }
        _ => class,
    }
}

fn map_like(base: &str) -> bool {
    !["Doryani", "Maple"].iter().any(|s| base.contains(s))
        && [
            "Map",
            "Chart",
            "Invitation",
            "Blueprint:",
            "Contract:",
            "Expedition Logbook",
        ]
        .iter()
        .any(|s| base.contains(s))
}

fn special_class(name: &str) -> Option<&'static str> {
    [
        ("Essence of", "Essence"),
        ("Scarab", "Scarab"),
        ("Catalyst", "Catalyst"),
        (" Oil", "Oil"),
        ("Memory of ", "Memory"),
    ]
    .into_iter()
    .find_map(|(needle, class)| name.contains(needle).then_some(class))
}

/// PoE2 위키 문서 이름. 종류 이름 그대로인 문서가 없는 종류만 바꾼다.
fn poe2_wiki_class_page(class_en: &str) -> &str {
    match class_en {
        "Body Armours" => "Body armour",
        "Tower Shields" | "Targes" | "Crest Shields" => "Shield",
        "Life Flasks" => "Life flask",
        "Mana Flasks" => "Mana flask",
        "Jewels" => "Jewel",
        "One Hand Swords" | "Two Hand Swords" => "Sword",
        "One Hand Axes" | "Two Hand Axes" => "Axe",
        _ => class_en,
    }
}

fn poe2_wiki_url(page: &str) -> String {
    let mut url = String::from("https://www.poe2wiki.net/wiki/");
    push_url_component(&mut url, page);
    url
}

fn poe2_augment(name_en: Option<&str>, name_ko: &str) -> Option<(&'static str, &'static str)> {
    let soul_core = ("영혼핵", "Soul core");
    let idol = ("우상", "Idol");
    let rune = ("룬", "Rune");
    if let Some(name) = name_en {
        let mut words = name.split_whitespace().peekable();
        while let Some(word) = words.next() {
            if word.eq_ignore_ascii_case("Soul")
                && words
                    .peek()
                    .is_some_and(|next| next.eq_ignore_ascii_case("Core"))
            {
                return Some(soul_core);
            }
            if word.eq_ignore_ascii_case("Idol") {
                return Some(idol);
            }
            if word.eq_ignore_ascii_case("Rune") {
                return Some(rune);
            }
        }
        return None;
    }
    let mut words = name_ko.split_whitespace().rev();
    match words.next()? {
        "영혼핵" => Some(soul_core),
        "핵" if words.next() == Some("영혼") => Some(soul_core),
        "우상" => Some(idol),
        "룬" => Some(rune),
        _ => None,
    }
}

/// `poe2db.tw/kr`의 장비 페이지. 방어 속성으로 나뉘는 종류는 베이스를 알아야 한다.
fn poe2db_class_page(class_en: &str, split: bool, base: Option<&BaseEntry>) -> Option<String> {
    let mut path = match (class_en, base) {
        ("Jewels", Some(b)) => b.en.clone(),
        ("Crossbows", Some(b)) if b.en == "Trarthan Cannon" => b.en.clone(),
        _ => class_en.to_owned(),
    };
    if split {
        let base = base?;
        for (flag, suffix) in [
            (base.armour, "_str"),
            (base.evasion, "_dex"),
            (base.energy_shield, "_int"),
        ] {
            if flag {
                path.push_str(suffix);
            }
        }
    }
    let mut url = String::from("https://poe2db.tw/kr/");
    push_url_component(&mut url, &path);
    Some(url)
}

fn build_poe2(item: &ItemText, pack: &DataPack, stats: Option<&item_info::ItemStats>) -> ItemMenu {
    let mut menu = ItemMenu::default();
    let Some(class) = pack
        .names
        .item_classes
        .get(&item.class)
        .filter(|class| !class.en.is_empty())
    else {
        return menu;
    };
    let base_by_name = |ko: &str| pack.base_in_class(ko, &item.class);
    let base = item.base.as_deref().and_then(base_by_name);
    // 이름과 아이템 종류가 같아 팩에 방어 조합 하나만 남는 갑옷이다.
    let variant = base
        .filter(|base| {
            matches!(
                base.en.as_str(),
                "Runemastered Grasping Mail"
                    | "Runeforged Grasping Mail"
                    | "Runeforged Sacrificial Regalia"
            )
        })
        .zip(stats)
        .filter(|(_, stats)| {
            stats.armour.is_some() || stats.evasion.is_some() || stats.energy_shield.is_some()
        })
        .map(|(base, stats)| BaseEntry {
            armour: stats.armour.is_some(),
            evasion: stats.evasion.is_some(),
            energy_shield: stats.energy_shield.is_some(),
            ..base.clone()
        });
    let base = variant.as_ref().or(base);
    let base_en = base.map(|b| b.en.as_str());
    let unique = item.rarity.as_ref().map(|rarity| *rarity == Rarity::Unique);
    let identified = item.unidentified == Some(false);
    let name = match unique {
        Some(true) => pack.unique_en(&item.name),
        None => None,
        Some(false) if item.base.as_deref() == Some(&item.name) => base_en,
        Some(false) => base_by_name(&item.name).map(|b| b.en.as_str()),
    };
    let augment = is_poe2_augment_class(&class.en);
    if (unique == Some(false) || identified)
        && (item.base.is_some()
            || !matches!(
                item.rarity,
                Some(Rarity::Magic | Rarity::Rare | Rarity::Currency)
            )
            || (item.rarity == Some(Rarity::Currency) && !augment))
        && let Some(target) = if unique == Some(false) && item.base.is_some() {
            base_en
        } else {
            name
        }
    {
        let name = if unique == Some(false) {
            item.base.as_deref().unwrap_or(&item.name)
        } else {
            &item.name
        };
        menu.add(format!("{WIKI}{name}"), poe2_wiki_url(target), None);
    }

    let equipment = poe2_equipment_class(&class.en);
    if unique == Some(false) {
        if let Some((class_en, split)) = equipment {
            menu.add(
                format!("{WIKI}{}", class.ko),
                poe2_wiki_url(poe2_wiki_class_page(class_en)),
                None,
            );
            if let Some(mut url) = poe2db_class_page(class_en, split, base) {
                url.push_str("#ModifiersCalc");
                menu.add("PoE2DB: 속성 부여", url, item.item_level);
            }
            if identified && base.is_some() {
                menu.add(
                    "Craft of Exile",
                    "https://www.craftofexile.com/?game=poe2",
                    None,
                );
            }
        } else if augment && let Some((label, page)) = poe2_augment(base_en.or(name), &item.name) {
            menu.add(format!("{WIKI}{label}"), poe2_wiki_url(page), None);
        }
    } else if unique == Some(true)
        && let Some((class_en, true)) = equipment
        && let Some(b) = base.filter(|b| b.armour || b.evasion || b.energy_shield)
        && let Some(mut url) = poe2db_class_page(class_en, true, Some(b))
    {
        // PoE2DB 한국어 페이지의 바알 오브 타락 인챈트 절.
        url.push('#');
        url.extend(utf8_percent_encode("바알오브타락인챈트", ENCODE_SET));
        menu.add("PoE2DB: 바알 타락 인챈트", url, item.item_level);
    }
    if menu.entries.is_empty() {
        // PoE2DB에는 베이스 색인에 없는 종류에도 종류 페이지가 있다.
        let mut url = String::from("https://poe2db.tw/kr/");
        push_url_component(&mut url, &class.en);
        menu.add(format!("PoE2DB: {}", class.ko), url, None);
    }
    menu
}

pub fn build(item: &ItemText, clip: &str, pack: &DataPack) -> ItemMenu {
    build_with_options(item, clip, pack, true)
}

pub fn build_with_options(
    item: &ItemText,
    clip: &str,
    pack: &DataPack,
    essence_tooltip: bool,
) -> ItemMenu {
    let clip = &*crate::item_text::without_stash_notes(clip);
    let stats = item_info::parse(clip, pack);
    ItemMenu {
        stats: stats
            .as_ref()
            .map(|stats| item_info::lines(stats, item.item_level))
            .unwrap_or_default(),
        mods: item_info::mods(
            clip,
            pack.meta.game == Game::Poe2 && item.rarity == Some(Rarity::Unique),
        ),
        notes: if essence_tooltip {
            crate::essence::notes(item, pack)
        } else {
            Vec::new()
        },
        ..build_links(item, clip, stats.as_ref(), pack)
    }
}

fn ultimatum_field<'a>(clip: &'a str, ko: &str, en: &str) -> Option<&'a str> {
    clip.lines().find_map(|line| {
        let (label, value) = line.split_once(':')?;
        (label == ko || label.eq_ignore_ascii_case(en)).then(|| value.trim())
    })
}

fn ultimatum_target<'a>(pack: &'a DataPack, name: &str) -> Option<&'a str> {
    let target = pack
        .base_by_ko(name)
        .map(|b| b.en.as_str())
        .or_else(|| pack.unique_en(name));
    if target.is_some() || name.is_empty() || !name.is_ascii() {
        return target;
    }
    pack.items
        .bases
        .values()
        .map(|b| b.en.as_str())
        .chain(pack.items.uniques.iter().map(|u| u.en.as_str()))
        .find(|en| en.eq_ignore_ascii_case(name))
}

fn ultimatum_items(pack: &DataPack, sacrifice: &str, reward: &str) -> Option<MenuEntry> {
    static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+x\d+개?$").unwrap());
    if reward.contains("소모되는 화폐") || contains_ci(reward, "sacrificed currency") {
        return None;
    }
    let mut names = Vec::new();
    let mut urls = Vec::new();
    let specific = !reward.contains("소모되는") && !contains_ci(reward, "sacrificed");
    for value in std::iter::once(sacrifice).chain(specific.then_some(reward)) {
        let name = COUNT.find(value).map_or(value, |m| &value[..m.start()]);
        if let Some(target) = ultimatum_target(pack, name) {
            let url = wiki_url(target, None, None);
            if !urls.contains(&url) {
                names.push(name);
                urls.push(url);
            }
        }
    }
    (!urls.is_empty()).then(|| MenuEntry {
        label: format!("{WIKI}{}", names.join(" / ")),
        urls,
        clipboard_after: None,
    })
}

fn build_links(
    item: &ItemText,
    clip: &str,
    stats: Option<&item_info::ItemStats>,
    pack: &DataPack,
) -> ItemMenu {
    if pack.meta.game == Game::Poe2 {
        return build_poe2(item, pack, stats);
    }
    let mut menu = ItemMenu::default();
    let base_by_name = |ko: &str| pack.base_in_class(ko, &item.class);
    let base = item.base.as_deref().and_then(base_by_name);
    // 방어 조합이 다른 세 종류의 이름이 같아 데이터팩에는 하나만 남는다. 복사한 수치로 가른다.
    let two_toned = base
        .filter(|b| b.en == "Two-Toned Boots")
        .zip(stats)
        .map(|(b, stats)| BaseEntry {
            armour: stats.armour.is_some(),
            evasion: stats.evasion.is_some(),
            energy_shield: stats.energy_shield.is_some(),
            ..b.clone()
        });
    let base = two_toned.as_ref().or(base);
    let base_en = base.map(|b| b.en.as_str());
    let class = pack
        .names
        .item_classes
        .get(&item.class)
        .map(|c| menu_class(&c.en, base_en))
        .filter(|c| !c.is_empty());
    if let Some(target) = base_en.filter(|b| b.eq_ignore_ascii_case("Inscribed Ultimatum"))
        && let Some(sacrifice) = ultimatum_field(clip, "필요한 대가", "Requires Sacrifice")
    {
        menu.wiki(
            target,
            item.base.as_deref().unwrap_or(&item.name),
            base_en,
            class,
            false,
        );
        let reward = item
            .map_reward
            .as_deref()
            .or_else(|| ultimatum_field(clip, "보상", "Reward"))
            .unwrap_or_default();
        menu.entries
            .extend(ultimatum_items(pack, sacrifice, reward));
        return menu;
    }
    if base_en.is_some_and(map_like)
        && let Some(reward) = &item.map_reward
    {
        if let Some(reward_en) = pack
            .base_by_ko(reward)
            .map(|b| b.en.as_str())
            .or_else(|| pack.unique_en(reward))
        {
            menu.wiki(reward_en, reward, base_en, class, false);
        }
        return menu;
    }
    let unique = item.rarity.as_ref().map(|rarity| *rarity == Rarity::Unique);
    let equipment = class.and_then(|class| {
        EQUIPMENT_CLASSES
            .iter()
            .copied()
            .find(|c| c.eq_ignore_ascii_case(class))
    });
    let armour_base = base_en.filter(|_| {
        unique == Some(false) && matches!(equipment, Some("Helmets" | "Gloves" | "Boots"))
    });
    let identified = item.unidentified == Some(false);
    // 변이 고유(`삿된 …`)는 원래 고유의 위키 문서를 열고 그 이름을 보인다.
    let unique_name = pack
        .names
        .client_strings
        .get("MutatedUniqueName")
        .and_then(|entry| entry.ko.split_once("{0}"))
        .and_then(|(prefix, _)| item.name.strip_prefix(prefix))
        .unwrap_or(&item.name);
    let name = match unique {
        Some(true) => pack.unique_en(unique_name),
        None => None,
        Some(false) if item.base.as_deref() == Some(&item.name) => base_en,
        Some(false) => base_by_name(&item.name).map(|b| b.en.as_str()),
    };
    let english_name = name.unwrap_or("");
    if (unique == Some(false) || identified)
        && (item.base.is_some()
            || english_name.contains("Splinter")
            || !matches!(
                item.rarity,
                Some(Rarity::Magic | Rarity::Rare | Rarity::Currency)
            ))
        && let Some(target) = if unique == Some(false) && item.base.is_some() {
            base_en
        } else {
            name
        }
    {
        let name = if unique == Some(false) {
            item.base.as_deref().unwrap_or(&item.name)
        } else {
            unique_name
        };
        menu.wiki(target, name, armour_base, equipment, false);
    }

    let mut wiki_class = None;
    if unique == Some(false)
        && let Some(class) = class
    {
        let special = special_class(english_name);
        wiki_class = equipment.or_else(|| {
            special.or_else(|| {
                if class.eq_ignore_ascii_case("Corpses") {
                    Some("Corpse item")
                } else {
                    (!contains_ci(class, "currency")).then_some(class)
                }
            })
        });
        if let Some(target) = wiki_class {
            menu.wiki(
                target,
                poe1_class_name(pack, target),
                armour_base,
                equipment,
                armour_base.is_some_and(|b| contains_ci(b, "Runic ")),
            );
            if !target.eq_ignore_ascii_case("Cluster Jewels")
                && equipment.is_some()
                && (base.is_some() || !requires_base_page(class))
            {
                menu.add(
                    "PoEDB: 속성 부여",
                    poedb_url(class, base, PoedbPage::Modifiers),
                    item.item_level,
                );
            }
            if identified
                && equipment.is_some()
                && !matches!(special, Some("Essence" | "Scarab" | "Catalyst" | "Oil"))
            {
                menu.add(
                    "Craft of Exile",
                    "https://www.craftofexile.com/?game=poe1",
                    None,
                );
            }
        }
    } else if unique == Some(true)
        && let (Some(class), Some(b)) = (class, base)
        && (b.armour
            || b.evasion
            || b.energy_shield
            // 룬 방어구는 수호만 있어 세 방어 속성이 모두 꺼져 있다.
            || (matches!(equipment, Some("Helmets" | "Gloves" | "Boots"))
                && b.en.starts_with("Runic ")))
    {
        menu.add(
            "PoEDB: 바알 속성 부여",
            poedb_url(class, base, PoedbPage::VaalImplicits),
            item.item_level,
        );
    }
    if contains_ci(english_name, "to the goddess") {
        menu.add("poelab.com", "https://www.poelab.com/", None);
    }
    if wiki_class.is_some_and(|c| c.eq_ignore_ascii_case("oil")) {
        menu.add("raelys' blight-helper", "https://blight.raelys.com/", None);
    }
    if let Some(class) = wiki_class.filter(|c| c.eq_ignore_ascii_case("Cluster Jewels")) {
        menu.add(
            "PoEDB: 스킬 군 주얼 전체",
            poedb_url(class, base, PoedbPage::AllClusters),
            item.item_level,
        );
        if let Some(b) = base {
            let size = cluster_size(&b.en);
            let name = Some(b.ko.trim())
                .filter(|ko| !ko.is_empty())
                .unwrap_or(&b.en);
            menu.add(
                format!("PoEDB: {name}"),
                poedb_url(class, base, PoedbPage::Modifiers),
                item.item_level,
            );
            if size == "Large" {
                menu.add("군 주얼 계산기", "https://clusters.poetools.dev/", None);
            }
        }
    }
    if identified
        && base_en.is_some_and(|b| b.eq_ignore_ascii_case("Timeless Jewel"))
        && let Some(l) = item
            .unique_modifier
            .then(|| parse_legion(clip))
            .flatten()
            .or_else(|| clip.lines().find_map(ordinary_legion))
    {
        let mut url = String::with_capacity(105);
        write!(
            url,
            "https://vilsol.github.io/timeless-jewels/tree?jewel={}&conqueror={}&seed={}&mode=seed",
            l.jewel, l.conqueror, l.seed
        )
        .unwrap();
        menu.add("무궁한 주얼 계산기", url, None);
    }
    if identified && item.sockets != 0 {
        menu.add("색채 계산기", "https://siveran.github.io/calc.html", None);
    }
    menu
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Legion {
    pub jewel: u8,
    pub conqueror: &'static str,
    pub seed: u32,
}

const LEADERS: [(&str, &str, u8); 15] = [
    ("아후아나", "Ahuana", 1),
    ("도리아니", "Doryani", 1),
    ("지바콰", "Xibaqua", 1),
    ("아코야", "Akoya", 2),
    ("카옴", "Kaom", 2),
    ("라키아타", "Rakiata", 2),
    ("아세나스", "Asenath", 3),
    ("발바라", "Balbala", 3),
    ("나시마", "Nasima", 3),
    ("아배리우스", "Avarius", 4),
    ("도미누스", "Dominus", 4),
    ("막사리우스", "Maxarius", 4),
    ("카디로", "Cadiro", 5),
    ("카스피로", "Caspiro", 5),
    ("빅타리오", "Victario", 5),
];

// 일반 복사에는 고유 속성 표시가 없어 군단별 문장 전체를 확인한다.
fn ordinary_legion(line: &str) -> Option<Legion> {
    LEADERS.iter().find_map(|&(ko, conqueror, jewel)| {
        let (prefix, before, after) = match jewel {
            1 => ("", "의 이름으로 희생된 ", "명의 피로 적셔짐"),
            2 => ("", " 휘하 전사 ", "명에게 지휘권 행사"),
            3 => ("", "의 아카라에 속한 데카라 ", "명의 봉사 상징"),
            4 => (
                "고위 템플러 ",
                "가 개종시킨 새로운 신도 ",
                "명을 찬미하기 위해 조각됨",
            ),
            5 => ("", "를 기념하기 위해 제작한 주화 ", "개"),
            _ => return None,
        };
        let digits = line
            .strip_prefix(prefix)?
            .strip_prefix(ko)?
            .strip_prefix(before)?
            .strip_suffix(after)?;
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Legion {
            jewel,
            conqueror,
            seed: digits.parse().ok()?,
        })
    })
}

pub fn parse_legion(clip: &str) -> Option<Legion> {
    for line in clip.lines() {
        let Some(&(_, conqueror, jewel)) = line
            .match_indices('(')
            .find_map(|(pos, _)| LEADERS.iter().find(|(ko, _, _)| line[..pos].ends_with(ko)))
        else {
            continue;
        };
        let Some(seed) = line
            .split(|c: char| !c.is_ascii_digit())
            .find(|s| !s.is_empty())
            .and_then(|digits| digits.parse().ok())
        else {
            continue;
        };
        return Some(Legion {
            jewel,
            conqueror,
            seed,
        });
    }
    None
}
