use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::item_text::{ItemText, Rarity};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ModDanger {
    Safe,
    Info,
    Warn,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModCategory {
    Player,
    Monsters,
    Bosses,
    Area,
}

impl ModCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Player => "플레이어",
            Self::Monsters => "몬스터",
            Self::Bosses => "보스",
            Self::Area => "지역",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapModRule {
    pub id: &'static str,
    pub label: &'static str,
    pub category: ModCategory,
    pub default_danger: ModDanger,
    pub patterns: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedMod {
    pub id: &'static str,
    pub label: &'static str,
    pub category: ModCategory,
    pub danger: ModDanger,
    pub raw_line: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapReport {
    pub title: String,
    pub item_rarity: Option<Rarity>,
    pub tier: Option<u32>,
    pub quantity: Option<i32>,
    pub atlas_loot: Option<i32>,
    pub rarity: Option<i32>,
    pub pack_size: Option<i32>,
    pub unidentified: bool,
    pub corrupted: bool,
    pub explicit_lines: usize,
    pub mods: Vec<MatchedMod>,
    pub unknown_mods: Vec<String>,
}

impl MapReport {
    pub fn is_uncertain(&self) -> bool {
        self.unidentified || !self.unknown_mods.is_empty()
    }

    pub fn max_danger(&self) -> ModDanger {
        self.mods
            .iter()
            .map(|modifier| modifier.danger)
            .max()
            .unwrap_or(ModDanger::Safe)
    }

    /// Applies one character's choices over the global settings, most dangerous first.
    pub fn apply_overrides(&mut self, overrides: &MapModOverrides) {
        for modifier in &mut self.mods {
            if let Some(&danger) = overrides.get(modifier.id) {
                modifier.danger = danger;
            }
        }
        self.mods.sort_by_key(|modifier| Reverse(modifier.danger));
    }

    /// Changes one rule in place, keeping row order so the row stays under the cursor.
    pub fn set_danger(&mut self, id: &str, danger: ModDanger) -> bool {
        let mut changed = false;
        for modifier in self.mods.iter_mut().filter(|modifier| modifier.id == id) {
            changed |= std::mem::replace(&mut modifier.danger, danger) != danger;
        }
        changed
    }

    pub fn critical_count(&self) -> usize {
        self.mods
            .iter()
            .filter(|modifier| modifier.danger == ModDanger::Critical)
            .count()
    }

    pub fn warn_count(&self) -> usize {
        self.mods
            .iter()
            .filter(|modifier| modifier.danger == ModDanger::Warn)
            .count()
    }

    pub fn safe_count(&self) -> usize {
        self.mods
            .iter()
            .filter(|modifier| matches!(modifier.danger, ModDanger::Safe | ModDanger::Info))
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MapInfoSettings {
    pub enabled: bool,
    pub critical: Vec<String>,
    pub warn: Vec<String>,
    pub ignored: Vec<String>,
    #[serde(
        default,
        deserialize_with = "crate::settings::validate::map_roll_threshold"
    )]
    pub min_quantity: u32,
    #[serde(
        default,
        deserialize_with = "crate::settings::validate::map_roll_threshold"
    )]
    pub min_rarity: u32,
    #[serde(
        default,
        deserialize_with = "crate::settings::validate::map_roll_threshold"
    )]
    pub min_pack_size: u32,
}

impl Default for MapInfoSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            critical: Vec::new(),
            warn: Vec::new(),
            ignored: Vec::new(),
            min_quantity: 0,
            min_rarity: 0,
            min_pack_size: 0,
        }
    }
}

const fn rule(
    id: &'static str,
    label: &'static str,
    category: ModCategory,
    default_danger: ModDanger,
    patterns: &'static [&'static str],
) -> MapModRule {
    MapModRule {
        id,
        label,
        category,
        default_danger,
        patterns,
    }
}

use ModCategory::{Area, Bosses, Monsters, Player};
use ModDanger::{Critical, Info, Warn};

