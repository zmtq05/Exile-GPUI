use crate::ui::widgets::Pressable as _;
use gpui::{
    App, Context, Div, EventEmitter, FontWeight, IndentAdjustment, LineFragment, ScrollHandle,
    SharedString, Window, div, prelude::*, px,
};

use exile_core::{
    gear::{Change, Comparison, GearView},
    item_info::{ItemMod, ModKind},
    settings::OverlayKind,
};

use super::{
    icon_set::IconSet,
    keep_all::keep_all,
    theme::{self, Theme},
    widgets::{self, single_line},
};

pub enum ItemMenuEvent {
    Picked(usize),
    Close,
}

pub use exile_core::item_info::StatLine as StatRow;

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

/// 1·2등급은 밝게, 1등급은 추가로 굵게 표시한다.
fn tier_color(tier: Option<u32>, theme: &Theme) -> gpui::Rgba {
    match tier {
        Some(1 | 2) => theme.colors.text,
        Some(_) | None => theme.colors.muted_text,
    }
}

pub struct ItemMenuWindow {
    title: SharedString,
    stats: Vec<StatRow>,
    mods: Vec<ModRow>,
    gear: Option<GearView>,
    labels: Vec<SharedString>,
    notes: Vec<SharedString>,
    /// 설명 글마다 화면 줄. [`ItemMenuWindow::layout`]이 창 폭에 맞춰 나눈다.
    note_lines: Vec<Vec<SharedString>>,
    /// 옵션 줄마다 화면 줄. 설명 글과 같이 [`ItemMenuWindow::layout`]이 나눈다.
    mod_lines: Vec<Vec<SharedString>>,
    icon_row: bool,
    browser_icons: bool,
    scroll: ScrollHandle,
}

const ROW_HEIGHT: f32 = 34.;
const STAT_ROW_HEIGHT: f32 = 24.;
/// 네 자리 정수와 소수 한 자리, Q20 열과의 간격을 포함한 폭.
const STAT_VALUE_WIDTH: f32 = 62.;
/// 정보·옵션·설명·링크 줄의 좌우 안쪽 여백.
const ROW_PADDING_X: f32 = 7.;
/// 줄바꿈된 옵션 글의 줄 높이. 한 줄짜리 옵션은 위아래 여백을 더해 정보 칸 줄과 같은 높이다.
const MOD_LINE_HEIGHT: f32 = 16.;
const MOD_PAD_Y: f32 = (STAT_ROW_HEIGHT - MOD_LINE_HEIGHT) / 2.;
const SAVE_GAP: f32 = 6.;
const DIFFERENCE_WIDTH: f32 = 78.;
const MOD_BADGE_WIDTH: f32 = 52.;
const MOD_GAP: f32 = 8.;
/// 정보 칸과 링크 줄 사이 구분선의 위아래 여백.
const STAT_GAP: f32 = 6.;
const ICON_CELL_WIDTH: f32 = 74.;
const ICON_CELL_HEIGHT: f32 = 54.;
const ICON_GAP: f32 = 2.;
const ICON_PADDING: f32 = 4.;
const ICON_SIZE: f32 = 28.;

struct WrappedRow {
    first: f32,
    line: f32,
}

const MOD_ROW: WrappedRow = WrappedRow {
    first: STAT_ROW_HEIGHT,
    line: MOD_LINE_HEIGHT,
};
const NOTE_ROW: WrappedRow = WrappedRow {
    first: ROW_HEIGHT,
    line: theme::LINE_HEIGHT,
};

impl WrappedRow {
    fn line_height(&self, font_size: u8) -> u32 {
        theme::whole_px(self.line, font_size)
    }

    fn height(&self, rows: usize, extra: usize, font_size: u8) -> u32 {
        rows as u32 * theme::whole_px(self.first, font_size)
            + extra as u32 * self.line_height(font_size)
    }
}

impl ItemMenuWindow {
    pub(crate) const LINK_TITLE: &str = crate::copy::feature::ITEM_LINK;
    pub(crate) const INFO_TITLE: &str = crate::copy::feature::ITEM_INFO;

