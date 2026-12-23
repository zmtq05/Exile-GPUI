use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use aho_corasick::AhoCorasick;

use crate::game::Game;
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
    /// 이 규칙에 걸린 원문 줄. 한 규칙에 서로 다른 줄이 여럿 걸리면 줄바꿈으로 모두 잇는다.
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
    /// PoE2 경로석일 때만 `Some`이다.
    pub waystone: Option<WaystoneRolls>,
    pub unidentified: bool,
    pub corrupted: bool,
    pub explicit_lines: usize,
    pub mods: Vec<MatchedMod>,
    pub unknown_mods: Vec<String>,
}

/// PoE2 경로석 머리말의 몬스터, 보상 배율과 부활 횟수.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WaystoneRolls {
    pub monster_rarity: Option<i32>,
    pub monster_effectiveness: Option<i32>,
    pub waystone_chance: Option<i32>,
    pub revives: Option<i32>,
}

impl MapReport {
    pub fn is_uncertain(&self) -> bool {
        self.unidentified || !self.unknown_mods.is_empty()
    }

    pub fn apply_overrides_and_sort(&mut self, overrides: &MapModOverrides) {
        for modifier in &mut self.mods {
            modifier.danger = overrides
                .get(modifier.id)
                .copied()
                .unwrap_or_else(|| default_danger(modifier.id).unwrap_or(ModDanger::Safe));
        }
        self.mods.sort_by_key(|modifier| Reverse(modifier.danger));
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
#[serde(from = "RawMapInfoSettings")]
pub struct MapInfoSettings {
    pub enabled: bool,
    pub min_quantity: u32,
    pub min_rarity: u32,
    pub min_pack_size: u32,
    /// 다시 보기 키를 누르는 동안만 보여 준다. 끄면 누를 때마다 열고 닫는다.
    pub recall_hold: bool,
}

#[derive(serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawMapInfoSettings {
    enabled: bool,
    #[serde(
        default,
        deserialize_with = "crate::settings::validate::map_roll_threshold"
    )]
    min_quantity: u32,
    #[serde(
        default,
        deserialize_with = "crate::settings::validate::map_roll_threshold"
    )]
    min_rarity: u32,
    #[serde(
        default,
        deserialize_with = "crate::settings::validate::map_roll_threshold"
    )]
    min_pack_size: u32,
    recall_hold: bool,
    critical: Vec<String>,
    warn: Vec<String>,
    ignored: Vec<String>,
}

impl Default for RawMapInfoSettings {
    fn default() -> Self {
        let defaults = MapInfoSettings::default();
        Self {
            enabled: defaults.enabled,
            min_quantity: defaults.min_quantity,
            min_rarity: defaults.min_rarity,
            min_pack_size: defaults.min_pack_size,
            recall_hold: defaults.recall_hold,
            critical: Vec::new(),
            warn: Vec::new(),
            ignored: Vec::new(),
        }
    }
}

impl From<RawMapInfoSettings> for MapInfoSettings {
    fn from(raw: RawMapInfoSettings) -> Self {
        let _ = (raw.critical, raw.warn, raw.ignored);
        Self {
            enabled: raw.enabled,
            min_quantity: raw.min_quantity,
            min_rarity: raw.min_rarity,
            min_pack_size: raw.min_pack_size,
            recall_hold: raw.recall_hold,
        }
    }
}

impl Default for MapInfoSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            min_quantity: 0,
            min_rarity: 0,
            min_pack_size: 0,
            recall_hold: true,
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

