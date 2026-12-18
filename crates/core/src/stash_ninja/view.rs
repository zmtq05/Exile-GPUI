//! 열린 창고 탭 한 장면의 계산(상류 `Stash`, `Stash_PriceInfo`, `Stash_Hotkeys`).
//! 좌표는 모두 게임 창 왼쪽 위 기준 물리 픽셀이다.

use super::{config::Config, config::TabConfig, *};
use crate::{rune_ninja::parse_hex_rgb, settings::StashNinjaSettings};

/// 상류 `Stash_PriceFetch`: 한 종류라도 받지 못하거나 비어 있으면 묶음 전체가 실패다.
pub fn collect_group(
    responses: Vec<(&str, Result<String, String>)>,
) -> Result<BTreeMap<String, Price>, String> {
    let mut prices = BTreeMap::new();
    for (kind, response) in responses {
        let rows = response
            .and_then(|body| parse_overview(&body).map_err(|e| e.to_string()))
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
    pub id: String,
    pub slots: Vec<Slot>,
    pub box_size: i32,
    pub height: i32,
    pub offset: (i32, i32),
}

impl OpenTab {
    pub fn new(
        layout: &Layout,
        tab: usize,
        height: i32,
        controller: bool,
        config: &TabConfig,
    ) -> Self {
        let place = placement(&layout.tabs[tab], height, controller, config);
        Self {
            tab,
            id: layout.tabs[tab].id.clone(),
            slots: layout.tabs[tab].slots(place),
            box_size: layout.tabs[tab].box_size(height),
            height,
            offset: place.offset,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn group(&self) -> &str {
        price_group(&self.id)
    }
}

/// 탭별 간격과 폴더 설정을 반영한 배치. 간격을 고치지 않았으면 상류 기본값이다.
pub fn placement(tab: &TabLayout, height: i32, controller: bool, config: &TabConfig) -> Placement {
    Placement {
        height,
        gap: config.gap.unwrap_or_else(|| tab.default_gap(height)),
        in_folder: config.in_folder,
        offset: if controller {
            controller_offset(height)
        } else {
            (0, 0)
        },
    }
}

/// 옴니키를 누른 칸이 든 탭. 커서로 가리지 못하면 이름이 든 탭이 하나뿐일 때 그 탭을 연다.
pub fn pick_tab(
    layout: &Layout,
    name: &str,
    cursor: Option<PhysicalPoint>,
    height: i32,
    controller: bool,
    config: &Config,
) -> Option<usize> {
    cursor
        .and_then(|p| {
            layout.pick(name, p, |tab| {
                placement(tab, height, controller, &config.tab(&tab.id))
            })
        })
        .or_else(|| {
            let mut tabs = layout
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab.has_item(name));
            let (index, _) = tabs.next()?;
            tabs.next().is_none().then_some(index)
        })
}

/// 배지 하나. 좌표는 게임 창 왼쪽 위 기준 물리 픽셀이다.
#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabButton {
    pub x: i32,
    pub y: i32,
    pub size: i32,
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
    pub trend: Vec<f64>,
    pub labels: [String; 3],
}

/// 창에 그릴 한 장면.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub badges: Vec<Badge>,
    pub buttons: Vec<TabButton>,
    pub profiles: Vec<ProfileCell>,
    pub league: String,
    pub detail: Option<Detail>,
    pub height: i32,
    pub offset: (i32, i32),
    pub font: f32,
    /// 상류 배지 색 1·2: 글자와 배경. 고른 하위 탭 버튼과 프로필 칸도 이 색을 쓴다.
    pub text_color: u32,
    pub fill_color: u32,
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
}

pub fn line_height(font: f32) -> i32 {
    (font * 1.3).round() as i32
}

