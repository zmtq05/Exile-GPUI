//! Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`) 이식: 보관함 전용 탭 칸 좌표,
//! 프로필 거름망, poe.ninja 탭별 시세.

use crate::{
    datapack::DataPack,
    game::Game,
    geometry::PhysicalPoint,
    number::decimal,
    rune_ninja::{NinjaLeague, PRICE_GROUPS},
};
use serde::{Deserialize, Serialize, de::IntoDeserializer};
use std::collections::BTreeMap;

pub mod config;
pub mod mirror;
mod tab;
pub mod view;

pub use tab::{GroupId, Tab};
use tab::{TabSpec, known_keys};

/// 상류 `data/global/[stash-ninja] tabs 2.json`. 출처와 라이선스는 같은 폴더의 NOTICE.
pub const POE2_LAYOUT: &str = include_str!("../data/stash-ninja/tabs-poe2.json");
/// 상류 `data/global/[stash-ninja] tabs.json`(PoE1).
pub const POE1_LAYOUT: &str = include_str!("../data/stash-ninja/tabs-poe1.json");

/// 기본 칸 간격. 상류는 대부분 창 높이에 비례하지만 PoE1 정수 탭은 4픽셀로 고정이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gap {
    /// 높이 × 분자 / 분모를 반올림한다.
    Ratio(i32, i32),
    Pixels(i32),
}

/// 상류는 61분이 지나면 다시 받는다(`now >= 61`, 분 단위 내림).
pub const PRICE_TTL_SECS: u64 = 61 * 60;
/// 실패하면 11분 뒤에 다시 받는다(상류는 받은 시각을 50분 전으로 적는다).
pub const RETRY_SECS: u64 = 11 * 60;

/// 물리 픽셀 단위. 잘못된 저장값은 창 높이에 따른 기본 간격으로 되돌린다.
pub const MAX_GAP: i32 = 255;

