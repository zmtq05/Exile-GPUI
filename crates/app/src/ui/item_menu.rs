use gpui::{
    ClickEvent, Context, Div, EventEmitter, FontWeight, ScrollHandle, SharedString, Window, div,
    prelude::*,
};

use exile_core::item_info::{ItemMod, ModKind};

use super::{
    icon_set::IconSet,
    theme::{self, Theme},
    widgets::{self, is_left_click, single_line},
};

pub enum ItemMenuEvent {
    Picked(usize),
    Close,
}

/// 아이템 정보 칸의 한 줄. 이름은 왼쪽, 값은 오른쪽에 놓는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatRow {
    pub label: SharedString,
    pub value: SharedString,
    pub emphasis: bool,
}

/// 옵션 칸의 한 줄. 속성 부여 하나의 첫 줄에만 종류·등급 표시가 붙는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModRow {
    pub badge: SharedString,
    pub tier: Option<u32>,
    pub text: SharedString,
}

/// 고급 복사 속성 부여를 화면 줄로 편다.
pub fn mod_rows(mods: &[ItemMod]) -> Vec<ModRow> {
    let mut rows = Vec::new();
    for item_mod in mods {
        let kind = if item_mod.crafted {
            "제작"
        } else if item_mod.desecrated {
            "훼손"
        } else {
            match item_mod.kind {
                ModKind::Prefix => "접두",
                ModKind::Suffix => "접미",
                ModKind::Implicit => "고정",
                ModKind::Other => "",
            }
        };
        let badge = match item_mod.tier {
            Some(tier) if kind.is_empty() => format!("T{tier}"),
            Some(tier) => format!("{kind} T{tier}"),
            None => kind.to_owned(),
        };
        let mut lines = item_mod.lines.iter();
        rows.push(ModRow {
            badge: badge.into(),
            tier: item_mod.tier,
            text: lines.next().cloned().unwrap_or_default().into(),
        });
        rows.extend(lines.map(|line| ModRow {
            badge: SharedString::default(),
            tier: item_mod.tier,
            text: line.clone().into(),
        }));
    }
    rows
}

/// 1등급이 가장 좋다. 등급은 색 역할(theme.rs)대로 색 없이 밝기로만 나누고, 1등급은 굵게 둔다.
/// 등급이 없는 고정·고유 속성은 흐리게 두지 않는다.
fn tier_color(tier: Option<u32>) -> gpui::Rgba {
    match tier {
        Some(1) => theme::BONE,
        Some(2) => theme::TEXT,
        Some(3) => theme::BODY_TEXT,
        Some(_) => theme::DIM_TEXT,
        None => theme::MUTED_TEXT,
    }
}

pub struct ItemMenuWindow {
    title: &'static str,
    stats: Vec<StatRow>,
    mods: Vec<ModRow>,
    labels: Vec<SharedString>,
    notes: Vec<SharedString>,
    icon_row: bool,
    scroll: ScrollHandle,
}

const ROW_HEIGHT: f32 = 34.;
const STAT_ROW_HEIGHT: f32 = 24.;
/// 정보 칸과 링크 줄 사이 구분선의 위아래 여백.
const STAT_GAP: f32 = 6.;
const ICON_CELL: f32 = 34.;
const ICON_GAP: f32 = 2.;
const ICON_PADDING: f32 = 4.;
const ICON_SIZE: f32 = 28.;

impl ItemMenuWindow {
    pub(crate) const LINK_TITLE: &str = "아이템 링크";
    pub(crate) const INFO_TITLE: &str = "아이템 정보";

