use std::borrow::Cow;

use crate::datapack::{DataPack, GemKind};
use crate::game::Game;
use crate::ids::{GemId, ItemClassId};
use crate::pob::gems;

/// PoE2 룬·영혼핵·우상의 `ItemClasses` 영어 이름.
pub const POE2_AUGMENT_CLASS: &str = "Augment";

pub fn is_poe2_augment_class(class_en: &str) -> bool {
    class_en.eq_ignore_ascii_case(POE2_AUGMENT_CLASS)
}

pub const CUT_GEM_CLASSES: [(&str, bool); 2] =
    [("Active Skill Gem", false), ("Support Skill Gem", true)];
pub const POE2_UNCUT_CLASSES: [(&str, GemKind); 3] = [
    ("UncutSkillGemStackable", GemKind::Skill),
    ("UncutSupportGemStackable", GemKind::Support),
    ("UncutReservationGemStackable", GemKind::Spirit),
];

pub fn poe2_uncut_kind(class: &str) -> Option<GemKind> {
    POE2_UNCUT_CLASSES
        .into_iter()
        .find_map(|(id, kind)| (class == id).then_some(kind))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GemItem {
    Cut(Option<GemId>),
    Uncut { kind: GemKind, level: Option<u32> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Currency,
    Gem,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemText {
    pub class: ItemClassId,
    /// 팩에 희귀도 값 라벨이 모자라 판정할 수 없으면 `None`. `Rarity::Other`는 모든 라벨과 다른 값이다.
    pub rarity: Option<Rarity>,
    pub name: String,
    pub gem: Option<GemItem>,
    pub base: Option<String>,
    /// 팩에 미확인 라벨이 없으면 `None`(확인 여부를 알 수 없다).
    pub unidentified: Option<bool>,
    pub required_level: Option<u32>,
    pub item_level: Option<u32>,
    pub sockets: u8,
    pub map_reward: Option<String>,
    pub unique_modifier: bool,
}

impl ItemText {
    pub(crate) fn is_unique(&self) -> Option<bool> {
        self.rarity.as_ref().map(|rarity| *rarity == Rarity::Unique)
    }

    pub(crate) fn is_identified(&self) -> bool {
        self.unidentified == Some(false)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotParsed {
    /// 종류·희귀도 머리줄이 없다. 아이템 글이 아니다.
    NotItem,
    /// 아이템 머리줄은 있지만 종류가 팩에 없거나 이름 줄이 없다. 메뉴 항목을 만들 수 없다.
    Unresolved,
}

/// 요구치가 모자란 아이템은 희귀도 줄 다음에 이 안내 줄과 구분선이 끼고, 이름은 다음 칸에 온다.
const UNUSABLE_BANNERS: [&str; 2] = [
    "아이템 착용 불가. 아이템 효과 미적용",
    "You cannot use this item. Its stats will be ignored",
];

/// 착용 불가 안내 줄과 그 뒤 구분선을 지워 이름·베이스가 머리 칸에 오게 한다.
pub fn without_unusable_banner(clip: &str) -> Cow<'_, str> {
    let mut lines = clip.lines();
    let head: Vec<&str> = lines
        .by_ref()
        .take_while(|&line| line != "--------")
        .collect();
    match head.split_last() {
        Some((last, rest)) if UNUSABLE_BANNERS.contains(&last.trim()) => {
            let mut out = rest.join("\n");
            for line in lines {
                out.push('\n');
                out.push_str(line);
            }
            Cow::Owned(out)
        }
        _ => Cow::Borrowed(clip),
    }
}

pub(crate) fn starts_with_ignore_ascii_case(line: &str, prefix: &str) -> bool {
    line.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// PoE2는 미확인 표시 뒤에 등급을 붙이기도 한다.
pub(crate) fn is_unidentified(line: &str, label: &str) -> bool {
    let status = line
        .strip_suffix(')')
        .and_then(|s| s.split_once(" ("))
        .filter(|(_, tier)| !tier.is_empty() && !tier.contains(['(', ')']))
        .map_or(line, |(status, _)| status);
    status == label || status.eq_ignore_ascii_case("unidentified")
}

pub(crate) fn is_item_status(line: &str) -> bool {
    is_unidentified(line, "미확인")
        || matches!(line, "타락" | "복제됨" | "분열됨")
        || line.eq_ignore_ascii_case("corrupted")
        || line.eq_ignore_ascii_case("mirrored")
        || line.eq_ignore_ascii_case("split")
}

fn is_stash_note(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("메모:") || starts_with_ignore_ascii_case(line, "Note:")
}

pub(crate) fn without_stash_notes(clip: &str) -> Cow<'_, str> {
    if !clip.lines().any(is_stash_note) {
        return Cow::Borrowed(clip);
    }
    let mut block_start = true;
    let mut note_block = false;
    let lines = clip.lines().filter(|line| {
        let trimmed = line.trim();
        if trimmed == "--------" {
            block_start = true;
            note_block = false;
        } else if !trimmed.is_empty() {
            let note = is_stash_note(line);
            if block_start {
                note_block = note;
                block_start = false;
            }
            if note {
                return false;
            }
        }
        !note_block
    });
    Cow::Owned(lines.collect::<Vec<_>>().join("\n"))
}

pub fn parse(clip: &str, pack: &DataPack) -> Result<ItemText, NotParsed> {
    let clip = &*without_stash_notes(clip);
    let clip = &*without_unusable_banner(clip);
    let strings = &pack.names.client_strings;
    let client_string = |id: &str| strings.get(id).map(|entry| entry.ko.as_str());
    let template_prefix = |id| {
        let (prefix, _) = client_string(id)?.split_once("{0}")?;
        Some(prefix)
    };
    let class_label = client_string("ItemDisplayStringClass").ok_or(NotParsed::NotItem)?;
    let rarity_label = client_string("ItemDisplayStringRarity").ok_or(NotParsed::NotItem)?;
    let mut header = clip.lines().take_while(|&line| line != "--------");
    let class_name = header.clone().find_map(|line| {
        label_value(line, class_label)
            .or_else(|| (line.strip_prefix(class_label)? == ":").then_some(""))
    });
    if class_name.is_none() && pack.meta.game == Game::Poe1 {
        return Err(NotParsed::NotItem);
    }
    let rarity_text = header
        .by_ref()
        .find_map(|line| label_value(line, rarity_label))
        .ok_or(NotParsed::NotItem)?;
    let name = header.next().ok_or(NotParsed::Unresolved)?;
    let base_line = header.next();
    let class = match class_name {
        Some(label) if !label.is_empty() => {
            // 지도·인큐베이터처럼 표시명이 같으면 가장 긴 베이스가 맞는 종류를 선택한다.
            let score = |id: &ItemClassId| {
                pack.longest_base_in(base_line.unwrap_or(name), id)
                    .map_or(0, |base| base.ko.chars().count())
            };
            Some(
                pack.names
                    .item_classes
                    .iter()
                    .filter(|(_, entry)| entry.ko == label)
                    .map(|(id, _)| id)
                    .min_by(|a, b| score(b).cmp(&score(a)))
                    .ok_or(NotParsed::Unresolved)?
                    .clone(),
            )
        }
        _ => None,
    };
    let mut every_label = true;
    let rarity = [
        ("ItemDisplayStringNormal", Rarity::Normal),
        ("ItemDisplayStringMagic", Rarity::Magic),
        ("ItemDisplayStringRare", Rarity::Rare),
        ("ItemDisplayStringUnique", Rarity::Unique),
        ("ItemDisplayStringCurrency", Rarity::Currency),
        ("ItemDisplayStringGem", Rarity::Gem),
    ]
    .into_iter()
    .find_map(|(id, rarity)| {
        let label = client_string(id);
        every_label &= label.is_some();
        (label == Some(rarity_text)).then_some(rarity)
    })
    .or_else(|| every_label.then(|| Rarity::Other(rarity_text.to_owned())));

    // 증강물의 `상급`은 장비의 품질 접두사가 아니라 이름의 일부다.
    let augment = pack.meta.game == Game::Poe2
        && class
            .as_ref()
            .and_then(|id| pack.names.item_classes.get(id))
            .is_some_and(|entry| is_poe2_augment_class(&entry.en));
    let (quality, synthesised) = if augment {
        (None, None)
    } else {
        (
            template_prefix("QualityItem"),
            template_prefix("SynthesisedItem"),
        )
    };
    // 상급 화폐나 결합된 지도처럼 접두어까지 등록된 이름은 그대로 쓴다.
    let strip = |value, prefix| {
        let stripped = strip_template_prefix(value, prefix);
        if stripped != value
            && class
                .as_ref()
                .is_some_and(|id| pack.base_in_class(value, id).is_some())
        {
            value
        } else {
            stripped
        }
    };
    let without_quality = strip(name, quality);
    let name = if without_quality != name {
        strip(without_quality, synthesised)
    } else {
        strip(strip(name, synthesised), quality)
    };
    if name.trim().is_empty() {
        return Err(NotParsed::Unresolved);
    }
    let unidentified_label = client_string("ItemPopupUnidentified");
    let item_level_label = client_string("ItemDisplayStringItemLevel");
    let reward_label = client_string("ItemDisplayCompletionReward");
    let has_sockets = !matches!(
        class.as_ref().map(ItemClassId::as_str),
        Some("Ring" | "Belt" | "Amulet")
    );
    let mut unidentified = false;
    let mut item_level = None;
    let mut sockets = 0;
    let mut map_reward = None;
    for line in clip.lines() {
        unidentified |= unidentified_label.is_some_and(|label| is_unidentified(line, label));
        if item_level.is_none() {
            item_level = item_level_label
                .and_then(|label| label_value(line, label))
                .and_then(|value| value.parse().ok());
        }
        if map_reward.is_none() {
            map_reward = reward_label.and_then(|label| label_value(line, label));
        }
        if has_sockets
            && sockets == 0
            && let Some(("홈" | "Sockets", value)) = line.split_once(": ")
            && value
                .as_bytes()
                .split(|&byte| matches!(byte, b' ' | b'-'))
                .all(|color| matches!(color, [b'R' | b'G' | b'B' | b'W' | b'A' | b'S']))
        {
            sockets = u8::try_from(value.len().div_ceil(2)).unwrap_or(u8::MAX);
        }
    }
    let unidentified = unidentified_label.is_some().then_some(unidentified);
    let base = match base_line {
        Some(base) => Some(strip(base, synthesised)),
        None if pack.meta.game == Game::Poe2 && rarity == Some(Rarity::Normal) => {
            let candidate = strip(name, Some("특출난 "));
            if candidate != name
                && let Some(id) = class.as_ref()
                && let Some(entry) = pack.names.item_classes.get(id)
                && crate::item_menu::poe2_equipment_class(&entry.en).is_some()
                && pack.base_in_class(candidate, id).is_some()
            {
                Some(candidate)
            } else {
                Some(name)
            }
        }
        None if augment || unidentified == Some(true) || rarity == Some(Rarity::Normal) => {
            Some(name)
        }
        None if pack.meta.game == Game::Poe2 && rarity == Some(Rarity::Currency) => class
            .as_ref()
            .and_then(|class| pack.base_in_class(name, class))
            .map(|base| base.ko.as_str()),
        None => class
            .as_ref()
            .and_then(|class| pack.longest_base_in(name, class))
            .map(|base| base.ko.as_str()),
    };
    let map_reward = map_reward.map(|reward| {
        strip_template_prefix(reward, template_prefix("ItemDisplayFoilReliquaryReward"))
    });
    let unique_modifier =
        client_string("ModDescriptionLineUnique").is_some_and(|label| clip.contains(label));
    let class_id = class.as_ref().map(ItemClassId::as_str);
    let support = CUT_GEM_CLASSES
        .into_iter()
        .find_map(|(id, support)| (class_id == Some(id)).then_some(support));
    let cut = || Some(GemItem::Cut(gems::resolve_korean(name, support, pack)));
    let gem = match pack.meta.game {
        Game::Poe1 if support.is_some() => cut(),
        Game::Poe1 => None,
        Game::Poe2 => match class_id.and_then(poe2_uncut_kind) {
            Some(kind) => Some(GemItem::Uncut {
                kind,
                level: uncut_rank(clip, name, pack),
            }),
            None if rarity == Some(Rarity::Gem) => cut(),
            None => None,
        },
    };
    let class = match class {
        Some(class) => class,
        None if gem.is_some() => ItemClassId::from(""),
        None if class_name.is_none() => return Err(NotParsed::NotItem),
        None => return Err(NotParsed::Unresolved),
    };
    Ok(ItemText {
        class,
        rarity,
        name: name.to_owned(),
        gem,
        base: base.map(str::to_owned),
        unidentified,
        required_level: required_level(clip, pack),
        item_level,
        sockets,
        map_reward: map_reward.map(str::to_owned),
        unique_modifier,
    })
}

fn labels<'a>(pack: &'a DataPack, key: &str) -> impl Iterator<Item = &'a str> + Clone {
    pack.names
        .client_strings
        .get(key)
        .into_iter()
        .flat_map(|entry| {
            [&entry.ko, &entry.en].map(|label| {
                label
                    .split("{0}")
                    .next()
                    .unwrap_or("")
                    .trim_end_matches([':', ' '])
            })
        })
        .filter(|label| !label.is_empty())
}

fn requirement_headings(pack: &DataPack) -> impl Iterator<Item = &str> + Clone {
    labels(pack, "ItemPopupRequirements")
        .chain(labels(pack, "ItemRequirementsLabel"))
        .chain(["요구사항", "요구 사항", "Requirements"])
}

fn after_heading<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(label)?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.trim_start()
            .strip_prefix(':')
            .or_else(|| rest.strip_prefix(char::is_whitespace))
    }
}