pub fn valid_gap(gap: i32) -> bool {
    (0..=MAX_GAP).contains(&gap)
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

/// 상류 주 반복문 989행: 커서가 보관함 패널(옮긴 양 포함) 안에 있을 때만 칸을 찾는다.
pub fn in_panel(p: PhysicalPoint, height: i32, offset: (i32, i32)) -> bool {
    (offset.0..=panel_width(height) + offset.0).contains(&p.x)
        && (offset.1..=height + offset.1).contains(&p.y)
}

/// 상류 주 반복문 996~1011행: 커서 아래 첫 칸.
pub fn hover(slots: &[Slot], p: PhysicalPoint) -> Option<usize> {
    slots.iter().position(|slot| slot.contains(p))
}

/// 클립보드 이름을 배치 자료의 영어 이름으로 바꾼다. 한국어 클라이언트는 데이터 팩의
/// 베이스 이름표로 찾고, 영어 이름이면 그대로 쓴다.
pub fn english_name<'a>(pack: &'a DataPack, name: &'a str) -> &'a str {
    pack.base_en_by_ko(name).unwrap_or(name)
}

/// 배치 자료의 영어 이름을 게임 화면의 이름으로 바꾼다. 한국어 이름이 없으면 그대로 쓴다.
pub fn local_name<'a>(pack: &'a DataPack, english: &'a str) -> &'a str {
    pack.base_ko_by_en(english).unwrap_or(english)
}

/// 오버레이에 그릴 칸. 하위 탭 버튼은 늘 보이고, 아이템 칸은 프로필을 통과하거나 북마크해야
/// 한다(`marked`는 아이템 이름을 받는다). 프로필이 켜져 있으면 시세 없는 칸도 회색으로 보인다.
/// 커서가 아이템 칸 위에 있으면 그 칸만 남긴다(상류 `hidden`).
pub fn visible_slots(
    slots: &[Slot],
    profile: Option<&Profile>,
    price: impl Fn(&str) -> Result<Price, NoPrice>,
    marked: impl Fn(&str) -> bool,
    hover: Option<usize>,
) -> Vec<usize> {
    let hover_item = hover.filter(|&i| slots.get(i).is_some_and(|s| s.item_name().is_some()));
    slots
        .iter()
        .enumerate()
        .filter(|&(i, slot)| match &slot.kind {
            SlotKind::Button { .. } => hover_item.is_none(),
            SlotKind::Item { name, ninja_id } => {
                hover_item.is_none_or(|h| h == i)
                    && (marked(name)
                        || profile.is_some_and(|p| {
                            // 선택한 단위의 값이 없으면 비교하지 않고 회색 "–"로 남긴다.
                            price(ninja_id).ok().is_none_or(|price| {
                                p.unit.is_some_and(|unit| !price.has_value(unit))
                                    || p.passes(&price)
                            })
                        }))
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// 상류 하위 탭 버튼 크기(너비, 높이). PoE2는 높이/20 정사각형이다. PoE1 화폐 탭 버튼은
/// 높이/36에 너비가 4.5배, 조각·실 탭 버튼은 높이×19/720에 너비가 4배다. 상류는 조각·실 탭
/// 버튼도 높이/36 × 4.5 크기로 커서를 찾지만, 여기서는 그린 크기로 찾는다.
pub fn button_size(game: Game, button: Tab, height: i32) -> (i32, i32) {
    let h = f64::from(height);
    match game {
        Game::Poe2 => {
            let size = (h / 20.).round() as i32;
            (size, size)
        }
        Game::Poe1 if matches!(button, Tab::Currency1 | Tab::Currency2 | Tab::Currency3) => {
            let size = (h / 36.).round() as i32;
            (size * 9 / 2, size)
        }
        Game::Poe1 => {
            let size = (h * 19. / 720.).round() as i32;
            (size * 4, size)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotKind {
    Item {
        name: String,
        ninja_id: String,
    },
    /// 하위 탭 버튼(PoE2 룬1·룬2·영혼핵·우상, PoE1 화폐 1~3과 조각·실). 누르면 `tab`으로 바뀐다.
    Button {
        tab: Tab,
    },
}

/// 게임 창 왼쪽 위 기준 물리 픽셀 칸.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub kind: SlotKind,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Slot {
    /// 상류 `LLK_IsBetween`처럼 양 끝을 포함한다.
    pub fn contains(&self, p: PhysicalPoint) -> bool {
        (self.x..=self.x + self.width).contains(&p.x)
            && (self.y..=self.y + self.height).contains(&p.y)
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
    /// 비었으면 다음 칸의 좌표만 정하는 줄이다.
    kind: Option<SlotKind>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabLayout {
    pub id: Tab,
    game: Game,
    spec: TabSpec,
    entries: Vec<Entry>,
}

impl TabLayout {
    pub fn box_size(&self, height: i32) -> i32 {
        height / self.spec.denom
    }

    pub fn default_gap(&self, height: i32) -> i32 {
        match self.spec.gap {
            Gap::Ratio(num, den) => {
                (f64::from(height) * f64::from(num) / f64::from(den)).round() as i32
            }
            Gap::Pixels(px) => px,
        }
    }

    /// 상류 `Init_stash` 118~135행. `x=0`이면 앞 x + 칸 + 간격, `y=0`이면 앞 y.
    /// 같은 탭에 같은 이름이 두 번 있으면 상류 사전처럼 뒤 칸만 남는다.
    pub fn slots(&self, p: Placement) -> Vec<Slot> {
        let h = f64::from(p.height);
        let dbox = self.box_size(p.height);
        let gap = if valid_gap(p.gap) {
            p.gap
        } else {
            self.default_gap(p.height)
        };
        let (mut x, mut y) = (0, 0);
        let mut slots: Vec<Slot> = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            x = if e.x != 0. {
                let ratio = (e.x / 1440. * 1e10).round() / 1e10;
                (ratio * h).floor() as i32
            } else {
                x + dbox + gap
            };
            if e.y != 0. {
                let folder = if p.in_folder { 47. } else { 0. };
                y = ((e.y + folder) / 1440. * h).floor() as i32;
            }
            let Some(kind) = &e.kind else {
                continue;
            };
            let (width, height) = match kind {
                SlotKind::Button { tab } => button_size(self.game, *tab, p.height),
                SlotKind::Item { name, .. } => self.item_size(name, p.height),
            };
            slots.retain(|s| match (&s.kind, kind) {
                (SlotKind::Item { name: a, .. }, SlotKind::Item { name: b, .. }) => {
                    !a.eq_ignore_ascii_case(b)
                }
                (SlotKind::Button { tab: a }, SlotKind::Button { tab: b }) => a != b,
                (SlotKind::Item { .. }, SlotKind::Button { .. })
                | (SlotKind::Button { .. }, SlotKind::Item { .. }) => true,
            });
            slots.push(Slot {
                kind: kind.clone(),
                x: x + p.offset.0,
                y: y + p.offset.1,
                width,
                height,
            });
        }
        slots
    }

    /// 상류 PoE1 공명기 예외: potent·powerful·prime 공명기 칸은 높이/12만큼 길고,
    /// powerful·prime은 그만큼 넓다. 나머지는 정사각형 칸이다.
    fn item_size(&self, name: &str, height: i32) -> (i32, i32) {
        let dbox = self.box_size(height);
        if self.game != Game::Poe1 {
            return (dbox, dbox);
        }
        let long = height / 12;
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        let tall = has(&["potent", "powerful", "prime"]);
        let wide = has(&["powerful", "prime"]);
        (
            if wide { long } else { dbox },
            if tall { long } else { dbox },
        )
    }

    /// 이 탭에 이 이름 칸이 있으면 `true`. 이름은 대소문자를 가리지 않는다.
    pub fn has_item(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(&e.kind, Some(SlotKind::Item { name: n, .. }) if n.eq_ignore_ascii_case(name)))
    }
}

/// 상류 PoE1 배치 자료는 이름을 줄여 적는다(`Init_stash` 121~133행). 정수는 앞자리 숫자가 등급,
/// 기름·섬망 구슬·촉매·화석은 뒤 단어를 붙인다.
fn poe1_name(tab: Tab, raw: &str) -> String {
    match tab {
        Tab::Essences => {
            if let Some(digit) = raw.chars().next()
                && let Some(index) = digit.to_digit(10).and_then(|n| n.checked_sub(1))
                && let Some(tier) = crate::essence::TIERS.get(index as usize)
            {
                raw.replace(digit, &format!("{tier} essence of"))
            } else {
                raw.into()
            }
        }
        Tab::Blight if !raw.contains("extractor") => format!("{raw} oil"),
        Tab::Delirium if !raw.contains("simulacrum") => format!("{raw} delirium orb"),
        Tab::Ultimatum => format!("{raw} catalyst"),
        Tab::Delve if !raw.contains("resonator") => format!("{raw} fossil"),
        Tab::Abyss
        | Tab::Blight
        | Tab::Breach
        | Tab::Currency1
        | Tab::Currency2
        | Tab::Currency3
        | Tab::Delirium
        | Tab::Delve
        | Tab::Expedition
        | Tab::Fragments
        | Tab::Idols
        | Tab::Ritual
        | Tab::Runes1
        | Tab::Runes2
        | Tab::SoulCores
        | Tab::Threads => raw.into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub game: Game,
    pub tabs: Vec<TabLayout>,
}

impl Layout {
    #[cfg_attr(
        not(test),
        expect(clippy::expect_used, reason = "컴파일 시점에 포함한 내장 배치 JSON")
    )]
    pub fn poe2() -> Self {
        Self::parse(POE2_LAYOUT, Game::Poe2).expect("내장 PoE2 Stash-Ninja 배치 자료")
    }

    #[cfg_attr(
        not(test),
        expect(clippy::expect_used, reason = "컴파일 시점에 포함한 내장 배치 JSON")
    )]
    pub fn poe1() -> Self {
        Self::parse(POE1_LAYOUT, Game::Poe1).expect("내장 PoE1 Stash-Ninja 배치 자료")
    }

    pub fn parse(json: &str, game: Game) -> Result<Self, serde_json::Error> {
        let raw: BTreeMap<Tab, Vec<Vec<serde_json::Value>>> = serde_json::from_str(json)?;
        let invalid = |what: String| <serde_json::Error as serde::de::Error>::custom(what);
        // 상류 PoE1 자료는 좌표를 글자로 적는다.
        let number = |v: &serde_json::Value| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        };
        let mut tabs = Vec::new();
        for (id, rows) in raw {
            let spec = id
                .spec(game)
                .ok_or_else(|| invalid(format!("이 게임에 없는 탭: {id}")))?;
            let entries = rows
                .into_iter()
                .map(|row| match row.as_slice() {
                    // 상류는 앞 네 값만 읽는다. PoE1 `divine vessel` 줄은 뒤에 값이 더 붙어 있다.
                    [x, y, name, rest @ ..] => {
                        let name = name
                            .as_str()
                            .ok_or_else(|| invalid(format!("{id}: 이름")))?;
                        let ninja_id = rest.first().and_then(|v| v.as_str());
                        let kind = match (name.strip_prefix("tab_"), ninja_id) {
                            (Some(tab), _) => Some(SlotKind::Button {
                                tab: Tab::deserialize(tab.into_deserializer())?,
                            }),
                            (None, Some(ninja_id)) => Some(SlotKind::Item {
                                name: match game {
                                    Game::Poe1 => poe1_name(id, name),
                                    Game::Poe2 => name.into(),
                                },
                                ninja_id: ninja_id.into(),
                            }),
                            (None, None) => None,
                        };
                        Ok(Entry {
                            x: number(x).ok_or_else(|| invalid(format!("{id}: x")))?,
                            y: number(y).ok_or_else(|| invalid(format!("{id}: y")))?,
                            kind,
                        })
                    }
                    _ => Err(invalid(format!("{id}: 칸 형식"))),
                })
                .collect::<Result<_, _>>()?;
            tabs.push(TabLayout {
                id,
                game,
                spec,
                entries,
            });
        }
        Ok(Self { game, tabs })
    }

    pub fn tab(&self, id: Tab) -> Option<usize> {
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

    /// 프로필에서 고를 수 있는 단위. 상류 PoE1 프로필은 엑잘 단위가 없다.
    pub fn choices(game: Game) -> &'static [Unit] {
        match game {
            Game::Poe1 => &[Unit::Chaos, Unit::Divine, Unit::Trend],
            Game::Poe2 => &Self::ALL,
        }
    }

    /// 데이터 팩의 화폐 그림 이름(상류 `img/GUI/currency/`). 변동률은 그림이 없다.
    pub fn icon_kind(self) -> Option<&'static str> {
        match self {
            Unit::Chaos => Some("currency_chaos"),
            Unit::Exalted => Some("currency_exalted"),
            Unit::Divine => Some("currency_divine"),
            Unit::Trend => None,
        }
    }

    /// 화폐 그림의 데이터 팩 안 경로.
    pub fn icon_path(self) -> Option<String> {
        self.icon_kind().map(crate::datapack::icon_path)
    }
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

    /// 상류 `Stash`의 거름망. 상류는 둘째 자리로 반올림하지만 여기서는 값을 배지에 보이는 자리로 반올림하고, 빈 하한은 0(변동률은 -999),
    /// 빈 상한은 999999로 본다. 양 끝을 포함한다.
    pub fn passes(&self, price: &Price) -> bool {
        let Some(unit) = self.unit else {
            return false;
        };
        let Some(mut value) = price.value(unit) else {
            return false;
        };
        let bot = self
            .bot
            .unwrap_or(if unit == Unit::Trend { -999. } else { 0. });
        let top = self.top.unwrap_or(999_999.);
        if unit != Unit::Trend {
            // `<0.001`로 보이는 값은 반올림으로 하한을 넘기지 않는다.
            if value < SMALLEST_PRICE && bot >= SMALLEST_PRICE {
                return false;
            }
            value = round_price(value, true);
        }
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
    let scaled = value * factor;
    if scaled.is_finite() {
        scaled.round() / factor
    } else {
        value
    }
}

/// 시세를 모르는 까닭. 0원과 구분해 회색 "–"로 보이고 프로필·합계에서 뺀다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoPrice {
    /// 받은 시세 목록에 이 칸이 없다.
    NotListed,
    /// 이 리그의 시세를 아직 받지 못했다(받는 중이거나 실패).
    NotFetched,
}

/// 칸 하나의 시세.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Price {
    /// poe.ninja의 영어 이름.
    pub name: String,
    /// 카오스, 엑잘, 디바인.
    #[serde(with = "price_units")]
    pub units: [Option<f64>; 3],
    /// poe.ninja 7일 변동률(%). 관측값이 없는 자리는 `None`으로 남긴다.
    #[serde(default)]
    pub trend: Vec<Option<f64>>,
}

mod price_units {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(units: &[Option<f64>; 3], s: S) -> Result<S::Ok, S::Error> {
        units.map(super::unit_quote).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[Option<f64>; 3], D::Error> {
        let units = <[Option<f64>; 3]>::deserialize(d)?;
        Ok(units.map(super::unit_quote))
    }
}

pub(crate) fn valid_price(value: f64) -> bool {
    value.is_finite() && value >= 0.
}

fn unit_quote(value: Option<f64>) -> Option<f64> {
    value.filter(|&v| valid_price(v))
}

impl Price {
    fn has_value(&self, unit: Unit) -> bool {
        self.value(unit).is_some()
    }

    pub fn value(&self, unit: Unit) -> Option<f64> {
        match unit {
            Unit::Chaos => unit_quote(self.units[0]),
            Unit::Exalted => unit_quote(self.units[1]),
            Unit::Divine => unit_quote(self.units[2]),
            Unit::Trend => self
                .trend
                .last()
                .copied()
                .flatten()
                .filter(|v| v.is_finite()),
        }
    }
}

/// 이보다 작은 시세는 `<0.001`로 적고, 시세 상자에서는 그 단위 줄을 뺀다.
pub const SMALLEST_PRICE: f64 = 0.001;

fn round_price(value: f64, compact: bool) -> f64 {
    let decimals = if compact && value > 1000. {
        0
    } else if compact && value > 10. {
        1
    } else if value < 0.1 {
        3
    } else {
        2
    };
    round_to(value, decimals)
}

/// 합계 등 단가보다 큰 값도 소수 둘째 자리까지 표시한다.
pub fn price_text(value: f64) -> String {
    if !valid_price(value) {
        return view::NO_PRICE.into();
    }
    if value > 0. && value < SMALLEST_PRICE {
        return format!("<{SMALLEST_PRICE}");
    }
    decimal(round_price(value, false), 3)
}

/// 변동률 글자. 시세와 헷갈리지 않게 부호와 `%`를 붙인다.
pub fn trend_text(value: f64) -> String {
    let value = round_to(value, 1);
    let sign = if value > 0. { "+" } else { "" };
    format!("{sign}{}%", decimal(value, 1))
}

/// 상류 배지 글자: 1000 넘으면 정수, 10 넘으면 소수 한 자리까지, 아니면 `price_text`.
pub fn badge_text(price: &Price, unit: Unit) -> String {
    let Some(value) = price.value(unit) else {
        return view::NO_PRICE.into();
    };
    match unit {
        Unit::Trend => trend_text(value),
        _ if value < SMALLEST_PRICE => price_text(value),
        Unit::Chaos | Unit::Exalted | Unit::Divine => price_text(round_price(value, true)),
    }
}

/// 같은 물건의 세 단위 가격에서 엑잘 한 개의 가격을 구한다. 환율이 없어도 엑잘로는 1이다.
fn per_exalted([chaos, exalted, divine]: [Option<f64>; 3]) -> [Option<f64>; 3] {
    let convert = |price: Option<f64>| {
        let value = price? / exalted.filter(|v| *v > 0.)?;
        value.is_finite().then_some(value)
    };
    [convert(chaos), Some(1.), convert(divine)]
}

/// poe.ninja 거래소 개요 한 종류를 ninja id → 시세로 푼다.
pub fn parse_overview(
    json: &str,
    game: Game,
    group: GroupId,
) -> Result<BTreeMap<String, Price>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Overview {
        core: Core,
        #[serde(default)]
        items: Vec<Item>,
        lines: Vec<Line>,
    }
    #[derive(Deserialize)]
    struct Item {
        id: String,
        name: String,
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
        value: Option<f64>,
        #[serde(default)]
        sparkline: Option<Sparkline>,
    }
    #[derive(Deserialize)]
    struct Sparkline {
        data: Option<Vec<Option<f64>>>,
    }
    let Overview { core, items, lines } = serde_json::from_str(json)?;
    let mut names: BTreeMap<_, _> = items.into_iter().map(|i| (i.id, i.name)).collect();
    let convert = |value: f64, unit: &str| {
        let converted = if core.primary == unit {
            value
        } else {
            value * core.rates.get(unit).filter(|&&rate| rate > 0.)?
        };
        converted.is_finite().then_some(converted)
    };
    let units = |value| {
        [
            convert(value, "chaos"),
            match game {
                Game::Poe1 => None,
                Game::Poe2 => convert(value, "exalted"),
            },
            convert(value, "divine"),
        ]
    };
    let mut prices: BTreeMap<_, _> = lines
        .into_iter()
        .filter_map(|line| {
            let value = unit_quote(line.value)?;
            let trend = line.sparkline.and_then(|s| s.data).unwrap_or_default();
            let price = Price {
                name: names.remove(&line.id).unwrap_or_default(),
                units: if game == Game::Poe2 && line.id == "exalted" && value == 0. {
                    per_exalted(units(1.))
                } else {
                    units(value)
                },
                trend,
            };
            Some((line.id, price))
        })
        .collect();
    if game == Game::Poe2 && group == GroupId::Currency {
        restore_exalted(&mut prices, units(1.));
    }
    Ok(prices)
}

fn restore_exalted(prices: &mut BTreeMap<String, Price>, basis: [Option<f64>; 3]) {
    if prices.is_empty() {
        return;
    }
    let orb = prices.entry("exalted".into()).or_default();
    if orb.name.is_empty() {
        orb.name = "Exalted Orb".into();
    }
    if orb.units == [None; 3] || orb.units == [Some(0.); 3] {
        orb.units = per_exalted(basis);
    }
}

/// 시세 묶음 하나. 받은 리그와 시각을 함께 둔다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PriceGroup {
    pub league: String,
    /// `prices`를 받은 시각. 다시 받다 실패해도 그대로다.
    pub fetched_unix_secs: u64,
    /// 마지막 받기가 실패했으면 다시 받을 시각.
    #[serde(default)]
    pub retry_unix_secs: Option<u64>,
    /// 이 묶음에서 현재 캐시와 다른 리그의 재시도 시각.
    #[serde(
        default,
        alias = "other_failure",
        deserialize_with = "read_retries",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub other_retries: BTreeMap<String, u64>,
    pub prices: BTreeMap<String, Price>,
}

