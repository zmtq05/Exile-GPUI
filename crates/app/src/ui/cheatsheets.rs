use exile_core::{
    cheatsheets::{Highlight, SheetRow, SheetTab, sheet},
    geometry::PhysicalRect,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, Div, EventEmitter, FontWeight, Render, Subscription, Window, div,
    prelude::*, rgb,
};

use super::theme::{self, ButtonKind, Theme};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatSheetEvent {
    Close,
}

pub struct CheatSheetView {
    active_tab: SheetTab,
}

impl CheatSheetView {
    pub fn new(initial_tab: SheetTab) -> Self {
        Self {
            active_tab: initial_tab,
        }
    }

    pub fn active_tab(&self) -> SheetTab {
        self.active_tab
    }

    pub fn select_tab(&mut self, tab: SheetTab, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.active_tab = tab;
            cx.notify();
        }
    }
}

impl EventEmitter<CheatSheetEvent> for CheatSheetView {}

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
                            .child(div().font_weight(FontWeight::BOLD).child(sheet.title))
                            .child(div().text_color(theme::MUTED_TEXT).child(sheet.summary)),
                    )
                    .child(
                        theme::settings_button("✕", ButtonKind::Normal, theme, scale)
                            .id("cheat-sheet-close")
                            .debug_selector(|| "cheat-sheet-close".into())
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(CheatSheetEvent::Close))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .gap(theme.px(4., scale))
                    .children(SheetTab::ALL.into_iter().map(|choice| {
                        let label = choice.label();
                        let kind = if choice == tab {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Normal
                        };
                        theme::settings_button(label, kind, theme, scale)
                            .id(label)
                            .debug_selector(move || format!("cheat-sheet-tab-{label}"))
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.select_tab(choice, cx)),
                            )
                    })),
            )
            .child(
                div()
                    .id(("cheat-sheet-scroll", tab as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(sheet.rows.iter().map(|row| sheet_row(row, theme, scale))),
            )
    }
}

pub(crate) struct CheatSheetWindow {
    window: OverlayWindow<CheatSheetView>,
    _subscription: Subscription,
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
        initial_tab: SheetTab,
        client: PhysicalRect,
        scale: f32,
        mut on_event: impl FnMut(CheatSheetEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let rect = cheat_sheet_rect(client, scale);
        let mut subscription = None;
        let opened = cx.update(|cx| {
            open_hidden_overlay(cx, rect, scale, |_, cx| {
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, &event, _| {
                    on_event(event);
                }));
                CheatSheetView::new(initial_tab)
            })
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            window: opened,
            _subscription: subscription.expect("치트시트 창 이벤트 구독"),
            scale,
            placed: None,
        })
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
