//! `Ctrl+C` 아이템 글의 속성 칸에서 무기 피해·방어 수치를 읽어 DPS 같은 요약 줄을 만든다.

use std::sync::LazyLock;

use regex::Regex;

use crate::datapack::DataPack;
use crate::game::Game;
use crate::number::{decimal, leading_number};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageRange {
    pub min: f32,
    pub max: f32,
}

impl DamageRange {
    pub fn average(self) -> f32 {
        self.min.midpoint(self.max)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemStats {
    pub quality: Option<u32>,
    /// 물리 피해·방어 수치 표시값에 곱하면 퀄리티 20% 값이 되는 배율. 보일 값이 없으면 `None`이다.
    q20_scale: Option<f64>,
    pub physical: Option<DamageRange>,
    pub elemental: Vec<DamageRange>,
    pub chaos: Option<DamageRange>,
    pub critical_chance: Option<f32>,
    pub attacks_per_second: Option<f32>,
    pub block: Option<u32>,
    pub armour: Option<u32>,
    pub evasion: Option<u32>,
    pub energy_shield: Option<u32>,
    pub ward: Option<u32>,
}

impl ItemStats {
    fn dps(&self, ranges: impl IntoIterator<Item = DamageRange>) -> Option<f32> {
        // 공격 속도의 소수 오차가 DPS 반올림을 바꾸지 않도록 0.01회 단위로 곱한다.
        let aps_hundredths = (f64::from(self.attacks_per_second?) * 100.).round();
        let mut ranges = ranges.into_iter().peekable();
        ranges.peek()?;
        let damage: f64 = ranges.map(|range| f64::from(range.average())).sum();
        let dps = (damage * aps_hundredths / 100.) as f32;
        dps.is_finite().then_some(dps)
    }

    pub fn physical_dps(&self) -> Option<f32> {
        self.dps(self.physical)
    }

    pub fn elemental_dps(&self) -> Option<f32> {
        self.dps(self.elemental.iter().copied())
    }

    pub fn chaos_dps(&self) -> Option<f32> {
        self.dps(self.chaos)
    }

    pub fn total_dps(&self) -> Option<f32> {
        self.dps(
            self.physical
                .into_iter()
                .chain(self.elemental.iter().copied())
                .chain(self.chaos),
        )
    }

    fn is_empty(&self) -> bool {
        let Self {
            quality: _,
            q20_scale: _,
            physical,
            elemental,
            chaos,
            critical_chance: _,
            attacks_per_second,
            block,
            armour,
            evasion,
            energy_shield,
            ward,
        } = self;
        physical.is_none()
            && elemental.is_empty()
            && chaos.is_none()
            && attacks_per_second.is_none()
            && block.is_none()
            && armour.is_none()
            && evasion.is_none()
            && energy_shield.is_none()
            && ward.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatLine {
    pub label: String,
    pub value: String,
    /// 퀄리티 20% 예상치. 현재 수치와 별도로 정렬한다.
    pub q20: Option<String>,
    /// 가장 중요한 줄(무기의 전체 DPS)이다.
    pub emphasis: bool,
}

impl StatLine {
    fn new(label: &str, value: String) -> Self {
        Self {
            label: label.to_owned(),
            value,
            q20: None,
            emphasis: false,
        }
    }

    fn with_q20(label: &str, value: impl Into<f64>, scale: Option<f64>, places: usize) -> Self {
        let value = value.into();
        Self {
            q20: scale.map(|scale| decimal(value * scale, places)),
            ..Self::new(label, decimal(value, places))
        }
    }

    pub fn value_text(&self) -> String {
        match &self.q20 {
            Some(estimate) => format!("{} (Q20 {estimate})", self.value),
            None => self.value.clone(),
        }
    }
}

#[derive(Clone, Copy)]
enum Field {
    Quality,
    Physical,
    Elemental,
    Chaos,
    Critical,
    AttacksPerSecond,
    Block,
    Armour,
    Evasion,
    EnergyShield,
    Ward,
}

/// 속성 이름표. 팩의 `ClientStrings` 값을 먼저 쓰고, 팩이 그 값을 싣기 전에도 읽도록 한국어·영어 문구를 함께 둔다.
/// 고정 문구는 PoE1 3.29·PoE2 1.0 원본 표의 `Korean`/`English` 값이다.
const FIELDS: [(Field, &str, &[&str]); 14] = [
    (Field::Quality, "Quality", &["퀄리티", "Quality"]),
    (
        Field::Physical,
        "ItemDisplayWeaponPhysicalDamage",
        &["물리 피해", "Physical Damage"],
    ),
    (
        Field::Elemental,
        "ItemDisplayWeaponElementalDamage",
        &["원소 피해", "Elemental Damage"],
    ),
    (
        Field::Elemental,
        "ItemDisplayWeaponFireDamage",
        &["화염 피해", "Fire Damage"],
    ),
    (
        Field::Elemental,
        "ItemDisplayWeaponColdDamage",
        &["냉기 피해", "Cold Damage"],
    ),
    (
        Field::Elemental,
        "ItemDisplayWeaponLightningDamage",
        &["번개 피해", "Lightning Damage"],
    ),
    (
        Field::Chaos,
        "ItemDisplayWeaponChaosDamage",
        &["카오스 피해", "Chaos Damage"],
    ),
    (
        Field::Critical,
        "ItemDisplayWeaponCriticalStrikeChance",
        &[
            "치명타 확률",
            "치명타 명중 확률",
            "Critical Strike Chance",
            "Critical Hit Chance",
        ],
    ),
    (
        Field::AttacksPerSecond,
        "ItemDisplayWeaponAttacksPerSecond",
        &["초당 공격 횟수", "Attacks per Second"],
    ),
    (
        Field::Block,
        "ItemDisplayShieldBlockChance",
        &["막기 확률", "Chance to Block", "Block chance"],
    ),
    (
        Field::Armour,
        "ItemDisplayArmourArmour",
        &["방어도", "Armour"],
    ),
    (
        Field::Evasion,
        "ItemDisplayArmourEvasionRating",
        &["회피", "Evasion Rating"],
    ),
    (
        Field::EnergyShield,
        "ItemDisplayArmourEnergyShield",
        &["에너지 보호막", "Energy Shield"],
    ),
    (
        Field::Ward,
        "ItemDisplayArmourWard",
        &["수호", "룬 수호", "Ward", "Runic Ward"],
    ),
];

/// PoE2 원본 표의 `[Physical|물리] 피해` 같은 표시 서식을 보이는 글자만 남긴다.
pub fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let inner = &rest[start + 1..];
        match inner.find(']') {
            Some(end) if !inner[..end].contains('[') => {
                let tag = &inner[..end];
                out.push_str(tag.rsplit_once('|').map_or(tag, |(_, shown)| shown));
                rest = &inner[end + 1..];
            }
            _ => {
                out.push('[');
                rest = inner;
            }
        }
    }
    out.push_str(rest);
    out
}

fn field_for(name: &str, pack: &DataPack) -> Option<Field> {
    FIELDS.iter().find_map(|&(field, id, fallback)| {
        let from_pack = pack.names.client_strings.get(id).is_some_and(|entry| {
            strip_markup(&entry.ko) == name || strip_markup(&entry.en) == name
        });
        (from_pack || fallback.contains(&name)).then_some(field)
    })
}

fn number(text: &str) -> Option<f32> {
    leading_number::<f32>(text).filter(|v| v.is_finite() && v.is_sign_positive())
}

fn whole(text: &str) -> Option<u32> {
    let value = leading_number::<f64>(text)?.round();
    (value.is_sign_positive() && value <= f64::from(u32::MAX)).then_some(value as u32)
}

fn damage_ranges(value: &str) -> impl Iterator<Item = DamageRange> + '_ {
    value.split(", ").filter_map(|part| {
        let range = part.split_whitespace().next()?;
        let (min, max) = range
            .split_once('-')
            .or_else(|| part.split_once(" 또는 "))
            .or_else(|| part.split_once(" or "))?;
        Some(DamageRange {
            min: number(min)?,
            max: number(max)?,
        })
    })
}

/// PoE1 3.25부터 퀄리티는 물리 피해와 로컬 방어 수치에 곱연산이다.
/// 하베스트 인챈트는 퀄리티로 방어력 대신 번개 저항 등을 올린다.
fn q20_scale(clip: &str, quality: Option<u32>, pack: &DataPack) -> Option<f64> {
    match pack.meta.game {
        Game::Poe1 => {}
        Game::Poe2 => return None,
    }
    let mentions = clip
        .lines()
        .filter(|line| line.contains("퀄리티") || line.to_ascii_lowercase().contains("quality"))
        .count();
    let has_quality_outside_header = mentions != usize::from(quality.is_some());
    if has_quality_outside_header {
        return None;
    }
    let quality = quality.unwrap_or(0);
    (quality < 20).then(|| 120. / f64::from(100 + quality))
}

/// 이름 줄 다음 칸(속성 칸)만 읽는다. 옵션 줄의 `물리 피해 N% 증가` 같은 글을 속성으로 읽지 않기 위해서다.
pub fn parse(clip: &str, pack: &DataPack) -> Option<ItemStats> {
    let clip = &*crate::item_text::without_unusable_banner(clip);
    let mut stats = ItemStats::default();
    let properties = clip
        .lines()
        .map(str::trim)
        .skip_while(|&line| line != "--------")
        .skip(1)
        .take_while(|&line| line != "--------");
    for line in properties {
        let Some((name, value)) = line.split_once(": ") else {
            continue;
        };
        match field_for(name, pack) {
            Some(Field::Quality) => stats.quality = whole(value),
            Some(Field::Physical) => stats.physical = damage_ranges(value).next(),
            Some(Field::Elemental) => stats.elemental.extend(damage_ranges(value)),
            Some(Field::Chaos) => stats.chaos = damage_ranges(value).next(),
            Some(Field::Critical) => stats.critical_chance = number(value),
            Some(Field::AttacksPerSecond) => stats.attacks_per_second = number(value),
            Some(Field::Block) => stats.block = whole(value),
            Some(Field::Armour) => stats.armour = whole(value),
            Some(Field::Evasion) => stats.evasion = whole(value),
            Some(Field::EnergyShield) => stats.energy_shield = whole(value),
            Some(Field::Ward) => stats.ward = whole(value),
            None => {}
        }
    }
    stats.q20_scale = q20_scale(clip, stats.quality, pack);
    (!stats.is_empty()).then_some(stats)
}

/// 툴팁에 보일 요약 줄. 게임 툴팁에 이미 있는 값보다 계산해야 아는 값을 앞에 둔다.
pub fn lines(stats: &ItemStats, item_level: Option<u32>) -> Vec<StatLine> {
    let mut lines = Vec::new();
    if let Some(total) = stats.total_dps() {
        let kinds: Vec<_> = [
            ("물리 DPS", stats.physical_dps(), stats.q20_scale),
            ("원소 DPS", stats.elemental_dps(), None),
            ("카오스 DPS", stats.chaos_dps(), None),
        ]
        .into_iter()
        .filter_map(|(label, dps, q20_scale)| {
            let dps = dps.filter(|&dps| dps > 0.)?;
            Some(StatLine::with_q20(label, dps, q20_scale, 1))
        })
        .collect();
        // 피해 유형이 하나뿐이면 합계 줄의 이름으로 유형을 알린다.
        if kinds.len() != 1 {
            lines.push(StatLine::new("DPS", decimal(total, 1)));
        }
        lines.extend(kinds);
        lines[0].emphasis = true;
    }
    if let Some(block) = stats.block.filter(|&block| block > 0) {
        lines.push(StatLine::new("막기 확률", format!("{block}%")));
    }
    for (label, value) in [
        ("방어도", stats.armour),
        ("회피", stats.evasion),
        ("에너지 보호막", stats.energy_shield),
        ("수호", stats.ward),
    ] {
        if let Some(value) = value.filter(|&value| value > 0) {
            lines.push(StatLine::with_q20(label, value, stats.q20_scale, 0));
        }
    }
    if !lines.is_empty()
        && let Some(level) = item_level
    {
        lines.push(StatLine::new("아이템 레벨", level.to_string()));
    }
    lines
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Prefix,
    Suffix,
    Implicit,
    /// 고유·룬 등 접두·접미로 나뉘지 않는 속성 부여.
    Other,
}

/// 고급 복사(`{ 접두어 속성 부여 "이름" (등급: N) — 태그 }`) 머리줄 하나와 그 아래 옵션 줄.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemMod {
    pub kind: ModKind,
    pub name: Option<String>,
    /// 1이 가장 좋은 등급이다.
    pub tier: Option<u32>,
    pub crafted: bool,
    pub desecrated: bool,
    /// 표시할 옵션 글. PoE2 고유 아이템에는 각 옵션 바로 다음에 범위 내 위치가 온다.
    pub lines: Vec<String>,
}