fn read_retries<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Current(BTreeMap<String, u64>),
        Legacy(Option<(String, u64)>),
    }
    Ok(match Saved::deserialize(d)? {
        Saved::Current(map) => map,
        Saved::Legacy(pair) => pair.into_iter().collect(),
    })
}

impl PriceGroup {
    fn expires_at(&self) -> u64 {
        self.fetched_unix_secs.saturating_add(PRICE_TTL_SECS)
    }

    pub fn refresh_at(&self, league: &str) -> Option<u64> {
        if self.league == league {
            return Some(self.retry_unix_secs.unwrap_or_else(|| self.expires_at()));
        }
        self.other_retries.get(league).copied()
    }
}

/// 오버레이의 리그 줄.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LeagueLine {
    pub text: String,
    /// 마지막 받기가 실패했다. 경고색으로 그린다.
    pub failed: bool,
    price_stamp: Option<PriceStamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PriceStamp {
    league: String,
    fetched_unix_secs: u64,
}

impl LeagueLine {
    pub fn refresh_age(&mut self, now: u64) -> bool {
        let Some(stamp) = &self.price_stamp else {
            return false;
        };
        let age = age_text(now.saturating_sub(stamp.fetched_unix_secs));
        let failure = if self.failed { ", 갱신 실패" } else { "" };
        let text = format!("{}({age}{failure})", stamp.league);
        if text == self.text {
            return false;
        }
        self.text = text;
        true
    }
}

