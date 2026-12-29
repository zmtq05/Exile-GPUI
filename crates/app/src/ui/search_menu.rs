use super::{
    theme::{self, Theme},
    widgets::{self, single_line},
};
use crate::copy::feature;
use crate::omni::{MenuRequest, calibration_targets};
use crate::ui::widgets::{HintInput, MousePart, Pressable as _};
use exile_core::{search_strings::SearchStrings, settings::OverlayKind};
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
            MenuRow::Item { .. }
            | MenuRow::GuideSelect
            | MenuRow::Calibrate
            | MenuRow::Target { .. } => ROW_HEIGHT,
        }
    }
}

#[derive(Clone)]
pub enum SearchMenuEvent {
    Close {
        opening_id: u64,
    },
    Pick {
        opening_id: u64,
        mode_ticket: Option<u64>,
        list_id: String,
        entry_index: usize,
    },
    GuideSelect {
        opening_id: u64,
    },
    Calibrate {
        opening_id: Option<u64>,
    },
    CalibrateTarget {
        opening_id: u64,
        id: String,
    },
}
impl SearchMenuEvent {
    pub(crate) fn accepts_opening(&self, current: Option<u64>) -> bool {
        match self {
            Self::Close { opening_id }
            | Self::Pick { opening_id, .. }
            | Self::GuideSelect { opening_id }
            | Self::CalibrateTarget { opening_id, .. }
            | Self::Calibrate {
                opening_id: Some(opening_id),
            } => current == Some(*opening_id),
            // 트레이에서 시작한 보정은 검색 창과 무관하다.
            Self::Calibrate { opening_id: None } => true,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchContext {
    pub title: SharedString,
    pub hotkey: Option<String>,
    pub wheel_hint: bool,
}

#[derive(Default)]
pub struct SearchMenu {
    pub rows: Vec<MenuRow>,
    scroll: ScrollHandle,
    context: SearchContext,
    next_context: Option<SearchContext>,
    revision: u64,
    opening_id: u64,
    mode_ticket: Option<Box<dyn Fn() -> Option<u64>>>,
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

    pub(crate) fn set_mode_ticket(&mut self, ticket: impl Fn() -> Option<u64> + 'static) {
        self.mode_ticket = Some(Box::new(ticket));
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

fn content_height(rows: &[MenuRow], font_size: u8) -> u32 {
    let whole = |base: f32| theme::whole_px(base, font_size);
    let has_items = rows.iter().any(|row| matches!(row, MenuRow::Item { .. }));
    2 * theme::BORDER_WIDTH as u32
        + whole(theme::OVERLAY_HEADER_HEIGHT)
        + 2 * whole(theme::PANEL_PADDING_Y)
        + whole(CONTEXT_MARGIN_TOP - theme::PANEL_PADDING_Y)
        + whole(CONTEXT_HEIGHT)
        + whole(CONTEXT_MARGIN_BOTTOM + theme::PANEL_PADDING_Y)
        + rows.iter().map(|row| whole(row.base_height())).sum::<u32>()
        + if has_items { whole(HINTS_HEIGHT) } else { 0 }
}

pub fn window_height(rows: &[MenuRow], font_size: u8) -> u32 {
    content_height(rows, font_size).min((480 * u32::from(font_size)).div_ceil(14))
}

impl Render for SearchMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Search);
        let row_revision = self.revision;
        let on_pick = |action: SearchMenuEvent| {
            cx.listener(move |view, _: &ClickEvent, _, cx| {
                // The previous frame's handler can still receive the release before repaint.
                if view.revision == row_revision {
                    let mut event = action.clone();
                    if let SearchMenuEvent::Pick { mode_ticket, .. } = &mut event {
                        *mode_ticket = view.mode_ticket.as_ref().and_then(|ticket| ticket());
                    }
                    cx.emit(event);
                }
            })
        };
        let narrow = window.viewport_size().width <= gpui::px(160.);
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
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .line_height(theme.px(15., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.muted_text)
        };
        let opening_id = self.opening_id;
        let render_row = |(index, row): (usize, &MenuRow)| {
            let (category, name, action) = match row {
                MenuRow::Header(name) => {
                    return header()
                        .debug_selector(move || format!("search-header-{index}"))
                        .child(label(index, name))
                        .into_any_element();
                }
                MenuRow::Separator => {
                    return div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .h(theme.px(SEPARATOR_HEIGHT, scale))
                        .child(widgets::divider(theme, scale))
                        .into_any_element();
                }
                MenuRow::GuideSelect => (
                    "도구",
                    feature::SLOT_SELECT,
                    SearchMenuEvent::GuideSelect { opening_id },
                ),
                MenuRow::Calibrate => (
                    "도구",
                    feature::CALIBRATION,
                    SearchMenuEvent::Calibrate {
                        opening_id: Some(opening_id),
                    },
                ),
                MenuRow::Item {
                    list_id,
                    entry_index,
                    name,
                    category,
                } => (
                    category.as_str(),
                    name.as_str(),
                    SearchMenuEvent::Pick {
                        opening_id,
                        mode_ticket: None,
                        list_id: list_id.clone(),
                        entry_index: *entry_index,
                    },
                ),
                MenuRow::Target { id, name, .. } => (
                    "보정",
                    name.as_str(),
                    SearchMenuEvent::CalibrateTarget {
                        opening_id,
                        id: id.clone(),
                    },
                ),
            };
            widgets::list_row(false, theme, scale)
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
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .debug_selector(move || format!("search-row-category-{index}"))
                            .child(SharedString::from(single_line(category))),
                    )
                })
                .child(label(index, name))
                .when(matches!(row, MenuRow::Target { needed: true, .. }), |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .px(theme.px(5., scale))
                            .rounded(theme.radius(theme::Radius::Control, scale))
                            .bg(theme.colors.warning_bg)
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.colors.warning_text)
                            .debug_selector(move || format!("search-row-needed-{index}"))
                            .child("필요"),
                    )
                })
                .pressable(("search-row", index), true, on_pick(action))
                .into_any_element()
        };
        let footer_start = tools_start(&self.rows).unwrap_or(self.rows.len());
        let rows = self.rows.iter().enumerate();
        let mut chrome = widgets::OverlayTitleBar::new(
            feature::REGEX,
            widgets::CloseAction::new(
                "search-menu-close",
                on_pick(SearchMenuEvent::Close { opening_id }),
            )
            .with_id(("search-menu-close", row_revision)),
        )
        .gap(12.);
        if let Some(hotkey) = self.context.hotkey.as_deref() {
            chrome = chrome.trailing(widgets::key_combo(hotkey, theme, scale));
        }
        let context_bar = div()
            .debug_selector(|| "search-context".into())
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.px(10., scale))
            .mx(theme.px(4., scale))
            .mt(theme.px(CONTEXT_MARGIN_TOP - theme::PANEL_PADDING_Y, scale))
            .mb(theme.px(CONTEXT_MARGIN_BOTTOM + theme::PANEL_PADDING_Y, scale))
            .h(theme.px(CONTEXT_HEIGHT, scale))
            .px(theme.px(12., scale))
            .border_b(theme::border_width(scale))
            .border_color(theme.colors.line)
            .child(
                widgets::icon(widgets::Icon::Search, theme.px(14., scale))
                    .text_size(theme.px(theme::FONT_SIZE, scale))
                    .text_color(theme.colors.muted_text),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(theme::FONT_SIZE, scale))
                    .text_color(theme.colors.text)
                    .child(self.context.title.clone()),
            );
        let has_items = self
            .rows
            .iter()
            .any(|row| matches!(row, MenuRow::Item { .. }));
        let mut pairs: Vec<(&[HintInput<'_>], _)> = Vec::new();
        if has_items {
            pairs.push((&[HintInput::Mouse(MousePart::Left)], "붙여넣기"));
        }
        if self.context.wheel_hint {
            pairs.push((&[HintInput::Mouse(MousePart::Wheel)], "순환"));
        }
        let hints = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .py_0()
                .h(theme.px(HINTS_HEIGHT, scale))
                .px(theme.px(if narrow { 6. } else { 14. }, scale))
                .child(
                    widgets::input_hint(None, &pairs, theme, scale)
                        .debug_selector(|| "search-menu-hint".into()),
                )
        });
        let list = div()
            // Scope row IDs to discard their pending mouse-down state after repaint.
            .id(("search-menu-rows", row_revision))
            .debug_selector(|| "search-menu-rows".into())
            .flex()
            .flex_col()
            .flex_1()
            .children(rows.clone().take(footer_start).map(&render_row));
        let mut scroll_body = widgets::OverlayScroll::new(
            list,
            &self.scroll,
            "search-menu",
            widgets::OverlayScrollbar::InGutter,
        )
        .top(context_bar)
        .padding(8., theme::PANEL_PADDING_Y, theme::PANEL_PADDING_Y);
        if footer_start < self.rows.len() {
            scroll_body = scroll_body.bottom(
                div()
                    .id(("search-menu-footer", row_revision))
                    .debug_selector(|| "search-menu-footer".into())
                    .flex()
                    .flex_col()
                    .children(rows.skip(footer_start).map(render_row)),
            );
        }
        widgets::overlay_panel(
            chrome,
            widgets::OverlayBody::Scroll(scroll_body),
            has_items.then_some(hints),
            theme,
            scale,
        )
        .size_full()
    }
}
