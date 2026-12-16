use gpui::{
    ClickEvent, Context, Div, EventEmitter, ScrollHandle, SharedString, Window, div, prelude::*,
};

use super::{
    icon_set::IconSet,
    theme::{self, Theme},
    widgets::{self, is_left_click, single_line, vertical_scrollbar_in_gutter},
};

pub enum ItemMenuEvent {
    Picked(usize),
    Close,
}

pub struct ItemMenuWindow {
    title: &'static str,
    labels: Vec<SharedString>,
    notes: Vec<SharedString>,
    /// 빠른 이동 메뉴: 목적지(`/kingsmarch` 등)를 글자 없이 지도 핀 그림 한 줄로 보인다.
    icon_row: bool,
    scroll: ScrollHandle,
}

const ROW_HEIGHT: f32 = 34.;
/// 그림 줄의 칸, 칸 사이, 창 안쪽 여백.
const ICON_CELL: f32 = 34.;
const ICON_GAP: f32 = 2.;
const ICON_PADDING: f32 = 4.;
const ICON_SIZE: f32 = 28.;

impl ItemMenuWindow {
    pub(crate) const LINK_TITLE: &str = "아이템 링크";

    pub fn new(labels: Vec<SharedString>) -> Self {
        Self {
            title: Self::LINK_TITLE,
            labels,
            notes: Vec::new(),
            icon_row: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn with_title(mut self, title: &'static str) -> Self {
        self.title = title;
        self
    }

    /// 줄 대신 빠른 이동 목적지 그림만 가로로 놓는다. 모든 목적지의 그림이 팩에 있을 때만 쓴다.
    pub fn with_icon_row(mut self) -> Self {
        self.icon_row = true;
        self
    }

    pub fn with_notes(mut self, notes: Vec<SharedString>) -> Self {
        self.notes = notes;
        self
    }

    /// What decides the window size; kept by the opener to place the window again.
    pub fn layout(&self) -> MenuLayout {
        if self.icon_row {
            MenuLayout::Icons(self.labels.len())
        } else {
            MenuLayout::Rows(self.notes.len() + self.labels.len())
        }
    }

    /// 창의 물리 크기.
    pub fn physical_size(&self, font_size: u8, client_width: u32) -> (u32, u32) {
        self.layout().physical_size(font_size, client_width)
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

/// 글자 목록(메모와 선택지 줄 수) 또는 그림 줄(그림 수).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuLayout {
    Rows(usize),
    Icons(usize),
}

impl MenuLayout {
    pub fn physical_size(self, font_size: u8, client_width: u32) -> (u32, u32) {
        match self {
            Self::Rows(rows) => (
                ItemMenuWindow::width(font_size, client_width),
                ItemMenuWindow::height(rows, font_size),
            ),
            Self::Icons(count) => icon_row_size(count, font_size),
        }
    }
}

/// 그림 `count`개를 한 줄로 놓은 창의 물리 크기(테두리 포함).
fn icon_row_size(count: usize, font_size: u8) -> (u32, u32) {
    let scale = f32::from(font_size) / theme::FONT_SIZE;
    let count = count as f32;
    let content_w = count * ICON_CELL + (count - 1.).max(0.) * ICON_GAP + 2. * ICON_PADDING;
    let content_h = ICON_CELL + 2. * ICON_PADDING;
    let edge = 2. * theme::BORDER_WIDTH;
    (
        (content_w * scale + edge).ceil() as u32,
        (content_h * scale + edge).ceil() as u32,
    )
}

/// 그림 `count`개 한 줄이 게임 창 폭 안에 들어가는지. 넘치면 글자 목록을 써야 모든 명령을 누를 수 있다.
pub fn icon_row_fits(count: usize, font_size: u8, client_width: u32) -> bool {
    icon_row_size(count, font_size).0 <= client_width
}

impl EventEmitter<ItemMenuEvent> for ItemMenuWindow {}

impl Render for ItemMenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        if self.icon_row {
            return self.render_icon_row(scale, cx).into_any_element();
        }
        let theme = cx.global::<Theme>();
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
            widgets::rail_row(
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .debug_selector(move || format!("item-link-label-{index}"))
                    .child(SharedString::from(single_line(&label))),
            )
            .child(
                widgets::symbol(theme::glyph::EXTERNAL)
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .text_color(theme::DIM_TEXT),
            )
            .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    cx.emit(ItemMenuEvent::Picked(index));
                }
            }))
        });
        let header = widgets::overlay_header(self.title, None, theme, scale)
            .debug_selector(|| "item-menu-header".into())
            .child(div().flex_1())
            .child(
                widgets::header_close(theme, scale)
                    .id("item-menu-close")
                    .debug_selector(|| "item-menu-close".into())
                    .on_click(cx.listener(|_, click: &ClickEvent, _, cx| {
                        if is_left_click(click) {
                            cx.emit(ItemMenuEvent::Close);
                        }
                    })),
            );
        widgets::panel_frame(theme, scale)
            .size_full()
            .gap_0()
            .overflow_hidden()
            .child(header)
            .child(
                widgets::padded(div().flex().flex_col().flex_1().min_h_0(), theme, scale).child(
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
            .into_any_element()
    }
}

impl ItemMenuWindow {
    fn render_icon_row(&self, scale: f32, cx: &mut Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let icons = cx.try_global::<IconSet>();
        let cells = self.labels.iter().enumerate().map(|(index, label)| {
            let selector = label.clone();
            let cell = div()
                .id(("item-link", index))
                .debug_selector(move || selector.to_string())
                .size(theme.px(ICON_CELL, scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.px(4., scale))
                .cursor_pointer()
                .hover(|style| style.bg(theme::FILL_STRONG))
                .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                    if is_left_click(click) {
                        cx.emit(ItemMenuEvent::Picked(index));
                    }
                }));
            match icons.and_then(|icons| icons.travel(label, theme.px(ICON_SIZE, scale))) {
                Some(icon) => cell.child(icon),
                // 호출부는 그림이 모두 있을 때만 이 모양을 쓴다. 그래도 빠지면 글자 첫머리를 둔다.
                None => cell
                    .text_size(theme.px(theme::TEXT_XS, scale))
                    .child(SharedString::from(
                        label.chars().skip(1).take(3).collect::<String>(),
                    )),
            }
        });
        widgets::panel_frame(theme, scale)
            .size_full()
            .debug_selector(|| "item-menu-icon-row".into())
            .flex_row()
            .items_center()
            .gap(theme.px(ICON_GAP, scale))
            .p(theme.px(ICON_PADDING, scale))
            .children(cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_row_falls_back_when_wider_than_the_game_window() {
        // PoE1 기본 빠른 이동 메뉴 7개.
        assert!(icon_row_fits(7, 14, 640));
        assert!(!icon_row_fits(7, 48, 640));
        assert!(icon_row_fits(7, 48, 1920));
        let (width, _) = MenuLayout::Icons(7).physical_size(14, 640);
        assert!(icon_row_fits(7, 14, width) && !icon_row_fits(7, 14, width - 1));
    }
}