static POE1_RULES: &[MapModRule] = &[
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
        "막기, 억제 약화",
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
            "to amount of Suppressed Spell Damage Prevented",
        ],
    ),
    rule(
        "less_armour",
        "방어도 감폭",
        Player,
        Warn,
        &["플레이어의 방어도 #% 감폭", "Players have #% less Armour"],
    ),
    rule(
        "less_defences",
        "방어력 감폭",
        Player,
        Warn,
        &["플레이어의 방어력 #% 감폭", "Players have #% less Defences"],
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
            "추가 무작위 원소 피해로 획득",
            "as Extra Damage of a random Element",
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
        "명중 시 중독, 출혈",
        Monsters,
        Info,
        &[
            "확률로 적 중독 유발",
            "확률로 적 출혈 유발",
            "확률로 중독 유발",
            "확률로 출혈 유발",
            "명중 시 중독 유발",
            "명중 시 출혈 유발",
            "공격 명중 시 중독",
            "명중 피해가 중독 유발 가능",
            "중독 지속시간 #% 증가",
            "Poison on Hit",
            "Bleed on Hit",
            "cause Bleeding on Hit",
            "Hits can Poison",
            "increased Poison Duration",
        ],
    ),
    rule(
        "withered",
        "명중 시 위축",
        Monsters,
        Warn,
        &[
            "명중 시 #초 동안 위축 유발",
            "inflict Withered for # seconds on Hit",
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
    // 3.30 "Area contains..." 콘텐츠 모드(Exile-UI 091~099). 한국어는 게임 데이터 문장의
    // "지역에 …" 앞부분까지 넣어, 같은 명사가 든 다른 문장은 잡지 않는다.
    rule(
        "area_pandemonium_sentinel",
        "대혼란 파수꾼",
        Area,
        Info,
        &[
            "지역에 묻힌 대혼란 파수꾼",
            "Area contains a buried Pandemonium Sentinel",
        ],
    ),
    rule(
        "area_apex_sentinel",
        "거물 파수꾼",
        Area,
        Info,
        &[
            "지역에 묻힌 거물 파수꾼",
            "Area contains a buried Apex Sentinel",
        ],
    ),
    rule(
        "area_stalker_sentinel",
        "추적자 파수꾼",
        Area,
        Info,
        &[
            "지역에 묻힌 추적자 파수꾼",
            "Area contains a buried Stalker Sentinel",
        ],
    ),
    rule(
        "area_mirage",
        "허상",
        Area,
        Info,
        &["지역에 허상", "Area contains a Mirage"],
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
        &[
            "지역에 베이다트의 환기자",
            "Area contains an Evocator of Beidat",
        ],
    ),
    rule(
        "area_ktash_evocator",
        "크타쉬 환기자",
        Area,
        Info,
        &[
            "지역에 크타쉬의 환기자",
            "Area contains an Evocator of K'Tash",
        ],
    ),
    rule(
        "area_ghorr_evocator",
        "고르 환기자",
        Area,
        Info,
        &["지역에 고르의 환기자", "Area contains an Evocator of Ghorr"],
    ),
    rule(
        "area_delirium_mirror",
        "환영의 거울",
        Area,
        Info,
        &["지역에 환영의 거울", "Area contains a Mirror of Delirium"],
    ),
    rule(
        "area_totems",
        "다수의 토템",
        Area,
        Info,
        &["지역에 다수의 토템", "Area contains many Totems"],
    ),
    rule(
        "monster_variety",
        "몬스터 종류 증가",
        Monsters,
        Info,
        &[
            "등장하는 몬스터 종류 증가",
            "Area has increased monster variety",
        ],
    ),
    rule(
        "corrupted_implicit",
        "타락 고정 속성",
        Area,
        Info,
        &[
            "지역에 방어되는 정교한 바알 그릇",
            "고유 몬스터가 타락한 아이템을 떨어뜨림",
            "바알 스킬에 영혼 획득 방지가 적용되지 않음",
            "아틀라스 패시브 스킬의 효과 #% 증가",
            "할당되지 않은 무작위 주요 아틀라스 패시브 스킬 추가",
            "additional guarded Exquisite Vaal Vessel",
            "Unique Monsters drop Corrupted Items",
            "Vaal Skills do not apply Soul Gain Prevention",
            "Atlas Passives have #% increased Effect on Area",
            "additional random Unallocated Notable Atlas Passives",
        ],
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
    rule(
        "monster_res",
        "몬스터 원소, 카오스 저항",
        Monsters,
        Info,
        &[
            "몬스터의 원소 저항 +#%",
            "몬스터의 카오스 저항 +#%",
            "Monster Elemental Resistances",
            "Monster Chaos Resistance",
        ],
    ),
    rule(
        "monster_phys_res",
        "몬스터 물리 피해 감소",
        Monsters,
        Info,
        &[
            "몬스터의 물리 피해 감소 +#%",
            "Monster Physical Damage Reduction",
        ],
    ),
    rule(
        "monster_extra_es",
        "생명력을 에너지 보호막으로 추가",
        Monsters,
        Info,
        &[
            "최대 생명력의 #%를 추가 에너지 보호막 최대치로 획득",
            "of Maximum Life as Extra Maximum Energy Shield",
        ],
    ),
    rule(
        "monster_crit_res",
        "치명타 추가 피해 감소",
        Monsters,
        Info,
        &[
            "치명타로 받는 추가 피해 #% 감소",
            "reduced Extra Damage from Critical Strikes",
        ],
    ),
    rule(
        "monster_less_curse",
        "몬스터 저주 효과 감폭",
        Monsters,
        Info,
        &[
            "몬스터에게 걸리는 저주 효과 #% 감폭",
            "less effect of Curses on Monsters",
        ],
    ),
    rule(
        "monster_avoid_dot",
        "중독, 꿰뚫기, 출혈 회피",
        Monsters,
        Info,
        &[
            "확률로 중독, 꿰뚫기, 출혈 회피",
            "chance to avoid Poison, Impale, and Bleeding",
        ],
    ),
    rule(
        "monster_ele_ailments",
        "명중 시 점화, 동결, 감전",
        Monsters,
        Warn,
        &[
            "점화, 동결, 감전 유발",
            "Ignite, Freeze and Shock on Hit",
            "All Monster Damage can Ignite, Freeze and Shock",
        ],
    ),
    rule(
        "monster_always_ignite",
        "적중 시 항상 점화",
        Monsters,
        Warn,
        &["적중 피해가 항상 점화 유발", "Hits always Ignites"],
    ),
    rule(
        "monster_impale",
        "명중 시 꿰뚫기",
        Monsters,
        Info,
        &["명중 시 #%의 확률로 꿰뚫음", "chance to Impale on Hit"],
    ),
    rule(
        "monster_on_hit_debuffs",
        "명중 시 힘줄 절단, 실명, 이동 방해",
        Monsters,
        Info,
        &[
            "공격 명중 시 힘줄 절단 유발",
            "명중 시 실명 유발",
            "주문 명중 시 이동 방해 유발",
            "Maim on Hit with Attacks",
            "Blind on Hit",
            "Hinder on Hit with Spells",
        ],
    ),
    rule(
        "monster_charges",
        "몬스터 충전 획득",
        Monsters,
        Info,
        &[
            "명중 시 격분 충전 획득",
            "명중 시 권능 충전 획득",
            "명중 시 인내 충전 획득",
            "피격 시 인내 충전 획득",
            "격분 충전 최대치 +#",
            "권능 충전 최대치 +#",
            "인내 충전 최대치 +#",
            "gain a Frenzy Charge on Hit",
            "gain a Power Charge on Hit",
            "gain an Endurance Charge on Hit",
            "gain an Endurance Charge when hit",
            "to Maximum Endurance Charges",
            "to Maximum Frenzy Charges",
            "to Maximum Power Charges",
        ],
    ),
    rule(
        "monster_steal_charges",
        "몬스터 충전 강탈",
        Monsters,
        Info,
        &[
            "명중 시 권능, 격분, 인내 충전 강탈",
            "steal Power, Frenzy and Endurance charges on Hit",
        ],
    ),
    rule(
        "monster_immunities",
        "기절, 도발, 감속 면역",
        Monsters,
        Info,
        &[
            "몬스터 기절 면역",
            "몬스터 도발 면역",
            "동작 속도가 기본 수치 밑으로 내려가지 않음",
            "이동 속도가 기본 수치 밑으로 내려가지 않음",
            "Monsters cannot be Stunned",
            "Monsters cannot be Taunted",
            "Action Speed cannot be modified to below Base Value",
            "Movement Speed cannot be modified to below Base Value",
        ],
    ),
    rule(
        "monster_ele_pen",
        "몬스터 원소 저항 관통",
        Monsters,
        Warn,
        &[
            "몬스터 피해가 #%의 원소 저항 관통",
            "Monster Damage Penetrates #% Elemental Resistances",
        ],
    ),
    rule(
        "monster_accuracy",
        "몬스터 정확도 증가",
        Monsters,
        Info,
        &[
            "몬스터의 정확도 #% 증가",
            "Monsters have #% increased Accuracy Rating",
        ],
    ),
    rule(
        "monster_aoe",
        "몬스터 효과 범위 증가",
        Monsters,
        Info,
        &[
            "몬스터의 효과 범위 #% 증가",
            "Monsters have #% increased Area of Effect",
        ],
    ),
    rule(
        "monster_chain",
        "몬스터 스킬 연쇄",
        Monsters,
        Info,
        &[
            "스킬 #회 추가 연쇄",
            "투사체가 지형과 충돌 시 연쇄 가능",
            "skills Chain # additional times",
            "Projectiles can Chain when colliding with Terrain",
        ],
    ),
    rule(
        "monster_block",
        "몬스터 공격 막기",
        Monsters,
        Info,
        &["공격 피해 막기 확률 +#%", "Chance to Block Attack Damage"],
    ),
    rule(
        "monster_debuff_expiry",
        "몬스터 디버프 빠른 만료",
        Monsters,
        Info,
        &[
            "몬스터에게 적용되는 디버프가 #% 더 빠르게 만료",
            "Debuffs on Monsters expire #% faster",
        ],
    ),
    rule(
        "rare_monsters",
        "희귀 몬스터 강화",
        Monsters,
        Warn,
        &[
            "희귀 몬스터 수 #% 증가",
            "희귀 몬스터가 각각 속성 #개 추가 보유",
            "희귀 몬스터가 폭발성 중심부 보유",
            "희귀 몬스터가 사망 시 일시적으로 부활",
            "희귀 몬스터가 쉐이퍼의 손길에 닿음",
            "희귀 몬스터가 사망 시 #%의 확률로 분쇄됨",
            "increased number of Rare Monsters",
            "Rare Monsters each have # additional Modifier",
            "Rare Monsters have Volatile Cores",
            "Temporarily Revive on death",
            "Rare monsters in area are Shaper-Touched",
            "chance for Rare Monsters to Fracture on death",
        ],
    ),
    rule(
        "magic_monsters",
        "마법 몬스터 증가",
        Monsters,
        Info,
        &["마법 몬스터 #% 증가", "increased Magic Monsters"],
    ),
    rule(
        "monster_habitat",
        "몬스터 종류 지정",
        Monsters,
        Info,
        &["서식", "광신도 거주", "광신자 거주", "Area is inhabited by"],
    ),
    rule(
        "unique_shrine_buff",
        "고유 몬스터 성소 버프",
        Monsters,
        Warn,
        &[
            "고유 몬스터가 무작위 성소 버프",
            "Unique Monsters have a random Shrine Buff",
        ],
    ),
    rule(
        "boss_stronger",
        "고유 보스 강화",
        Bosses,
        Info,
        &[
            "고유 보스가 주는 피해 #% 증가",
            "고유 보스의 공격 및 시전 속도 #% 증가",
            "고유 보스의 생명력 #% 증가",
            "고유 보스의 효과 범위 #% 증가",
            "Unique Boss deals #% increased Damage",
            "Unique Boss has #% increased Attack and Cast Speed",
            "Unique Boss has #% increased Life",
            "Unique Boss has #% increased Area of Effect",
        ],
    ),
    rule(
        "boss_extra",
        "추가 보스, 메이븐 개입",
        Bosses,
        Warn,
        &[
            "지도 보스가 결합 보스 대동",
            "메이븐이 모든 보스를 한꺼번에 내보냄",
            "메이븐이 플레이어를 방해함",
            "Map Boss is accompanied by a Synthesis Boss",
            "Maven releases all Bosses at once",
            "The Maven interferes with Players",
        ],
    ),
    rule(
        "area_hazards",
        "지역 위험 요소",
        Area,
        Warn,
        &[
            "지역에 미궁 위해 요소 등장",
            "지역에 불안정한 촉수 마귀 등장",
            "징표 찍힌 지대",
            "지역에 작열의 총주교의 룬 등장",
            "지역에 질식의 구체 등장",
            "피얼룩 톱날에 습격당함",
            "플라스크 사용 시 유성의 대상이 됨",
            "명중 시 탐욕스러운 덩굴 #개 유발",
            "Area contains Labyrinth Hazards",
            "Area contains Unstable Tentacle Fiends",
            "patches of moving Marked Ground",
            "Area contains Runes of the Searing Exarch",
            "Area contains Drowning Orbs",
            "assaulted by Bloodstained Sawblades",
            "targeted by a Meteor when they use a Flask",
            "Grasping Vines on Hit",
        ],
    ),
    rule(
        "auras_on_enemies",
        "플레이어 오라가 적에게도 적용",
        Player,
        Warn,
        &[
            "동료에게 영향을 주는 플레이어의 오라 스킬이 적에게도 영향을 줌",
            "Auras from Player Skills which affect Allies also affect Enemies",
        ],
    ),
    rule(
        "player_buff_expiry",
        "플레이어 버프 빠른 만료",
        Player,
        Warn,
        &[
            "플레이어에게 적용되는 버프가 #% 더 빠르게 만료",
            "Buffs on Players expire #% faster",
        ],
    ),
    rule(
        "less_flask",
        "플라스크 충전, 효과 감소",
        Player,
        Warn,
        &[
            "플레이어의 플라스크 충전량 #% 감소",
            "플레이어에게 적용되는 플라스크 효과 #% 감폭",
            "Players gain #% reduced Flask Charges",
            "less effect of Flasks applied to them",
        ],
    ),
    rule(
        "less_accuracy",
        "플레이어 정확도 감폭",
        Player,
        Info,
        &[
            "플레이어의 정확도 #% 감폭",
            "Players have #% less Accuracy Rating",
        ],
    ),
    rule(
        "less_player_aoe",
        "플레이어 효과 범위 감폭",
        Player,
        Info,
        &[
            "플레이어의 효과 범위 #% 감폭",
            "Players have #% less Area of Effect",
        ],
    ),
    rule(
        "no_exposure",
        "노출 유발 불가",
        Player,
        Info,
        &[
            "플레이어가 노출 유발 불가",
            "Players cannot inflict Exposure",
        ],
    ),
];

// PoE2 1.0 경로석 모드. 한국어는 poe2db kr 경로석 모드 목록(1.0), 영어는 상류
// Exile-UI `map-info 2.txt`에서 옮겼다. 카카오 `Ctrl+C` 표본과 대조하지 않았다.
static POE2_RULES: &[MapModRule] = &[
    rule(
        "poe2_max_res",
        "최대 저항 감소",
        Player,
        Critical,
        &["플레이어 저항 최대치", "maximum Player Resistances"],
    ),
    rule(
        "poe2_less_recovery",
        "회복 속도 감폭",
        Player,
        Critical,
        &[
            "생명력 및 에너지 보호막 회복 속도",
            "less Recovery Rate of Life and Energy Shield",
        ],
    ),
    rule(
        "poe2_less_cdr",
        "재사용 대기시간 회복 감폭",
        Player,
        Warn,
        &[
            "플레이어의 재사용 대기시간 회복 속도",
            "less Cooldown Recovery Rate",
        ],
    ),
    rule(
        "poe2_flask_charges",
        "플라스크 충전량 감소",
        Player,
        Warn,
        &["플레이어의 플라스크 충전량", "reduced Flask Charges"],
    ),
    rule(
        "poe2_temp_chains",
        "시간의 사슬 저주",
        Player,
        Warn,
        &["시간의 사슬 저주에 걸림", "Cursed with Temporal Chains"],
    ),
    rule(
        "poe2_ele_weakness",
        "원소 약화 저주",
        Player,
        Warn,
        &["원소 약화 저주에 걸림", "Cursed with Elemental Weakness"],
    ),
    rule(
        "poe2_enfeeble",
        "쇠약화 저주",
        Player,
        Warn,
        &["쇠약화 저주에 걸림", "Cursed with Enfeeble"],
    ),
    rule(
        "poe2_less_curse",
        "몬스터 저주 효과 감폭",
        Player,
        Info,
        &[
            "몬스터에게 적용되는 저주 효과",
            "less effect of Curses on Monsters",
        ],
    ),
    rule(
        "poe2_ele_pen",
        "몬스터 원소 저항 관통",
        Monsters,
        Warn,
        &["원소 저항 관통", "Penetrates # Elemental Resistances"],
    ),
    rule(
        "poe2_extra_dmg",
        "몬스터 추가 속성 피해",
        Monsters,
        Warn,
        &[
            "추가 화염 피해로 줌",
            "추가 냉기 피해로 줌",
            "추가 번개 피해로 줌",
            "추가 카오스 피해로 줌",
            "of Damage as Extra Fire",
            "of Damage as Extra Cold",
            "of Damage as Extra Lightning",
            "of Damage as Extra Chaos",
        ],
    ),
    rule(
        "poe2_crit",
        "몬스터 치명타 강화",
        Monsters,
        Warn,
        &[
            "몬스터의 치명타 명중 확률",
            "몬스터의 치명타 피해 보너스",
            "increased Critical Hit Chance",
            "Critical Damage Bonus",
        ],
    ),
    rule(
        "poe2_extra_proj",
        "추가 투사체",
        Monsters,
        Warn,
        &["투사체 #개 추가 발사", "additional Projectiles"],
    ),
    rule(
        "poe2_ele_ailment",
        "원소 상태 이상 적용 증가",
        Monsters,
        Warn,
        &[
            "몬스터의 원소 상태 이상 적용",
            "increased Elemental Ailment Application",
        ],
    ),
    rule(
        "poe2_armour_break",
        "방어구 파괴",
        Monsters,
        Info,
        &["와 동일한 방어구 파괴", "Monsters Break Armour"],
    ),
    rule(
        "poe2_monster_damage",
        "몬스터 피해 증가",
        Monsters,
        Info,
        &["몬스터 피해 #% 증가", "increased Monster Damage"],
    ),
    rule(
        "poe2_monster_speed",
        "몬스터 속도 증가",
        Monsters,
        Info,
        &[
            "몬스터의 공격, 시전 및 이동 속도",
            "increased Attack, Cast and Movement Speed",
        ],
    ),
    rule(
        "poe2_monster_life",
        "몬스터 생명력 증폭",
        Monsters,
        Info,
        &["몬스터의 생명력", "more Monster Life"],
    ),
    rule(
        "poe2_monster_res",
        "몬스터 원소 저항",
        Monsters,
        Info,
        &["몬스터의 원소 저항", "Monster Elemental Resistances"],
    ),
    rule(
        "poe2_armoured",
        "장갑 몬스터",
        Monsters,
        Info,
        &["장갑을 두른 몬스터", "Monsters are Armoured"],
    ),
    rule(
        "poe2_evasive",
        "회피 몬스터",
        Monsters,
        Info,
        &["회피하는 몬스터", "Monsters are Evasive"],
    ),
    rule(
        "poe2_extra_es",
        "생명력을 에너지 보호막으로 추가",
        Monsters,
        Info,
        &[
            "추가 에너지 보호막 최대치로 획득",
            "Maximum Life as Extra Maximum Energy Shield",
        ],
    ),
    rule(
        "poe2_poison_bleed",
        "명중 시 중독, 출혈",
        Monsters,
        Info,
        &[
            "확률로 중독 유발",
            "확률로 출혈 유발",
            "chance to Poison on Hit",
            "chance to inflict Bleeding on Hit",
        ],
    ),
    rule(
        "poe2_thresholds",
        "상태 이상, 기절 한계치 증가",
        Monsters,
        Info,
        &[
            "몬스터의 상태 이상 한계치",
            "몬스터의 기절 한계치",
            "increased Ailment Threshold",
            "increased Stun Threshold",
        ],
    ),
    rule(
        "poe2_accuracy",
        "몬스터 정확도 증가",
        Monsters,
        Info,
        &["몬스터의 정확도", "increased Accuracy Rating"],
    ),
    rule(
        "poe2_stun_buildup",
        "몬스터 기절 축적 증가",
        Monsters,
        Info,
        &["몬스터의 기절 축적", "increased Stun Buildup"],
    ),
    rule(
        "poe2_aoe",
        "몬스터 효과 범위 증가",
        Monsters,
        Info,
        &[
            "몬스터의 효과 범위",
            "Monsters have # increased Area of Effect",
        ],
    ),
    rule(
        "poe2_crit_res",
        "치명타 추가 피해 감소",
        Monsters,
        Info,
        &[
            "치명타 명중으로 받는 추가 피해",
            "reduced Extra Damage from Critical Hits",
        ],
    ),
    rule(
        "poe2_rare_mods",
        "희귀 몬스터 속성 추가",
        Monsters,
        Info,
        &[
            "희귀 몬스터가 속성 부여 #개 추가 보유",
            "Rare Monsters have # additional Modifier",
        ],
    ),
    rule(
        "poe2_ground",
        "지대 효과",
        Area,
        Info,
        &[
            "점화 지대 존재",
            "얼음 지대 존재",
            "감전 지대 존재",
            "patches of Ignited Ground",
            "patches of Chilled Ground",
            "patches of Shocked Ground",
        ],
    ),
];

/// 경로석 모드 줄 중 보상 배율만 적힌 줄. 머리말 수치로 이미 보이므로 위험도 판정에서 뺀다.
/// 끝의 "증가"나 "증폭"을 떼고 정규화한 줄 전체와 비교한다.
const POE2_REWARD_LINES: &[&str] = &[
    "지역에서 발견하는 경로석",
    "이 지역에서 발견하는 아이템의 희귀도",
    "무리 규모",
    "몬스터의 효율",
    "마법 및 희귀 몬스터",
    "희귀 몬스터",
    "희귀 몬스터가 몬스터 속성을 보유할 확률",
    "increased Waystones found in Area",
    "increased Rarity of Items found in this Area",
    "increased Pack size",
    "increased Magic Monsters",
    "increased number of Rare Monsters",
];

pub fn rules(game: Game) -> &'static [MapModRule] {
    match game {
        Game::Poe1 => POE1_RULES,
        Game::Poe2 => POE2_RULES,
    }
}

/// 빌드에 따라 위험도가 크게 달라지는 모드. 설정 화면에서 맨 위에 따로 모아 보여 준다.
pub fn build_dependent_rules(game: Game) -> impl Iterator<Item = &'static MapModRule> {
    let ids: &[&str] = match game {
        Game::Poe1 => &[
            "reflect_phys",
            "reflect_ele",
            "no_regen",
            "no_leech",
            "hexproof",
        ],
        Game::Poe2 => &["poe2_less_curse", "poe2_less_cdr", "poe2_flask_charges"],
    };
    rules(game)
        .iter()
        .filter(move |rule| ids.contains(&rule.id))
}

