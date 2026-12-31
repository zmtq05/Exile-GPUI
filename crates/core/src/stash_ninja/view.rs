//! 열린 창고 탭 한 장면의 계산(상류 `Stash`, `Stash_PriceInfo`, `Stash_Hotkeys`).
//! 좌표는 모두 게임 창 왼쪽 위 기준 물리 픽셀이다.

use super::{config::Config, config::TabConfig, *};
use crate::{
    geometry::{PhysicalRect, PhysicalSize, pillarbox_offset},
    rune_ninja::parse_hex_rgb,
    settings::{Hotkey, Settings, StashNinjaSettings},
};
use std::sync::Arc;

/// 종류마다 받은 응답에서 묶음 하나를 모은다. 여러 묶음이 같은 종류를 함께 쓴다.
/// 상류 `Stash_PriceFetch`처럼 한 종류라도 받지 못하거나 비어 있으면 묶음 전체가 실패다.
pub fn collect_group(
    game: Game,
    group: GroupId,
    responses: &BTreeMap<&str, Result<String, String>>,
) -> Result<BTreeMap<String, Price>, String> {
    let kinds = group.fetch_types(game);
    if kinds.is_empty() {
        return Err(format!("시세 종류가 없는 묶음: {group}"));
    }
    let mut prices = BTreeMap::new();
    for kind in kinds {
        let rows = responses
            .get(kind)
            .ok_or_else(|| "응답 없음".to_owned())
            .and_then(|response| response.as_ref().map_err(Clone::clone))
            .and_then(|body| parse_overview(body, game, group).map_err(|e| e.to_string()))
            .map_err(|e| format!("{kind}: {e}"))?;
        if rows.is_empty() {
            return Err(format!("{kind}: 빈 응답"));
        }
        prices.extend(rows);
    }
    Ok(prices)
}

/// 커서가 보관함 패널 밖이면 칸을 찾지 않는다(상류 주 반복문 989행).
pub fn hover_at(
    slots: &[Slot],
    point: PhysicalPoint,
    height: i32,
    offset: (i32, i32),
) -> Option<usize> {
    in_panel(point, height, offset)
        .then(|| hover(slots, point))
        .flatten()
}

/// 탭을 연 뒤 바뀌지 않는 값: 칸, 고른 프로필, 리그.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenTab {
    pub tab: usize,
    pub id: Tab,
    pub game: Game,
    /// 이 탭의 시세를 받는 묶음.
    pub group: GroupId,
    pub slots: Vec<Slot>,
    pub height: i32,
    pub offset: (i32, i32),
}

impl OpenTab {
    pub fn item_at(&self, rect: PhysicalRect, cursor: PhysicalPoint) -> Option<&str> {
        if !rect.contains(cursor) {
            return None;
        }
        let point = PhysicalPoint {
            x: cursor.x - rect.x,
            y: cursor.y - rect.y,
        };
        let index = hover_at(&self.slots, point, self.height, self.offset)?;
        self.slots[index].item_name()
    }

    pub fn new(
        layout: &Layout,
        tab: usize,
        size: PhysicalSize,
        controller: bool,
        config: &TabConfig,
    ) -> Self {
        let place = placement(&layout.tabs[tab], size, controller, config);
        Self {
            tab,
            id: layout.tabs[tab].id,
            group: layout.tabs[tab].spec.group,
            game: layout.game,
            slots: layout.tabs[tab].slots(place),
            height: place.height,
            offset: place.offset,
        }
    }
}

/// 탭별 간격과 폴더 설정을 반영한 배치. 간격을 고치지 않았으면 상류 기본값이다.
pub fn placement(
    tab: &TabLayout,
    size: PhysicalSize,
    controller: bool,
    config: &TabConfig,
) -> Placement {
    let height = size.height as i32;
    let (x, y) = if controller {
        controller_offset(height)
    } else {
        (0, 0)
    };
    Placement {
        height,
        gap: config.gap.unwrap_or_else(|| tab.default_gap(height)),
        in_folder: config.in_folder,
        offset: (x + pillarbox_offset(size.width, size.height), y),
    }
}

