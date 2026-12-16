use super::{
    theme::{self, Theme},
    widgets::{self, is_left_click, single_line, vertical_scrollbar_in_gutter},
};
use crate::copy::feature;
use crate::omni::{MenuRequest, calibration_targets};
use exile_core::search_strings::SearchStrings;
use gpui::{
    ClickEvent, Context, EventEmitter, FontWeight, Pixels, ScrollHandle, SharedString, Window, div,
    point, prelude::*,
};

pub fn menu_width(font_size: u8, client_width: u32) -> u32 {
    (360 * u32::from(font_size)).div_ceil(14).min(client_width)
}

const ROW_HEIGHT: f32 = 34.;
const CONTEXT_HEIGHT: f32 = 40.;
const CONTEXT_MARGIN_TOP: f32 = 12.;
const CONTEXT_MARGIN_BOTTOM: f32 = 8.;
const HINTS_HEIGHT: f32 = 34.;
const HEADER_HEIGHT: f32 = 20.;
const SEPARATOR_HEIGHT: f32 = 9.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRow {
    Header(String),
    Item {
        list_id: String,
        entry_index: usize,
        category: String,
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
    Close { opening_id: u64 },
    Pick { list_id: String, entry_index: usize },
    GuideSelect,
    Calibrate,
    CalibrateTarget { id: String },
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchContext {
    pub title: SharedString,
    pub count: usize,
    pub hotkey: Option<String>,
    pub wheel_hint: bool,
}

pub fn result_count(rows: &[MenuRow]) -> usize {
    rows.iter()
        .filter(|row| matches!(row, MenuRow::Item { .. } | MenuRow::Target { .. }))
        .count()
}

#[derive(Default)]
pub struct SearchMenu {
    pub rows: Vec<MenuRow>,
    scroll: ScrollHandle,
    context: SearchContext,
    next_context: Option<SearchContext>,
    revision: u64,
    opening_id: u64,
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

    pub(crate) fn set_opening_id(&mut self, id: u64) {
        self.opening_id = id;
    }

    pub fn set_context(&mut self, context: SearchContext, cx: &mut Context<Self>) {
        self.context = context.clone();
        self.next_context = Some(context);
        cx.notify();
    }

    pub fn set_rows(&mut self, rows: Vec<MenuRow>, cx: &mut Context<Self>) {
        self.context = self.next_context.take().unwrap_or_else(|| SearchContext {
            title: if rows.iter().any(|row| matches!(row, MenuRow::Target { .. })) {
                "화면 보정 대상".into()
            } else if tools_start(&rows).is_some() {
                "전체 목록".into()
            } else {
                match rows.first() {
                    Some(MenuRow::Item { category, .. } | MenuRow::Header(category)) => {
                        category.clone().into()
                    }
                    _ => "전체 목록".into(),
                }
            },
            count: result_count(&rows),
            ..SearchContext::default()
        });
        self.rows = rows;
        self.revision = self.revision.wrapping_add(1);
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        cx.notify();
    }
}

pub fn rows_for(
    context: exile_core::search_strings::EntryContext<'_>,
    request: &MenuRequest,
    search: &SearchStrings,
    guide_enabled: bool,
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
    for list in search.lists.iter().filter(|list| list.enabled) {
        if match request {
            MenuRequest::Universal => list.id != exile_core::search_strings::UNIVERSAL_ID,
            MenuRequest::Detected(id) => list.id != *id,
            MenuRequest::All | MenuRequest::CalibrationTargets(_) => false,
        } {
            continue;
        }
        rows.extend(
            list.entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.visible(context))
                .map(|(entry_index, entry)| MenuRow::Item {
                    list_id: list.id.clone(),
                    entry_index,
                    name: entry.name.clone(),
                    category: list.name.clone(),
                }),
        );
    }
    if *request == MenuRequest::All {
        if !rows.is_empty() {
            rows.push(MenuRow::Separator);
        }
        if guide_enabled {
            rows.push(MenuRow::GuideSelect);
        }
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
        | [rows @ .., MenuRow::GuideSelect, MenuRow::Calibrate]
        | [rows @ .., MenuRow::Separator, MenuRow::Calibrate]
        | [rows @ .., MenuRow::Calibrate] => Some(rows.len()),
        _ => None,
    }
}

fn content_height(rows: &[MenuRow], font_size: u8) -> f32 {
    let scale = f32::from(font_size) / theme::FONT_SIZE;
    let rows_height: f32 = rows.iter().map(MenuRow::base_height).sum();
    (theme::OVERLAY_HEADER_HEIGHT
        + CONTEXT_HEIGHT
        + CONTEXT_MARGIN_TOP
        + CONTEXT_MARGIN_BOTTOM
        + rows_height
        + if rows.iter().any(|row| matches!(row, MenuRow::Item { .. })) {
            HINTS_HEIGHT
        } else {
            0.
        }
        + 2. * theme::PANEL_PADDING_Y)
        * scale
        + 2. * theme::BORDER_WIDTH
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
                if view.revision == row_revision && is_left_click(event) {
                    cx.emit(action.clone());
                }
            })
        };
        let narrow = window.viewport_size().width <= gpui::px(160.);
        let row_base = |index: usize, category: &str| {
            let group = SharedString::from(format!("sr{index}"));
            widgets::rail_row(false, Some(group), theme, scale)
                .id(("search-row", index))
                .flex_shrink_0()
                .h(theme.px(ROW_HEIGHT, scale))
                .px(theme.px(10., scale))
                .gap(theme.px(if narrow { 5. } else { 12. }, scale))
                .debug_selector(move || format!("search-row-{index}"))
                .when(!narrow, |row| {
                    row.child(
                        div()
                            .w(theme.px(56., scale))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(theme.px(theme::TEXT_XS, scale))
                            .text_color(theme::MUTED_TEXT)
                            .debug_selector(move || format!("search-row-category-{index}"))
                            .child(SharedString::from(single_line(&category))),
                    )
                })
        };
        let enter = |index| {
            (!narrow).then(|| {
                widgets::keycap_sm("↵", theme, scale)
                    .invisible()
                    .group_hover(SharedString::from(format!("sr{index}")), |style| {
                        style.visible()
                    })
            })
        };
        let label = |index, text: &str| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("search-row-label-{index}"))
                .child(SharedString::from(single_line(text)))
        };
        let header = || {
            div()
                .flex()
                .items_end()
                .flex_shrink_0()
                .h(theme.px(HEADER_HEIGHT, scale))
                .px(theme.px(6., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
                .line_height(theme.px(15., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(theme::DIM_TEXT)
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
                        .bg(theme::LINE),
                )
                .into_any_element(),
            MenuRow::GuideSelect => row_base(index, "도구")
                .child(label(index, feature::GUIDE_SELECT))
                .children(enter(index))
                .on_click(on_pick(SearchMenuEvent::GuideSelect))
                .into_any_element(),
            MenuRow::Calibrate => row_base(index, "도구")
                .child(label(index, feature::CALIBRATION))
                .children(enter(index))
                .on_click(on_pick(SearchMenuEvent::Calibrate))
                .into_any_element(),
            MenuRow::Item {
                list_id,
                entry_index,
                name,
                category,
            } => row_base(index, category)
                .child(label(index, name))
                .children(enter(index))
                .on_click(on_pick(SearchMenuEvent::Pick {
                    list_id: list_id.clone(),
                    entry_index: *entry_index,
                }))
                .into_any_element(),
            MenuRow::Target { id, name, needed } => row_base(index, "보정")
                .child(label(index, name))
                .children((!*needed).then(|| enter(index)).flatten())
                .when(*needed, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .px(theme.px(5., scale))
                            .rounded(theme.px(theme::RADIUS, scale))
                            .bg(theme::DANGER_BG)
                            .text_size(theme.px(theme::TEXT_SM, scale))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::DANGER)
                            .debug_selector(move || format!("search-row-needed-{index}"))
                            .child("필요"),
                    )
                })
                .on_click(on_pick(SearchMenuEvent::CalibrateTarget { id: id.clone() }))
                .into_any_element(),
        };
        let footer_start = tools_start(&self.rows).unwrap_or(self.rows.len());
        let rows = self.rows.iter().enumerate();
        let chrome = widgets::overlay_header("빠른 검색", None, theme, scale)
            .gap(theme.px(12., scale))
            .child(div().flex_1())
            .when_some(self.context.hotkey.as_deref(), |header, hotkey| {
                header.child(widgets::key_combo(hotkey, true, theme, scale))
            })
            .child(
                widgets::header_close(theme, scale)
                    .id(("search-menu-close", row_revision))
                    .debug_selector(|| "search-menu-close".into())
                    .on_click(on_pick(SearchMenuEvent::Close {
                        opening_id: self.opening_id,
                    })),
            );
        let context_bar = div()
            .debug_selector(|| "search-context".into())
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.px(10., scale))
            .mx(theme.px(12., scale))
            .mt(theme.px(CONTEXT_MARGIN_TOP, scale))
            .mb(theme.px(CONTEXT_MARGIN_BOTTOM, scale))
            .h(theme.px(CONTEXT_HEIGHT, scale))
            .px(theme.px(12., scale))
            .border_b(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::LINE)
            .child(
                widgets::symbol(theme::glyph::SEARCH)
                    .text_size(theme.px(theme::FONT_SIZE, scale))
                    .text_color(theme::DIM_TEXT),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(theme::FONT_SIZE, scale))
                    .text_color(theme::BONE)
                    .child(self.context.title.clone()),
            )
            .child(
                div()
                    .debug_selector(|| "search-context-count".into())
                    .child(widgets::ledger_tag(
                        format!("{}개", self.context.count),
                        theme::MUTED_TEXT,
                        theme,
                        scale,
                    )),
            );
        let has_items = self
            .rows
            .iter()
            .any(|row| matches!(row, MenuRow::Item { .. }));
        let hint = match (has_items, self.context.wheel_hint) {
            (true, true) => Some("클릭 붙여넣기 | 휠 다음 문자열"),
            (true, false) => Some("클릭 붙여넣기"),
            (false, true) => Some("휠 다음 문자열"),
            (false, false) => None,
        };
        let hints = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(theme.px(HINTS_HEIGHT, scale))
            .px(theme.px(if narrow { 6. } else { 14. }, scale))
            .border_t(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::LINE)
            .text_size(theme.px(theme::TEXT_SM, scale))
            .text_color(theme::DIM_TEXT)
            .when_some(hint, |bar, text| {
                bar.child(div().min_w_0().truncate().child(text))
            });
        widgets::panel_frame(theme, scale)
            .size_full()
            .gap_0()
            .overflow_hidden()
            .child(chrome)
            .child(context_bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(theme.px(8., scale))
                    .py(theme.px(theme::PANEL_PADDING_Y, scale))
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
                                    .children(rows.clone().take(footer_start).map(&render_row)),
                            )
                            .child(vertical_scrollbar_in_gutter(
                                &self.scroll,
                                "search-menu",
                                scale,
                            )),
                    )
                    .when(footer_start < self.rows.len(), |panel| {
                        panel.child(
                            div()
                                .id(("search-menu-footer", row_revision))
                                .debug_selector(|| "search-menu-footer".into())
                                .flex()
                                .flex_col()
                                .flex_shrink_0()
                                .children(rows.skip(footer_start).map(render_row)),
                        )
                    }),
            )
            .when(has_items, |panel| panel.child(hints))
    }
}