/// 설정 파일은 두 게임이 함께 쓰므로 어느 게임의 규칙이든 찾는다.
pub fn find_rule(id: &str) -> Option<&'static MapModRule> {
    Game::ALL
        .into_iter()
        .flat_map(rules)
        .find(|rule| rule.id == id)
}

pub type MapModOverrides = BTreeMap<String, ModDanger>;

pub fn default_danger(id: &str) -> Option<ModDanger> {
    find_rule(id).map(|rule| rule.default_danger)
}

pub fn cycle_danger(danger: ModDanger) -> ModDanger {
    use ModDanger::*;
    match danger {
        Safe => Info,
        Info => Warn,
        Warn => Critical,
        Critical => Safe,
    }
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
    matcher: AhoCorasick,
    pattern_to_rule: Vec<usize>,
}

fn compile(rules: &[MapModRule]) -> CompiledPatterns {
    let mut normalized = String::new();
    let mut patterns = Vec::new();
    let mut pattern_to_rule = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        for pattern in rule.patterns {
            normalize(pattern, &mut normalized);
            patterns.push(normalized.clone());
            pattern_to_rule.push(index);
        }
    }
    CompiledPatterns {
        matcher: AhoCorasick::new(patterns).expect("map mod literals fit in one matcher"),
        pattern_to_rule,
    }
}