pub(crate) fn mod_header(line: &str) -> Option<(ModKind, &str)> {
    let inner = line.strip_prefix('{')?.strip_suffix('}')?.trim();
    let label = inner.split(['"', '“', '(', '—']).next()?;
    let has = |ko, en| {
        label
            .split_whitespace()
            .any(|word| word == ko || word.eq_ignore_ascii_case(en))
    };
    let kind = if has("접두어", "Prefix") {
        ModKind::Prefix
    } else if has("접미어", "Suffix") {
        ModKind::Suffix
    } else if has("고정", "Implicit") {
        ModKind::Implicit
    } else {
        ModKind::Other
    };
    Some((kind, inner))
}

fn parse_mod_header(line: &str) -> Option<ItemMod> {
    let (kind, inner) = mod_header(line)?;
    let inner = inner.split_once(" — ").map_or(inner, |(head, _)| head);
    let name = inner
        .split_once('"')
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(name, _)| name.to_owned());
    let tier = ["(등급: ", "(단계: ", "(Tier: ", "(Rank: "]
        .iter()
        .find_map(|label| {
            let (_, rest) = inner.split_once(label)?;
            rest.split_once(')')?.0.trim().parse().ok()
        });
    Some(ItemMod {
        kind,
        name,
        tier,
        crafted: ["제작된", "대가의 제작", "Crafted", "Master Crafted"]
            .iter()
            .any(|prefix| inner.starts_with(prefix)),
        desecrated: inner.starts_with("훼손된") || inner.starts_with("Desecrated"),
        lines: Vec::new(),
    })
}