static RULES: &[MapModRule] = &[
    rule(
        "reflect_phys",
        "물리 피해 반사",
        Monsters,
        Critical,
        &[
            "몬스터가 물리 피해의 #%를 반사",
            "몬스터가 받는 물리 피해의 #%를 반사",
            "물리 가시를 보유하고 #의 물리 피해 반사",
            "Physical Thorns, reflecting",
            "Monsters reflect #% of Physical Damage",
        ],
    ),
    rule(
        "reflect_ele",
        "원소 피해 반사",
        Monsters,
        Critical,
        &[
            "몬스터가 원소 피해의 #%를 반사",
            "몬스터가 받는 원소 피해의 #%를 반사",
            "원소 가시를 보유하고 #의 원소 피해 반사",
            "Elemental Thorns, reflecting",
            "Monsters reflect #% of Elemental Damage",
        ],
    ),
    rule(
        "no_regen",
        "재생 불가",
        Player,
        Critical,
        &[
            "생명력, 마나 또는 에너지 보호막을 재생할 수 없",
            "생명력, 마나 또는 에너지 보호막 재생 불가",
            "생명력, 마나, 에너지 보호막 재생 불가",
            "마나를 재생할 수 없",
            "생명력 재생 불가",
            "Cannot Regenerate Life",
            "Cannot Regenerate Mana",
            "Cannot Regenerate Energy Shield",
        ],
    ),
    rule(
        "no_leech",
        "흡수 불가",
        Player,
        Critical,
        &[
            "몬스터는 흡수 대상이 되지 않음",
            "몬스터에게서 흡수 불가",
            "몬스터로부터 흡수 불가",
            "몬스터로부터 흡수할 수 없",
            "생명력 및 마나 흡수 불가",
            "생명력, 마나 또는 에너지 보호막 흡수 불가",
            "Monsters cannot be Leeched from",
            "Cannot Leech Life",
            "Cannot Leech Mana",
        ],
    ),
    rule(
        "less_leech_cap",
        "흡수 회복량 상한 감소",
        Player,
        Warn,
        &[
            "흡수로 인한 플레이어의 초당 총 생명력, 마나, 에너지 보호막 회복량 최대치 #% 감소",
            "흡수당 총 회복량 최대치 #% 감소",
            "흡수당 총 회복량 최대치 #% 감폭",
            "reduced Maximum total Life, Mana and Energy Shield Recovery per second from Leech",
            "reduced Maximum total Life Recovery per second from Leech",
            "less Maximum total Life Recovery per second from Leech",
        ],
    ),
    rule(
        "less_recovery",
        "회복 속도 감폭",
        Player,
        Critical,
        &[
            "에너지 보호막 회복 속도 #% 감폭",
            "에너지 보호막 회복 속도 #% 감소",
            "생명력 회복 속도 #% 감폭",
            "생명력 회복 속도 #% 감소",
            "마나 회복 속도 #% 감폭",
            "마나 회복 속도 #% 감소",
            "less Recovery Rate of Life",
            "less Life Recovery Rate",
            "less Mana Recovery Rate",
            "less Energy Shield Recovery Rate",
        ],
    ),
    rule(
        "max_res",
        "최대 저항 감소",
        Player,
        Critical,
        &[
            "최대 저항 -#%",
            "모든 저항 최대치 -#%",
            "최대 저항 #% 감소",
            "저항 최대치 #% 감소",
            "-#% to all maximum Resistances",
            "reduced maximum Resistances",
        ],
    ),
    rule(
        "less_aura",
        "오라 효과 감소",
        Player,
        Warn,
        &[
            "오라 효과 #% 감소",
            "오라 효과 #% 감폭",
            "오라 스킬의 효과 #% 감소",
            "오라 스킬의 효과 #% 감폭",
            "비-저주 오라 스킬로 받는 효과 #% 감소",
            "reduced effect of Non-Curse Auras",
            "less effect of Non-Curse Auras",
            "reduced effect of Auras",
        ],
    ),
    rule(
        "less_block",
        "막기·억제 약화",
        Player,
        Warn,
        &[
            "막기 확률 #% 감폭",
            "막기 확률 #% 감소",
            "주문 피해 억제 확률 #% 감폭",
            "주문 피해 억제 확률 #% 감소",
            "플레이어가 방지하는 억제된 주문 피해 -#%",
            "플레이어가 주문 피해 억제 불가",
            "reduced Chance to Block",
            "less Chance to Block",
            "less chance to Suppress Spell Damage",
            "reduced chance to Suppress Spell Damage",
            "Players cannot Suppress Spell Damage",
            "Players prevent -#% of Suppressed Spell Damage",
        ],
    ),
    rule(
        "less_armour",
        "방어도 감폭",
        Player,
        Warn,
        &[
            "플레이어의 방어도 #% 감폭",
            "플레이어의 방어력 #% 감폭",
            "Players have #% less Armour",
            "Players have #% less Defences",
        ],
    ),
    rule(
        "temp_chains",
        "시간의 사슬 저주",
        Player,
        Warn,
        &[
            "시간의 사슬 저주에 걸림",
            "Temporal Chains curse",
            "cursed with Temporal Chains",
        ],
    ),
    rule(
        "ele_weakness",
        "원소 약화 저주",
        Player,
        Warn,
        &[
            "원소 약화 저주에 걸림",
            "Elemental Weakness curse",
            "cursed with Elemental Weakness",
        ],
    ),
    rule(
        "vulnerability",
        "취약성 저주",
        Player,
        Warn,
        &[
            "취약성 저주에 걸림",
            "Vulnerability curse",
            "cursed with Vulnerability",
        ],
    ),
    rule(
        "enfeeble",
        "쇠약화 저주",
        Player,
        Warn,
        &[
            "쇠약화 저주에 걸림",
            "Enfeeble curse",
            "cursed with Enfeeble",
        ],
    ),
    rule(
        "crit",
        "몬스터 치명타 강화",
        Monsters,
        Warn,
        &[
            "몬스터의 치명타 확률",
            "몬스터의 치명타 피해 배율",
            "increased Monster Critical Strike Chance",
            "to Monster Critical Strike Multiplier",
            "Monsters have #% increased Critical Strike Chance",
            "Monsters have +#% to Critical Strike Multiplier",
        ],
    ),
    rule(
        "extra_dmg",
        "몬스터 추가 속성 피해",
        Monsters,
        Warn,
        &[
            "추가 물리 피해를 화염 속성",
            "추가 물리 피해를 냉기 속성",
            "추가 물리 피해를 번개 속성",
            "추가 물리 피해를 카오스 속성",
            "추가 카오스 피해로 획득",
            "추가 화염 피해로 획득",
            "추가 냉기 피해로 획득",
            "추가 번개 피해로 획득",
            "extra Physical Damage as Fire",
            "extra Physical Damage as Cold",
            "extra Physical Damage as Lightning",
            "extra Physical Damage as Chaos",
            "Damage as Extra Chaos Damage",
            "Damage as Extra Fire Damage",
            "Damage as Extra Cold Damage",
            "Damage as Extra Lightning Damage",
        ],
    ),
    rule(
        "less_cdr",
        "재사용 대기시간 회복 감폭",
        Player,
        Warn,
        &[
            "재사용 대기시간 회복 속도 #% 감폭",
            "재사용 대기시간 회복 속도 #% 감소",
            "less Cooldown Recovery Rate",
            "reduced Cooldown Recovery Rate",
        ],
    ),
    rule(
        "hexproof",
        "사술 면역",
        Monsters,
        Warn,
        &[
            "몬스터가 사술 방지",
            "몬스터가 사술에 면역",
            "몬스터가 사술 면역",
            "Monsters are Hexproof",
        ],
    ),
    rule(
        "ailment_avoid",
        "원소 상태 이상 회피",
        Monsters,
        Warn,
        &[
            "원소 상태 이상 긴급회피",
            "원소 상태 이상 회피",
            "chance to Avoid Elemental Ailments",
        ],
    ),
    rule(
        "extra_proj",
        "추가 투사체",
        Monsters,
        Warn,
        &[
            "몬스터가 투사체 #개 추가 발사",
            "몬스터가 투사체 #개를 추가 발사",
            "몬스터가 추가 투사체 #개 발사",
            "Monsters fire # additional Projectiles",
        ],
    ),
    rule(
        "poison_bleed",
        "명중 시 중독·출혈",
        Monsters,
        Info,
        &[
            "확률로 적 중독 유발",
            "확률로 적 출혈 유발",
            "확률로 중독 유발",
            "확률로 출혈 유발",
            "명중 시 중독 유발",
            "명중 시 출혈 유발",
            "Poison on Hit",
            "Bleed on Hit",
            "cause Bleeding on Hit",
        ],
    ),
    rule(
        "monster_damage",
        "몬스터 피해 증가",
        Monsters,
        Info,
        &[
            "몬스터 피해 #% 증가",
            "몬스터가 주는 피해 #% 증가",
            "몬스터의 피해 #% 증가",
            "increased Monster Damage",
            "Monsters deal #% increased Damage",
        ],
    ),
    rule(
        "monster_speed",
        "몬스터 속도 증가",
        Monsters,
        Info,
        &[
            "몬스터의 이동 속도 #% 증가",
            "몬스터의 공격 속도 #% 증가",
            "몬스터의 시전 속도 #% 증가",
            "몬스터의 이동, 공격 및 시전 속도 #% 증가",
            "increased Monster Movement Speed",
            "increased Monster Attack Speed",
            "increased Monster Cast Speed",
            "Monsters have #% increased Movement Speed",
            "Monsters have #% increased Attack Speed",
            "Monsters have #% increased Cast Speed",
            "Monsters have #% increased Attack, Cast and Movement Speed",
        ],
    ),
    rule(
        "boss_possessed",
        "고유 보스 빙의",
        Bosses,
        Info,
        &[
            "고유 보스가 사로잡힘",
            "고유 보스가 고통받는 혼백에 사로잡힘",
            "고유 보스가 빙의",
            "Unique Boss is Possessed",
            "Unique Bosses are Possessed",
        ],
    ),
    rule(
        "boss_twinned",
        "고유 보스 2마리",
        Bosses,
        Info,
        &[
            "지역에 고유 보스 #마리",
            "지역에 고유 보스 #명",
            "고유 보스가 #마리",
            "고유 보스 두 마리",
            "Area contains two Unique Bosses",
            "Area contains # Unique Bosses",
        ],
    ),
    // 3.30 "Area contains..." 콘텐츠 모드(Exile-UI 091~099). 한국어는 기존 "지역에 …" 문장 틀에
    // 게임 표의 고유 명칭을 붙여, 같은 명사가 든 다른 문장은 잡지 않는다. 명칭을 확인하지
    // 못한 신기루·환기자는 영어 문구만 둔다.
    rule(
        "area_pandemonium_sentinel",
        "대혼란 파수꾼",
        Area,
        Info,
        &[
            "지역에 대혼란 파수꾼",
            "Area contains a buried Pandemonium Sentinel",
        ],
    ),
    rule(
        "area_apex_sentinel",
        "거물 파수꾼",
        Area,
        Info,
        &["지역에 거물 파수꾼", "Area contains a buried Apex Sentinel"],
    ),
    rule(
        "area_stalker_sentinel",
        "추적자 파수꾼",
        Area,
        Info,
        &[
            "지역에 추적자 파수꾼",
            "Area contains a buried Stalker Sentinel",
        ],
    ),
    rule(
        "area_mirage",
        "허상",
        Area,
        Info,
        &["Area contains a Mirage"],
    ),
    rule(
        "area_wildwood",
        "취록의 야생림",
        Area,
        Info,
        &[
            "지역에 취록의 야생림",
            "Area contains the Viridian Wildwood",
        ],
    ),
    rule(
        "area_beidat_evocator",
        "베이다트 환기자",
        Area,
        Info,
        &["Area contains an Evocator of Beidat"],
    ),
    rule(
        "area_ktash_evocator",
        "크타쉬 환기자",
        Area,
        Info,
        &["Area contains an Evocator of K'Tash"],
    ),
    rule(
        "area_ghorr_evocator",
        "고르 환기자",
        Area,
        Info,
        &["Area contains an Evocator of Ghorr"],
    ),
    rule(
        "area_delirium_mirror",
        "환영의 거울",
        Area,
        Info,
        &["지역에 환영의 거울", "Area contains a Mirror of Delirium"],
    ),
    rule(
        "ground_effects",
        "지대 효과",
        Area,
        Info,
        &[
            "용암 지대 존재",
            "화염 지대 존재",
            "얼음 지대 존재",
            "냉각 지대 존재",
            "감전 지대 존재",
            "신성화 지대 존재",
            "훼손된 지대 존재",
            "patches of Burning Ground",
            "patches of Chilled Ground",
            "patches of Shocked Ground",
            "patches of Consecrated Ground",
            "patches of Desecrated Ground",
        ],
    ),
    rule(
        "monster_suppress",
        "몬스터 주문 피해 억제",
        Monsters,
        Info,
        &[
            "몬스터의 주문 피해 억제 확률",
            "몬스터가 억제된 주문 피해의",
            "Monsters have +#% chance to Suppress Spell Damage",
            "Monsters prevent +#% of Suppressed Spell Damage",
        ],
    ),
    rule(
        "monster_life",
        "몬스터 생명력 증폭",
        Monsters,
        Info,
        &[
            "몬스터의 생명력 #% 증폭",
            "몬스터의 생명력 #% 증가",
            "more Monster Life",
            "increased Monster Life",
            "Monsters have #% more Life",
        ],
    ),
];

