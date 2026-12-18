//! Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`) 이식: 보관함 전용 탭 칸 좌표,
//! 프로필 거름망, poe.ninja 탭별 시세.

use crate::{game::Game, geometry::PhysicalPoint};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 상류 `data/global/[stash-ninja] tabs 2.json`. 출처와 라이선스는 같은 폴더의 NOTICE.
pub const POE2_LAYOUT: &str = include_str!("../data/stash-ninja/tabs-poe2.json");

/// 상류 `Init_stash`의 PoE2 탭 표(74행): 칸 = 높이 / `denom`, 기본 간격 = 높이 × `gap_num` / `gap_den`.
const POE2_TABS: &[(&str, i32, i32, i32)] = &[
    ("abyss", 20, 1, 90),
    ("breach", 20, 1, 80),
    ("currency1", 20, 1, 160),
    ("delirium", 20, 7, 480),
    ("essences", 24, 1, 120),
    ("fragments", 20, 1, 80),
    ("idols", 20, 1, 80),
    ("ritual", 20, 1, 160),
    ("runes1", 20, 1, 180),
    ("runes2", 20, 1, 80),
    ("expedition", 20, 1, 80),
    ("soulcores", 20, 1, 80),
];

/// 상류 `Settings_stash2`의 PoE2 "폴더 안" 묶음. 한 탭을 바꾸면 묶음 전체가 바뀐다.
const POE2_FOLDER_GROUPS: &[&[&str]] = &[
    &["currency1"],
    &["delirium"],
    &["essences"],
    &["ritual"],
    &["runes1", "runes2", "soulcores", "idols"],
    &["fragments"],
    &["abyss"],
    &["expedition"],
    &["breach"],
];

/// 상류 `Stash_PriceFetch`의 PoE2 종류 표. 열쇠는 시세 묶음(`price_group`).
const POE2_TYPES: &[(&str, &[&str])] = &[
    ("abyss", &["Fragments", "Abyss", "Ritual"]),
    ("currency", &["Currency"]),
    ("delirium", &["Delirium", "Fragments", "Ritual"]),
    ("essences", &["Essences"]),
    ("expedition", &["Expedition", "Verisium", "Ritual"]),
    ("fragments", &["Fragments", "Breach", "Ritual"]),
    ("idols", &["Idols"]),
    ("ritual", &["Ritual"]),
    ("runes", &["Runes"]),
    ("soulcores", &["SoulCores"]),
];

/// 상류는 61분이 지나면 다시 받는다(`now >= 61`, 분 단위 내림).
pub const PRICE_TTL_SECS: u64 = 61 * 60;
/// 실패하면 받은 시각을 50분 전으로 적어 11분 뒤에 다시 받는다.
pub const FAILED_AGE_SECS: u64 = 50 * 60;

/// 탭 하나의 시세를 받는 묶음. 화폐는 `currency`, 룬 두 탭은 `runes`, 균열은 `fragments`를 쓴다.
pub fn price_group(tab: &str) -> &str {
    match tab {
        "currency1" => "currency",
        "runes1" | "runes2" => "runes",
        "breach" => "fragments",
        other => other,
    }
}

/// 시세 묶음 하나가 poe.ninja에 묻는 종류들.
pub fn fetch_types(group: &str) -> &'static [&'static str] {
    POE2_TYPES
        .iter()
        .find(|(id, _)| *id == group)
        .map_or(&[], |(_, types)| types)
}

/// 같은 폴더 묶음에 든 탭들. 표에 없는 탭은 자기만 든다.
pub fn folder_group(tab: &str) -> Vec<&str> {
    POE2_FOLDER_GROUPS
        .iter()
        .find(|group| group.contains(&tab))
        .map_or_else(|| vec![tab], |group| group.to_vec())
}

/// 상류 `vars.stash.width`: 보관함 패널 너비.
pub fn panel_width(height: i32) -> i32 {
    height * 37 / 60
}

/// 상류 `settings.stash.offsets[2]`: 컨트롤러 화면일 때 칸 좌표를 옮기는 양.
pub fn controller_offset(height: i32) -> (i32, i32) {
    let h = f64::from(height);
    (
        (h * 173. / 720.).round() as i32 - (h / 30.).round() as i32,
        (h * 13. / 72.).round() as i32 - (h * 17. / 120.).round() as i32,
    )
}