fn required_level(clip: &str, pack: &DataPack) -> Option<u32> {
    let headings = requirement_headings(pack);
    let levels = labels(pack, "Level").chain(["레벨", "Level"]);
    let parse_level = |line: &str| {
        levels.clone().find_map(|label| {
            let value = line.strip_prefix(label)?;
            let value = value
                .strip_prefix(':')
                .or_else(|| value.strip_prefix(char::is_whitespace))?
                .trim_start();
            value
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        })
    };
    let mut in_requirements = false;
    for line in clip
        .lines()
        .map(str::trim)
        .skip_while(|&line| line != "--------")
    {
        if line == "--------" {
            in_requirements = false;
        } else if let Some(rest) = headings
            .clone()
            .find_map(|label| after_heading(line, label))
        {
            in_requirements = rest.trim().is_empty();
            if let Some(level) = rest.split(',').find_map(|part| parse_level(part.trim())) {
                return Some(level);
            }
        } else if in_requirements && let Some(level) = parse_level(line) {
            return Some(level);
        }
    }
    None
}

fn uncut_rank(clip: &str, name: &str, pack: &DataPack) -> Option<u32> {
    let positive_rank = |text: &str| text.trim().parse::<u32>().ok().filter(|&rank| rank > 0);
    let headings = requirement_headings(pack);
    let mut in_requirements = false;
    let mut generic = None;
    for line in clip.lines().map(str::trim) {
        if line == "--------" {
            in_requirements = false;
        } else if headings
            .clone()
            .any(|label| after_heading(line, label).is_some())
        {
            in_requirements = true;
        } else if !in_requirements {
            if let Some(rank) = ["젬 레벨", "Gem Level", "티어", "Tier"]
                .into_iter()
                .find_map(|label| label_value(line, label).and_then(positive_rank))
            {
                return Some(rank);
            }
            if generic.is_none() {
                generic = ["레벨", "Level"]
                    .into_iter()
                    .find_map(|label| label_value(line, label).and_then(positive_rank));
            }
        }
    }
    let title_rank = name
        .strip_suffix(')')
        .and_then(|name| name.rsplit_once(" ("))
        .filter(|(base, _)| !base.is_empty())
        .and_then(|(_, rank)| {
            ["레벨 ", "Level ", "티어 ", "Tier "]
                .into_iter()
                .find_map(|label| rank.strip_prefix(label).and_then(positive_rank))
                .or_else(|| rank.strip_suffix("레벨").and_then(positive_rank))
        });
    title_rank.or(generic)
}

fn strip_template_prefix<'a>(value: &'a str, prefix: Option<&str>) -> &'a str {
    prefix
        .and_then(|prefix| value.strip_prefix(prefix))
        .unwrap_or(value)
}

fn label_value<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    line.strip_prefix(label)?.strip_prefix(": ")
}