/// 복사본에 적힌 숫자만 사용한다. 퍼센트는 성능 등급이 아니라 작은 값에서 큰 값까지의 위치다.
static COPIED_ROLL: LazyLock<Regex> = LazyLock::new(|| {
    const NUMBER: &str = r"[+-]?(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\.[0-9]+)?";
    Regex::new(&format!(r"^({NUMBER})\(({NUMBER})[-~–]({NUMBER})\)$")).unwrap()
});

fn append_mod_line(lines: &mut Vec<String>, line: &str, show_roll_positions: bool) {
    let mut text = String::with_capacity(line.len());
    let mut details = Vec::new();
    let mut from = 0;
    let mut depth = 0usize;
    let mut open = 0;
    for (i, byte) in line.bytes().enumerate() {
        match byte {
            b'(' => {
                if depth == 0 {
                    open = i;
                }
                depth += 1;
                continue;
            }
            b')' if depth > 0 => depth -= 1,
            _ => continue,
        }
        if depth != 0 {
            continue;
        }
        let Some([value, low, high]) = copied_roll(line, open, i) else {
            continue;
        };
        if show_roll_positions {
            let Some(position) = range_position(value, low, high) else {
                continue;
            };
            details.push(format!("{value} ({low}~{high}), 범위 내 위치 {position}%"));
        }
        text.push_str(&line[from..open]);
        from = i + 1;
    }
    text.push_str(&line[from..]);
    lines.push(text);
    lines.extend(details);
}

