//! 링크 메뉴는 순서대로 표시하고, 클릭한 행의 번호만 전경 조정 작업에 전달한다.
use gpui::{Context, EventEmitter, SharedString, Window, div, prelude::*};

use super::theme::{self, Theme};

pub enum ItemMenuEvent {
    Picked(usize),
}

pub struct ItemMenuWindow {
    labels: Vec<SharedString>,
}

impl ItemMenuWindow {
    pub fn new(labels: Vec<SharedString>) -> Self {
        Self { labels }
    }

    pub fn width(font_size: u8, client_width: u32) -> u32 {
        (240 * u32::from(font_size)).div_ceil(14).min(client_width)
    }

    pub(crate) fn height(rows: usize, font_size: u8) -> u32 {
        let scale = f32::from(font_size) / theme::FONT_SIZE;
        ((rows as f32 * theme::BUTTON_HEIGHT + 16.) * scale + 2. * theme::BORDER_WIDTH).ceil()
            as u32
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
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ItemMenuEvent::Picked(index))))
        });
        theme::panel(theme, scale).size_full().child(
            div()
                .id("item-links")
                .min_h_0()
                .flex_1()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(rows),
        )
    }
}