static POE1_PATTERNS: LazyLock<CompiledPatterns> = LazyLock::new(|| compile(POE1_RULES));
static POE2_PATTERNS: LazyLock<CompiledPatterns> = LazyLock::new(|| compile(POE2_RULES));

static POE2_REWARDS: LazyLock<Vec<String>> = LazyLock::new(|| {
    POE2_REWARD_LINES
        .iter()
        .map(|line| {
            let mut normalized = String::new();
            normalize(line, &mut normalized);
            normalized
        })
        .collect()
});

fn is_reward_line(normalized: &str) -> bool {
    let stem = ["증가", "증폭"]
        .iter()
        .find_map(|suffix| normalized.strip_suffix(suffix))
        .unwrap_or(normalized);
    POE2_REWARDS.iter().any(|reward| reward == stem)
}

/// T17 지도의 보상 줄("지역에서 발견하는 화폐 #% 증폭", "#% more Maps found in Area").
/// 위험도와 무관하므로 인식하지 못한 모드로 세지 않는다.
fn is_poe1_reward_line(normalized: &str) -> bool {
    ["화폐", "지도", "실낱"]
        .iter()
        .any(|item| normalized.strip_prefix("지역에서발견하는") == Some(&format!("{item}증폭")))
        || ["currency", "maps", "threads"]
            .iter()
            .any(|item| normalized == format!("more{item}foundinarea"))
}

