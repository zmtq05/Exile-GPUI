//! Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`) 이식: 보관함 전용 탭 칸 좌표,
//! 프로필 거름망, poe.ninja 탭별 시세.

use crate::{
    datapack::Items,
    game::Game,
    geometry::PhysicalPoint,
    rune_ninja::{NinjaLeague, PRICE_GROUPS},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod config;
pub mod view;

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

/// 상류 `Init_stash`의 PoE2 탭 표(74행): 칸 = 높이 / 분모와 기본 간격.
const POE2_TABS: &[(&str, i32, Gap)] = &[
    ("abyss", 20, Gap::Ratio(1, 90)),
    ("breach", 20, Gap::Ratio(1, 80)),
    ("currency1", 20, Gap::Ratio(1, 160)),
    ("delirium", 20, Gap::Ratio(7, 480)),
    ("essences", 24, Gap::Ratio(1, 120)),
    ("fragments", 20, Gap::Ratio(1, 80)),
    ("idols", 20, Gap::Ratio(1, 80)),
    ("ritual", 20, Gap::Ratio(1, 160)),
    ("runes1", 20, Gap::Ratio(1, 180)),
    ("runes2", 20, Gap::Ratio(1, 80)),
    ("expedition", 20, Gap::Ratio(1, 80)),
    ("soulcores", 20, Gap::Ratio(1, 80)),
];

/// 상류 `Init_stash`의 PoE1 탭 표(69~72행).
const POE1_TABS: &[(&str, i32, Gap)] = &[
    ("delve", 20, Gap::Ratio(1, 80)),
    ("essences", 24, Gap::Pixels(4)),
    ("fragments", 24, Gap::Ratio(1, 72)),
    ("threads", 20, Gap::Ratio(1, 72)),
    ("currency1", 24, Gap::Ratio(1, 90)),
    ("currency2", 24, Gap::Ratio(1, 90)),
    ("currency3", 24, Gap::Ratio(1, 90)),
    ("blight", 24, Gap::Ratio(1, 60)),
    ("delirium", 20, Gap::Ratio(1, 72)),
    ("ultimatum", 20, Gap::Ratio(1, 90)),
];

/// 상류 `Settings_stash2`의 "폴더 안" 묶음. 한 탭을 바꾸면 묶음 전체가 바뀐다.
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
const POE1_FOLDER_GROUPS: &[&[&str]] = &[
    &["fragments", "threads"],
    &["currency1", "currency2", "currency3"],
    &["delve"],
    &["blight"],
    &["delirium"],
    &["essences"],
    &["ultimatum"],
];

/// 상류 `Stash_PriceFetch`의 종류 표. 열쇠는 시세 묶음(`price_group`).
const POE2_TYPES: &[(&str, &[&str])] = &[
    ("abyss", &["Fragments", "Abyss", "Ritual"]),
    ("currency", &["Currency"]),
    ("delirium", &["Delirium", "Fragments", "Ritual"]),
    ("essences", &["Essences"]),
    ("expedition", &["Expedition", "Verisium"]),
    ("fragments", &["Fragments", "Breach", "Ritual"]),
    ("idols", &["Idols"]),
    ("ritual", &["Ritual"]),
    ("runes", &["Runes"]),
    ("soulcores", &["SoulCores"]),
    // 창고 탭에는 없고 룬 닌자만 쓴다.
    ("uncut-gems", &["UncutGems"]),
];
/// PoE1. 상류는 정수 탭의 시뮬라크룸을 fragments 묶음에서, 조각 탭의 현실 조각 같은 칸을
/// currency 묶음에서 읽는다(`exceptions`). 여기서는 탭 묶음이 그 종류까지 함께 받는다.
const POE1_TYPES: &[(&str, &[&str])] = &[
    (
        "currency",
        &[
            "Currency",
            "Astrolabe",
            "EnshroudingCrystal",
            "Fragment",
            "AllflameEmber",
        ],
    ),
    ("fragments", &["Fragment", "Currency"]),
    ("delve", &["Fossil", "Resonator"]),
    ("essences", &["Essence"]),
    ("blight", &["Oil"]),
    ("delirium", &["DeliriumOrb", "Fragment"]),
];

/// 상류는 61분이 지나면 다시 받는다(`now >= 61`, 분 단위 내림).
pub const PRICE_TTL_SECS: u64 = 61 * 60;
/// 실패하면 11분 뒤에 다시 받는다(상류는 받은 시각을 50분 전으로 적는다).
pub const RETRY_SECS: u64 = 11 * 60;

/// 탭 하나의 시세를 받는 묶음. PoE2는 화폐가 `currency`, 룬 두 탭이 `runes`, 균열이
/// `fragments`를 쓴다. PoE1은 화폐 세 탭과 촉매 탭이 `currency`를 쓴다. 상류에서 종류 표가
/// 없는 PoE1 실 탭은 같은 폴더의 `fragments`를 쓴다.
pub fn price_group(game: Game, tab: &str) -> &str {
    match (game, tab) {
        (Game::Poe2, "currency1") => "currency",
        (Game::Poe2, "runes1" | "runes2") => "runes",
        (Game::Poe2, "breach") => "fragments",
        (Game::Poe1, "currency1" | "currency2" | "currency3" | "ultimatum") => "currency",
        (Game::Poe1, "threads") => "fragments",
        (_, other) => other,
    }
}

/// 시세 묶음 하나가 poe.ninja에 묻는 종류들.
pub fn fetch_types(game: Game, group: &str) -> &'static [&'static str] {
    let types = match game {
        Game::Poe1 => POE1_TYPES,
        Game::Poe2 => POE2_TYPES,
    };
    types
        .iter()
        .find(|(id, _)| *id == group)
        .map_or(&[], |(_, types)| types)
}