/// 옴니키를 누른 칸이 든 탭. 커서로 가리지 못하면 이름이 든 탭 가운데서 고른다.
/// 조각 탭과 전용 탭(균열·환영·의식·심연)에 함께 있으면 게임이 조각 탭에 넣으므로 조각 탭을
/// 열고, `dedicated`가 그 전용 탭 ID에 `true`를 주면 전용 탭을 연다. 그 밖에는 첫 탭(상류
/// omni-key.ahk 319~323행)이다.
pub fn pick_tab(
    layout: &Layout,
    name: &str,
    cursor: Option<PhysicalPoint>,
    size: PhysicalSize,
    controller: bool,
    config: &Config,
    dedicated: impl Fn(Tab) -> bool,
) -> Option<usize> {
    cursor
        .and_then(|p| {
            layout.pick(name, p, |tab| {
                placement(tab, size, controller, &config.tab(tab.id))
            })
        })
        .or_else(|| {
            let tabs: Vec<(usize, Tab)> = layout
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab.has_item(name))
                .map(|(index, tab)| (index, tab.id))
                .collect();
            let fragments = tabs.iter().find(|&&(_, id)| id == Tab::Fragments);
            let preferred = fragments.and_then(|_| {
                tabs.iter()
                    .find(|&&(_, id)| id != Tab::Fragments && dedicated(id))
            });
            preferred
                .or(fragments)
                .or(tabs.first())
                .map(|&(index, _)| index)
        })
}

/// 선택한 단위의 값이 없는 칸의 배지와 북마크 줄 글자.
pub const NO_PRICE: &str = "–";

/// 배지 하나. 좌표는 게임 창 왼쪽 위 기준 물리 픽셀이다.
#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub text: String,
    /// 지금 북마크 묶음에 든 칸. 북마크 색으로 그린다.
    pub bookmarked: bool,
    /// 선택한 단위의 값이 없는 칸. 북마크한 칸이 아니면 회색으로 그린다.
    pub missing: bool,
}

/// 북마크를 켠 탭의 지금 묶음(상류 `settings.stash[tab].bookmarks[bookmark]`).
#[derive(Debug, Clone, Copy)]
pub struct Bookmarks<'a> {
    /// 0부터 센다.
    pub set: usize,
    pub items: &'a BTreeMap<String, u32>,
}

