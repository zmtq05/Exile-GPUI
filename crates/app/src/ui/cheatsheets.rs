use exile_core::{
    cheatsheets::{Highlight, SheetRow, SheetTab, filter_tab_rows, quick_filters, sheet},
    game::Game,
    geometry::PhysicalRect,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, Render, ScrollHandle,
    Subscription, Window, WindowId, div, point, prelude::*, px, rgb,
};

use super::{
    map_info::{action_button, is_left_click},
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, ButtonKind, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatSheetEvent {
    Close,
}

pub struct CheatSheetView {
    game: Game,
    active_tab: SheetTab,
    high_only: bool,
    selected_filter: Option<&'static str>,
    scroll: ScrollHandle,
}

impl CheatSheetView {
    pub fn new(game: Game, initial_tab: SheetTab) -> Self {
        let tabs = SheetTab::for_game(game);
        Self {
            game,
            active_tab: if tabs.contains(&initial_tab) {
                initial_tab
            } else {
                tabs[0]
            },
            high_only: false,
            selected_filter: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn active_tab(&self) -> SheetTab {
        self.active_tab
    }

    pub fn select_tab(&mut self, tab: SheetTab, cx: &mut Context<Self>) {
        if self.active_tab != tab && SheetTab::for_game(self.game).contains(&tab) {
            self.active_tab = tab;
            self.selected_filter = None;
            self.reset_scroll();
            cx.notify();
        }
    }

    fn reset_scroll(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

impl EventEmitter<CheatSheetEvent> for CheatSheetView {}

fn chip_kind(selected: bool) -> ButtonKind {
    if selected {
        ButtonKind::Primary
    } else {
        ButtonKind::Normal
    }
}

fn sheet_row(row: &SheetRow, theme: &Theme, scale: f32) -> Div {
    let name = row.name;
    div()
        .flex()
        .flex_col()
        .gap(theme.px(3., scale))
        .border_t(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(rgb(0x3A3A3A))
        .py(theme.px(5., scale))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(theme.px(8., scale))
                .child(
                    div()
                        .debug_selector(move || format!("cheat-sheet-row-{name}"))
                        .max_w_full()
                        .font_weight(FontWeight::BOLD)
                        .child(name),
                )
                .child(
                    div()
                        .max_w_full()
                        .text_color(theme::MUTED_TEXT)
                        .child(row.subtitle),
                ),
        )
        .children(row.cells.iter().map(|cell| {
            let color = match cell.highlight {
                Highlight::High => theme::ACCENT_TEXT,
                Highlight::Normal => theme::TEXT,
                Highlight::Muted => theme::MUTED_TEXT,
            };
            div()
                .flex()
                .items_start()
                .gap(theme.px(8., scale))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme::MUTED_TEXT)
                        .child(cell.header),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color)
                        .when(cell.highlight == Highlight::High, |text| {
                            text.font_weight(FontWeight::BOLD)
                        })
                        .child(cell.text),
                )
        }))
}

impl Render for CheatSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let tab = self.active_tab();
        let sheet = sheet(tab);
        let filters = std::iter::once((None, "전체", "cheatsheet-filter-all".to_owned())).chain(
            quick_filters(tab)
                .iter()
                .enumerate()
                .map(|(idx, &label)| (Some(label), label, format!("cheatsheet-filter-{idx}"))),
        );
        theme::panel(theme, scale)
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_start()
                    .gap(theme.px(6., scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::BOLD)
                            .child(sheet.title),
                    )
                    .child(
                        theme::settings_button("✕", ButtonKind::Normal, theme, scale)
                            .id("cheat-sheet-close")
                            .debug_selector(|| "cheat-sheet-close".into())
                            .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                                if is_left_click(event) {
                                    cx.emit(CheatSheetEvent::Close);
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .gap_x(theme.px(4., scale))
                    .text_color(theme::MUTED_TEXT)
                    .children(
                        sheet
                            .summary
                            .split_whitespace()
                            .map(|word| div().flex_shrink_0().whitespace_nowrap().child(word)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .gap(theme.px(4., scale))
                    .children(SheetTab::for_game(self.game).iter().copied().map(|choice| {
                        let label = choice.label();
                        theme::settings_button(label, chip_kind(choice == tab), theme, scale)
                            .border_b(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(if choice == tab {
                                theme::ACCENT
                            } else {
                                theme::BUTTON_BORDER
                            })
                            .id(label)
                            .debug_selector(move || format!("cheat-sheet-tab-{label}"))
                            .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                                if is_left_click(event) {
                                    view.select_tab(choice, cx);
                                }
                            }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .gap(theme.px(4., scale))
                    .child(
                        action_button("추천만", chip_kind(self.high_only), theme, scale)
                            .rounded_full()
                            .id("cheatsheet-filter-high")
                            .debug_selector(|| "cheatsheet-filter-high".into())
                            .on_click(cx.listener(|view, event: &ClickEvent, _, cx| {
                                if is_left_click(event) {
                                    view.high_only = !view.high_only;
                                    view.reset_scroll();
                                    cx.notify();
                                }
                            })),
                    )
                    .children(filters.map(|(filter, label, selector)| {
                        action_button(
                            label,
                            chip_kind(self.selected_filter == filter),
                            theme,
                            scale,
                        )
                        .rounded_full()
                        .id(selector.clone())
                        .debug_selector(move || selector)
                        .on_click(cx.listener(
                            move |view, event: &ClickEvent, _, cx| {
                                if is_left_click(event) && view.selected_filter != filter {
                                    view.selected_filter = filter;
                                    view.reset_scroll();
                                    cx.notify();
                                }
                            },
                        ))
                    })),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(("cheat-sheet-scroll", tab as usize))
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr(theme::px(TRACK_WIDTH + 6., scale))
                            .children(
                                filter_tab_rows(tab, self.high_only, self.selected_filter)
                                    .into_iter()
                                    .map(|row| sheet_row(row, theme, scale)),
                            )
                            .child(div().h(theme.px(12., scale))),
                    )
                    .child(vertical_scrollbar(&self.scroll, "cheatsheet", scale)),
            )
    }
}

pub(crate) struct CheatSheetWindow {
    window: OverlayWindow<CheatSheetView>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    scale: f32,
    placed: Option<PhysicalRect>,
}

fn cheat_sheet_rect(client: PhysicalRect, scale: f32) -> PhysicalRect {
    let width = ((760. * scale).round() as u32).min(client.width);
    let height = ((540. * scale).round() as u32).min(client.height);
    PhysicalRect {
        x: client.x.saturating_add_unsigned((client.width - width) / 2),
        y: client
            .y
            .saturating_add_unsigned((client.height - height) / 2),
        width,
        height,
    }
}

impl CheatSheetWindow {
    pub fn open(
        cx: &mut AsyncApp,
        game: Game,
        initial_tab: SheetTab,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        mut on_event: impl FnMut(WindowId, CheatSheetEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let rect = cheat_sheet_rect(client, scale);
        let mut subscription = None;
        let opened = cx.update(|cx| {
            open_hidden_overlay(cx, rect, scale, |window, cx| {
                let id = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, &event, _| {
                    on_event(id, event);
                }));
                CheatSheetView::new(game, initial_tab)
            })
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            window: opened,
            _subscription: subscription.expect("치트시트 창 이벤트 구독"),
            generation,
            scale,
            placed: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub fn active_tab(&self, cx: &mut AsyncApp) -> Option<SheetTab> {
        self.window
            .handle()
            .update(cx, |view, _, _| view.active_tab())
            .ok()
    }

    pub fn place(
        &mut self,
        _cx: &mut AsyncApp,
        client: PhysicalRect,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = cheat_sheet_rect(client, self.scale);
        let hwnd = self.window.hwnd();
        if rect.width == 0
            || rect.height == 0
            || self.placed == Some(rect)
            || !foreground()
            || place_overlay_and_measure(hwnd, rect) != Some(rect)
        {
            return false;
        }
        if self.placed.is_some() {
            self.placed = Some(rect);
            return false;
        }
        if !foreground() {
            return false;
        }
        window::show(hwnd);
        self.placed = Some(rect);
        true
    }

    pub fn close(self, cx: &mut AsyncApp) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}