pub fn all_rules() -> &'static [MapModRule] {
    RULES
}

/// Per-character danger choices keyed by rule id, made from the map info popup.
pub type MapModOverrides = BTreeMap<String, ModDanger>;

/// Danger of a rule when the character has no choice of its own.
pub fn global_danger(id: &str, settings: &MapInfoSettings) -> Option<ModDanger> {
    RULES
        .iter()
        .find(|rule| rule.id == id)
        .map(|rule| effective_danger(rule, settings))
}

fn normalize(text: &str, normalized: &mut String) {
    normalized.clear();
    if text.is_ascii() {
        for &b in text.as_bytes() {
            if !b.is_ascii_whitespace()
                && b != 0x0b
                && !b.is_ascii_digit()
                && !matches!(
                    b,
                    b'#' | b'+' | b'-' | b'%' | b',' | b'.' | b'\'' | b'(' | b')'
                )
            {
                normalized.push(char::from(b.to_ascii_lowercase()));
            }
        }
        return;
    }
    for ch in text.chars() {
        if ch.is_ascii() {
            let b = ch as u8;
            if !b.is_ascii_whitespace()
                && b != 0x0b
                && !b.is_ascii_digit()
                && !matches!(
                    b,
                    b'#' | b'+' | b'-' | b'%' | b',' | b'.' | b'\'' | b'(' | b')'
                )
            {
                normalized.push(char::from(b.to_ascii_lowercase()));
            }
        } else if !ch.is_whitespace() && !matches!(ch, '−' | '–' | '—' | '’') {
            if ('가'..='힣').contains(&ch) {
                normalized.push(ch);
            } else {
                normalized.extend(ch.to_lowercase());
            }
        }
    }
}