/// 상류 하위 탭 버튼 크기(`vars.stash.buttons`, PoE2).
pub fn button_size(height: i32) -> i32 {
    (f64::from(height) / 20.).round() as i32
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotKind {
    Item {
        name: String,
        ninja_id: String,
    },
    /// 룬1·룬2·영혼핵·우상 하위 탭 버튼. 누르면 `tab`으로 바뀐다.
    Button {
        tab: String,
    },
}

/// 게임 창 왼쪽 위 기준 물리 픽셀 칸.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub kind: SlotKind,
    pub x: i32,
    pub y: i32,
    pub size: i32,
}

impl Slot {
    /// 상류 `LLK_IsBetween`처럼 양 끝을 포함한다.
    pub fn contains(&self, p: PhysicalPoint) -> bool {
        (self.x..=self.x + self.size).contains(&p.x) && (self.y..=self.y + self.size).contains(&p.y)
    }

    pub fn item_name(&self) -> Option<&str> {
        match &self.kind {
            SlotKind::Item { name, .. } => Some(name),
            SlotKind::Button { .. } => None,
        }
    }
}

/// 칸 좌표를 계산할 때 쓰는 값. `gap`과 `in_folder`는 탭별 설정이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub height: i32,
    pub gap: i32,
    pub in_folder: bool,
    pub offset: (i32, i32),
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    x: f64,
    y: f64,
    name: String,
    ninja_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabLayout {
    pub id: String,
    denom: i32,
    gap_num: i32,
    gap_den: i32,
    entries: Vec<Entry>,
}

impl TabLayout {
    pub fn box_size(&self, height: i32) -> i32 {
        height / self.denom
    }

    pub fn default_gap(&self, height: i32) -> i32 {
        (f64::from(height) * f64::from(self.gap_num) / f64::from(self.gap_den)).round() as i32
    }

    /// 상류 `Init_stash` 118~135행. `x=0`이면 앞 x + 칸 + 간격, `y=0`이면 앞 y.
    /// 같은 탭에 같은 이름이 두 번 있으면 상류 사전처럼 뒤 칸만 남는다.
    pub fn slots(&self, p: Placement) -> Vec<Slot> {
        let h = f64::from(p.height);
        let dbox = self.box_size(p.height);
        let (mut x, mut y) = (0, 0);
        let mut slots: Vec<Slot> = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            x = if e.x != 0. {
                let ratio = (e.x / 1440. * 1e10).round() / 1e10;
                (ratio * h).floor() as i32
            } else {
                x + dbox + p.gap
            };
            if e.y != 0. {
                let folder = if p.in_folder { 47. } else { 0. };
                y = ((e.y + folder) / 1440. * h).floor() as i32;
            }
            let (kind, size) = match (e.name.strip_prefix("tab_"), &e.ninja_id) {
                (Some(tab), _) => (SlotKind::Button { tab: tab.into() }, button_size(p.height)),
                (None, Some(id)) => (
                    SlotKind::Item {
                        name: e.name.clone(),
                        ninja_id: id.clone(),
                    },
                    dbox,
                ),
                (None, None) => continue,
            };
            let key = e.name.to_lowercase();
            slots.retain(|s| match &s.kind {
                SlotKind::Item { name, .. } => name.to_lowercase() != key,
                SlotKind::Button { tab } => format!("tab_{tab}") != key,
            });
            slots.push(Slot {
                kind,
                x: x + p.offset.0,
                y: y + p.offset.1,
                size,
            });
        }
        slots
    }

    /// 이 탭에 이 이름 칸이 있으면 `true`. 이름은 대소문자를 가리지 않는다.
    pub fn has_item(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.ninja_id.is_some() && e.name.eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub tabs: Vec<TabLayout>,
}