fn age_text(secs: u64) -> String {
    match secs / 60 {
        0 => "방금".into(),
        minutes @ 1..60 => format!("{minutes}분 전"),
        minutes @ 60..1440 => format!("{}시간 전", minutes / 60),
        minutes => format!("{}일 전", minutes / 1440),
    }
}

/// 상류 `[stash-ninja] prices 2.ini`에 해당하는 디스크 캐시. 창고 시세와 룬 닌자가 함께 읽는다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PriceCache {
    #[serde(deserialize_with = "known_keys")]
    pub groups: BTreeMap<GroupId, PriceGroup>,
    /// 마지막으로 받은 poe.ninja 경제 리그 목록.
    #[serde(default)]
    pub leagues: Vec<NinjaLeague>,
}

#[derive(Clone, Copy, Debug)]
pub struct RuneQuote {
    pub value: f64,
    /// 갱신에 실패한 값은 즉시 만료된다.
    pub expires: u64,
}

impl PriceCache {
    pub fn from_json(bytes: &[u8], game: Game) -> serde_json::Result<Self> {
        let mut cache: Self = serde_json::from_slice(bytes)?;
        // 이전 캐시는 환율을 따로 저장하지 않았다. PoE2 화폐 묶음은 모두 한 응답에서 환산했다.
        if game == Game::Poe2
            && let Some(group) = cache.groups.get_mut(&GroupId::Currency)
        {
            let basis = group
                .prices
                .values()
                .find(|p| p.units[1].is_some_and(|v| v > 0.))
                .map_or([None; 3], |p| p.units);
            restore_exalted(&mut group.prices, basis);
        }
        Ok(cache)
    }

