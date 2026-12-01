//! 검색 목록 행을 표시하고 선택만 전달한다. 커서 이탈은 창 전체 물리 사각형으로 조정자가 판정한다(`omni::CursorExit`).
use super::theme::{self, Theme};
use crate::omni::{MenuRequest, calibration_targets};
use exile_core::search_strings::SearchStrings;
use gpui::{
    Context, EventEmitter, Pixels, ScrollHandle, SharedString, Window, div, point, prelude::*, rgb,
    transparent_black,
};

/// 글자 크기에 비례하는 창 폭(물리 px). 게임 클라이언트 폭을 넘지 않는다.
pub fn menu_width(font_size: u8, client_width: u32) -> u32 {
    (360 * u32::from(font_size)).div_ceil(14).min(client_width)
}

// 글자 14 기준 물리 px. 렌더와 창 높이 계산이 같은 값을 쓴다.
const ROW_HEIGHT: f32 = 26.;
const HEADER_HEIGHT: f32 = 20.;
const SEPARATOR_HEIGHT: f32 = 9.;
const HEADER_TEXT_SIZE: f32 = 12.;
const ERROR_TEXT: u32 = 0xF2C2B8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRow {
    Header(String),
    Item {
        list_id: String,
        entry_index: usize,
        name: String,
    },
    Separator,
    GuideSelect,
    Calibrate,
    Target {
        id: String,
        name: String,
        needed: bool,
    },
}

impl MenuRow {
    fn base_height(&self) -> f32 {
        match self {
            MenuRow::Header(_) => HEADER_HEIGHT,
            MenuRow::Separator => SEPARATOR_HEIGHT,
            _ => ROW_HEIGHT,
        }
    }
}

#[derive(Clone)]
pub enum SearchMenuEvent {
    Pick { list_id: String, entry_index: usize },
    GuideSelect,
    Calibrate,
    CalibrateTarget { id: String },
}
#[derive(Default)]
pub struct SearchMenu {
    pub rows: Vec<MenuRow>,
    scroll: ScrollHandle,
}
impl EventEmitter<SearchMenuEvent> for SearchMenu {}
impl SearchMenu {
    /// Update status in place; preserve the scroll position of an open list.
    pub fn refresh_calibration(
        &mut self,
        templates: &crate::omni::TemplateCache,
        context: Option<&exile_core::detect::CaptureContext>,
    ) -> bool {
        let mut changed = false;
        for row in &mut self.rows {
            if let MenuRow::Target { id, needed, .. } = row {
                let next = templates.needs_calibration(id, context);
                changed |= *needed != next;
                *needed = next;
            }
        }
        changed
    }

    pub fn set_rows(&mut self, rows: Vec<MenuRow>, cx: &mut Context<Self>) {
        self.rows = rows;
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        cx.notify();
    }
}

/// 보이는 행. 검색 문자열이 빈 항목은 숨기되 `entry_index`는 파일의 원래 순서를 유지해 동작이 어긋나지 않는다.
/// `needs_calibration`은 보정 대상 목록에서만 쓰며 참이면 `필요`가 붙는다.
pub fn rows_for(
    request: &MenuRequest,
    search: &SearchStrings,
    needs_calibration: &dyn Fn(&str) -> bool,
) -> Vec<MenuRow> {
    if let MenuRequest::CalibrationTargets(game) = *request {
        return calibration_targets(search, game)
            .into_iter()
            .map(|target| MenuRow::Target {
                needed: needs_calibration(&target.id),
                id: target.id,
                name: target.name,
            })
            .collect();
    }
    let mut rows = Vec::new();
    for list in &search.lists {
        if match request {
            MenuRequest::Universal => list.id != exile_core::search_strings::UNIVERSAL_ID,
            MenuRequest::Detected(id) => list.id != *id,
            MenuRequest::All | MenuRequest::CalibrationTargets(_) => false,
        } {
            continue;
        }
        let items = list
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.enabled())
            .map(|(entry_index, entry)| MenuRow::Item {
                list_id: list.id.clone(),
                entry_index,
                name: entry.name.clone(),
            })
            .collect::<Vec<_>>();
        if *request == MenuRequest::All && !items.is_empty() {
            rows.push(MenuRow::Header(list.name.clone()));
        }
        rows.extend(items);
    }
    if *request == MenuRequest::All {
        if !rows.is_empty() {
            rows.push(MenuRow::Separator);
        }
        rows.push(MenuRow::GuideSelect);
        rows.push(MenuRow::Calibrate);
    }
    rows
}