/// 왼쪽 아래 북마크 목록(상류 `Stash`의 bookmarking 부분). 좌표는 물리 픽셀이다.
#[derive(Debug, Clone, PartialEq)]
pub struct BookmarkPanel {
    pub unit: Unit,
    pub x: i32,
    /// 머리 줄("북마크 N")의 위쪽.
    pub y: i32,
    pub width: i32,
    /// 1부터 센다.
    pub set: usize,
    pub rows: Arc<[BookmarkRow]>,
    /// 가격 칸의 너비. 합계와 정규식 칸이 이 너비에 맞춰 선다.
    pub price_width: i32,
    /// 두 줄 이상이고 목록이 화면 아래로 넘치지 않을 때의 합계(변동률이면 평균).
    pub total: Option<String>,
    /// 합계 줄 왼쪽의 정규식 칸. 누르면 정규식을 복사한다.
    pub regex: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BookmarkRow {
    pub name: String,
    pub label: String,
    pub price: String,
    pub hovered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn contains(&self, p: PhysicalPoint) -> bool {
        (self.x..self.x + self.width).contains(&p.x)
            && (self.y..self.y + self.height).contains(&p.y)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabButton {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileCell {
    /// 1부터 센다. 숫자키와 같다.
    pub number: usize,
    pub unit: Unit,
    pub top: Option<f64>,
    pub bot: Option<f64>,
    pub active: bool,
}

/// 커서 아래 아이템의 시세 상자(상류 `Stash_PriceInfo` 흐름 모드).
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub x: i32,
    pub y: i32,
    pub name: String,
    pub values: Vec<(Unit, String)>,
    pub trend: Vec<Option<f64>>,
    /// 시세 없는 칸이면 그 까닭. 이때 `values`와 `trend`는 비어 있다.
    pub missing: Option<NoPrice>,
    /// 효과 표를 열 때 누를 실제 스마트키.
    pub essence_key: Option<Hotkey>,
}

/// 창에 그릴 한 장면.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub badges: Vec<Badge>,
    pub buttons: Vec<TabButton>,
    pub profiles: Vec<ProfileCell>,
    pub league: LeagueLine,
    pub detail: Option<Detail>,
    pub bookmarks: Option<BookmarkPanel>,
    pub profile_bar: (i32, i32),
    pub profile_column: i32,
    pub font: f32,
    /// 일반 배지 글자와 배경. 지정하지 않은 색은 화면을 그릴 때 테마에서 고른다.
    pub text_color: Option<u32>,
    pub fill_color: Option<u32>,
    /// 상류 배지 색 5·6: 북마크한 칸과 목록에서 커서 아래 줄.
    pub bookmark_text_color: Option<u32>,
    pub bookmark_fill_color: Option<u32>,
}

/// 오버레이가 보일 것.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 고른 프로필을 통과한 칸의 시세. 켜진 프로필이 없으면 `None`.
    Prices(Option<usize>),
    /// 상류 시험 표시: 간격을 고친 뒤 모든 칸에 번호를 적어 칸이 맞는지 본다.
    Numbers,
}

impl Frame {
    /// 상류 `fSize2`.
    pub fn small_font(&self) -> f32 {
        (self.font - 3.).max(6.)
    }

    /// 상류 `fHeight2`: 작은 글자 줄 높이.
    pub fn small_line(&self) -> i32 {
        line_height(self.small_font())
    }

    pub fn line(&self) -> i32 {
        line_height(self.font)
    }

    // 커서가 움직여도 막대와 목록이 흔들리지 않도록 모든 아이템 칸을 본다.
    fn panel_y(&self, open: &OpenTab, x: i32, width: i32) -> i32 {
        let y = (f64::from(open.height) * 0.8) as i32 + open.offset.1
            - self.profile_column
            - self.line();
        open.slots
            .iter()
            .filter(|s| s.item_name().is_some() && s.x < x + width && s.x + s.width > x)
            .map(|s| s.y + s.height)
            .fold(y, i32::max)
    }
}

pub fn line_height(font: f32) -> i32 {
    (font * 1.3).round() as i32
}

/// `frame`이 한 장면을 계산할 재료.
pub struct Scene<'a> {
    pub open: &'a OpenTab,
    pub profiles: &'a [Profile; 5],
    pub mode: Mode,
    /// 북마크를 켠 탭만 `Some`이다.
    pub bookmarks: Option<Bookmarks<'a>>,
    /// 커서 아래 칸.
    pub hover: Option<usize>,
    pub league: LeagueLine,
    pub settings: &'a StashNinjaSettings,
    /// 창고 시세 글자 크기가 0일 때 쓰는 앱 글자 크기.
    pub app_font: u32,
    /// poe.ninja ID의 시세.
    pub prices: &'a dyn Fn(&str) -> Result<Price, NoPrice>,
    /// 배치 자료의 영어 이름을 게임 화면의 이름(한국어 클라이언트면 한국어)으로 바꾼다.
    /// 시세 상자와 북마크 줄에만 쓴다.
    pub names: &'a dyn Fn(&str) -> String,
}