    /// 리그가 다르거나, 받은 적 없거나, 61분이 지났으면 다시 받는다.
    pub fn stale(&self, group: GroupId, league: &str, now: u64) -> bool {
        self.groups
            .get(&group)
            .and_then(|entry| entry.refresh_at(league))
            .is_none_or(|at| now >= at)
    }

    /// `리그 이름(12분 전)`. 리그를 아직 모르거나 시세가 없으면 그 까닭을 적는다.
    pub fn league_line(&self, group: GroupId, league: &str, now: u64) -> LeagueLine {
        let group = self.groups.get(&group);
        let other = group.and_then(|g| g.other_retries.iter().max_by_key(|(_, at)| *at));
        let league = if league.is_empty() {
            group
                .filter(|g| g.retry_unix_secs.is_some() && g.prices.is_empty())
                .map(|g| g.league.as_str())
                .or_else(|| other.map(|(name, _)| name.as_str()))
                .unwrap_or_default()
        } else {
            league
        };
        if league.is_empty() {
            return LeagueLine {
                text: "리그 확인 중…".into(),
                ..LeagueLine::default()
            };
        }
        let failed = group.is_some_and(|g| {
            g.other_retries.contains_key(league)
                || (g.league == league && g.retry_unix_secs.is_some())
        });
        let group = group.filter(|g| g.league == league);
        let price_stamp = group.filter(|g| !g.prices.is_empty()).map(|g| PriceStamp {
            league: league.into(),
            fetched_unix_secs: g.fetched_unix_secs,
        });
        let mut line = LeagueLine {
            text: String::new(),
            failed,
            price_stamp,
        };
        if line.price_stamp.is_some() {
            line.refresh_age(now);
        } else {
            let status = if failed {
                "받기 실패"
            } else {
                "받는 중…"
            };
            line.text = format!("{league}({status})");
        }
        line
    }