/// 같은 폴더 묶음에 든 탭들. 표에 없는 탭은 자기만 든다.
pub fn folder_group(game: Game, tab: &str) -> Vec<&str> {
    let groups = match game {
        Game::Poe1 => POE1_FOLDER_GROUPS,
        Game::Poe2 => POE2_FOLDER_GROUPS,
    };
    groups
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
pub fn english_name<'a>(items: &'a Items, name: &'a str) -> &'a str {
    items
        .bases
        .values()
        .find(|base| base.ko == name)
        .map_or(name, |base| base.en.as_str())
}

/// 배치 자료의 영어 이름을 게임 화면의 이름으로 바꾼다. 한국어 이름이 없으면 그대로 쓴다.
pub fn local_name<'a>(items: &'a Items, english: &'a str) -> &'a str {
    items
        .bases
        .values()
        .find(|base| base.en.eq_ignore_ascii_case(english) && !base.ko.is_empty())
        .map_or(english, |base| base.ko.as_str())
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
                            // 시세 없는 칸은 걸러지지 않고 회색 "–"로 남는다.
                            price(ninja_id).ok().is_none_or(|price| p.passes(&price))
                        }))
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// 상류 `Stash_PriceHistory`의 오른쪽 숫자: 최고 상승, 마지막 값, 최저 하락(소수 한 자리).
/// 상승이 없으면 최고는 0, 하락이 없으면 최저는 0이다.
pub fn trend_summary(trend: &[f64]) -> [f64; 3] {
    let up = trend.iter().copied().fold(0., f64::max);
    let down = trend.iter().copied().fold(0., f64::min);
    let last = trend.last().copied().unwrap_or(0.);
    [round_to(up, 1), round_to(last, 1), round_to(down, 1)]
}

/// 상류는 0.0%인 최고·최저와 마지막 값과 같은 최고·최저를 비워 둔다.
pub fn trend_labels(summary: [f64; 3]) -> [String; 3] {
    let [up, last, down] = summary;
    let text = |v: f64, hide: bool| {
        if hide {
            String::new()
        } else {
            format!("{v:.1}%")
        }
    };
    [
        text(up, up == 0. || up == last),
        format!("{last:.1}%"),
        text(down, down == 0. || down == last),
    ]
}