struct CompiledPatterns {
    set: regex::RegexSet,
    pattern_to_rule: Vec<usize>,
}

static PATTERNS: LazyLock<CompiledPatterns> = LazyLock::new(|| {
    let mut normalized = String::new();
    let mut patterns = Vec::new();
    let mut pattern_to_rule = Vec::new();
    for (index, rule) in RULES.iter().enumerate() {
        for pattern in rule.patterns {
            normalize(pattern, &mut normalized);
            patterns.push(regex::escape(&normalized));
            pattern_to_rule.push(index);
        }
    }
    CompiledPatterns {
        set: regex::RegexSet::new(patterns).expect("map mod patterns are escaped literals"),
        pattern_to_rule,
    }
});

pub fn effective_danger(rule: &MapModRule, settings: &MapInfoSettings) -> ModDanger {
    let contains = |ids: &[String]| ids.iter().any(|id| id == rule.id);
    if contains(&settings.ignored) {
        ModDanger::Safe
    } else if contains(&settings.critical) {
        Critical
    } else if contains(&settings.warn) {
        Warn
    } else {
        rule.default_danger
    }
}

fn leading_integer<T: std::str::FromStr>(value: &str) -> Option<T> {
    let value = value.trim_start();
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    let end = value.len() - digits.len() + digits.bytes().take_while(u8::is_ascii_digit).count();
    value[..end].parse().ok()
}

