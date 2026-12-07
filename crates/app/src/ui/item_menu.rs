use gpui::{
    ClickEvent, Context, EventEmitter, ScrollHandle, SharedString, Window, div, prelude::*,
};

use super::{
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, Theme},
};

pub enum ItemMenuEvent {
    Picked(usize),
}

pub struct ItemMenuWindow {
    labels: Vec<SharedString>,
    scroll: ScrollHandle,
}

impl ItemMenuWindow {
    pub fn new(labels: Vec<SharedString>) -> Self {
        Self {
            labels,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn width(font_size: u8, client_width: u32) -> u32 {
        (240 * u32::from(font_size)).div_ceil(14).min(client_width)
    }

    pub(crate) fn height(rows: usize, font_size: u8) -> u32 {
        let scale = f32::from(font_size) / theme::FONT_SIZE;
        let content = rows as f32 * theme::BUTTON_HEIGHT + 2. * theme::PANEL_PADDING_Y;
        (content * scale + 2. * theme::BORDER_WIDTH).ceil() as u32
    }
}

impl EventEmitter<ItemMenuEvent> for ItemMenuWindow {}

impl Render for ItemMenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        let rows = self.labels.iter().enumerate().map(|(index, label)| {
            let selector = label.clone();
            theme::selectable(false, theme, scale)
                .id(("item-link", index))
                .debug_selector(move || selector.to_string())
                .h(theme.px(theme::BUTTON_HEIGHT, scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .hover(|style| {
                    style
                        .border_color(theme::ACCENT)
                        .text_color(theme::ACCENT_TEXT)
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .debug_selector(move || format!("item-link-label-{index}"))
                        .child(SharedString::from(label.replace(['\r', '\n'], " "))),
                )
                .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                    if is_left_click(click) {
                        cx.emit(ItemMenuEvent::Picked(index));
                    }
                }))
        });
        theme::panel(theme, scale).size_full().child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("item-links")
                        .debug_selector(|| "item-links".into())
                        .min_h_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .pr(theme::px(TRACK_WIDTH, scale))
                        .children(rows),
                )
                .child(vertical_scrollbar(&self.scroll, "item-menu", scale)),
        )
    }
}