fn copied_roll(line: &str, open: usize, close: usize) -> Option<[&str; 3]> {
    let before = &line[..open];
    let left = before.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ','));
    // "4(3-6)-8(7-9)"의 가운데 하이픈은 둘째 값의 부호가 아니다.
    let follows_value = |s: &str| s.ends_with(|c: char| c.is_ascii_digit() || c == ')');
    let prefix = left
        .strip_suffix(['+', '-'])
        .filter(|s| !follows_value(s))
        .unwrap_or(left);
    if prefix
        .strip_suffix(['e', 'E'])
        .is_some_and(|s| s.ends_with(|c: char| c.is_ascii_digit()))
        || prefix
            .strip_suffix(['+', '-'])
            .is_some_and(|s| !follows_value(s))
    {
        return None;
    }
    let token = &line[prefix.len()..=close];
    let capture = COPIED_ROLL.captures(token.strip_prefix(',').unwrap_or(token))?;
    Some(capture.extract().1)
}

// 복사한 소수를 같은 자릿수의 정수로 맞춘 뒤 반올림한다. 예: (2.01 - 2) / 0.08 = 12.5%.
fn range_position(value: &str, low: &str, high: &str) -> Option<u8> {
    let decimals = |s: &str| s.split_once('.').map_or(0, |(_, frac)| frac.len());
    let places = decimals(value).max(decimals(low)).max(decimals(high));
    let number = |s: &str| {
        let n = s.replace([',', '.'], "").parse::<i128>().ok()?;
        n.checked_mul(10_i128.checked_pow((places - decimals(s)).try_into().ok()?)?)
    };
    let (value, low, high) = (number(value)?, number(low)?, number(high)?);
    if low >= high || !(low..=high).contains(&value) {
        return None;
    }
    let span = high.checked_sub(low)?;
    let rounded = value
        .checked_sub(low)?
        .checked_mul(100)?
        .checked_add(span / 2)?;
    u8::try_from(rounded / span).ok()
}