fn is_usage(line: &str) -> bool {
    [
        "travel to this map",
        "travel to a map",
        "maps can only be used once",
        "while viewing your atlas",
        "right-click this item to pinpoint",
        "지도를 지도 장치에",
        "개인 지도 장치",
        "전용 지도 장치에서",
        "지도는 한 번만",
        "지도는 1회만",
        "지도를 한 번만",
        "아틀라스를 보는 동안",
    ]
    .iter()
    .any(|prefix| starts_with_ignore_ascii_case(line, prefix))
}

fn starts_with_ignore_ascii_case(line: &str, prefix: &str) -> bool {
    line.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn is_status(line: &str) -> bool {
    let line = line.trim();
    matches!(line, "미확인" | "타락" | "복제됨" | "분열됨")
        || line.eq_ignore_ascii_case("unidentified")
        || line.eq_ignore_ascii_case("corrupted")
        || line.eq_ignore_ascii_case("mirrored")
        || line.eq_ignore_ascii_case("split")
}

fn is_stash_note(line: &str) -> bool {
    line.trim_start()
        .split_once(':')
        .is_some_and(|(label, _)| label == "메모" || label.eq_ignore_ascii_case("note"))
}

pub fn parse_map(item: &ItemText, clip: &str, settings: &MapInfoSettings) -> Option<MapReport> {
    if !settings.enabled || item.class.as_str() != "Map" {
        return None;
    }

    let mut report = MapReport {
        title: item.name.clone(),
        item_rarity: item.rarity.clone(),
        tier: None,
        quantity: None,
        atlas_loot: None,
        rarity: None,
        pack_size: None,
        unidentified: item.unidentified.unwrap_or(false),
        corrupted: false,
        explicit_lines: 0,
        mods: Vec::new(),
        unknown_mods: Vec::new(),
    };

    let lines: Vec<_> = clip
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let mut blocks = lines
        .split(|line| line.trim() == "--------")
        .filter(|block| !block.first().is_some_and(|line| is_stash_note(line)))
        .peekable();
    if lines.iter().any(|line| line.trim() == "--------")
        && blocks.peek().is_some_and(|block| {
            block.first().is_some_and(|line| {
                ["item class:", "아이템 종류:", "rarity:", "아이템 희귀도:"]
                    .iter()
                    .any(|prefix| starts_with_ignore_ascii_case(line.trim(), prefix))
            })
        })
    {
        blocks.next();
    }

    let mut matched = vec![None; RULES.len()];
    let mut seen_explicit = false;
    let mut normalized = String::new();
    while let Some(block) = blocks.next() {
        // 고유 지도는 모드와 사용 안내 사이에 별도의 플레이버 블록을 둔다.
        let flavor = item.rarity == Some(Rarity::Unique)
            && seen_explicit
            && !block.iter().any(|line| is_status(line))
            && blocks
                .clone()
                .find(|next| next.iter().any(|line| !is_status(line)))
                .is_some_and(|next| next.first().is_some_and(|line| is_usage(line.trim())));
        if flavor {
            continue;
        }
        let mut in_implicit_header = false;
        for &raw_line in block {
            if is_stash_note(raw_line) {
                continue;
            }
            let line = raw_line.trim();
            if line == "미확인" || line.eq_ignore_ascii_case("unidentified") {
                report.unidentified = true;
                continue;
            }
            if line == "타락" || line.eq_ignore_ascii_case("corrupted") {
                report.corrupted = true;
                continue;
            }
            if is_status(line) {
                continue;
            }
            if is_usage(line) {
                break;
            }
            let (label, value) = line.split_once(':').unwrap_or_default();
            let label = label.trim_end();
            let is_label = |english, korean| label.eq_ignore_ascii_case(english) || label == korean;
            match label {
                _ if is_label("map tier", "지도 등급") => report.tier = leading_integer(value),
                _ if is_label("item quantity", "아이템 수량") => {
                    report.quantity = leading_integer(value)
                }
                _ if is_label("atlas drops", "아틀라스 획득물") => {
                    report.atlas_loot = leading_integer(value)
                }
                _ if is_label("item rarity", "아이템 희귀도") => {
                    report.rarity = leading_integer(value)
                }
                _ if is_label("monster pack size", "몬스터 무리 규모") || label == "무리 규모" =>
                {
                    report.pack_size = leading_integer(value);
                }
                _ if [
                    "item class",
                    "아이템 종류",
                    "rarity",
                    "item level",
                    "아이템 레벨",
                    "monster level",
                    "몬스터 레벨",
                    "지역 레벨",
                    "area level",
                    "quality",
                    "퀄리티",
                    "품질",
                    "guild character",
                    "길드 문자",
                    "completion reward",
                    "완료 보상",
                    "requirements",
                    "요구 사항",
                    "delirium reward type",
                ]
                .iter()
                .any(|header| label.eq_ignore_ascii_case(header)) => {}
                _ => {
                    if line.starts_with('{') {
                        in_implicit_header =
                            line.to_ascii_lowercase().contains("implicit") || line.contains("고정");
                        continue;
                    }
                    if line.starts_with(['(', '"', '“'])
                        || item.name == raw_line.trim()
                        || item.base.as_deref() == Some(raw_line.trim())
                    {
                        continue;
                    }
                    let explicit = !in_implicit_header
                        && !line.rsplit_once('(').is_some_and(|(_, suffix)| {
                            suffix.eq_ignore_ascii_case("implicit)") || suffix == "고정)"
                        });
                    if explicit {
                        seen_explicit = true;
                        report.explicit_lines += 1;
                    }
                    normalize(line, &mut normalized);
                    let matches = PATTERNS.set.matches(&normalized);
                    for pattern in matches.iter() {
                        let index = PATTERNS.pattern_to_rule[pattern];
                        let rule = &RULES[index];
                        matched[index].get_or_insert_with(|| MatchedMod {
                            id: rule.id,
                            label: rule.label,
                            category: rule.category,
                            danger: effective_danger(rule, settings),
                            raw_line: raw_line.to_owned(),
                        });
                    }
                    if !matches.matched_any() {
                        report
                            .unknown_mods
                            .push(raw_line.replace(['\r', '\n'], " "));
                    }
                }
            }
        }
    }
    // Stable sort preserves rule order for mods with the same danger.
    report.mods = matched.into_iter().flatten().collect();
    report.mods.sort_by_key(|modifier| Reverse(modifier.danger));
    Some(report)
}