    /// 빈 목록은 실패로 본다(상류 443~452행). 예전 시세를 두고 11분 뒤 다시 받는다.
    pub fn store(
        &mut self,
        group: GroupId,
        league: &str,
        now: u64,
        prices: BTreeMap<String, Price>,
    ) {
        if prices.is_empty() {
            return self.failed(group, league, now);
        }
        let entry = self.groups.entry(group).or_default();
        if let Some(at) = entry.retry_unix_secs.take() {
            entry
                .other_retries
                .insert(std::mem::take(&mut entry.league), at);
        }
        entry
            .other_retries
            .retain(|name, at| name != league && *at > now);
        entry.league = league.into();
        entry.fetched_unix_secs = now;
        entry.prices = prices;
    }

    /// 실패한 리그만 11분 뒤에 다시 받는다.
    pub fn failed(&mut self, group: GroupId, league: &str, now: u64) {
        let retry = now.saturating_add(RETRY_SECS);
        let entry = self.groups.entry(group).or_default();
        entry.other_retries.retain(|_, at| *at > now);
        if entry.league != league && (!entry.prices.is_empty() || entry.retry_unix_secs.is_some()) {
            entry.other_retries.insert(league.into(), retry);
        } else {
            entry.league = league.into();
            entry.retry_unix_secs = Some(retry);
        }
    }

