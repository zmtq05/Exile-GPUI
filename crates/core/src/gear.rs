//! 캐릭터가 낀 장비를 부위별로 저장하고, 주운 장비와 수치를 비교한다.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::datapack::DataPack;
use crate::ids::ItemClassId;
use crate::item_info::{self, ItemStats};
use crate::item_text::{self, ItemText};
use crate::number::{decimal, parse_grouped};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GearSlot {
    Helmet,
    BodyArmour,
    Gloves,
    Boots,
    Belt,
    Amulet,
    LeftRing,
    RightRing,
    LeftHand,
    RightHand,
}

impl GearSlot {
    fn side(self) -> Option<&'static str> {
        match self {
            Self::LeftRing | Self::LeftHand => Some("왼쪽"),
            Self::RightRing | Self::RightHand => Some("오른쪽"),
            Self::Helmet
            | Self::BodyArmour
            | Self::Gloves
            | Self::Boots
            | Self::Belt
            | Self::Amulet => None,
        }
    }

    fn other_hand(self) -> Option<Self> {
        match self {
            Self::LeftHand => Some(Self::RightHand),
            Self::RightHand => Some(Self::LeftHand),
            Self::Helmet
            | Self::BodyArmour
            | Self::Gloves
            | Self::Boots
            | Self::Belt
            | Self::Amulet
            | Self::LeftRing
            | Self::RightRing => None,
        }
    }
}

/// 부위마다 [`saved_text`]로 다듬은 아이템 글. 계산이 바뀌어도 다시 읽을 수 있게 원문을 둔다.
pub type SavedGear = BTreeMap<GearSlot, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Single(GearSlot),
    Ring,
    OneHand,
    TwoHand,
    Bow,
    OffHand,
    Quiver,
}

impl Kind {
    fn of(class: &ItemClassId) -> Option<Self> {
        Some(match class.as_str() {
            "Helmet" => Self::Single(GearSlot::Helmet),
            "Body Armour" => Self::Single(GearSlot::BodyArmour),
            "Gloves" => Self::Single(GearSlot::Gloves),
            "Boots" => Self::Single(GearSlot::Boots),
            "Belt" => Self::Single(GearSlot::Belt),
            "Amulet" => Self::Single(GearSlot::Amulet),
            "Ring" => Self::Ring,
            "Claw"
            | "Dagger"
            | "Rune Dagger"
            | "One Hand Axe"
            | "One Hand Mace"
            | "One Hand Sword"
            | "Thrusting One Hand Sword"
            | "Sceptre"
            | "Wand"
            | "Spear"
            | "Flail" => Self::OneHand,
            "Two Hand Axe" | "Two Hand Mace" | "Two Hand Sword" | "Staff" | "Warstaff"
            | "Crossbow" | "Talisman" => Self::TwoHand,
            "Bow" => Self::Bow,
            "Shield" | "Buckler" | "CrestShield" | "TowerShield" | "Targe" | "Focus" => {
                Self::OffHand
            }
            "Quiver" => Self::Quiver,
            _ => return None,
        })
    }

    fn shows_own_defences(self) -> bool {
        match self {
            Self::Single(slot) => !matches!(slot, GearSlot::Belt | GearSlot::Amulet),
            Self::OffHand => true,
            Self::Ring | Self::OneHand | Self::TwoHand | Self::Bow | Self::Quiver => false,
        }
    }

    fn fills_both_hands(self) -> bool {
        matches!(self, Self::TwoHand | Self::Bow)
    }

    fn pairs_with(self, right: Self) -> bool {
        match self {
            Self::Bow => right == Self::Quiver,
            Self::OneHand => matches!(right, Self::OneHand | Self::OffHand),
            Self::TwoHand | Self::Single(_) | Self::Ring | Self::OffHand | Self::Quiver => false,
        }
    }