    pub fn new(labels: Vec<SharedString>) -> Self {
        Self {
            title: Self::LINK_TITLE.into(),
            stats: Vec::new(),
            mods: Vec::new(),
            gear: None,
            labels,
            notes: Vec::new(),
            note_lines: Vec::new(),
            mod_lines: Vec::new(),
            icon_row: false,
            browser_icons: true,
            scroll: ScrollHandle::new(),
        }
    }

    /// 브라우저를 열지 않는 채팅 명령 목록에서는 브라우저 아이콘을 그리지 않는다(규칙 R8).
    pub fn without_browser_icons(mut self) -> Self {
        self.browser_icons = false;
        self
    }

    pub fn with_title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    /// 줄 대신 빠른 이동 목적지 그림과 이름을 가로로 놓는다. 모든 목적지의 그림이 팩에 있을 때만 쓴다.
    pub fn with_icon_row(mut self) -> Self {
        self.icon_row = true;
        self
    }

    /// 링크 위에 아이템 정보 칸을 놓고, 칸이 있으면 제목을 "아이템 정보"로 바꾼다.
    pub fn with_stats(mut self, stats: Vec<StatRow>) -> Self {
        if !stats.is_empty() {
            self.title = Self::INFO_TITLE.into();
        }
        self.stats = stats;
        self
    }

    /// 맨 위에 장착 장비와의 차이를, 링크 위에 저장 줄을 놓는다.
    /// 저장 동작은 링크 다음 번호로 [`ItemMenuEvent::Picked`]를 보낸다.
    pub fn with_gear(mut self, gear: Option<GearView>) -> Self {
        if gear.is_some() {
            self.title = Self::INFO_TITLE.into();
        }
        self.gear = gear;
        self
    }

    fn gear_lines(&self) -> usize {
        match &self.gear {
            None
            | Some(GearView::Other {
                comparison: None, ..
            }) => 0,
            Some(GearView::Saved { .. }) => 1,
            Some(GearView::Other {
                comparison: Some(comparison),
                ..
            }) => {
                comparison.worn.len()
                    + usize::from(!comparison.columns.is_empty())
                    + comparison.rows.len().max(1)
            }
        }
    }

    fn has_q20(&self) -> bool {
        self.stats.iter().any(|stat| stat.q20.is_some())
    }

    /// 정보 칸 아래에 옵션 칸을 놓는다. 긴 옵션 글이 들어가도록 창이 넓어진다.
    pub fn with_mods(mut self, mods: Vec<ModRow>) -> Self {
        if !mods.is_empty() {
            self.title = Self::INFO_TITLE.into();
        }
        self.mod_lines = mods.iter().map(|row| vec![row.text.clone()]).collect();
        self.mods = mods;
        self
    }

    pub fn with_notes(mut self, notes: Vec<SharedString>) -> Self {
        self.note_lines = notes.iter().map(|note| vec![note.clone()]).collect();
        self.notes = notes;
        self
    }

