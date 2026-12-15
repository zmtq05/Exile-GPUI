use gpui::{
    ClickEvent, Context, EventEmitter, ScrollHandle, SharedString, Window, div, prelude::*,
};

use super::{
    fast_travel_icons,
    map_info::is_left_click,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, Theme},
};

pub enum ItemMenuEvent {
    Picked(usize),
    Close,
}

pub struct ItemMenuWindow {
    title: &'static str,
    labels: Vec<SharedString>,
    notes: Vec<SharedString>,
    /// 줄 글자(`/kingsmarch` 등)가 빠른 이동 목적지면 앞에 아이콘을 붙인다.
    travel_icons: bool,
    scroll: ScrollHandle,
}

const ROW_HEIGHT: f32 = 34.;

impl ItemMenuWindow {
    pub(crate) const LINK_TITLE: &str = "아이템 링크";

    pub fn new(labels: Vec<SharedString>) -> Self {
        Self {
            title: Self::LINK_TITLE,
            labels,
            notes: Vec::new(),
            travel_icons: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn with_title(mut self, title: &'static str) -> Self {
        self.title = title;
        self
    }

    pub fn with_travel_icons(mut self) -> Self {
        self.travel_icons = true;
        self
    }

    pub fn with_notes(mut self, notes: Vec<SharedString>) -> Self {
        self.notes = notes;
        self
    }

    /// Rows the window shows: notes first, then the choices.
    pub(crate) fn row_count(&self) -> usize {
        self.notes.len() + self.labels.len()
    }

    pub fn width(font_size: u8, client_width: u32) -> u32 {
        (240 * u32::from(font_size)).div_ceil(14).min(client_width)
    }

    pub fn height(rows: usize, font_size: u8) -> u32 {
        let scale = f32::from(font_size) / theme::FONT_SIZE;
        let content =
            theme::OVERLAY_HEADER_HEIGHT + rows as f32 * ROW_HEIGHT + 2. * theme::PANEL_PADDING_Y;
        (content * scale + 2. * theme::BORDER_WIDTH).ceil() as u32
    }
}

impl EventEmitter<ItemMenuEvent> for ItemMenuWindow {}

impl Render for ItemMenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        let notes = self.notes.iter().enumerate().map(|(index, note)| {
            div()
                .debug_selector(move || format!("item-note-{index}"))
                .h(theme.px(ROW_HEIGHT, scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(theme.px(10., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
                .text_color(theme::INFO_TEXT)
                .child(note.clone())
        });
        let rows = self.labels.iter().enumerate().map(|(index, label)| {
            let selector = label.clone();
            theme::rail_row(
                false,
                Some(format!("item-link-{index}").into()),
                theme,
                scale,
            )
            .id(("item-link", index))
            .debug_selector(move || selector.to_string())
            .h(theme.px(ROW_HEIGHT, scale))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px(theme.px(10., scale))
            .justify_between()
            .gap(theme.px(6., scale))
            .children(
                self.travel_icons
                    .then(|| fast_travel_icons::icon(label, theme.px(16., scale)))
                    .flatten()
                    .map(|icon| {
                        icon.opacity(0.8)
                            .debug_selector(move || format!("item-link-icon-{index}"))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .debug_selector(move || format!("item-link-label-{index}"))
                    .child(SharedString::from(label.replace(['\r', '\n'], " "))),
            )
            .child(
                theme::symbol(theme::glyph::EXTERNAL)
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .text_color(theme::DIM_TEXT),
            )
            .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    cx.emit(ItemMenuEvent::Picked(index));
                }
            }))
        });
        let header = theme::overlay_header(self.title, None, theme, scale)
            .debug_selector(|| "item-menu-header".into())
            .child(div().flex_1())
            .child(
                theme::header_close(theme, scale)
                    .id("item-menu-close")
                    .debug_selector(|| "item-menu-close".into())
                    .on_click(cx.listener(|_, click: &ClickEvent, _, cx| {
                        if is_left_click(click) {
                            cx.emit(ItemMenuEvent::Close);
                        }
                    })),
            );
        theme::panel_frame(theme, scale)
            .size_full()
            .gap_0()
            .overflow_hidden()
            .child(header)
            .child(
                theme::padded(div().flex().flex_col().flex_1().min_h_0(), theme, scale).child(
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
                                .children(notes)
                                .children(rows),
                        )
                        .child(vertical_scrollbar_in_gutter(
                            &self.scroll,
                            "item-menu",
                            scale,
                        )),
                ),
            )
    }
}