impl Layout {
    pub fn poe2() -> Self {
        Self::parse(POE2_LAYOUT).expect("내장 Stash-Ninja 배치 자료")
    }

    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let raw: BTreeMap<String, Vec<Vec<serde_json::Value>>> = serde_json::from_str(json)?;
        let invalid = |what: String| <serde_json::Error as serde::de::Error>::custom(what);
        let mut tabs = Vec::new();
        for (id, rows) in raw {
            let &(_, denom, gap_num, gap_den) = POE2_TABS
                .iter()
                .find(|(tab, ..)| *tab == id)
                .ok_or_else(|| invalid(format!("탭 표에 없는 탭: {id}")))?;
            let entries = rows
                .into_iter()
                .map(|row| match row.as_slice() {
                    [x, y, name, rest @ ..] if rest.len() <= 1 => Ok(Entry {
                        x: x.as_f64().ok_or_else(|| invalid(format!("{id}: x")))?,
                        y: y.as_f64().ok_or_else(|| invalid(format!("{id}: y")))?,
                        name: name
                            .as_str()
                            .ok_or_else(|| invalid(format!("{id}: 이름")))?
                            .into(),
                        ninja_id: rest.first().and_then(|v| v.as_str()).map(Into::into),
                    }),
                    _ => Err(invalid(format!("{id}: 칸 형식"))),
                })
                .collect::<Result<_, _>>()?;
            tabs.push(TabLayout {
                id,
                denom,
                gap_num,
                gap_den,
                entries,
            });
        }
        Ok(Self { tabs })
    }

    pub fn tab(&self, id: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// 어느 탭이든 이 이름 칸이 있으면 `true`.
    pub fn has_item(&self, name: &str) -> bool {
        self.tabs.iter().any(|t| t.has_item(name))
    }

    /// 커서가 이 이름 칸 위에 있는 탭이 정확히 하나일 때만 그 탭을 돌려준다.
    /// 상류는 이름이 든 첫 탭을 열지만, 같은 이름이 여러 탭에 있어 커서로 가린다.
    pub fn pick(
        &self,
        name: &str,
        cursor: PhysicalPoint,
        placement: impl Fn(&TabLayout) -> Placement,
    ) -> Option<usize> {
        let mut found = self.tabs.iter().enumerate().filter(|(_, tab)| {
            tab.has_item(name)
                && tab.slots(placement(tab)).iter().any(|s| {
                    s.item_name().is_some_and(|n| n.eq_ignore_ascii_case(name))
                        && s.contains(cursor)
                })
        });
        let (index, _) = found.next()?;
        found.next().is_none().then_some(index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Chaos,
    Exalted,
    Divine,
    /// 7일 변동률(%)의 마지막 값.
    Trend,
}

impl Unit {
    pub const ALL: [Unit; 4] = [Unit::Chaos, Unit::Exalted, Unit::Divine, Unit::Trend];
}

/// 프로필 하나: 하한·상한·단위. 단위가 없으면 꺼진 프로필이다.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub bot: Option<f64>,
    pub top: Option<f64>,
    pub unit: Option<Unit>,
}

impl Profile {
    const fn new(bot: Option<f64>, top: Option<f64>, unit: Option<Unit>) -> Self {
        Self { bot, top, unit }
    }

    /// 상류 `Stash`의 거름망: 값은 소수 둘째 자리로 반올림하고, 빈 하한은 0(변동률은 -999),
    /// 빈 상한은 999999로 본다. 양 끝을 포함한다.
    pub fn passes(&self, price: &Price) -> bool {
        let Some(unit) = self.unit else {
            return false;
        };
        let value = match unit {
            Unit::Trend => price.trend_last(),
            unit => round_to(price.value(unit), 2),
        };
        let bot = self
            .bot
            .unwrap_or(if unit == Unit::Trend { -999. } else { 0. });
        let top = self.top.unwrap_or(999_999.);
        (bot..=top).contains(&value)
    }
}

/// 상류 `dLimits`.
pub fn default_profiles(game: Game) -> [Profile; 5] {
    use Unit::*;
    match game {
        Game::Poe2 => [
            Profile::new(Some(1.), None, Some(Divine)),
            Profile::new(Some(10.), None, Some(Chaos)),
            Profile::new(Some(5.), None, Some(Chaos)),
            Profile::new(Some(10.), None, Some(Exalted)),
            Profile::new(Some(5.), None, Some(Exalted)),
        ],
        Game::Poe1 => [
            Profile::new(Some(0.5), None, Some(Divine)),
            Profile::new(Some(0.25), Some(0.5), Some(Divine)),
            Profile::new(Some(10.), Some(30.), Some(Chaos)),
            Profile::new(Some(1.), Some(10.), Some(Chaos)),
            Profile::new(None, Some(1.), Some(Chaos)),
        ],
    }
}

/// 상류 `Stash`: 고른 프로필이 꺼져 있으면 켜진 첫 프로필로 바꾼다.
pub fn active_profile(profiles: &[Profile; 5], current: usize) -> Option<usize> {
    profiles
        .get(current)
        .filter(|p| p.unit.is_some())
        .map(|_| current)
        .or_else(|| profiles.iter().position(|p| p.unit.is_some()))
}

fn round_to(value: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (value * factor).round() / factor
}

/// 칸 하나의 시세. 모르는 칸은 모두 0이다(상류 `"0, 0, 0"`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Price {
    /// 카오스, 엑잘, 디바인.
    pub units: [f64; 3],
    /// poe.ninja 7일 변동률(%).
    #[serde(default)]
    pub trend: Vec<f64>,
}