    /// 창 크기를 정하는 줄 수. 창 높이를 그리기 전에 정하므로, 긴 설명·옵션 글은 여기서 창 폭에
    /// 맞춰 줄을 나눠 두고 그릴 때도 그 줄대로 그린다.
    pub fn layout(&mut self, cx: &App, client_width: u32) -> MenuLayout {
        if self.icon_row {
            return MenuLayout::Icons(self.labels.len());
        }
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::ItemMenu);
        let gear = self.gear_lines();
        let width = MenuLayout::rows_width(self.mods.len() + gear, theme.font_size, client_width);
        let scale = f32::from(theme.font_size) / theme::FONT_SIZE;
        // 창 테두리, 패널 안쪽 여백, 줄 좌우 여백을 뺀 글자 폭. 옵션 줄은 종류 칸과 간격도 뺀다.
        let note_width =
            width as f32 - 2. * theme::BORDER_WIDTH - 2. * widgets::TITLE_INSET * scale;
        let mod_width = note_width - (MOD_BADGE_WIDTH + MOD_GAP) * scale;
        let mut wrapper = cx
            .text_system()
            .line_wrapper(theme.font(), px(theme::TEXT_SUB * scale));
        self.note_lines = self
            .notes
            .iter()
            .map(|text| wrap(&mut wrapper, text, note_width))
            .collect();
        self.mod_lines = self
            .mods
            .iter()
            .map(|row| wrap(&mut wrapper, &row.text, mod_width))
            .collect();
        let extra = |lines: &[Vec<SharedString>]| lines.iter().map(|lines| lines.len() - 1).sum();
        MenuLayout::Rows {
            gear,
            stats: self.stats.len() + usize::from(self.has_q20()),
            mods: self.mods.len(),
            notes: self.notes.len(),
            rows: self.labels.len() + usize::from(self.gear.is_some()),
            wrapped_lines: extra(&self.note_lines),
            wrapped_mod_lines: extra(&self.mod_lines),
        }
    }

    /// 창의 물리 크기.
    pub fn physical_size(&mut self, cx: &App, client_width: u32) -> (u32, u32) {
        let font_size = cx.global::<Theme>().font_sizes().of(OverlayKind::ItemMenu);
        self.layout(cx, client_width)
            .physical_size(font_size, client_width)
    }

    #[expect(clippy::too_many_arguments, reason = "칸마다 줄 수가 하나씩이다")]
    pub fn height(
        gear: usize,
        stats: usize,
        mods: usize,
        notes: usize,
        rows: usize,
        wrapped_lines: usize,
        wrapped_mod_lines: usize,
        font_size: u8,
    ) -> u32 {
        let whole = |base: f32| theme::whole_px(base, font_size);
        let border = theme::BORDER_WIDTH as u32;
        let divider = |count: usize| {
            if count == 0 {
                0
            } else {
                2 * whole(STAT_GAP) + border
            }
        };
        widgets::titled_panel_height(font_size, theme::PANEL_PADDING_Y)
            + (gear + stats) as u32 * whole(STAT_ROW_HEIGHT)
            + divider(gear)
            + divider(stats)
            + MOD_ROW.height(mods, wrapped_mod_lines, font_size)
            + divider(mods)
            + NOTE_ROW.height(notes, wrapped_lines, font_size)
            + divider(notes)
            + rows as u32 * whole(ROW_HEIGHT)
    }
}