    fn slots(self) -> Vec<GearSlot> {
        match self {
            Self::Single(slot) => vec![slot],
            Self::Ring => vec![GearSlot::LeftRing, GearSlot::RightRing],
            Self::OneHand => vec![GearSlot::LeftHand, GearSlot::RightHand],
            Self::TwoHand | Self::Bow => vec![GearSlot::LeftHand],
            Self::OffHand | Self::Quiver => vec![GearSlot::RightHand],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WornGear {
    pub side: Option<&'static str>,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Better,
    Worse,
    Same,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub text: String,
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DifferenceRow {
    pub label: &'static str,
    /// [`Comparison::columns`]와 같은 순서와 개수.
    pub values: Vec<Difference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub worn: Vec<WornGear>,
    /// 차이 열마다 붙는 이름. 열이 하나면 비어 있다.
    pub columns: Vec<&'static str>,
    pub rows: Vec<DifferenceRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearEdit {
    pub side: Option<&'static str>,
    save: Option<(GearSlot, String)>,
    clear: Vec<GearSlot>,
}

impl GearEdit {
    pub fn is_save(&self) -> bool {
        self.save.is_some()
    }

    /// 저장한 내용이 바뀌었는지 돌려준다.
    pub fn apply(self, gear: &mut SavedGear) -> bool {
        let mut changed = false;
        for slot in self.clear {
            changed |= gear.remove(&slot).is_some();
        }
        if let Some((slot, text)) = self.save {
            changed |= gear.get(&slot) != Some(&text);
            gear.insert(slot, text);
        }
        changed
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GearView {
    Saved {
        clear: GearEdit,
    },
    Other {
        comparison: Option<Comparison>,
        /// 반지와 한손 무기는 왼쪽, 오른쪽 순서로 둘이다.
        saves: Vec<GearEdit>,
    },
}

impl GearView {
    pub fn edits(&self) -> &[GearEdit] {
        match self {
            Self::Saved { clear } => std::slice::from_ref(clear),
            Self::Other { saves, .. } => saves,
        }
    }
}

fn saved_text(clip: &str) -> String {
    let clip = item_text::without_stash_notes(clip);
    let clip = item_text::without_unusable_banner(&clip);
    let mut lines: Vec<_> = clip.lines().map(str::trim_end).collect();
    while matches!(lines.last(), Some(&("" | "--------"))) {
        lines.pop();
    }
    lines.join("\n").replace(" (unmet)", "")
}

#[derive(Debug, Clone, Copy)]
enum Stat {
    Dps,
    Life,
    Fire,
    Cold,
    Lightning,
    Chaos,
    Strength,
    Dexterity,
    Intelligence,
    Block,
    Armour,
    Evasion,
    EnergyShield,
    Ward,
}

const STATS: [(Stat, &str, &str); 14] = [
    (Stat::Dps, "DPS", ""),
    (Stat::Life, "생명력", ""),
    (Stat::Fire, "화염 저항", "%"),
    (Stat::Cold, "냉기 저항", "%"),
    (Stat::Lightning, "번개 저항", "%"),
    (Stat::Chaos, "카오스 저항", "%"),
    (Stat::Strength, "힘", ""),
    (Stat::Dexterity, "민첩", ""),
    (Stat::Intelligence, "지능", ""),
    (Stat::Block, "막기 확률", "%"),
    (Stat::Armour, "방어도", ""),
    (Stat::Evasion, "회피", ""),
    (Stat::EnergyShield, "에너지 보호막", ""),
    (Stat::Ward, "수호", ""),
];

const ELEMENTS: [Stat; 3] = [Stat::Fire, Stat::Cold, Stat::Lightning];
const RESISTANCES: [Stat; 4] = [Stat::Fire, Stat::Cold, Stat::Lightning, Stat::Chaos];
const ATTRIBUTES: [Stat; 3] = [Stat::Strength, Stat::Dexterity, Stat::Intelligence];

#[derive(Debug, Clone, Copy, Default)]
struct Totals([f64; STATS.len()]);

impl Totals {
    fn get(&self, stat: Stat) -> f64 {
        self.0[stat as usize]
    }

    fn add(&mut self, stat: Stat, value: f64) {
        self.0[stat as usize] += value;
    }

    fn of(kind: Kind, clip: &str, pack: &DataPack) -> Self {
        let mut totals = Self::default();
        if let Some(stats) = item_info::parse(clip, pack) {
            totals.add_properties(&stats);
        }
        for line in clip.lines() {
            let line = item_info::plain_mod_line(line.trim());
            let Some((stats, value)) = whole_line_stats(&line) else {
                continue;
            };
            for stat in stats {
                let in_properties = kind.shows_own_defences()
                    && matches!(stat, Stat::Armour | Stat::Evasion | Stat::EnergyShield);
                if !in_properties {
                    totals.add(stat, value);
                }
            }
        }
        totals
    }

    fn add_properties(&mut self, stats: &ItemStats) {
        self.add(Stat::Dps, stats.total_dps().unwrap_or(0.).into());
        for (stat, value) in [
            (Stat::Block, stats.block),
            (Stat::Armour, stats.armour),
            (Stat::Evasion, stats.evasion),
            (Stat::EnergyShield, stats.energy_shield),
            (Stat::Ward, stats.ward),
        ] {
            self.add(stat, value.unwrap_or(0).into());
        }
    }

    /// 게임은 쌍수 무기로 번갈아 때리므로 DPS는 평균을 쓴다.
    fn worn_together(items: &[Self]) -> Self {
        let mut sum = Self::default();
        for item in items {
            for (total, value) in sum.0.iter_mut().zip(item.0) {
                *total += value;
            }
        }
        let weapons = items.iter().filter(|item| item.get(Stat::Dps) > 0.).count();
        sum.0[Stat::Dps as usize] /= weapons.max(1) as f64;
        sum
    }
}

fn whole_line_stats(line: &str) -> Option<(Vec<Stat>, f64)> {
    let line = match line
        .strip_suffix(')')
        .and_then(|line| line.rsplit_once(" ("))
    {
        Some((rest, tag)) if tag.bytes().all(|byte| byte.is_ascii_lowercase()) => rest,
        _ => line,
    };
    let (name, value) = line.rsplit_once(' ')?;
    if !value.starts_with(['+', '-']) {
        return None;
    }
    let (stats, value) = match value.strip_suffix('%') {
        Some(value) => (resistances(name.strip_suffix(" 저항")?)?, value),
        None => (flat_stats(name)?, value),
    };
    let value = parse_grouped::<f64>(value).filter(|value| value.is_finite())?;
    Some((stats, value))
}

fn resistances(name: &str) -> Option<Vec<Stat>> {
    match name {
        "모든 원소" => Some(ELEMENTS.into()),
        "모든" => Some(RESISTANCES.into()),
        _ => each_name(name, |name| match name {
            "화염" => Some(Stat::Fire),
            "냉기" => Some(Stat::Cold),
            "번개" => Some(Stat::Lightning),
            "카오스" => Some(Stat::Chaos),
            _ => None,
        }),
    }
}

fn flat_stats(name: &str) -> Option<Vec<Stat>> {
    match name {
        "생명력 최대치" | "최대 생명력" => Some(vec![Stat::Life]),
        "모든 능력치" => Some(ATTRIBUTES.into()),
        "방어도" => Some(vec![Stat::Armour]),
        "회피" => Some(vec![Stat::Evasion]),
        "에너지 보호막 최대치" => Some(vec![Stat::EnergyShield]),
        _ => each_name(name, |name| match name {
            "힘" => Some(Stat::Strength),
            "민첩" => Some(Stat::Dexterity),
            "지능" => Some(Stat::Intelligence),
            _ => None,
        }),
    }
}

fn each_name(names: &str, stat: impl Fn(&str) -> Option<Stat>) -> Option<Vec<Stat>> {
    names
        .split(" 및 ")
        .flat_map(|part| part.split(", "))
        .map(stat)
        .collect()
}

struct Worn {
    slot: GearSlot,
    kind: Kind,
    name: String,
    totals: Totals,
}

fn read_worn(slot: GearSlot, gear: &SavedGear, pack: &DataPack) -> Option<Worn> {
    let text = gear.get(&slot)?;
    let item = item_text::parse(text, pack).ok()?;
    let kind = Kind::of(&item.class)?;
    Some(Worn {
        slot,
        kind,
        name: item.name,
        totals: Totals::of(kind, text, pack),
    })
}

fn replaced(kind: Kind, gear: &SavedGear, pack: &DataPack) -> Vec<Vec<Worn>> {
    let worn = |slot| read_worn(slot, gear, pack);
    let left = || worn(GearSlot::LeftHand);
    let right = |fits: fn(Kind) -> bool| {
        worn(GearSlot::RightHand)
            .into_iter()
            .filter(move |worn| fits(worn.kind))
    };
    let both = || left().into_iter().chain(right(|_| true)).collect();
    let groups: Vec<Vec<Worn>> = match kind {
        Kind::Single(_) | Kind::Ring => kind
            .slots()
            .into_iter()
            .map(|slot| worn(slot).into_iter().collect())
            .collect(),
        Kind::OneHand => match left() {
            Some(worn) if worn.kind.fills_both_hands() => vec![both()],
            worn => vec![
                worn.into_iter().collect(),
                right(|kind| kind == Kind::OneHand).collect(),
            ],
        },
        // 게임에서 활과 화살통은 함께 낀다.
        Kind::Bow if right(|kind| kind == Kind::Quiver).next().is_some() => {
            vec![left().into_iter().collect()]
        }
        Kind::TwoHand | Kind::Bow => vec![both()],
        Kind::OffHand => vec![right(|kind| kind != Kind::Quiver).collect()],
        Kind::Quiver => vec![right(|kind| kind == Kind::Quiver).collect()],
    };
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect()
}

fn compare(kind: Kind, item: &Totals, gear: &SavedGear, pack: &DataPack) -> Option<Comparison> {
    let groups = replaced(kind, gear, pack);
    if groups.is_empty() {
        return None;
    }
    let sided = matches!(kind, Kind::Ring | Kind::OneHand);
    let side = |group: &[Worn], worn: &Worn| {
        let named = group.len() > 1 || (sided && !worn.kind.fills_both_hands());
        named.then(|| worn.slot.side()).flatten()
    };
    let columns = if groups.len() > 1 {
        groups
            .iter()
            .filter_map(|group| group[0].slot.side())
            .collect()
    } else {
        Vec::new()
    };
    let before: Vec<_> = groups
        .iter()
        .map(|group| {
            let totals: Vec<_> = group.iter().map(|worn| worn.totals).collect();
            Totals::worn_together(&totals)
        })
        .collect();
    let rows = STATS
        .into_iter()
        .filter_map(|(stat, label, unit)| {
            let values: Vec<_> = before
                .iter()
                .map(|before| difference(item.get(stat) - before.get(stat), unit))
                .collect();
            values
                .iter()
                .any(|value| value.change != Change::Same)
                .then_some(DifferenceRow { label, values })
        })
        .collect();
    let worn = groups
        .iter()
        .flat_map(|group| {
            group.iter().map(|worn| WornGear {
                side: side(group, worn),
                name: worn.name.clone(),
            })
        })
        .collect();
    Some(Comparison {
        worn,
        columns,
        rows,
    })
}

fn difference(value: f64, unit: &str) -> Difference {
    let number = decimal(value, 1);
    let (sign, change) = match number.as_bytes() {
        b"0" => {
            return Difference {
                text: number,
                change: Change::Same,
            };
        }
        [b'-', ..] => ("", Change::Worse),
        _ => ("+", Change::Better),
    };
    Difference {
        text: format!("{sign}{number}{unit}"),
        change,
    }
}

fn incompatible_hand(
    kind: Kind,
    slot: GearSlot,
    gear: &SavedGear,
    pack: &DataPack,
) -> Option<GearSlot> {
    let other = slot.other_hand()?;
    let worn = read_worn(other, gear, pack)?.kind;
    let fits = if slot == GearSlot::LeftHand {
        kind.pairs_with(worn)
    } else {
        worn.pairs_with(kind)
    };
    (!fits).then_some(other)
}

/// 부위를 정할 수 없거나 미확인인 아이템은 `None`이다.
pub fn view(item: &ItemText, clip: &str, pack: &DataPack, gear: &SavedGear) -> Option<GearView> {
    let kind = Kind::of(&item.class)?;
    if item.unidentified == Some(true) {
        return None;
    }
    let text = saved_text(clip);
    let clear: Vec<_> = kind
        .slots()
        .into_iter()
        .filter(|slot| gear.get(slot) == Some(&text))
        .collect();
    if !clear.is_empty() {
        return Some(GearView::Saved {
            clear: GearEdit {
                side: None,
                save: None,
                clear,
            },
        });
    }
    let slots = kind.slots();
    let sided = slots.len() > 1;
    Some(GearView::Other {
        comparison: compare(kind, &Totals::of(kind, &text, pack), gear, pack),
        saves: slots
            .into_iter()
            .map(|slot| GearEdit {
                side: slot.side().filter(|_| sided),
                save: Some((slot, text.clone())),
                clear: incompatible_hand(kind, slot, gear, pack)
                    .into_iter()
                    .collect(),
            })
            .collect(),
    })
}