/// 상류 `Stash`와 `Stash_PriceInfo`를 한 장면으로 계산한다.
#[allow(clippy::too_many_arguments)]
pub fn frame(
    open: &OpenTab,
    profiles: &[Profile; 5],
    mode: Mode,
    prices: impl Fn(&str) -> Price,
    hover: Option<usize>,
    league: &str,
    s: &StashNinjaSettings,
    app_font: u32,
) -> Frame {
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
    let small_line = line_height((font - 3.).max(6.));
    let dbox = open.box_size;
    let mut frame = Frame {
        badges: Vec::new(),
        buttons: Vec::new(),
        profiles: Vec::new(),
        league: league.into(),
        detail: None,
        height: open.height,
        offset: open.offset,
        font,
        text_color: parse_hex_rgb(&s.text_color).unwrap_or_default(),
        fill_color: parse_hex_rgb(&s.background_color).unwrap_or_default(),
    };
    let shown = if numbers {
        (0..open.slots.len()).collect()
    } else {
        visible_slots(&open.slots, profile, &prices, hover)
    };
    let mut number = 0;
    for i in shown {
        let slot = &open.slots[i];
        match &slot.kind {
            SlotKind::Button { tab } => frame.buttons.push(TabButton {
                x: slot.x,
                y: slot.y,
                size: slot.size,
                active: tab == open.id(),
            }),
            SlotKind::Item { name, ninja_id } => {
                let price = prices(ninja_id);
                number += 1;
                let text = if numbers {
                    number.to_string()
                } else {
                    badge_text(&price, unit)
                };
                let badge = Badge {
                    x: slot.x,
                    y: slot.y + dbox - small_line,
                    width: dbox,
                    text: format!("{text} "),
                };
                if !numbers && hover == Some(i) {
                    frame.detail = Some(detail(&badge, name, &price, s));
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
    frame
}

fn detail(badge: &Badge, name: &str, price: &Price, s: &StashNinjaSettings) -> Detail {
    let values = [Unit::Chaos, Unit::Exalted, Unit::Divine]
        .into_iter()
        .filter(|&unit| unit != Unit::Exalted || s.show_exalt)
        .map(|unit| (unit, format!("{:.2} ", round_to(price.value(unit), 2))))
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
        labels: trend_labels(trend_summary(&trend)),
        trend,
    }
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

/// 묶음마다 진행 중인 요청의 리그 설정. 설정이 바뀌면 새로 받고, 옛 설정의 응답은 버린다.
#[derive(Debug, Default)]
pub struct Requests {
    pending: BTreeMap<String, String>,
    /// 빈 설정으로 리그를 확인하지 못한 묶음이 다시 물을 수 있는 시각.
    retry_at: BTreeMap<String, u64>,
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

    /// 같은 설정으로 받는 중이면 `false`. 다른 설정이면 그 요청으로 바꾼다.
    pub fn begin(&mut self, group: &str, setting: &str) -> bool {
        let setting = setting.trim();
        if self.pending.get(group).is_some_and(|s| s == setting) {
            return false;
        }
        self.pending.insert(group.into(), setting.into());
        true
    }

    /// 요청할 때의 설정이 지금 설정과 같고 받은 리그가 지금 볼 리그와 맞을 때만 `true`.
    /// 옛 설정의 응답이나 이미 확인한 자동 리그와 다른 대체 응답은 요청만 끝내고 버린다.
    /// `confirmed`는 빈 설정으로 리그 목록에서 확인한 리그다. 목록을 못 받았으면 `None`이고,
    /// 그 묶음은 실패한 시세처럼 11분 뒤에 다시 묻는다.
    pub fn finish(
        &mut self,
        group: &str,
        setting: &str,
        current: &str,
        league: &str,
        confirmed: Option<&str>,
        now: u64,
    ) -> bool {
        let setting = setting.trim();
        if self.pending.get(group).is_none_or(|s| s != setting) {
            return false;
        }
        self.pending.remove(group);
        if setting != current.trim() {
            return false;
        }
        if setting.is_empty() {
            match confirmed.filter(|l| !l.is_empty()) {
                Some(found) => {
                    self.auto = Some(found.into());
                    self.retry_at.remove(group);
                }
                None => {
                    self.retry_at
                        .insert(group.into(), now + PRICE_TTL_SECS - FAILED_AGE_SECS);
                }
            }
        }
        let want = self.league(current);
        want.is_empty() || want == league
    }

    /// 빈 설정으로 리그를 확인하지 못한 묶음이 다시 물을 때를 기다리는지.
    pub fn waiting(&self, group: &str, now: u64) -> bool {
        self.retry_at.get(group).is_some_and(|&at| now < at)
    }

    pub fn idle(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests;