/// `text`를 `width` 물리 px에 맞춰 화면 줄로 나눈다. 한글은 낱말 사이에서만 끊는다.
fn wrap(wrapper: &mut gpui::LineWrapper, text: &str, width: f32) -> Vec<SharedString> {
    let text = keep_all(text);
    let mut lines = Vec::new();
    let mut start = 0;
    for boundary in wrapper.wrap_line(
        &[LineFragment::text(&text)],
        px(width.max(1.)),
        IndentAdjustment::NoIndent,
    ) {
        lines.push(text[start..boundary.ix].trim().to_owned().into());
        start = boundary.ix;
    }
    lines.push(text[start..].trim().to_owned().into());
    lines
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuLayout {
    Rows {
        gear: usize,
        stats: usize,
        mods: usize,
        notes: usize,
        /// 저장 줄과 링크 줄 수.
        rows: usize,
        /// 설명 글이 창 폭을 넘어 더 쓴 줄 수.
        wrapped_lines: usize,
        /// 옵션 글이 창 폭을 넘어 더 쓴 줄 수.
        wrapped_mod_lines: usize,
    },
    Icons(usize),
}

impl MenuLayout {
    fn rows_width(wide_rows: usize, font_size: u8, client_width: u32) -> u32 {
        theme::ceil_px(if wide_rows == 0 { 240 } else { 380 }, font_size).min(client_width)
    }

    pub fn physical_size(self, font_size: u8, client_width: u32) -> (u32, u32) {
        match self {
            Self::Rows {
                gear,
                stats,
                mods,
                notes,
                rows,
                wrapped_lines,
                wrapped_mod_lines,
            } => (
                Self::rows_width(mods + gear, font_size, client_width),
                ItemMenuWindow::height(
                    gear,
                    stats,
                    mods,
                    notes,
                    rows,
                    wrapped_lines,
                    wrapped_mod_lines,
                    font_size,
                ),
            ),
            Self::Icons(count) => icon_row_size(count, font_size),
        }
    }
}

fn icon_row_size(count: usize, font_size: u8) -> (u32, u32) {
    let whole = |base: f32| theme::whole_px(base, font_size);
    let count = count as u32;
    let edge = 2 * (theme::BORDER_WIDTH as u32 + whole(ICON_PADDING));
    (
        edge + count * whole(ICON_CELL_WIDTH) + count.saturating_sub(1) * whole(ICON_GAP),
        edge + whole(ICON_CELL_HEIGHT),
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
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::ItemMenu);
        if self.icon_row {
            return self.render_icon_row(theme, scale, cx).into_any_element();
        }
        let block = |selector: &'static str| {
            div()
                .debug_selector(move || selector.into())
                .flex_shrink_0()
                .flex()
                .flex_col()
                .pb(theme.px(STAT_GAP, scale))
                .mb(theme.px(STAT_GAP, scale))
                .border_b(theme::border_width(scale))
                .border_color(theme.colors.line)
        };
        // 여러 줄짜리 칸의 높이는 [`ItemMenuWindow::height`]처럼 한 줄씩 정수 px로 맞춰 더한다.
        let font_size = theme.font_size;
        let lines_height = |row: &WrappedRow, lines: usize| {
            theme::px(row.height(1, lines - 1, font_size) as f32, scale)
        };
        let line_height = |row: &WrappedRow| theme::px(row.line_height(font_size) as f32, scale);
        let mods = (!self.mods.is_empty()).then(|| {
            block("item-mods").children(self.mods.iter().zip(&self.mod_lines).enumerate().map(
                |(index, (row, lines))| {
                    div()
                        .debug_selector(move || format!("item-mod-{index}"))
                        .h(lines_height(&MOD_ROW, lines.len()))
                        .flex_shrink_0()
                        .flex()
                        .items_start()
                        .py(theme.px(MOD_PAD_Y, scale))
                        .gap(theme.px(MOD_GAP, scale))
                        .px(theme.px(ROW_PADDING_X, scale))
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(line_height(&MOD_ROW))
                        .child(
                            div()
                                .w(theme.px(MOD_BADGE_WIDTH, scale))
                                .flex_shrink_0()
                                .text_size(theme.px(theme::TEXT_SUB, scale))
                                .text_color(tier_color(row.tier, theme))
                                .when(row.tier == Some(1), |badge| {
                                    badge.font_weight(FontWeight::BOLD)
                                })
                                .child(row.badge.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .text_color(theme.colors.muted_text)
                                .children(
                                    lines
                                        .iter()
                                        .map(|line| div().whitespace_nowrap().child(line.clone())),
                                ),
                        )
                },
            ))
        });
        let stats = (!self.stats.is_empty()).then(|| {
            // 현재값은 항상 맨 오른쪽에 둔다. Q20은 예상치가 있는 항목끼리 같은 열을 쓴다.
            let row = |name: Div, estimate: Option<Div>, current: Div| {
                div()
                    .h(theme.px(STAT_ROW_HEIGHT, scale))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .px(theme.px(ROW_PADDING_X, scale))
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text)
                    .child(name.flex_1().min_w_0().truncate())
                    .children(estimate)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .min_w(theme.px(STAT_VALUE_WIDTH, scale))
                            .pl(theme.px(8., scale))
                            .child(current),
                    )
            };
            let header = self.has_q20().then(|| {
                row(
                    div().child("능력치"),
                    Some(
                        div()
                            .debug_selector(|| "item-q20-header".into())
                            .child("Q20"),
                    ),
                    div()
                        .debug_selector(|| "item-current-header".into())
                        .child("현재"),
                )
                .border_b(theme::border_width(scale))
                .border_color(theme.colors.line)
            });
            block("item-stats")
                .children(header)
                .children(self.stats.iter().enumerate().map(|(index, stat)| {
                    let estimate = stat.q20.as_ref().map(|value| {
                        div()
                            .debug_selector(move || format!("item-q20-digits-{index}"))
                            .child(value.clone())
                    });
                    let current = div()
                        .debug_selector(move || format!("item-stat-value-{index}"))
                        .text_color(theme.colors.text)
                        .when(stat.emphasis, |value| value.font_weight(FontWeight::BOLD))
                        .child(stat.value.clone());
                    row(div().child(stat.label.clone()), estimate, current)
                        .id(("item-stat", index))
                        .debug_selector(move || format!("item-stat-{index}"))
                        .when(stat.q20.is_some(), |row| {
                            row.role(gpui::Role::Label).aria_label(format!(
                                "{} {}",
                                stat.label,
                                stat.value_text()
                            ))
                        })
                }))
        });
        let notes = self.note_lines.iter().enumerate().map(|(index, lines)| {
            div()
                .debug_selector(move || format!("item-note-{index}"))
                .h(lines_height(&NOTE_ROW, lines.len()))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .justify_center()
                .px(theme.px(ROW_PADDING_X, scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .line_height(line_height(&NOTE_ROW))
                .text_color(theme.colors.info_text)
                .children(lines.iter().enumerate().map(move |(line_index, line)| {
                    div()
                        .debug_selector(move || format!("item-note-{index}-line-{line_index}"))
                        .whitespace_nowrap()
                        .child(line.clone())
                }))
        });
        let notes = (!self.note_lines.is_empty()).then(|| block("item-notes").children(notes));
        let gear = (self.gear_lines() > 0)
            .then(|| block("item-gear").children(self.render_comparison(theme, scale)));
        let save = self
            .gear
            .as_ref()
            .map(|gear| self.render_gear_edits(gear, theme, scale, cx));
        let travel = !self.browser_icons && exile_core::chat_macros::is_travel_menu(&self.labels);
        let rows = self.labels.iter().enumerate().map(|(index, label)| {
            let selector = label.clone();
            let name = travel
                .then(|| crate::copy::menu::travel_name(label))
                .flatten();
            widgets::list_row(false, theme, scale)
                .debug_selector(move || selector.to_string())
                .h(theme.px(ROW_HEIGHT, scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(theme.px(ROW_PADDING_X, scale))
                .justify_between()
                .gap(theme.px(6., scale))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .debug_selector(move || format!("item-link-label-{index}"))
                        .map(|row| match name {
                            Some(name) => {
                                row.child(div().debug_selector(move || name.into()).child(name))
                            }
                            None => row.child(single_line(label)),
                        }),
                )
                .when(self.browser_icons, |row| {
                    row.child(
                        widgets::icon(widgets::Icon::Browser, theme.px(12., scale))
                            .text_color(theme.colors.muted_text)
                            .debug_selector(move || format!("item-link-browser-icon-{index}")),
                    )
                })
                .pressable(
                    ("item-link", index),
                    true,
                    cx.listener(move |_, _, _, cx| {
                        cx.emit(ItemMenuEvent::Picked(index));
                    }),
                )
        });
        let close = widgets::OverlayTitleBar::new(
            self.title.clone(),
            widgets::CloseAction::new(
                "item-menu-close",
                cx.listener(|_, _, _, cx| cx.emit(ItemMenuEvent::Close)),
            ),
        )
        .selector("item-menu-header");
        let list = div()
            .id("item-links")
            .debug_selector(|| "item-links".into())
            .flex_1()
            .flex()
            .flex_col()
            .children(gear)
            .children(stats)
            .children(notes)
            .children(mods)
            .children(save)
            .children(rows);
        let body = widgets::OverlayBody::Scroll(
            widgets::OverlayScroll::new(
                list,
                &self.scroll,
                "item-menu",
                widgets::OverlayScrollbar::InGutter,
            )
            .align_to_title(
                ROW_PADDING_X,
                theme::PANEL_PADDING_Y,
                theme::PANEL_PADDING_Y,
            ),
        );
        widgets::overlay_panel(close, body, None, theme, scale)
            .size_full()
            .into_any_element()
    }
}

impl ItemMenuWindow {
    fn render_comparison(&self, theme: &Theme, scale: f32) -> Vec<Div> {
        let line = || {
            div()
                .h(theme.px(STAT_ROW_HEIGHT, scale))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .px(theme.px(ROW_PADDING_X, scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
        };
        let Some(GearView::Other {
            comparison:
                Some(Comparison {
                    worn,
                    columns,
                    rows,
                }),
            ..
        }) = &self.gear
        else {
            return vec![line().child("저장한 장비와 같습니다")];
        };
        let value = || {
            div()
                .flex()
                .flex_shrink_0()
                .justify_end()
                .w(theme.px(DIFFERENCE_WIDTH, scale))
        };
        let mut lines: Vec<_> = worn
            .iter()
            .map(|worn| {
                let label = match worn.side {
                    Some(side) => format!("{side} 장착:"),
                    None => "장착:".to_owned(),
                };
                line()
                    .gap(theme.px(4., scale))
                    .child(div().flex_shrink_0().child(label))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.colors.text)
                            .child(worn.name.clone()),
                    )
            })
            .collect();
        if !columns.is_empty() {
            lines.push(
                line()
                    .child(div().flex_1())
                    .children(columns.iter().map(|&side| value().child(side))),
            );
        }
        if rows.is_empty() {
            lines.push(line().child("비교하는 수치가 모두 같습니다"));
        }
        lines.extend(rows.iter().enumerate().map(|(index, row)| {
            line()
                .debug_selector(move || format!("item-gear-row-{index}"))
                .child(div().flex_1().min_w_0().truncate().child(row.label))
                .children(row.values.iter().map(|difference| {
                    value()
                        .text_color(match difference.change {
                            Change::Better => theme.colors.faster_text,
                            Change::Worse => theme.colors.slower_text,
                            Change::Same => theme.colors.muted_text,
                        })
                        .child(difference.text.clone())
                }))
        }));
        lines
    }

    fn render_gear_edits(
        &self,
        gear: &GearView,
        theme: &Theme,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let label = match gear {
            GearView::Saved { .. } => "저장 지우기",
            GearView::Other { .. } => "장착 장비로 저장",
        };
        let first = self.labels.len();
        let row = |row: Div| {
            row.debug_selector(|| "item-gear-edit".into())
                .h(theme.px(ROW_HEIGHT, scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(theme.px(ROW_PADDING_X, scale))
                .gap(theme.px(SAVE_GAP, scale))
                .child(div().flex_1().min_w_0().truncate().child(label))
        };
        let edits = gear.edits();
        if edits.len() == 1 {
            return row(widgets::list_row(false, theme, scale))
                .pressable(
                    ("item-gear", 0usize),
                    true,
                    cx.listener(move |_, _, _, cx| cx.emit(ItemMenuEvent::Picked(first))),
                )
                .into_any_element();
        }
        let buttons = edits.iter().enumerate().filter_map(|(index, edit)| {
            let side = edit.side?;
            Some(
                widgets::button(side, widgets::ButtonKind::Normal, theme, scale)
                    .debug_selector(move || format!("item-gear-{side}"))
                    .pressable(
                        ("item-gear", index),
                        true,
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(ItemMenuEvent::Picked(first + index));
                        }),
                    ),
            )
        });
        row(div().text_color(theme.colors.muted_text))
            .children(buttons)
            .into_any_element()
    }

    fn render_icon_row(&self, theme: &Theme, scale: f32, cx: &mut Context<Self>) -> Div {
        let icons = cx.try_global::<IconSet>();
        let cells = self.labels.iter().enumerate().map(|(index, label)| {
            let selector = label.clone();
            let name = crate::copy::menu::travel_name(label)
                .map(SharedString::from)
                .unwrap_or_else(|| label.clone());
            let caption = name.clone();
            let cell = div()
                .debug_selector(move || selector.to_string())
                .w(theme.px(ICON_CELL_WIDTH, scale))
                .h(theme.px(ICON_CELL_HEIGHT, scale))
                .flex_col()
                .gap(theme.px(2., scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius(theme::Radius::Control, scale))
                .pressable_fill(
                    ("item-link", index),
                    true,
                    theme,
                    cx.listener(move |_, _, _, cx| {
                        cx.emit(ItemMenuEvent::Picked(index));
                    }),
                );
            cell.role(gpui::Role::Button)
                .aria_label(name.clone())
                .children(icons.and_then(|icons| icons.travel(label, theme.px(ICON_SIZE, scale))))
                .child(
                    div()
                        .debug_selector(move || caption.to_string())
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(theme.px(16., scale))
                        .text_color(theme.colors.text)
                        .whitespace_nowrap()
                        .child(name),
                )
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
    fn every_travel_command_has_a_caption() {
        for game in [exile_core::game::Game::Poe1, exile_core::game::Game::Poe2] {
            for destination in exile_core::chat_macros::fast_travel_icon_destinations(game) {
                assert!(crate::copy::menu::travel_name(&format!("/{destination}")).is_some());
            }
        }
    }

    #[test]
    fn icon_row_falls_back_when_wider_than_the_game_window() {
        assert!(icon_row_fits(7, 14, 640));
        assert!(!icon_row_fits(7, 48, 640));
        assert!(icon_row_fits(7, 48, 1920));
        let (width, _) = MenuLayout::Icons(7).physical_size(14, 640);
        assert!(icon_row_fits(7, 14, width) && !icon_row_fits(7, 14, width - 1));
    }

    /// 폭을 1px씩 바꿔 가며, 나눈 줄이 늘 낱말 사이에서만 끊겼는지 본다.
    #[test]
    fn notes_and_mods_break_korean_only_between_words_at_every_narrow_width() {
        const TEXT: &str = "유탄 스킬의 재사용 대기시간 회복 속도 25% 증가, 보조된 스킬";
        let app = gpui::TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let mut wrapped = 0;
        for client_width in 170..=380 {
            let mut menu = ItemMenuWindow::new(vec!["위키".into()])
                .with_notes(vec![TEXT.into()])
                .with_mods(vec![ModRow {
                    badge: "접두 T1".into(),
                    tier: Some(1),
                    text: TEXT.into(),
                }]);
            app.update(|cx| menu.layout(cx, client_width));
            for lines in [&menu.note_lines[0], &menu.mod_lines[0]] {
                let words: Vec<_> = lines
                    .iter()
                    .map(|line| line.replace('\u{2060}', ""))
                    .flat_map(|line| line.split(' ').map(str::to_owned).collect::<Vec<_>>())
                    .collect();
                assert_eq!(
                    words,
                    TEXT.split(' ').collect::<Vec<_>>(),
                    "{client_width}px: {lines:?}"
                );
                wrapped += usize::from(lines.len() > 1);
            }
        }
        assert!(wrapped > 0);
    }

    #[gpui::test]
    fn layout_shift_q20_keeps_the_label_and_both_numbers_anchored(app: &mut gpui::TestAppContext) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        for (scale, emphasis) in [(1., false), (1.5, true), (2., false)] {
            let mut previous = None;
            for (base, estimate) in [
                ("50", "60"),
                ("180", "216"),
                ("180.8", "216.9"),
                ("900", "1080"),
                ("1343.2", "1611.9"),
            ] {
                let row = StatRow {
                    label: "물리 DPS".into(),
                    value: base.into(),
                    q20: Some(estimate.into()),
                    emphasis,
                };
                let level = StatRow {
                    label: "아이템 레벨".into(),
                    value: "84".into(),
                    q20: None,
                    emphasis: false,
                };
                let mut menu =
                    ItemMenuWindow::new(vec!["위키".into()]).with_stats(vec![row, level]);
                let (w, h) = app.update(|cx| menu.physical_size(cx, 640));
                let (_, mut cx) = app.add_window_view(|_, _| menu);
                cx.simulate_scale_factor_change(scale);
                cx.simulate_resize(gpui::size(px(w as f32 / scale), px(h as f32 / scale)));
                cx.run_until_parked_with_frame();
                let marker = cx.debug_bounds("item-q20-header").unwrap();
                let current_header = cx.debug_bounds("item-current-header").unwrap();
                let row = cx.debug_bounds("item-stat-0").unwrap();
                let digits = cx.debug_bounds("item-q20-digits-0").unwrap();
                let current = cx.debug_bounds("item-stat-value-0").unwrap();
                let level = cx.debug_bounds("item-stat-value-1").unwrap();
                let right = |bounds: gpui::Bounds<gpui::Pixels>| {
                    (f32::from(bounds.right()) * scale).round()
                };
                assert_eq!(right(current), right(current_header));
                assert_eq!(right(current), right(level), "DPS {base} at {scale}x");
                assert_eq!(right(marker), right(digits), "Q20 {estimate} at {scale}x");
                assert!(digits.right() < current.left());
                let anchors = (marker, right(digits), right(current), row);
                if let Some(before) = previous {
                    assert_eq!(anchors, before, "{estimate} at {scale}x");
                }
                previous = Some(anchors);
            }
        }
    }

    #[test]
    fn stats_add_their_rows_and_divider_to_the_height() {
        let links = ItemMenuWindow::new(vec!["a".into(), "b".into()]);
        assert_eq!(links.title, ItemMenuWindow::LINK_TITLE);
        let info = ItemMenuWindow::new(vec!["a".into(), "b".into()]).with_stats(vec![StatRow {
            label: "DPS".into(),
            value: "1.0".into(),
            q20: None,
            emphasis: true,
        }]);
        assert_eq!(info.title, ItemMenuWindow::INFO_TITLE);
        let height = |stats| {
            MenuLayout::Rows {
                gear: 0,
                stats,
                mods: 0,
                notes: 0,
                rows: 2,
                wrapped_lines: 0,
                wrapped_mod_lines: 0,
            }
            .physical_size(14, 1920)
            .1
        };
        let extra = STAT_ROW_HEIGHT + 2. * STAT_GAP + theme::BORDER_WIDTH;
        assert_eq!(height(1), height(0) + extra.ceil() as u32);
    }

    #[test]
    fn wrapped_rows_round_each_line_before_adding() {
        let height = |notes, mods| ItemMenuWindow::height(0, 0, 2, 2, 0, notes, mods, 15);
        assert_eq!(height(3, 0) - height(0, 0), 3 * 20);
        assert_eq!(height(0, 4) - height(0, 0), 4 * 17);
    }

    #[test]
    fn wrapped_note_lines_add_one_line_height_each() {
        let height = |wrapped_lines| {
            MenuLayout::Rows {
                gear: 0,
                stats: 0,
                mods: 0,
                notes: 0,
                rows: 2,
                wrapped_lines,
                wrapped_mod_lines: 0,
            }
            .physical_size(14, 1920)
            .1
        };
        assert_eq!(
            height(2),
            height(0) + (2. * theme::LINE_HEIGHT).ceil() as u32
        );
    }

    #[test]
    fn wrapped_mod_lines_add_one_mod_line_height_each() {
        let height = |wrapped_mod_lines| {
            MenuLayout::Rows {
                gear: 0,
                stats: 0,
                mods: 2,
                notes: 0,
                rows: 1,
                wrapped_lines: 0,
                wrapped_mod_lines,
            }
            .physical_size(14, 1920)
            .1
        };
        assert_eq!(height(2), height(0) + (2. * MOD_LINE_HEIGHT) as u32);
    }
}