impl Price {
    pub fn value(&self, unit: Unit) -> f64 {
        match unit {
            Unit::Chaos => self.units[0],
            Unit::Exalted => self.units[1],
            Unit::Divine => self.units[2],
            Unit::Trend => self.trend_last(),
        }
    }

    pub fn trend_last(&self) -> f64 {
        self.trend.last().copied().unwrap_or(0.)
    }
}

/// 상류 배지 글자: 1000 넘으면 정수, 10 넘으면 소수 한 자리, 아니면 두 자리. 변동률은 받은 값 그대로.
pub fn badge_text(price: &Price, unit: Unit) -> String {
    let value = price.value(unit);
    match unit {
        Unit::Trend => format!("{value}"),
        // 거름망과 같게 반은 0에서 먼 쪽으로 올린다(`format!`은 반을 짝수 쪽으로 보낸다).
        _ if value > 1000. => format!("{:.0}", round_to(value, 0)),
        _ if value > 10. => format!("{:.1}", round_to(value, 1)),
        _ => format!("{:.2}", round_to(value, 2)),
    }
}

/// poe.ninja PoE2 거래소 개요 한 종류를 ninja id → 시세로 푼다.
pub fn parse_overview(json: &str) -> Result<BTreeMap<String, Price>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Overview {
        core: Core,
        lines: Vec<Line>,
    }
    #[derive(Deserialize)]
    struct Core {
        primary: String,
        #[serde(default)]
        rates: BTreeMap<String, f64>,
    }
    #[derive(Deserialize)]
    struct Line {
        id: String,
        #[serde(rename = "primaryValue")]
        value: f64,
        #[serde(default)]
        sparkline: Option<Sparkline>,
    }
    #[derive(Deserialize)]
    struct Sparkline {
        #[serde(default)]
        data: Vec<Option<f64>>,
    }
    let Overview { core, lines } = serde_json::from_str(json)?;
    let convert = |value: f64, unit: &str| {
        let converted = if core.primary == unit {
            value
        } else {
            value * core.rates.get(unit).copied().unwrap_or(0.)
        };
        if converted.is_finite() { converted } else { 0. }
    };
    Ok(lines
        .into_iter()
        .map(|line| {
            let trend = line
                .sparkline
                .map(|s| {
                    s.data
                        .into_iter()
                        .map(|v| v.filter(|v| v.is_finite()).unwrap_or(0.))
                        .collect::<Vec<_>>()
                })
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| vec![0.; 7]);
            let price = Price {
                units: [
                    convert(line.value, "chaos"),
                    convert(line.value, "exalted"),
                    convert(line.value, "divine"),
                ],
                trend,
            };
            (line.id, price)
        })
        .collect())
}

/// 시세 묶음 하나. 받은 리그와 시각을 함께 둔다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PriceGroup {
    pub league: String,
    pub fetched_unix_secs: u64,
    pub prices: BTreeMap<String, Price>,
}

/// 상류 `[stash-ninja] prices 2.ini`에 해당하는 디스크 캐시.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PriceCache {
    pub groups: BTreeMap<String, PriceGroup>,
}

impl PriceCache {
    /// 리그가 다르거나, 받은 적 없거나, 61분이 지났으면 다시 받는다.
    pub fn stale(&self, group: &str, league: &str, now: u64) -> bool {
        self.groups.get(group).is_none_or(|g| {
            g.league != league || now.saturating_sub(g.fetched_unix_secs) >= PRICE_TTL_SECS
        })
    }

    /// 빈 목록은 실패로 본다(상류 443~452행). 예전 시세를 두고 11분 뒤 다시 받는다.
    pub fn store(&mut self, group: &str, league: &str, now: u64, prices: BTreeMap<String, Price>) {
        if prices.is_empty() {
            return self.failed(group, league, now);
        }
        self.groups.insert(
            group.into(),
            PriceGroup {
                league: league.into(),
                fetched_unix_secs: now,
                prices,
            },
        );
    }

    /// 실패하면 예전 시세는 두고 11분 뒤에 다시 받게 적는다. 리그가 바뀌었으면 예전 시세를 버린다.
    pub fn failed(&mut self, group: &str, league: &str, now: u64) {
        let entry = self.groups.entry(group.into()).or_default();
        if entry.league != league {
            entry.prices.clear();
        }
        entry.league = league.into();
        entry.fetched_unix_secs = now.saturating_sub(FAILED_AGE_SECS);
    }

    /// 이 리그의 시세만 돌려준다. 없으면 0.
    pub fn price(&self, group: &str, league: &str, ninja_id: &str) -> Price {
        self.groups
            .get(group)
            .filter(|g| g.league == league)
            .and_then(|g| g.prices.get(ninja_id))
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