/// 상류 `Stash`와 `Stash_PriceInfo`를 한 장면으로 계산한다.
pub fn frame(scene: Scene<'_>) -> Frame {
    let Scene {
        open,
        profiles,
        mode,
        bookmarks,
        hover,
        league,
        settings: s,
        app_font,
        prices,
        names,
    } = scene;
    let current = match mode {
        Mode::Prices(current) => current,
        Mode::Numbers => None,
    };
    let numbers = mode == Mode::Numbers;
    let profile = current.and_then(|i| profiles.get(i));
    let unit = profile.and_then(|p| p.unit).unwrap_or(Unit::Chaos);
    let font = if s.font_size == 0 {
        app_font
    } else {
        s.font_size
    } as f32;
    let mut frame = Frame {
        badges: Vec::new(),
        buttons: Vec::new(),
        profiles: Vec::new(),
        league,
        detail: None,
        bookmarks: None,
        profile_bar: (0, 0),
        profile_column: panel_width(open.height) / 10,
        font,
        text_color: parse_hex_rgb(&s.text_color),
        fill_color: parse_hex_rgb(&s.background_color),
        bookmark_text_color: parse_hex_rgb(&s.bookmark_text_color),
        bookmark_fill_color: parse_hex_rgb(&s.bookmark_background_color),
    };
    let marked = |name: &str| bookmarks.is_some_and(|b| b.items.contains_key(name));
    let shown = if numbers {
        (0..open.slots.len()).collect()
    } else {
        visible_slots(&open.slots, profile, prices, marked, hover)
    };
    let mut number = 0;
    for i in shown {
        let slot = &open.slots[i];
        match &slot.kind {
            SlotKind::Button { tab } => frame.buttons.push(TabButton {
                x: slot.x,
                y: slot.y,
                width: slot.width,
                height: slot.height,
                active: *tab == open.id,
            }),
            SlotKind::Item { name, ninja_id } => {
                let price = prices(ninja_id);
                number += 1;
                let text = match &price {
                    _ if numbers => number.to_string(),
                    Ok(price) => badge_text(price, unit),
                    Err(_) => NO_PRICE.into(),
                };
                let badge = Badge {
                    x: slot.x,
                    y: slot.y + slot.height - frame.small_line(),
                    width: slot.width,
                    text: format!("{text} "),
                    bookmarked: !numbers && marked(name),
                    missing: !numbers && !price.as_ref().is_ok_and(|p| p.has_value(unit)),
                };
                if !numbers && hover == Some(i) {
                    let exalt = open.game == Game::Poe2 && s.show_exalt;
                    frame.detail = Some(detail(&badge, &names(name), &price, exalt, s));
                }
                frame.badges.push(badge);
            }
        }
    }
    frame.profiles = profiles
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            Some(ProfileCell {
                number: i + 1,
                unit: p.unit?,
                top: p.top,
                bot: p.bot,
                active: current == Some(i),
            })
        })
        .collect();
    let width = frame.profiles.len() as i32 * frame.profile_column;
    let center = open.offset.0 + panel_width(open.height) / 2;
    // 북마크를 켜면 목록 오른쪽에서 시작한다.
    let x = if bookmarks.is_some() {
        center
    } else {
        center - width / 2
    };
    frame.profile_bar = (x, frame.panel_y(open, x, width));
    frame.bookmarks = bookmarks.map(|b| {
        let hovered = hover.and_then(|i| open.slots.get(i)?.item_name());
        bookmark_panel(open, b, unit, prices, names, hovered, &frame)
    });
    frame
}

