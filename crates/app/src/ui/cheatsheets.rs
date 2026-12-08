use exile_core::{
    cheatsheets::{
        Highlight, SheetColumn, SheetRow, SheetTab, filter_tab_rows, quick_filters, sheet,
    },
    game::Game,
    geometry::PhysicalRect,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, Render, ScrollHandle,
    Subscription, Window, WindowId, div, point, prelude::*, px,
};

use super::{
    map_info::is_left_click,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, Theme},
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

fn cell_value(cell: &SheetColumn, theme: &Theme, scale: f32) -> Div {
    let color = match cell.highlight {
        Highlight::High => theme::BONE,
        Highlight::Muted => theme::DANGER_TEXT,
        Highlight::Normal => theme::MUTED_TEXT,
    };
    div()
        .flex()
        .items_start()
        .flex_1()
        .min_w_0()
        .gap(theme.px(4., scale))
        .text_color(color)
        .when(cell.highlight == Highlight::High, |value| {
            value.font_weight(FontWeight::BOLD).child(
                div()
                    .flex_shrink_0()
                    .pt(theme.px(3., scale))
                    .text_size(theme.px(10., scale))
                    .line_height(theme.px(10., scale))
                    .text_color(theme::ACCENT)
                    .child("◆"),
            )
        })
        .child(
            div()
                .min_w_0()
                .text_size(theme.px(12., scale))
                .child(cell.text),
        )
}

fn sheet_row(row: &SheetRow, matrix: bool, theme: &Theme, scale: f32) -> Div {
    let name = row.name;
    div()
        .flex()
        .items_start()
        .gap(theme.px(10., scale))
        .min_h(theme.px(34., scale))
        .py(theme.px(6., scale))
        .border_b(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(theme::LINE)
        .child(
            div()
                .w(theme.px(136., scale))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .debug_selector(move || format!("cheat-sheet-row-{name}"))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::BONE)
                        .child(name),
                )
                .when(!row.subtitle.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(theme.px(10., scale))
                            .text_color(theme::DIM_TEXT)
                            .child(row.subtitle),
                    )
                }),
        )
        .when(matrix, |r| {
            r.children(row.cells.iter().map(|cell| cell_value(cell, theme, scale)))
        })
        .when(!matrix, |r| {
            r.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.px(4., scale))
                    .children(row.cells.iter().map(|cell| {
                        div()
                            .flex()
                            .items_baseline()
                            .gap(theme.px(10., scale))
                            .child(
                                div()
                                    .w(theme.px(90., scale))
                                    .flex_shrink_0()
                                    .text_size(theme.px(11., scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(cell.header),
                            )
                            .child(cell_value(cell, theme, scale))
                    })),
            )
        })
}

impl Render for CheatSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let tab = self.active_tab();
        let sheet = sheet(tab);
        let matrix_headers = sheet.matrix_headers();
        let matrix = matrix_headers.is_some();
        let filters = std::iter::once((None, "전체", "cheatsheet-filter-all".to_owned())).chain(
            quick_filters(tab)
                .iter()
                .enumerate()
                .map(|(idx, &label)| (Some(label), label, format!("cheatsheet-filter-{idx}"))),
        );
        let tabs = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(theme.px(2., scale))
            .ml(theme.px(4., scale))
            .children(SheetTab::for_game(self.game).iter().copied().map(|choice| {
                let label = choice.label();
                theme::ledger_tab(label, choice == tab, theme, scale)
                    .id(label)
                    .debug_selector(move || format!("cheat-sheet-tab-{label}"))
                    .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                        if is_left_click(event) {
                            view.select_tab(choice, cx);
                        }
                    }))
            }));
        let rows = filter_tab_rows(tab, self.high_only, self.selected_filter);
        let header = theme::overlay_header("치트시트", None, theme, scale)
            .child(div().flex_1())
            .child(tabs)
            .child(
                theme::header_close(theme, scale)
                    .id("cheat-sheet-close")
                    .debug_selector(|| "cheat-sheet-close".into())
                    .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                        if is_left_click(event) {
                            cx.emit(CheatSheetEvent::Close);
                        }
                    })),
            );
        theme::panel_frame(theme, scale)
            .gap_0()
            .size_full()
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(theme.px(14., scale))
                    .py(theme.px(10., scale))
                    .gap(theme.px(8., scale))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .flex_shrink_0()
                            .gap_x(theme.px(4., scale))
                            .text_size(theme.px(12., scale))
                            .text_color(theme::MUTED_TEXT)
                            .children(
                                sheet.summary.split_whitespace().map(|word| {
                                    div().flex_shrink_0().whitespace_nowrap().child(word)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.px(5., scale))
                            .child(
                                theme::filter_chip("추천만", self.high_only, theme, scale)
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
                                theme::filter_chip(
                                    label,
                                    self.selected_filter == filter,
                                    theme,
                                    scale,
                                )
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
                    .when_some(matrix_headers, |body, headers| {
                        body.child(
                            div()
                                .debug_selector(|| "cheatsheet-matrix-header".into())
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(theme.px(10., scale))
                                .pr(theme::px(4., scale))
                                .pb(theme.px(5., scale))
                                .border_b(theme::px(theme::BORDER_WIDTH, scale))
                                .border_color(theme::LINE_STRONG)
                                .text_size(theme.px(10.5, scale))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::DIM_TEXT)
                                .child(div().w(theme.px(136., scale)).flex_shrink_0().child(
                                    if tab == SheetTab::Betrayal {
                                        "구성원"
                                    } else {
                                        "항목"
                                    },
                                ))
                                .children(headers.into_iter().map(|header| {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(move || {
                                            format!("cheatsheet-column-{header}")
                                        })
                                        .child(header)
                                })),
                        )
                    })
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
                                    .pr(theme::px(4., scale))
                                    .when(rows.is_empty(), |list| {
                                        list.child(theme::empty_state(
                                            "필터 결과가 없습니다",
                                            theme,
                                            scale,
                                        ))
                                    })
                                    .children(
                                        rows.into_iter()
                                            .map(|row| sheet_row(row, matrix, theme, scale)),
                                    )
                                    .child(div().h(theme.px(10., scale))),
                            )
                            .child(vertical_scrollbar_in_gutter(
                                &self.scroll,
                                "cheatsheet",
                                scale,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(theme.px(14., scale))
                            .pt(theme.px(6., scale))
                            .border_t(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(theme::LINE)
                            .text_size(theme.px(11., scale))
                            .text_color(theme::DIM_TEXT)
                            .debug_selector(|| "cheatsheet-legend".into())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.px(4., scale))
                                    .child(
                                        div()
                                            .text_size(theme.px(10., scale))
                                            .text_color(theme::ACCENT)
                                            .child("◆"),
                                    )
                                    .child("우선 배치"),
                            )
                            .child(div().text_color(theme::DANGER).child("■ 기피"))
                            .child(
                                div()
                                    .debug_selector(move || {
                                        format!("cheatsheet-data-{}", sheet.data_version)
                                    })
                                    .child(format!("데이터 {}", sheet.data_version)),
                            ),
                    ),
            )
    }
}

pub(crate) struct CheatSheetWindow {
    window: OverlayWindow<CheatSheetView>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    placed: Option<PhysicalRect>,
}

fn cheat_sheet_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let width = (760 * u32::from(font_size)).div_ceil(14).min(client.width);
    let height = (540 * u32::from(font_size)).div_ceil(14).min(client.height);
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
        let mut subscription = None;
        let opened = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            let rect = cheat_sheet_rect(client, font_size);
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
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = cheat_sheet_rect(client, font_size);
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