pub fn effective_danger(rule: &MapModRule, overrides: &MapModOverrides) -> ModDanger {
    overrides
        .get(rule.id)
        .copied()
        .unwrap_or(rule.default_danger)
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
        "can be used in a map device",
        "지도 장치에서 사용하면",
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

/// `지도 (7등급)`, `경로석 (15등급)`이나 `Waystone (Tier 15)`의 등급.
fn base_tier(base: &str) -> Option<u32> {
    let (_, inside) = base.rsplit_once('(')?;
    let digits = inside.trim_start_matches(|ch: char| !ch.is_ascii_digit());
    leading_integer(digits)
}

/// PoE1 지도. 3.30부터 일반 지도의 종류 ID는 `MapKey`이고 `Map`과 표시 이름이 같다.
pub fn parse_map(item: &ItemText, clip: &str, settings: &MapInfoSettings) -> Option<MapReport> {
    parse(Game::Poe1, item, clip, settings)
}

/// PoE2 경로석. 아이템 종류 ID는 PoE1 지도와 같은 `Map`이다.
pub fn parse_waystone(
    item: &ItemText,
    clip: &str,
    settings: &MapInfoSettings,
) -> Option<MapReport> {
    parse(Game::Poe2, item, clip, settings)
}

fn parse(game: Game, item: &ItemText, clip: &str, settings: &MapInfoSettings) -> Option<MapReport> {
    if !settings.enabled || !matches!(item.class.as_str(), "Map" | "MapKey") {
        return None;
    }
    let (rules, patterns) = match game {
        Game::Poe1 => (POE1_RULES, &*POE1_PATTERNS),
        Game::Poe2 => (POE2_RULES, &*POE2_PATTERNS),
    };

    let mut report = MapReport {
        title: item.name.clone(),
        item_rarity: item.rarity.clone(),
        tier: None,
        quantity: None,
        atlas_loot: None,
        rarity: None,
        pack_size: None,
        waystone: (game == Game::Poe2).then(WaystoneRolls::default),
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

    let mut matched: Vec<Option<MatchedMod>> = vec![None; rules.len()];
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
        let mut in_explicit_header = false;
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
            if let Some(rolls) = report.waystone.as_mut() {
                let slot = match label {
                    _ if is_label("monster rarity", "몬스터 희귀도") => {
                        Some(&mut rolls.monster_rarity)
                    }
                    _ if is_label("monster effectiveness", "몬스터 효율") => {
                        Some(&mut rolls.monster_effectiveness)
                    }
                    _ if is_label("waystone drop chance", "경로석 출현 확률") => {
                        Some(&mut rolls.waystone_chance)
                    }
                    _ if is_label("revives available", "부활 횟수") => Some(&mut rolls.revives),
                    _ => None,
                };
                if let Some(slot) = slot {
                    *slot = leading_integer(value);
                    continue;
                }
            }
            match label {
                _ if is_label("map tier", "지도 등급")
                    || is_label("waystone tier", "경로석 등급") =>
                {
                    report.tier = leading_integer(value)
                }
                _ if is_label("item quantity", "아이템 수량") => {
                    report.quantity = leading_integer(value)
                }
                _ if is_label("atlas drops", "아틀라스 획득물") => {
                    report.atlas_loot = leading_integer(value)
                }
                _ if is_label("item rarity", "아이템 희귀도") => {
                    report.rarity = leading_integer(value)
                }
                _ if is_label("monster pack size", "몬스터 무리 규모")
                    || is_label("pack size", "무리 규모") =>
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
                    "reward",
                    "보상",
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
                        // 고급 복사는 모드 하나에 머리줄 하나를 둔다. 여러 줄짜리 모드를 한 번만 센다.
                        in_explicit_header = game == Game::Poe2 && !in_implicit_header;
                        if in_explicit_header {
                            seen_explicit = true;
                            report.explicit_lines += 1;
                        }
                        continue;
                    }
                    if line.starts_with(['(', '"', '“'])
                        || item.name == raw_line.trim()
                        || item.base.as_deref() == Some(raw_line.trim())
                    {
                        continue;
                    }
                    let suffix = line.rsplit_once('(').map(|(_, suffix)| suffix);
                    normalize(line, &mut normalized);
                    let reward = match game {
                        Game::Poe1 => is_poe1_reward_line(&normalized),
                        Game::Poe2 => is_reward_line(&normalized),
                    };
                    if reward {
                        continue;
                    }
                    let explicit = !in_implicit_header
                        && !suffix.is_some_and(|suffix| {
                            ["implicit)", "enchant)"]
                                .iter()
                                .any(|tag| suffix.eq_ignore_ascii_case(tag))
                                || suffix == "고정)"
                                || suffix == "인챈트)"
                        });
                    if explicit && !in_explicit_header {
                        seen_explicit = true;
                        report.explicit_lines += 1;
                    }
                    let mut matches = patterns
                        .matcher
                        .find_overlapping_iter(&normalized)
                        .peekable();
                    if matches.peek().is_none() {
                        report
                            .unknown_mods
                            .push(raw_line.replace(['\r', '\n'], " "));
                    }
                    for found in matches {
                        let index = patterns.pattern_to_rule[found.pattern().as_usize()];
                        let rule = &rules[index];
                        match &mut matched[index] {
                            Some(modifier) => {
                                if !modifier.raw_line.lines().any(|seen| seen == raw_line) {
                                    modifier.raw_line.push('\n');
                                    modifier.raw_line.push_str(raw_line);
                                }
                            }
                            None => {
                                matched[index] = Some(MatchedMod {
                                    id: rule.id,
                                    label: rule.label,
                                    category: rule.category,
                                    danger: rule.default_danger,
                                    raw_line: raw_line.to_owned(),
                                })
                            }
                        }
                    }
                }
            }
        }
    }
    // PoE1 3.30 지도와 PoE2 1.0 경로석 글에는 등급 줄이 없고 기본 유형 이름에만 등급이 있다.
    if report.tier.is_none() {
        report.tier = item.base.as_deref().and_then(base_tier);
    }
    // Stable sort preserves rule order for mods with the same danger.
    report.mods = matched.into_iter().flatten().collect();
    report.mods.sort_by_key(|modifier| Reverse(modifier.danger));
    Some(report)
}