/// 상류 북마크 목록: 패널 왼쪽 아래, 너비는 패널의 절반. 줄마다 "개수x 이름"(게임 화면의 이름)과 가격
/// (개수 × 단가, 변동률이면 마지막 값). 화면 아래에 닿으면 그 줄에서 멈추고 합계를 빼며,
/// 두 줄 이상일 때 합계(변동률이면 평균)와 그 왼쪽의 정규식 칸을 둔다.
fn bookmark_panel(
    open: &OpenTab,
    b: Bookmarks<'_>,
    unit: Unit,
    prices: &dyn Fn(&str) -> Result<Price, NoPrice>,
    names: &dyn Fn(&str) -> String,
    hovered: Option<&str>,
    f: &Frame,
) -> BookmarkPanel {
    let width = panel_width(open.height) / 2;
    let x = open.offset.0;
    let y = f.panel_y(open, x, width);
    let row = f.small_line();
    let ninja_id = |name: &str| {
        open.slots.iter().find_map(|s| match &s.kind {
            SlotKind::Item { name: n, ninja_id } if n == name => Some(ninja_id.as_str()),
            SlotKind::Item { .. } | SlotKind::Button { .. } => None,
        })
    };
    let mut rows = Vec::new();
    let mut values = Vec::new();
    let mut full = false;
    let text = |value| match unit {
        Unit::Trend => trend_text(value),
        Unit::Chaos | Unit::Exalted | Unit::Divine => price_text(value),
    };
    for (name, &count) in b.items {
        // 시세 없는 줄은 "–"로 적고 합계에서 뺀다.
        let price = if let Some(price) = ninja_id(name).and_then(|id| prices(id).ok())
            && let Some(quote) = price.value(unit)
        {
            let value = match unit {
                Unit::Trend => quote,
                Unit::Chaos | Unit::Exalted | Unit::Divine => f64::from(count) * quote,
            };
            values.push(value);
            format!("{} ", text(value))
        } else {
            format!("{NO_PRICE} ")
        };
        let local = names(name);
        rows.push(BookmarkRow {
            label: format!("{count}x {local}"),
            name: local,
            price,
            hovered: hovered == Some(name.as_str()),
        });
        let bottom = y + f.line() + row * rows.len() as i32;
        if bottom + row >= open.height {
            full = true;
            break;
        }
    }
    let sum: f64 = values.iter().sum();
    let total = (!full && values.len() > 1 && (unit == Unit::Trend || sum != 0.)).then(|| {
        let total = if unit == Unit::Trend {
            sum / values.len() as f64
        } else {
            sum
        };
        format!("{} ", text(total))
    });
    // 큰 글자에서 금액 앞자리가 잘리지 않게 가장 긴 가격만큼 넓힌다. 숫자 폭은 글자 크기의 0.6배로 넉넉히 잡는다.
    let longest = rows
        .iter()
        .map(|row| &row.price)
        .chain(&total)
        .map(|price| price.chars().count())
        .max()
        .unwrap_or(0);
    // 긴 금액은 글자를 줄여 맞추고 정규식과 이름에 적어도 3/8을 남긴다.
    let price_width = ((longest as f32 * f.small_font() * 0.6).ceil() as i32)
        .min(width * 5 / 8)
        .max(width * 3 / 10);
    // 정규식은 이름으로 만들므로 합계와 상관없이 두 줄 이상이 다 보이면 둔다.
    let regex = (!full && rows.len() > 1).then(|| {
        let room = width - price_width;
        let limit = if total.is_some() { room * 2 / 3 } else { room };
        let regex_width = ((f.small_font() * 6.5).round() as i32).min(limit);
        Rect {
            x,
            y: y + f.line() + row * rows.len() as i32,
            width: regex_width,
            height: row,
        }
    });
    BookmarkPanel {
        unit,
        x,
        y,
        width,
        set: b.set + 1,
        rows: rows.into(),
        price_width,
        total,
        regex,
    }
}

