use super::{
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, Theme},
};
use crate::omni::{MenuRequest, calibration_targets};
use exile_core::search_strings::SearchStrings;
use gpui::{
    ClickEvent, Context, EventEmitter, Pixels, ScrollHandle, SharedString, Window, div, point,
    prelude::*, rgb, transparent_black,
};

pub fn menu_width(font_size: u8, client_width: u32) -> u32 {
    (300 * u32::from(font_size)).div_ceil(14).min(client_width)
}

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
    revision: u64,
}
impl EventEmitter<SearchMenuEvent> for SearchMenu {}
impl SearchMenu {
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
        self.revision = self.revision.wrapping_add(1);
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        cx.notify();
    }
}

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

fn tools_start(rows: &[MenuRow]) -> Option<usize> {
    match rows {
        [
            rows @ ..,
            MenuRow::Separator,
            MenuRow::GuideSelect,
            MenuRow::Calibrate,
        ]
        | [rows @ .., MenuRow::GuideSelect, MenuRow::Calibrate] => Some(rows.len()),
        _ => None,
    }
}

fn content_height(rows: &[MenuRow], font_size: u8) -> f32 {
    let scale = f32::from(font_size) / theme::FONT_SIZE;
    // The stacked footer uses the same row heights at every popup width.
    let tools_header = tools_start(rows).map_or(0., |_| HEADER_HEIGHT);
    let rows_height: f32 = rows.iter().map(MenuRow::base_height).sum();
    (rows_height + tools_header + 2. * theme::PANEL_PADDING_Y) * scale + 2. * theme::BORDER_WIDTH
}

pub fn window_height(rows: &[MenuRow], font_size: u8) -> u32 {
    (content_height(rows, font_size).ceil() as u32).min((480 * u32::from(font_size)).div_ceil(14))
}

impl Render for SearchMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let row_revision = self.revision;
        let on_pick = |action: SearchMenuEvent| {
            cx.listener(move |view, event: &ClickEvent, _, cx| {
                // The previous frame's handler can still receive the release before repaint.
                if view.revision == row_revision && super::map_info::is_left_click(event) {
                    cx.emit(action.clone());
                }
            })
        };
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
        let header = || {
            div()
                .flex()
                .items_end()
                .flex_shrink_0()
                .h(theme.px(HEADER_HEIGHT, scale))
                .px(theme.px(6., scale))
                .text_size(theme.px(HEADER_TEXT_SIZE, scale))
                .line_height(theme.px(16., scale))
                .text_color(theme::MUTED_TEXT)
        };
        let render_row = |(index, row): (usize, &MenuRow)| match row {
            MenuRow::Header(name) => header()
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
                .on_click(on_pick(SearchMenuEvent::GuideSelect))
                .into_any_element(),
            MenuRow::Calibrate => row_base(index)
                .child(label(index, "화면 보정"))
                .on_click(on_pick(SearchMenuEvent::Calibrate))
                .into_any_element(),
            MenuRow::Item {
                list_id,
                entry_index,
                name,
            } => row_base(index)
                .child(label(index, name))
                .on_click(on_pick(SearchMenuEvent::Pick {
                    list_id: list_id.clone(),
                    entry_index: *entry_index,
                }))
                .into_any_element(),
            MenuRow::Target { id, name, needed } => row_base(index)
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
                .on_click(on_pick(SearchMenuEvent::CalibrateTarget { id: id.clone() }))
                .into_any_element(),
        };
        let footer_start = tools_start(&self.rows).unwrap_or(self.rows.len());
        let rows = self.rows.iter().enumerate();
        theme::panel(theme, scale)
            .size_full()
            .gap_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            // Scope row IDs to discard their pending mouse-down state after repaint.
                            .id(("search-menu-rows", row_revision))
                            .debug_selector(|| "search-menu-rows".into())
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr(theme::px(TRACK_WIDTH, scale))
                            .children(rows.clone().take(footer_start).map(&render_row)),
                    )
                    .child(vertical_scrollbar(&self.scroll, "search-menu", scale)),
            )
            .when(footer_start < self.rows.len(), |panel| {
                let command_start = self.rows.len() - 2;
                panel.child(
                    div()
                        .id(("search-menu-footer", row_revision))
                        .debug_selector(|| "search-menu-footer".into())
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .children(
                            rows.clone()
                                .skip(footer_start)
                                .take(command_start - footer_start)
                                .map(&render_row),
                        )
                        .child(
                            header()
                                .debug_selector(|| "search-menu-tools-heading".into())
                                .child("도구"),
                        )
                        .children(rows.skip(command_start).map(render_row)),
                )
            })
    }
}