    pub fn new(labels: Vec<SharedString>) -> Self {
        Self {
            title: Self::LINK_TITLE,
            stats: Vec::new(),
            mods: Vec::new(),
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

    /// 링크 위에 아이템 정보 칸을 놓고, 칸이 있으면 제목을 "아이템 정보"로 바꾼다.
    pub fn with_stats(mut self, stats: Vec<StatRow>) -> Self {
        if !stats.is_empty() {
            self.title = Self::INFO_TITLE;
        }
        self.stats = stats;
        self
    }

    /// 정보 칸 아래에 옵션 칸을 놓는다. 긴 옵션 글이 들어가도록 창이 넓어진다.
    pub fn with_mods(mut self, mods: Vec<ModRow>) -> Self {
        if !mods.is_empty() {
            self.title = Self::INFO_TITLE;
        }
        self.mods = mods;
        self
    }

    pub fn with_notes(mut self, notes: Vec<SharedString>) -> Self {
        self.notes = notes;
        self
    }

    pub fn layout(&self) -> MenuLayout {
        if self.icon_row {
            MenuLayout::Icons(self.labels.len())
        } else {
            MenuLayout::Rows {
                stats: self.stats.len(),
                mods: self.mods.len(),
                rows: self.notes.len() + self.labels.len(),
            }
        }
    }

    /// 창의 물리 크기.
    pub fn physical_size(&self, font_size: u8, client_width: u32) -> (u32, u32) {
        self.layout().physical_size(font_size, client_width)
    }

    fn width_for(base: u32, font_size: u8, client_width: u32) -> u32 {
        (base * u32::from(font_size)).div_ceil(14).min(client_width)
    }

    pub fn height(stats: usize, mods: usize, rows: usize, font_size: u8) -> u32 {
        let scale = f32::from(font_size) / theme::FONT_SIZE;
        let block = |count: usize| {
            if count == 0 {
                0.
            } else {
                count as f32 * STAT_ROW_HEIGHT + 2. * STAT_GAP + theme::BORDER_WIDTH
            }
        };
        let content = theme::OVERLAY_HEADER_HEIGHT
            + block(stats)
            + block(mods)
            + rows as f32 * ROW_HEIGHT
            + 2. * theme::PANEL_PADDING_Y;
        (content * scale + 2. * theme::BORDER_WIDTH).ceil() as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuLayout {
    Rows {
        stats: usize,
        mods: usize,
        rows: usize,
    },
    Icons(usize),
}

impl MenuLayout {
    pub fn physical_size(self, font_size: u8, client_width: u32) -> (u32, u32) {
        match self {
            Self::Rows { stats, mods, rows } => (
                ItemMenuWindow::width_for(
                    if mods == 0 { 240 } else { 380 },
                    font_size,
                    client_width,
                ),
                ItemMenuWindow::height(stats, mods, rows, font_size),
            ),
            Self::Icons(count) => icon_row_size(count, font_size),
        }
    }
}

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
        let block = |selector: &'static str| {
            div()
                .debug_selector(move || selector.into())
                .flex_shrink_0()
                .flex()
                .flex_col()
                .pb(theme.px(STAT_GAP, scale))
                .mb(theme.px(STAT_GAP, scale))
                .border_b(theme.px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
        };
        let mods = (!self.mods.is_empty()).then(|| {
            block("item-mods").children(self.mods.iter().enumerate().map(|(index, row)| {
                div()
                    .debug_selector(move || format!("item-mod-{index}"))
                    .h(theme.px(STAT_ROW_HEIGHT, scale))
                    .flex()
                    .items_center()
                    .gap(theme.px(8., scale))
                    .px(theme.px(10., scale))
                    .text_size(theme.px(theme::TEXT_MD, scale))
                    .child(
                        div()
                            .w(theme.px(52., scale))
                            .flex_shrink_0()
                            .text_size(theme.px(theme::TEXT_SM, scale))
                            .text_color(tier_color(row.tier))
                            .when(row.tier == Some(1), |badge| {
                                badge.font_weight(FontWeight::BOLD)
                            })
                            .child(row.badge.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme::BODY_TEXT)
                            .child(row.text.clone()),
                    )
            }))
        });
        let stats = (!self.stats.is_empty()).then(|| {
            block("item-stats").children(self.stats.iter().enumerate().map(|(index, stat)| {
                let value = div()
                    .debug_selector(move || format!("item-stat-value-{index}"))
                    .child(stat.value.clone());
                let value = if stat.emphasis {
                    value.text_color(theme::BONE).font_weight(FontWeight::BOLD)
                } else {
                    value.text_color(theme::TEXT)
                };
                div()
                    .debug_selector(move || format!("item-stat-{index}"))
                    .h(theme.px(STAT_ROW_HEIGHT, scale))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(theme.px(10., scale))
                    .text_size(theme.px(theme::TEXT_MD, scale))
                    .child(
                        div()
                            .text_color(theme::MUTED_TEXT)
                            .child(stat.label.clone()),
                    )
                    .child(value)
            }))
        });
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
                    .child(SharedString::from(single_line(label))),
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
            .child(widgets::close_button(
                "item-menu-close",
                cx.listener(|_, _, _, cx| cx.emit(ItemMenuEvent::Close)),
                theme,
                scale,
            ));
        let body = widgets::padded(div().flex().flex_col().flex_1().min_h_0(), theme, scale).child(
            widgets::scroll_area_in_gutter(
                div()
                    .id("item-links")
                    .debug_selector(|| "item-links".into())
                    .flex_1()
                    .flex()
                    .flex_col()
                    .children(stats)
                    .children(notes)
                    .children(mods)
                    .children(rows),
                &self.scroll,
                "item-menu",
                scale,
            )
            .flex_1(),
        );
        widgets::overlay_panel(header, body, None, theme, scale)
            .size_full()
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
                .rounded(theme.px(theme::RADIUS, scale))
                .cursor_pointer()
                .hover(|style| style.bg(theme::FILL_STRONG))
                .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                    if is_left_click(click) {
                        cx.emit(ItemMenuEvent::Picked(index));
                    }
                }));
            match icons.and_then(|icons| icons.travel(label, theme.px(ICON_SIZE, scale))) {
                Some(icon) => cell.child(icon),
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
        assert!(icon_row_fits(7, 14, 640));
        assert!(!icon_row_fits(7, 48, 640));
        assert!(icon_row_fits(7, 48, 1920));
        let (width, _) = MenuLayout::Icons(7).physical_size(14, 640);
        assert!(icon_row_fits(7, 14, width) && !icon_row_fits(7, 14, width - 1));
    }

    #[test]
    fn stats_add_their_rows_and_divider_to_the_height() {
        let links = ItemMenuWindow::new(vec!["a".into(), "b".into()]);
        assert_eq!(links.title, ItemMenuWindow::LINK_TITLE);
        let plain = links.physical_size(14, 1920).1;
        let info = ItemMenuWindow::new(vec!["a".into(), "b".into()]).with_stats(vec![StatRow {
            label: "DPS".into(),
            value: "1.0".into(),
            emphasis: true,
        }]);
        assert_eq!(info.title, ItemMenuWindow::INFO_TITLE);
        let extra = STAT_ROW_HEIGHT + 2. * STAT_GAP + theme::BORDER_WIDTH;
        assert_eq!(info.physical_size(14, 1920).1, plain + extra.ceil() as u32);
    }
}