/// 엑잘 환산은 PoE2에서 설정을 켰을 때만 보인다(상류 PoE1 `show_exalt`는 늘 0).
fn detail(
    badge: &Badge,
    name: &str,
    price: &Result<Price, NoPrice>,
    exalt: bool,
    s: &StashNinjaSettings,
) -> Detail {
    let price = match price {
        Ok(price) => price,
        Err(missing) => {
            return Detail {
                x: badge.x + badge.width,
                y: badge.y,
                name: name.into(),
                values: Vec::new(),
                trend: Vec::new(),
                missing: Some(*missing),
                essence_key: None,
            };
        }
    };
    let mut values: Vec<_> = [Unit::Chaos, Unit::Exalted, Unit::Divine]
        .into_iter()
        .filter(|&unit| unit != Unit::Exalted || exalt)
        .collect();
    // 너무 작아 읽을 값이 없는 단위 줄은 뺀다. 모두 작으면 카오스 줄만 둔다.
    values.retain(|&u| price.value(u).is_some_and(|v| v >= SMALLEST_PRICE));
    if values.is_empty() {
        values.push(Unit::Chaos);
    }
    let values = values
        .into_iter()
        .map(|unit| (unit, format!("{} ", badge_text(price, unit))))
        .collect();
    let trend = if s.history {
        price.trend.clone()
    } else {
        Vec::new()
    };
    Detail {
        x: badge.x + badge.width,
        y: badge.y,
        name: name.into(),
        values,
        trend,
        missing: None,
        essence_key: None,
    }
}

/// 효과 표가 있는 PoE1 에센스 칸이면 표를 여는 방법. 표를 끈 설정에서는 안내하지 않는다.
pub fn essence_key(open: &OpenTab, slot: usize, settings: &Settings) -> Option<Hotkey> {
    let SlotKind::Item { name, .. } = &open.slots.get(slot)?.kind else {
        return None;
    };
    (open.game == Game::Poe1
        && settings.cheatsheets.enabled
        && settings.cheatsheets.essence_tooltip
        && crate::essence::poe1_table_for(name).is_some())
    .then_some(settings.hotkeys.omni)
}