pub(crate) fn strip_unscalable(line: &str) -> &str {
    line.strip_suffix(" — 변경이 불가능한 값")
        .or_else(|| line.strip_suffix(" — Unscalable Value"))
        .unwrap_or(line)
}

pub(crate) fn plain_mod_line(line: &str) -> String {
    let mut lines = Vec::with_capacity(1);
    append_mod_line(&mut lines, strip_unscalable(line), false);
    lines.swap_remove(0)
}

// 마지막 옵션과 영향력 표시 사이에 구분선이 없을 수 있다.
fn is_item_trailer(line: &str) -> bool {
    crate::item_text::is_item_status(line)
        || matches!(
            line,
            "쉐이퍼 아이템"
                | "엘더 아이템"
                | "십자군 아이템"
                | "대속자 아이템"
                | "사냥꾼 아이템"
                | "전쟁군주 아이템"
                | "결합된 아이템"
                | "분열된 아이템"
                | "작열의 총주교 아이템"
                | "세계 포식자 아이템"
                | "Shaper Item"
                | "Elder Item"
                | "Crusader Item"
                | "Redeemer Item"
                | "Hunter Item"
                | "Warlord Item"
                | "Synthesised Item"
                | "Fractured Item"
                | "Searing Exarch Item"
                | "Eater of Worlds Item"
        )
}

/// PoE1 3.30과 PoE2 1.0은 Ctrl+C로도 속성 부여 머리줄을 복사한다. 머리줄이 없으면 비어 있다.
pub fn mods(clip: &str, show_roll_positions: bool) -> Vec<ItemMod> {
    let mut mods: Vec<ItemMod> = Vec::new();
    let mut open = false;
    for line in clip.lines().map(str::trim) {
        if line == "--------" || (open && is_item_trailer(line)) {
            open = false;
        } else if let Some(header) = parse_mod_header(line) {
            mods.push(header);
            open = true;
        } else if open
            && !line.is_empty()
            && !(line.starts_with('(') && line.ends_with(')'))
            && let Some(current) = mods.last_mut()
        {
            append_mod_line(
                &mut current.lines,
                strip_unscalable(line),
                show_roll_positions,
            );
        }
    }
    mods
}