/// 내용에 맞춘 창 높이(물리 px). 상하 여백과 테두리를 포함하며 높이 상한도 글자 크기에 비례한다.
pub fn window_height(rows: &[MenuRow], font_size: u8) -> u32 {
    let scale = f32::from(font_size) / theme::FONT_SIZE;
    let rows: f32 = rows.iter().map(MenuRow::base_height).sum();
    // panel(): 위아래 여백 8, 테두리는 글자 크기와 무관한 1px 두 변.
    let height = (rows + 2. * 8.) * scale + 2. * theme::BORDER_WIDTH;
    (height.ceil() as u32).min((480 * u32::from(font_size)).div_ceil(14))
}

impl Render for SearchMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let row_base = |index: usize| {
            div()
                .id(("search-row", index))
                .flex()
                .items_center()
                .flex_shrink_0()
                .h(theme.px(ROW_HEIGHT, scale))
                .px(theme.px(6., scale))
                .border(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(transparent_black())
                .text_color(theme::TEXT)
                .hover(|style| {
                    style
                        .border_color(theme::ACCENT)
                        .text_color(theme::ACCENT_TEXT)
                })
                .debug_selector(move || format!("search-row-{index}"))
        };
        let label = |index, text: &str| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("search-row-label-{index}"))
                .child(SharedString::from(text.replace(['\r', '\n'], " ")))
        };
        let rows = self.rows.iter().enumerate().map(|(index, row)| match row {
            MenuRow::Header(name) => div()
                .flex()
                .items_end()
                .flex_shrink_0()
                .h(theme.px(HEADER_HEIGHT, scale))
                .px(theme.px(6., scale))
                .text_size(theme.px(HEADER_TEXT_SIZE, scale))
                .line_height(theme.px(16., scale))
                .text_color(theme::MUTED_TEXT)
                .debug_selector(move || format!("search-header-{index}"))
                .child(label(index, name))
                .into_any_element(),
            MenuRow::Separator => div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .h(theme.px(SEPARATOR_HEIGHT, scale))
                .child(
                    div()
                        .w_full()
                        .h(theme::px(theme::BORDER_WIDTH, scale))
                        .bg(theme::BUTTON_BORDER),
                )
                .into_any_element(),
            MenuRow::GuideSelect => row_base(index)
                .child(label(index, "가이드 선택"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchMenuEvent::GuideSelect)))
                .into_any_element(),
            MenuRow::Calibrate => row_base(index)
                .child(label(index, "화면 보정"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchMenuEvent::Calibrate)))
                .into_any_element(),
            MenuRow::Item {
                list_id,
                entry_index,
                name,
            } => {
                let event = SearchMenuEvent::Pick {
                    list_id: list_id.clone(),
                    entry_index: *entry_index,
                };
                row_base(index)
                    .child(label(index, name))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
                    .into_any_element()
            }
            MenuRow::Target { id, name, needed } => {
                let event = SearchMenuEvent::CalibrateTarget { id: id.clone() };
                row_base(index)
                    .justify_between()
                    .child(label(index, name))
                    .when(*needed, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(ERROR_TEXT))
                                .debug_selector(move || format!("search-row-needed-{index}"))
                                .child("필요"),
                        )
                    })
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
                    .into_any_element()
            }
        });
        theme::panel(theme, scale).size_full().child(
            div()
                .id("search-menu-rows")
                .debug_selector(|| "search-menu-rows".into())
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows),
        )
    }
}