/// 상류 `Stash_Hotkeys`: 켜진 프로필이고 지금과 다를 때만 바꾼다.
pub fn digit_profile(
    profiles: &[Profile; 5],
    current: Option<usize>,
    index: usize,
) -> Option<usize> {
    profiles
        .get(index)
        .filter(|p| p.unit.is_some() && current != Some(index))
        .map(|_| index)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceReply {
    Stale,
    LeagueMismatch,
    Accepted,
    LeagueSelected,
}

impl PriceReply {
    pub fn accepted(self) -> bool {
        matches!(self, Self::Accepted | Self::LeagueSelected)
    }

    pub fn refreshes(self, group: GroupId, visible: GroupId) -> bool {
        match self {
            Self::Stale => false,
            Self::LeagueMismatch | Self::Accepted => group == visible,
            Self::LeagueSelected => true,
        }
    }
}

/// 묶음마다 진행 중인 요청의 리그 설정. 설정이 바뀌면 새로 받고, 옛 설정의 응답은 버린다.
#[derive(Debug, Default)]
pub struct Requests {
    pending: BTreeMap<GroupId, Arc<str>>,
    /// 빈 설정으로 리그를 확인하지 못한 묶음이 다시 물을 수 있는 시각.
    retry_at: BTreeMap<(String, GroupId), u64>,
    /// 목록 없이 자동 조회에서 시세를 확보한 리그. 다음 조회 때도 목록을 먼저 찾는다.
    fallback: Option<String>,
    /// 빈 설정으로 받아 이번 실행에서 자동으로 고른 리그.
    auto: Option<String>,
}

impl Requests {
    /// 캐시를 견줄 리그. 빈 설정은 아직 자동으로 고른 리그가 없으면 빈 값이라 새로 받는다.
    pub fn league(&self, setting: &str) -> String {
        match setting.trim() {
            "" => self.auto.clone().unwrap_or_default(),
            setting => setting.into(),
        }
    }

    pub fn fallback_league<'a>(&'a self, cache: &'a PriceCache) -> Option<&'a str> {
        cache
            .leagues
            .first()
            .map(|league| league.name.as_str())
            .or(self.fallback.as_deref())
            .or_else(|| cache.cached_league())
    }

    /// 자동 리그 재확인이 캐시의 만료나 재시도보다 늦어지지 않게 한다.
    pub fn use_prices(&mut self, group: GroupId, league: &str, cache: &PriceCache) {
        let Some(retry) = self.retry_at.get_mut(&(league.into(), group)) else {
            return;
        };
        let entry = &cache.groups[&group];
        if let Some(at) = entry.refresh_at(league) {
            *retry = (*retry).min(at);
        }
        if cache.leagues.is_empty()
            && self.fallback.is_none()
            && entry.league == league
            && entry.retry_unix_secs.is_none()
            && !entry.prices.is_empty()
        {
            self.fallback = Some(league.into());
        }
    }

    /// 같은 설정으로 받는 중이면 새 요청을 만들지 않는다.
    /// 같은 리그를 다시 골라도 이전 응답과 구별하도록 요청마다 새 할당을 공유한다.
    pub fn begin(&mut self, group: GroupId, setting: &str) -> Option<Arc<str>> {
        let setting = setting.trim();
        if self.pending.get(&group).is_some_and(|s| &**s == setting) {
            return None;
        }
        let request = Arc::<str>::from(setting);
        self.pending.insert(group, Arc::clone(&request));
        Some(request)
    }

    /// 설정과 시세 중 먼저 확인한 자동 리그를 모든 묶음에 쓴다.
    pub fn confirm_auto(&mut self, setting: &str, league: &str) -> bool {
        if !setting.trim().is_empty() || self.auto.is_some() || league.is_empty() {
            return false;
        }
        self.auto = Some(league.into());
        self.fallback = None;
        self.retry_at.clear();
        true
    }

    /// 같은 묶음에서 나중에 시작한 요청은 남긴다.
    pub fn remove_pending(&mut self, group: GroupId, request: &Arc<str>) -> bool {
        if self
            .pending
            .get(&group)
            .is_none_or(|pending| !Arc::ptr_eq(pending, request))
        {
            return false;
        }
        self.pending.remove(&group);
        true
    }

    /// 늦게 받은 대체 시세는 버리되, 그 묶음이 열려 있으면 확정된 리그로 다시 조회한다.
    pub fn finish(
        &mut self,
        group: GroupId,
        request: Arc<str>,
        current: &str,
        league: &str,
        confirmed: bool,
        now: u64,
    ) -> PriceReply {
        if !self.remove_pending(group, &request) || &*request != current.trim() {
            return PriceReply::Stale;
        }
        if confirmed && self.confirm_auto(current, league) {
            return PriceReply::LeagueSelected;
        }
        if request.is_empty() && self.auto.is_none() {
            self.retry_at.retain(|_, at| *at > now);
            self.retry_at
                .insert((league.into(), group), now.saturating_add(RETRY_SECS));
            return PriceReply::Accepted;
        }
        if self.league(current) == league {
            PriceReply::Accepted
        } else {
            PriceReply::LeagueMismatch
        }
    }

    /// 빈 설정으로 리그를 확인하지 못한 묶음이 다시 물을 때를 기다리는지.
    pub fn waiting(&self, group: GroupId, league: &str, now: u64) -> bool {
        self.retry_at
            .get(&(league.into(), group))
            .is_some_and(|&at| now < at)
    }

    pub fn reset_fallback(&mut self) {
        self.cancel_pending();
        self.fallback = None;
    }

    /// 리그 설정을 바꾸기 전에 보낸 요청을 무효화한다. 새 리그의 캐시가 신선해 새로 받지 않을 때도 부른다.
    pub fn cancel_other_leagues(&mut self, setting: &str) {
        let setting = setting.trim();
        self.pending.retain(|_, request| &**request == setting);
        if !setting.is_empty() {
            self.fallback = None;
            self.retry_at.clear();
        }
    }

    /// 작업자가 나중에 돌려줄 응답만 무효화하고 자동 리그와 재시도 시각은 유지한다.
    pub fn cancel_pending(&mut self) {
        self.pending.clear();
    }

    pub fn idle(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests;