/// 상류 하위 탭 버튼 크기(너비, 높이). PoE2는 높이/20 정사각형이다. PoE1 화폐 탭 버튼은
/// 높이/36에 너비가 4.5배, 조각·실 탭 버튼은 높이×19/720에 너비가 4배다. 상류는 조각·실 탭
/// 버튼도 높이/36 × 4.5 크기로 커서를 찾지만, 여기서는 그린 크기로 찾는다.
pub fn button_size(game: Game, button: &str, height: i32) -> (i32, i32) {
    let h = f64::from(height);
    match game {
        Game::Poe2 => {
            let size = (h / 20.).round() as i32;
            (size, size)
        }
        Game::Poe1 if button.contains("currency") => {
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
        tab: String,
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
    name: String,
    ninja_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabLayout {
    pub id: String,
    game: Game,
    denom: i32,
    gap: Gap,
    entries: Vec<Entry>,
}

impl TabLayout {
    pub fn box_size(&self, height: i32) -> i32 {
        height / self.denom
    }

    pub fn default_gap(&self, height: i32) -> i32 {
        match self.gap {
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
            let (kind, (width, height)) = match (e.name.strip_prefix("tab_"), &e.ninja_id) {
                (Some(tab), _) => (
                    SlotKind::Button { tab: tab.into() },
                    button_size(self.game, tab, p.height),
                ),
                (None, Some(id)) => (
                    SlotKind::Item {
                        name: e.name.clone(),
                        ninja_id: id.clone(),
                    },
                    self.item_size(&e.name, p.height),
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
            .any(|e| e.ninja_id.is_some() && e.name.eq_ignore_ascii_case(name))
    }
}

/// 상류 PoE1 배치 자료는 이름을 줄여 적는다(`Init_stash` 121~133행). 정수는 앞자리 숫자가 등급,
/// 기름·섬망 구슬·촉매·화석은 뒤 단어를 붙인다.
fn poe1_name(tab: &str, raw: &str) -> String {
    const ESSENCES: [&str; 7] = [
        "whispering",
        "muttering",
        "weeping",
        "wailing",
        "screaming",
        "shrieking",
        "deafening",
    ];
    match tab {
        "essences" => match raw.chars().next().and_then(|c| c.to_digit(10)) {
            Some(tier @ 1..=7) => raw.replace(
                char::from_digit(tier, 10).expect("한 자리 숫자"),
                &format!("{} essence of", ESSENCES[tier as usize - 1]),
            ),
            _ => raw.into(),
        },
        "blight" if !raw.contains("extractor") => format!("{raw} oil"),
        "delirium" if !raw.contains("simulacrum") => format!("{raw} delirium orb"),
        "ultimatum" => format!("{raw} catalyst"),
        "delve" if !raw.contains("resonator") => format!("{raw} fossil"),
        _ => raw.into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub game: Game,
    pub tabs: Vec<TabLayout>,
}

impl Layout {
    pub fn poe2() -> Self {
        Self::parse(POE2_LAYOUT, Game::Poe2).expect("내장 PoE2 Stash-Ninja 배치 자료")
    }

    pub fn poe1() -> Self {
        Self::parse(POE1_LAYOUT, Game::Poe1).expect("내장 PoE1 Stash-Ninja 배치 자료")
    }

    pub fn parse(json: &str, game: Game) -> Result<Self, serde_json::Error> {
        let raw: BTreeMap<String, Vec<Vec<serde_json::Value>>> = serde_json::from_str(json)?;
        let invalid = |what: String| <serde_json::Error as serde::de::Error>::custom(what);
        let table = match game {
            Game::Poe1 => POE1_TABS,
            Game::Poe2 => POE2_TABS,
        };
        // 상류 PoE1 자료는 좌표를 글자로 적는다.
        let number = |v: &serde_json::Value| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        };
        let mut tabs = Vec::new();
        for (id, rows) in raw {
            let &(_, denom, gap) = table
                .iter()
                .find(|(tab, ..)| *tab == id)
                .ok_or_else(|| invalid(format!("탭 표에 없는 탭: {id}")))?;
            let entries = rows
                .into_iter()
                .map(|row| match row.as_slice() {
                    // 상류는 앞 네 값만 읽는다. PoE1 `divine vessel` 줄은 뒤에 값이 더 붙어 있다.
                    [x, y, name, rest @ ..] => {
                        let name = name
                            .as_str()
                            .ok_or_else(|| invalid(format!("{id}: 이름")))?;
                        Ok(Entry {
                            x: number(x).ok_or_else(|| invalid(format!("{id}: x")))?,
                            y: number(y).ok_or_else(|| invalid(format!("{id}: y")))?,
                            name: match game {
                                Game::Poe1 => poe1_name(&id, name),
                                Game::Poe2 => name.into(),
                            },
                            ninja_id: rest.first().and_then(|v| v.as_str()).map(Into::into),
                        })
                    }
                    _ => Err(invalid(format!("{id}: 칸 형식"))),
                })
                .collect::<Result<_, _>>()?;
            tabs.push(TabLayout {
                id,
                game,
                denom,
                gap,
                entries,
            });
        }
        Ok(Self { game, tabs })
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
        self.icon_kind().map(|kind| format!("icons/{kind}.png"))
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
        let value = match unit {
            Unit::Trend => price.trend_last(),
            unit @ (Unit::Chaos | Unit::Exalted | Unit::Divine) => round_shown(price.value(unit)),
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

/// 이보다 작은 시세는 `<0.001`로 적고, 시세 상자에서는 그 단위 줄을 뺀다.
pub const SMALLEST_PRICE: f64 = 0.001;

/// 소수 둘째 자리로 반올림한다. 0.1보다 싼 값은 0.00으로 사라지지 않게 셋째 자리까지 둔다.
fn round_shown(value: f64) -> f64 {
    round_to(value, if value < 0.1 { 3 } else { 2 })
}

/// 시세 글자. 자릿수는 `round_shown`과 같다.
pub fn price_text(value: f64) -> String {
    if value <= 0. || value >= 0.1 {
        format!("{:.2}", round_shown(value))
    } else if value < SMALLEST_PRICE {
        format!("<{SMALLEST_PRICE}")
    } else {
        round_shown(value).to_string()
    }
}

/// 변동률 글자. 시세와 헷갈리지 않게 부호와 `%`를 붙인다.
pub fn trend_text(value: f64) -> String {
    let value = round_to(value, 1);
    if value == 0. {
        "0.0%".into()
    } else {
        format!("{value:+.1}%")
    }
}

/// 상류 배지 글자: 1000 넘으면 정수, 10 넘으면 소수 한 자리, 아니면 `price_text`.
pub fn badge_text(price: &Price, unit: Unit) -> String {
    let value = price.value(unit);
    match unit {
        Unit::Trend => trend_text(value),
        // 거름망과 같게 반은 0에서 먼 쪽으로 올린다(`format!`은 반을 짝수 쪽으로 보낸다).
        _ if value > 1000. => format!("{:.0}", round_to(value, 0)),
        _ if value > 10. => format!("{:.1}", round_to(value, 1)),
        Unit::Chaos | Unit::Exalted | Unit::Divine => price_text(value),
    }
}

/// poe.ninja 거래소 개요 한 종류를 ninja id → 시세로 푼다. PoE1은 상류처럼 엑잘 값을 0으로 둔다.
pub fn parse_overview(
    json: &str,
    game: Game,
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
        value: f64,
        #[serde(default)]
        sparkline: Option<Sparkline>,
    }
    #[derive(Deserialize)]
    struct Sparkline {
        #[serde(default)]
        data: Vec<Option<f64>>,
    }
    let Overview { core, items, lines } = serde_json::from_str(json)?;
    let mut names: BTreeMap<_, _> = items.into_iter().map(|i| (i.id, i.name)).collect();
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
                name: names.remove(&line.id).unwrap_or_default(),
                units: [
                    convert(line.value, "chaos"),
                    match game {
                        Game::Poe1 => 0.,
                        Game::Poe2 => convert(line.value, "exalted"),
                    },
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
    /// `prices`를 받은 시각. 다시 받다 실패해도 그대로다.
    pub fetched_unix_secs: u64,
    /// 마지막 받기가 실패했으면 다시 받을 시각.
    #[serde(default)]
    pub retry_unix_secs: Option<u64>,
    pub prices: BTreeMap<String, Price>,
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
    pub groups: BTreeMap<String, PriceGroup>,
    /// 마지막으로 받은 poe.ninja 경제 리그 목록.
    #[serde(default)]
    pub leagues: Vec<NinjaLeague>,
}

impl PriceCache {
    /// 리그가 다르거나, 받은 적 없거나, 61분이 지났으면 다시 받는다.
    pub fn stale(&self, group: &str, league: &str, now: u64) -> bool {
        self.groups.get(group).is_none_or(|g| {
            g.league != league
                || match g.retry_unix_secs {
                    Some(at) => now >= at,
                    None => now.saturating_sub(g.fetched_unix_secs) >= PRICE_TTL_SECS,
                }
        })
    }

    /// `리그 이름(12분 전)`. 리그를 아직 모르거나 시세가 없으면 그 까닭을 적는다.
    pub fn league_line(&self, group: &str, league: &str, now: u64) -> LeagueLine {
        if league.is_empty() {
            return LeagueLine {
                text: "리그 확인 중…".into(),
                ..LeagueLine::default()
            };
        }
        let group = self.groups.get(group).filter(|g| g.league == league);
        let failed = group.is_some_and(|g| g.retry_unix_secs.is_some());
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
    pub fn store(&mut self, group: &str, league: &str, now: u64, prices: BTreeMap<String, Price>) {
        if prices.is_empty() {
            return self.failed(group, league, now);
        }
        self.groups.insert(
            group.into(),
            PriceGroup {
                league: league.into(),
                fetched_unix_secs: now,
                retry_unix_secs: None,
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
        entry.retry_unix_secs = Some(now + RETRY_SECS);
    }

    /// 이 리그의 시세만 돌려준다. 받은 묶음에 칸이 없으면 `NotListed`, 이 리그의 묶음을
    /// 아직 받지 못했으면 `NotFetched`다(상류는 둘 다 0으로 둔다).
    pub fn price(&self, group: &str, league: &str, ninja_id: &str) -> Result<Price, NoPrice> {
        let prices = self
            .groups
            .get(group)
            .filter(|g| g.league == league && !g.prices.is_empty())
            .map(|g| &g.prices)
            .ok_or(NoPrice::NotFetched)?;
        prices.get(ninja_id).cloned().ok_or(NoPrice::NotListed)
    }

    /// 룬 닌자가 쓰는 영어 이름 → 엑잘티드 시세. 같은 이름이 여러 묶음에 있으면 나중에 받은 값이다.
    pub fn exalted_by_name(&self, league_of: impl Fn(&str) -> String) -> BTreeMap<String, f64> {
        let mut groups: Vec<_> = PRICE_GROUPS
            .iter()
            .filter_map(|&group| {
                let entry = self.groups.get(group)?;
                (entry.league == league_of(group)).then_some(entry)
            })
            .collect();
        groups.sort_by_key(|entry| entry.fetched_unix_secs);
        let mut prices: BTreeMap<_, _> = groups
            .into_iter()
            .flat_map(|entry| entry.prices.values())
            .filter(|price| !price.name.is_empty() && price.value(Unit::Exalted) > 0.)
            .map(|price| (price.name.clone(), price.value(Unit::Exalted)))
            .collect();
        // 기준 화폐라 목록에 없거나 값이 0으로 온다.
        if !prices.is_empty() {
            prices.insert("Exalted Orb".into(), 1.);
        }
        prices
    }
}

#[cfg(test)]
mod tests;