    /// 이 리그의 시세만 돌려준다. 받은 묶음에 칸이 없으면 `NotListed`, 이 리그의 묶음을
    /// 아직 받지 못했으면 `NotFetched`다(상류는 둘 다 0으로 둔다).
    pub fn price(&self, group: GroupId, league: &str, ninja_id: &str) -> Result<Price, NoPrice> {
        let prices = self
            .groups
            .get(&group)
            .filter(|g| g.league == league && !g.prices.is_empty())
            .map(|g| &g.prices)
            .ok_or(NoPrice::NotFetched)?;
        prices.get(ninja_id).cloned().ok_or(NoPrice::NotListed)
    }

    fn cached_league(&self) -> Option<&str> {
        let mut groups = PRICE_GROUPS
            .iter()
            .filter_map(|id| self.groups.get(id))
            .filter(|g| !g.prices.is_empty());
        let first = groups
            .next()
            .or_else(|| self.groups.values().find(|g| !g.prices.is_empty()))?;
        groups
            .all(|g| g.league == first.league)
            .then_some(&first.league)
    }

    /// 같은 이름이 여러 묶음에 있으면 나중에 받은 값이다.
    pub fn exalted_by_name(&self, league: &str) -> BTreeMap<String, RuneQuote> {
        let mut groups: Vec<_> = PRICE_GROUPS
            .iter()
            .filter_map(|group| self.groups.get(group))
            .filter(|entry| !league.is_empty() && entry.league == league)
            .collect();
        groups.sort_by_key(|entry| entry.fetched_unix_secs);
        let mut prices = BTreeMap::new();
        for group in groups {
            let expires = if group.retry_unix_secs.is_some() {
                0
            } else {
                group.expires_at()
            };
            for price in group.prices.values() {
                if let Some(value) = price.value(Unit::Exalted)
                    && !price.name.is_empty()
                    && value > 0.
                {
                    prices.insert(price.name.clone(), RuneQuote { value, expires });
                }
            }
        }
        // 기준 화폐라 목록에 없거나 값이 0으로 온다.
        if !prices.is_empty() {
            prices.insert(
                "Exalted Orb".into(),
                RuneQuote {
                    value: 1.,
                    expires: u64::MAX,
                },
            );
        }
        prices
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod regressions {
    use super::*;

    #[test]
    fn unknown_conversion_is_not_a_zero_quote() {
        let json = r#"{"core":{"primary":"chaos"},"lines":[{"id":"x","primaryValue":0}]}"#;
        let prices = parse_overview(json, Game::Poe2, GroupId::Runes).unwrap();
        let price = &prices["x"];
        assert_eq!(badge_text(price, Unit::Chaos), "0");
        assert_eq!(badge_text(price, Unit::Divine), view::NO_PRICE);
        assert!(!Profile::new(None, Some(0.), Some(Unit::Divine)).passes(price));
        let saved = serde_json::to_value(price).unwrap();
        assert_eq!(saved["units"], serde_json::json!([0.0, null, null]));
        let loaded: Price = serde_json::from_value(saved).unwrap();
        assert_eq!(loaded.value(Unit::Chaos), Some(0.));
        assert_eq!(loaded.value(Unit::Divine), None);
    }

    #[test]
    fn invalid_prices_never_pass_a_profile() {
        for value in [-1., f64::NAN, f64::INFINITY] {
            let price = Price {
                units: [Some(value); 3],
                ..Default::default()
            };
            assert_eq!(
                serde_json::to_value(&price).unwrap()["units"],
                serde_json::json!([null, null, null])
            );
            assert_eq!(badge_text(&price, Unit::Chaos), view::NO_PRICE);
            assert!(!Profile::new(Some(-2.), None, Some(Unit::Chaos)).passes(&price));
        }
        let loaded: Price = serde_json::from_str(r#"{"name":"","units":[-1,0,null]}"#).unwrap();
        assert_eq!(loaded.units, [None, Some(0.), None]);
        let body = r#"{"core":{"primary":"chaos","rates":{"divine":1e308}},"lines":[{"id":"x","primaryValue":2},{"id":"y","primaryValue":-1}]}"#;
        let prices = parse_overview(body, Game::Poe2, GroupId::Runes).unwrap();
        assert_eq!(badge_text(&prices["x"], Unit::Divine), view::NO_PRICE);
        assert!(!prices.contains_key("y"));
    }

    #[test]
    fn profile_matches_compact_badge_precision() {
        for (unit, value, shown) in [(Unit::Chaos, 10.25, 10.3), (Unit::Divine, 1000.5, 1001.)] {
            let price = Price {
                units: [Some(value); 3],
                ..Default::default()
            };
            assert_eq!(badge_text(&price, unit), shown.to_string());
            assert!(
                Profile::new(Some(shown), Some(shown), Some(unit)).passes(&price),
                "{value} should match {shown}"
            );
        }
    }

    #[test]
    fn retries_survive_failures_and_success_in_other_leagues() {
        let mut cache = PriceCache::default();
        let group = GroupId::Runes;
        cache.failed(group, "A", 10);
        cache.failed(group, "B", 11);
        cache.store(group, "C", 12, [("x".into(), Price::default())].into());
        let cache =
            PriceCache::from_json(&serde_json::to_vec(&cache).unwrap(), Game::Poe2).unwrap();
        assert!(!cache.stale(group, "A", 13));
        assert!(!cache.stale(group, "B", 10 + RETRY_SECS));
        assert!(cache.stale(group, "A", 10 + RETRY_SECS));
        assert!(cache.stale(group, "D", 13));
    }
}
