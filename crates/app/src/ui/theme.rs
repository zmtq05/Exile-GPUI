use exile_core::{
    datapack::GemColor,
    guide::{Span, SpanKind},
};
use gpui::{
    Bounds, Div, FontWeight, Global, HighlightStyle, PathBuilder, Pixels, Point, Rgba,
    SharedString, StyledText, canvas, div, point, prelude::*,
};

use super::icon_set::IconSet;

const fn color(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a: 1.,
    }
}

// ── Opus Ledger Palette (Muted Exile-UI Charcoal · Sage · Bronze · Crimson, Zero Gradients) ──
pub const INK: Rgba = color(0x090A0B);
pub const SLAB: Rgba = color(0x121417);
pub const BACKGROUND: Rgba = Rgba { a: 0.95, ..SLAB };
pub const BONE: Rgba = color(0xE2E4E7);
pub const TEXT: Rgba = Rgba { a: 0.92, ..BONE };
pub const BODY_TEXT: Rgba = Rgba { a: 0.72, ..BONE };
pub const MUTED_TEXT: Rgba = Rgba { a: 0.56, ..BONE };
pub const DIM_TEXT: Rgba = Rgba { a: 0.38, ..BONE };

pub const LINE: Rgba = Rgba { a: 0.10, ..BONE };
pub const LINE_STRONG: Rgba = Rgba { a: 0.17, ..BONE };
pub const FILL: Rgba = Rgba { a: 0.04, ..BONE };
pub const FILL_STRONG: Rgba = Rgba { a: 0.075, ..BONE };
pub const BORDER: Rgba = LINE_STRONG;
pub const BUTTON_BORDER: Rgba = LINE_STRONG;

pub const ACCENT: Rgba = color(0x7EB589);
pub const ACCENT_TEXT: Rgba = color(0x8FC79A);
pub const ACCENT_BG: Rgba = Rgba { a: 0.12, ..ACCENT };
pub const ACCENT_BORDER: Rgba = Rgba { a: 0.30, ..ACCENT };

pub const WARNING: Rgba = color(0xC4A870);
pub const WARNING_TEXT: Rgba = color(0xD6BC88);
pub const WARNING_BG: Rgba = Rgba { a: 0.11, ..WARNING };
pub const WARNING_BORDER: Rgba = Rgba { a: 0.30, ..WARNING };

pub const DANGER: Rgba = color(0xCC6666);
pub const DANGER_TEXT: Rgba = color(0xE29494);
pub const DANGER_BG: Rgba = Rgba { a: 0.12, ..DANGER };
pub const DANGER_BORDER: Rgba = Rgba { a: 0.34, ..DANGER };

pub const INFO: Rgba = color(0x7FAAB5);
pub const INFO_BG: Rgba = Rgba { a: 0.10, ..INFO };
pub const INFO_BORDER: Rgba = Rgba { a: 0.28, ..INFO };

// ── Settings Window Tokens (Opus Ledger Slab) ──
pub(super) const SETTINGS_BACKGROUND: Rgba = SLAB;
pub(super) const SETTINGS_CHROME: Rgba = color(0x0F1114);
pub(super) const SETTINGS_CARD: Rgba = SLAB;
pub(super) const SETTINGS_CARD_BORDER: Rgba = LINE;
pub(super) const SETTINGS_DIVIDER: Rgba = LINE;
pub(super) const SETTINGS_INSET: Rgba = INK;
pub(super) const SETTINGS_INSET_BORDER: Rgba = LINE_STRONG;
pub(super) const SETTINGS_INK_EDGE: Rgba = INK;
pub(super) const SETTINGS_TITLE: Rgba = BONE;
pub(super) const SETTINGS_BODY_TEXT: Rgba = TEXT;
pub(super) const SETTINGS_LABEL: Rgba = MUTED_TEXT;
pub(super) const SETTINGS_PLACEHOLDER: Rgba = DIM_TEXT;
pub(super) const SETTINGS_ACCENT: Rgba = ACCENT;
pub(super) const SETTINGS_ACCENT_TEXT: Rgba = ACCENT_TEXT;
pub(super) const SETTINGS_GOLD_RULE: Rgba = LINE;
pub(super) const SETTINGS_EMBER: Rgba = color(0x9E4A4A);
const SETTINGS_EMBER_HOVER: Rgba = color(0xB85C5C);
pub(super) const SETTINGS_CHOICE: Rgba = color(0x1E2126);
const SETTINGS_TOGGLE_OFF: Rgba = color(0x1E2126);
const SETTINGS_KEY_BACKGROUND: Rgba = color(0x1F2227);
const SETTINGS_KEY_BORDER: Rgba = color(0x32363E);
const SETTINGS_GHOST_DISABLED: Rgba = color(0x3E434B);
const SETTINGS_DISABLED: Rgba = color(0x0E1012);
pub(super) const SETTINGS_DISABLED_TEXT: Rgba = DIM_TEXT;
pub(super) const SETTINGS_CONTROL_BORDER: Rgba = LINE_STRONG;
pub(super) const SETTINGS_ERROR: Rgba = DANGER_TEXT;
pub(super) const SETTINGS_CRITICAL: Rgba = DANGER;
pub(super) const SETTINGS_CAUTION: Rgba = WARNING;
pub(super) const SETTINGS_INFO: Rgba = INFO;
pub(super) const SETTINGS_SAFE: Rgba = DIM_TEXT;
pub(super) const SETTINGS_CONTROL: Rgba = color(0x191C20);
pub(super) const SETTINGS_CONTROL_HOVER: Rgba = color(0x23272D);
const SETTINGS_SELECTED: Rgba = color(0x1A251D);
const SETTINGS_SELECTED_HOVER: Rgba = color(0x223026);
const SETTINGS_ERROR_BACKGROUND: Rgba = color(0x281617);
pub(super) const SETTINGS_GAP: f32 = 6.;
pub(super) const SETTINGS_GROUP_GAP: f32 = 16.;
pub(super) const SETTINGS_RADIUS: f32 = 7.;
pub(super) const SETTINGS_CONTROL_HEIGHT: f32 = 28.;
const SETTINGS_FIELD_PADDING: f32 = 8.;
pub const TREE_KEEP: Rgba = BONE;
pub const TREE_ADD: Rgba = ACCENT;
pub const TREE_REMOVE: Rgba = DANGER;
pub const FONT_FAMILY: &str = "Malgun Gothic";
pub const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: f32 = FONT_SIZE * 1.35;
pub const BUTTON_HEIGHT: f32 = 28.;
pub const PADDING: f32 = 12.;
pub const GAP: f32 = 8.;
pub const BORDER_WIDTH: f32 = 1.;
pub const PANEL_RADIUS: f32 = 10.;
pub const CONTROL_RADIUS: f32 = 6.;
pub(super) const TOAST_BAR_W: f32 = 4.;
pub(super) const TOAST_ICON: f32 = 32.;
pub(super) const LIFE_BAR_H: f32 = 2.;

pub struct Theme {
    pub font_family: SharedString,
    pub font_size: u8,
}

impl Global for Theme {}

impl Theme {
    pub fn px(&self, base: f32, scale: f32) -> Pixels {
        px(base * f32::from(self.font_size) / FONT_SIZE, scale)
    }
}

pub fn px(physical: f32, scale: f32) -> gpui::Pixels {
    gpui::px(exile_core::geometry::physical_to_logical(physical, scale))
}

pub fn span_color(kind: SpanKind) -> Rgba {
    match kind {
        SpanKind::Plain | SpanKind::Key | SpanKind::Icon(_) | SpanKind::Gem(GemColor::White) => {
            TEXT
        }
        SpanKind::Muted => MUTED_TEXT,
        SpanKind::Area => color(0xDFBC8A),
        SpanKind::Quest => color(0xDFC978),
        SpanKind::QuestItem => color(0x7EB589),
        SpanKind::Hint => color(0x7FAAB5),
        SpanKind::Npc => BONE,
        SpanKind::Monster => color(0xDE9664),
        SpanKind::Buy => color(0xC28FE0),
        SpanKind::Direction => color(0xDFBC8A),
        SpanKind::Gem(GemColor::Str) => color(0xD96D66),
        SpanKind::Gem(GemColor::Dex) => color(0x74C482),
        SpanKind::Gem(GemColor::Int) => color(0x7DA8E8),
    }
}

pub fn panel(theme: &Theme, scale: f32) -> Div {
    padded(panel_frame(theme, scale), theme, scale)
}

pub(super) const PANEL_PADDING_Y: f32 = 8.;

pub(super) fn padded(content: Div, theme: &Theme, scale: f32) -> Div {
    content
        .px(theme.px(12., scale))
        .py(theme.px(PANEL_PADDING_Y, scale))
}

pub(super) fn panel_frame(theme: &Theme, scale: f32) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(theme.px(6., scale))
        .bg(BACKGROUND)
        .rounded(px(PANEL_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(LINE_STRONG)
        .font_family(theme.font_family.clone())
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .text_color(TEXT)
}

/// Opus Ledger panel header bar (`01  Title  [sub]  ...  ✕`) separated by a 1px hairline rule.
pub(super) fn ledger_header_sub(
    index: &'static str,
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(10., scale))
        .h(theme.px(38., scale))
        .pl(theme.px(14., scale))
        .pr(theme.px(10., scale))
        .border_b(px(BORDER_WIDTH, scale))
        .border_color(LINE)
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.px(11., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(ACCENT)
                .child(index),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme.px(12., scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(TEXT)
                .child(title.into()),
        )
        .when_some(sub, |header, subtitle| {
            header.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(11., scale))
                    .text_color(DIM_TEXT)
                    .child(subtitle),
            )
        })
}

pub(super) fn mono_numeric(el: Div) -> Div {
    el
}

pub(super) fn section_rule(
    letter: char,
    label: impl Into<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .mt(theme.px(10., scale))
        .mb(theme.px(6., scale))
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.px(11., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(ACCENT)
                .child(letter.to_string()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.px(12., scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(BODY_TEXT)
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .h(px(BORDER_WIDTH, scale))
                .ml(theme.px(6., scale))
                .bg(LINE),
        )
}

pub(super) fn segmented_frame(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_stretch()
        .h(theme.px(28., scale))
        .rounded(theme.px(7., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(LINE_STRONG)
        .bg(INK)
        .overflow_hidden()
}

pub(super) fn segmented(
    items: impl IntoIterator<Item = (SharedString, bool)>,
    theme: &Theme,
    scale: f32,
) -> Vec<Div> {
    items
        .into_iter()
        .enumerate()
        .map(|(index, (label, active))| {
            let cell = div()
                .flex()
                .items_center()
                .justify_center()
                .min_w(theme.px(36., scale))
                .px(theme.px(8., scale))
                .text_size(theme.px(12., scale))
                .line_height(theme.px(14., scale))
                .cursor_pointer()
                .when(index > 0, |cell| {
                    cell.border_l(px(BORDER_WIDTH, scale)).border_color(LINE)
                })
                .child(label);
            if active {
                cell.bg(ACCENT)
                    .text_color(INK)
                    .font_weight(FontWeight::BOLD)
            } else {
                cell.text_color(BODY_TEXT)
                    .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
            }
        })
        .collect()
}

pub(super) fn select_box(
    label: impl Into<SharedString>,
    open: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(8., scale))
        .w(theme.px(210., scale))
        .h(theme.px(30., scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(7., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(if open { ACCENT_BORDER } else { LINE_STRONG })
        .bg(INK)
        .cursor_pointer()
        .hover(|style| style.bg(FILL_STRONG))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.px(12.5, scale))
                .text_color(TEXT)
                .child(label.into()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.px(10., scale))
                .text_color(DIM_TEXT)
                .child(if open { "▲" } else { "▼" }),
        )
}

pub(super) fn diamond(active: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(theme.px(12., scale))
        .font_family("Segoe UI Symbol")
        .text_size(theme.px(9., scale))
        .line_height(theme.px(10., scale))
        .text_color(if active { ACCENT } else { DIM_TEXT })
        .child(if active { "◆" } else { "◇" })
}

pub(super) fn segment_cells(
    done: usize,
    current: Option<usize>,
    total: usize,
    theme: &Theme,
    scale: f32,
) -> Div {
    let mut row = div()
        .flex()
        .flex_1()
        .items_center()
        .gap(theme.px(3., scale));
    if total == 0 {
        return row;
    }
    let cells = total.min(24);
    let mapped_done = if total <= cells {
        done
    } else {
        (done * cells) / total
    };
    let mapped_current = current.map(|idx| {
        if total <= cells {
            idx.min(cells - 1)
        } else {
            ((idx * cells) / total).min(cells - 1)
        }
    });
    for idx in 0..cells {
        let cell = div()
            .flex_1()
            .h(theme.px(6., scale))
            .rounded(theme.px(1., scale));
        let styled = if mapped_current == Some(idx) {
            cell.bg(ACCENT_BORDER)
                .border(px(BORDER_WIDTH, scale))
                .border_color(ACCENT)
        } else if idx < mapped_done {
            cell.bg(ACCENT)
        } else {
            cell.bg(FILL_STRONG)
        };
        row = row.child(styled);
    }
    row
}

pub(super) fn stat_value(
    value: impl Into<SharedString>,
    unit: Option<&str>,
    hi: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_start()
        .child(
            div()
                .text_size(theme.px(24., scale))
                .line_height(theme.px(26., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(if hi { ACCENT } else { BONE })
                .child(value.into()),
        )
        .when_some(unit, |row, u| {
            row.child(
                div()
                    .pt(theme.px(2., scale))
                    .ml(theme.px(1., scale))
                    .text_size(theme.px(12., scale))
                    .line_height(theme.px(14., scale))
                    .text_color(DIM_TEXT)
                    .child(SharedString::from(u.to_string())),
            )
        })
}

pub(super) fn ledger_tab(
    label: impl Into<SharedString>,
    active: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let tab = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(24., scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(5., scale))
        .text_size(theme.px(12., scale))
        .line_height(theme.px(14., scale))
        .cursor_pointer()
        .child(label.into());
    if active {
        tab.bg(FILL_STRONG)
            .text_color(BONE)
            .font_weight(FontWeight::SEMIBOLD)
            .border_b(px(2., scale))
            .border_color(ACCENT)
    } else {
        tab.text_color(DIM_TEXT)
            .hover(|style| style.bg(FILL).text_color(TEXT))
    }
}

pub(super) fn rail_row(
    active: bool,
    group_name: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let rail = div()
        .absolute()
        .left_0()
        .top(theme.px(8., scale))
        .bottom(theme.px(8., scale))
        .w(px(2., scale))
        .rounded_r(px(1., scale));
    let rail = if active {
        rail.bg(ACCENT)
    } else if let Some(ref g) = group_name {
        rail.bg(gpui::transparent_black())
            .group_hover(g.clone(), |style| style.bg(ACCENT))
    } else {
        rail.bg(gpui::transparent_black())
    };
    let row = div()
        .relative()
        .flex()
        .items_center()
        .rounded(theme.px(7., scale))
        .cursor_pointer()
        .child(rail);
    let row = if let Some(g) = group_name {
        row.group(g)
    } else {
        row
    };
    if active {
        row.bg(FILL_STRONG).text_color(BONE)
    } else {
        row.text_color(BODY_TEXT)
            .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
    }
}

pub(super) fn ledger_tag(
    label: impl Into<SharedString>,
    text_color: Rgba,
    bg: Rgba,
    border: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    let label = label.into();
    div()
        .debug_selector({
            let label = label.clone();
            move || label.to_string()
        })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(20., scale))
        .px(theme.px(7., scale))
        .rounded(theme.px(4., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(bg)
        .text_size(theme.px(11., scale))
        .line_height(theme.px(14., scale))
        .font_weight(FontWeight::BOLD)
        .text_color(text_color)
        .child(label)
}

/// Subtle filter chip (Opus Ledger: never blinding solid green; uses soft tint + bone text).
pub(super) fn filter_chip(
    label: impl Into<SharedString>,
    active: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(22., scale))
        .px(theme.px(9., scale))
        .rounded_full()
        .border(px(BORDER_WIDTH, scale))
        .border_color(if active { ACCENT_BORDER } else { LINE })
        .bg(if active { ACCENT_BG } else { FILL })
        .text_size(theme.px(11.5, scale))
        .line_height(theme.px(14., scale))
        .text_color(if active { BONE } else { MUTED_TEXT })
        .when(active, |chip| chip.font_weight(FontWeight::BOLD))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(if active { ACCENT_BG } else { FILL_STRONG })
                .border_color(if active { ACCENT } else { LINE_STRONG })
                .text_color(BONE)
        })
        .child(label.into())
}

pub(super) fn divider(scale: f32) -> Div {
    div()
        .w_full()
        .h(px(BORDER_WIDTH, scale))
        .flex_shrink_0()
        .bg(LINE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Normal,
    Primary,
    Disabled,
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let (bg, border, text) = match kind {
        ButtonKind::Normal => (FILL, LINE_STRONG, TEXT),
        ButtonKind::Primary => (ACCENT, ACCENT, INK),
        ButtonKind::Disabled => (SETTINGS_DISABLED, LINE, DIM_TEXT),
    };
    let el = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(12., scale))
        .rounded(theme.px(7., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(bg)
        .text_color(text)
        .when(kind == ButtonKind::Primary, |b| {
            b.font_weight(FontWeight::BOLD)
        })
        .child(label.into());
    el.when(kind != ButtonKind::Disabled, |el| {
        el.cursor_pointer().hover(move |style| {
            style.bg(if kind == ButtonKind::Primary {
                ACCENT_TEXT
            } else {
                FILL_STRONG
            })
        })
    })
}

pub fn settings_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .px(theme.px(8., scale))
        .py(theme.px(2., scale))
        .rounded(theme.px(CONTROL_RADIUS, scale))
        .whitespace_nowrap()
        .text_color(match kind {
            ButtonKind::Normal => TEXT,
            ButtonKind::Primary => ACCENT_TEXT,
            ButtonKind::Disabled => DIM_TEXT,
        })
        .child(label.into());
    if kind == ButtonKind::Disabled {
        button
    } else {
        settings_hover(button)
    }
}

fn settings_hover(element: Div) -> Div {
    element
        .cursor_pointer()
        .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
}

pub(super) fn settings_control(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let (background, border, text) = match kind {
        ButtonKind::Normal => (
            SETTINGS_CONTROL,
            SETTINGS_CONTROL_BORDER,
            SETTINGS_BODY_TEXT,
        ),
        ButtonKind::Primary => (SETTINGS_SELECTED, SETTINGS_ACCENT, SETTINGS_ACCENT_TEXT),
        ButtonKind::Disabled => (
            SETTINGS_DISABLED,
            SETTINGS_CARD_BORDER,
            SETTINGS_DISABLED_TEXT,
        ),
    };
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .min_w(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(background)
        .text_color(text)
        .whitespace_nowrap()
        .child(label.into());
    button.when(kind != ButtonKind::Disabled, |button| {
        settings_control_hover(button, kind == ButtonKind::Primary)
    })
}

pub(super) fn chevron_icon(up: bool, color: Rgba, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .size(theme.px(10., scale))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, (), window, _| {
                    let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
                    if side <= 0. {
                        return;
                    }
                    let u = side / 10.;
                    let ox =
                        f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - side) * 0.5;
                    let oy =
                        f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - side) * 0.5;
                    let pt = |x: f32, y: f32| -> Point<Pixels> {
                        point(gpui::px(ox + x * u), gpui::px(oy + y * u))
                    };
                    let mut path = PathBuilder::stroke(gpui::px((1.3 * u).max(1.)));
                    if up {
                        path.move_to(pt(1.8, 6.7));
                        path.line_to(pt(5.0, 3.3));
                        path.line_to(pt(8.2, 6.7));
                    } else {
                        path.move_to(pt(1.8, 3.3));
                        path.line_to(pt(5.0, 6.7));
                        path.line_to(pt(8.2, 3.3));
                    }
                    if let Ok(built) = path.build() {
                        window.paint_path(built, color);
                    }
                },
            )
            .size_full(),
        )
}

pub(super) fn settings_chevron_control(
    up: bool,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let (background, border, icon_color) = match kind {
        ButtonKind::Normal => (
            SETTINGS_CONTROL,
            SETTINGS_CONTROL_BORDER,
            SETTINGS_BODY_TEXT,
        ),
        ButtonKind::Primary => (SETTINGS_SELECTED, SETTINGS_ACCENT, SETTINGS_ACCENT_TEXT),
        ButtonKind::Disabled => (
            SETTINGS_DISABLED,
            SETTINGS_CARD_BORDER,
            SETTINGS_DISABLED_TEXT,
        ),
    };
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .min_w(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(background)
        .child(chevron_icon(up, icon_color, theme, scale));
    button.when(kind != ButtonKind::Disabled, |button| {
        settings_control_hover(button, kind == ButtonKind::Primary)
    })
}

pub(super) fn settings_control_hover(element: Div, selected: bool) -> Div {
    element.cursor_pointer().hover(move |style| {
        style.bg(if selected {
            SETTINGS_SELECTED_HOVER
        } else {
            SETTINGS_CONTROL_HOVER
        })
    })
}

pub(super) fn settings_choice(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(theme.px(BUTTON_HEIGHT, scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border_l(theme.px(2., scale))
        .border_color(if selected {
            SETTINGS_ACCENT
        } else {
            gpui::transparent_black().into()
        })
        .px(theme.px(8., scale))
        .when(selected, |row| {
            row.text_color(SETTINGS_ACCENT_TEXT).bg(SETTINGS_CHOICE)
        })
}

pub(super) fn settings_field(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(SETTINGS_FIELD_PADDING, scale))
        .bg(SETTINGS_INSET)
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_INSET_BORDER)
}

pub(super) fn settings_field_inset(theme: &Theme, scale: f32) -> Pixels {
    theme.px(SETTINGS_FIELD_PADDING, scale) + px(BORDER_WIDTH, scale)
}

pub(super) fn settings_toggle(checked: bool, theme: &Theme, scale: f32) -> Div {
    let (background, border, knob) = if checked {
        (SETTINGS_ACCENT, SETTINGS_ACCENT, SETTINGS_BACKGROUND)
    } else {
        (SETTINGS_TOGGLE_OFF, SETTINGS_CONTROL_BORDER, SETTINGS_LABEL)
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .min_h(theme.px(28., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .child(
            div()
                .flex()
                .items_center()
                .when(checked, |track| track.justify_end())
                .w(theme.px(36., scale))
                .h(theme.px(20., scale))
                .rounded(theme.px(10., scale))
                .border(px(BORDER_WIDTH, scale))
                .border_color(border)
                .p(theme.px(2., scale))
                .bg(background)
                .child(
                    div()
                        .size(theme.px(14., scale))
                        .rounded(theme.px(7., scale))
                        .bg(knob),
                ),
        )
}

pub(super) fn settings_stepper(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(theme.px(5., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_CONTROL_BORDER)
        .overflow_hidden()
        .bg(SETTINGS_INSET)
}

pub(super) fn settings_stepper_button(
    increase: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let border = px(BORDER_WIDTH, scale);
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(theme.px(28., scale))
        .h(theme.px(26., scale))
        .when(increase, |button| button.border_l(border))
        .when(!increase, |button| button.border_r(border))
        .border_color(SETTINGS_CONTROL_BORDER)
        .bg(if enabled {
            SETTINGS_CONTROL
        } else {
            SETTINGS_DISABLED
        })
        .text_color(if enabled {
            SETTINGS_BODY_TEXT
        } else {
            SETTINGS_DISABLED_TEXT
        })
        .when(enabled, |button| settings_control_hover(button, false))
        .child(if increase { "+" } else { "−" })
}

pub(super) fn settings_stepper_value(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(60., scale))
        .h(theme.px(26., scale))
}

pub(super) fn settings_key(
    label: Option<&str>,
    recording: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let radius = theme.px(5., scale);
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(radius)
        .whitespace_nowrap()
        .when(enabled, |button| button.cursor_pointer());
    if recording {
        button
            .px(theme.px(8., scale))
            .border(px(BORDER_WIDTH, scale))
            .border_color(SETTINGS_EMBER)
            .bg(SETTINGS_SELECTED)
            .text_color(SETTINGS_ACCENT_TEXT)
            .child("키를 누르세요…")
    } else if let Some(label) = label {
        button
            .justify_end()
            .when(enabled, |button| {
                button.hover(|style| style.bg(SETTINGS_CONTROL_HOVER))
            })
            .child(if label.contains('+') && label != "+" {
                key_combo(label, false, theme, scale).when(!enabled, |combo| combo.opacity(0.55))
            } else {
                settings_keycap(label, enabled, theme, scale)
            })
    } else {
        button
            .min_w(theme.px(96., scale))
            .px(theme.px(8., scale))
            .border(px(BORDER_WIDTH, scale))
            .border_color(SETTINGS_KEY_BORDER)
            .bg(if enabled {
                SETTINGS_INSET
            } else {
                SETTINGS_DISABLED
            })
            .text_color(if enabled {
                SETTINGS_LABEL
            } else {
                SETTINGS_DISABLED_TEXT
            })
            .when(enabled, |button| {
                button.hover(|style| style.bg(SETTINGS_KEY_BACKGROUND))
            })
            .child("지정 안 함")
    }
}

fn settings_keycap(label: &str, enabled: bool, theme: &Theme, scale: f32) -> Div {
    keycap(label.to_owned(), theme, scale).when(!enabled, |cap| {
        cap.bg(SETTINGS_DISABLED).text_color(SETTINGS_DISABLED_TEXT)
    })
}

pub(super) fn settings_gem_choice(
    label: String,
    selected: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(24., scale))
        .px(theme.px(8., scale))
        .rounded(theme.px(4., scale))
        .border(px(BORDER_WIDTH, scale))
        .bg(if selected {
            SETTINGS_SELECTED
        } else {
            SETTINGS_CONTROL
        })
        .border_color(if selected {
            SETTINGS_ACCENT
        } else {
            SETTINGS_CONTROL_BORDER
        })
        .text_color(if selected {
            SETTINGS_ACCENT_TEXT
        } else {
            SETTINGS_BODY_TEXT
        })
        .when(enabled, |button| settings_control_hover(button, selected))
        .child(label)
}

pub(super) fn settings_clear(enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(28., scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(5., scale))
        .text_color(if enabled {
            SETTINGS_LABEL
        } else {
            SETTINGS_GHOST_DISABLED
        })
        .when(enabled, |button| {
            button.cursor_pointer().hover(|style| {
                style
                    .bg(SETTINGS_CONTROL_HOVER)
                    .text_color(SETTINGS_EMBER_HOVER)
            })
        })
        .child("해제")
}

pub(super) fn settings_notice(warning: bool, theme: &Theme, scale: f32) -> Div {
    let (background, text) = if warning {
        (SETTINGS_SELECTED, WARNING)
    } else {
        (SETTINGS_ERROR_BACKGROUND, SETTINGS_ERROR)
    };
    div()
        .flex_shrink_0()
        .min_w_0()
        .px(theme.px(10., scale))
        .py(theme.px(6., scale))
        .bg(background)
        .text_color(text)
        .border_l(theme.px(2., scale))
        .border_color(text)
}

pub(super) fn settings_card(_theme: &Theme, _scale: f32) -> Div {
    // Opus Ledger: flat open ledger rows separated by 1px rules (no redundant card box borders).
    div().flex().flex_col().min_w_0()
}

pub(super) fn settings_card_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_h(theme.px(38., scale))
        .py(theme.px(4., scale))
        .justify_center()
}

pub(super) fn settings_card_rows(
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let mut rows = rows.into_iter().peekable();
    let mut card = settings_card(theme, scale);
    while let Some(row) = rows.next() {
        card = card.child(row.when(rows.peek().is_some(), |row| {
            row.border_b(px(BORDER_WIDTH, scale)).border_color(LINE)
        }));
    }
    card
}

pub(super) fn settings_group(
    letter: char,
    label: &'static str,
    card: Div,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(
            section_rule(letter, label, theme, scale)
                .debug_selector(move || format!("settings-group-{label}")),
        )
        .child(card)
}

pub(super) fn settings_single_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(16., scale))
}

pub(super) fn settings_secondary(theme: &Theme, scale: f32) -> Div {
    div()
        .text_color(SETTINGS_LABEL)
        .text_size(theme.px(12., scale))
        .line_height(theme.px(16., scale))
}

pub fn selectable(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .px(theme.px(8., scale))
        .py(theme.px(3., scale))
        .rounded(theme.px(CONTROL_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .when(selected, |row| {
            row.bg(ACCENT_BG)
                .border_color(ACCENT_BORDER)
                .text_color(BONE)
                .font_weight(FontWeight::BOLD)
        })
        .when(!selected, |row| {
            row.hover(|style| style.bg(FILL_STRONG).text_color(BONE))
        })
}

pub fn checkbox(checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(15., scale))
        .flex_shrink_0()
        .rounded(theme.px(4., scale))
        .border(px(BORDER_WIDTH, scale))
        .p(theme.px(2., scale))
        .bg(INK)
        .border_color(LINE_STRONG)
        .when(checked, |square| {
            square
                .border_color(ACCENT)
                .bg(ACCENT_BG)
                .child(div().size_full().rounded(theme.px(2., scale)).bg(ACCENT))
        })
}

pub fn close_button(theme: &Theme, scale: f32) -> Div {
    let border = px(BORDER_WIDTH, scale);
    div()
        .absolute()
        .top(-border)
        .right(-border)
        .size(theme.px(20., scale))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.px(6., scale))
        .border(border)
        .border_color(LINE_STRONG)
        .bg(SLAB)
        .text_size(theme.px(11., scale))
        .line_height(theme.px(14., scale))
        .text_color(DIM_TEXT)
        .cursor_pointer()
        .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
        .child("✕")
}

/// 오버레이 헤더 우측에 공통으로 쓰는 무테 닫기 버튼 (Opus 원장 .x).
pub fn header_close(theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(22., scale))
        .pb(theme.px(1., scale))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.px(6., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(gpui::transparent_black())
        .text_size(theme.px(11.5, scale))
        .line_height(theme.px(12., scale))
        .text_color(DIM_TEXT)
        .cursor_pointer()
        .hover(|style| style.border_color(LINE_STRONG).bg(FILL).text_color(BONE))
        .child("✕")
}

pub fn keycap(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(22., scale))
        .min_w(theme.px(24., scale))
        .px(theme.px(6., scale))
        .rounded(theme.px(5., scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(px(BORDER_WIDTH, scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(11., scale))
        .line_height(theme.px(14., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(super) fn keycap_sm(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(18., scale))
        .min_w(theme.px(20., scale))
        .px(theme.px(5., scale))
        .rounded(theme.px(4., scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(px(BORDER_WIDTH, scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(10., scale))
        .line_height(theme.px(12., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(super) fn key_combo(label: &str, small: bool, theme: &Theme, scale: f32) -> Div {
    let mut row = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(4., scale));
    let parts: Vec<&str> = if label.trim() == "+" {
        vec!["+"]
    } else {
        label
            .split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect()
    };
    if parts.is_empty() {
        return row;
    }
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(theme.px(if small { 10. } else { 11. }, scale))
                    .text_color(DIM_TEXT)
                    .child("+"),
            );
        }
        let cap = if small {
            keycap_sm(part.to_string(), theme, scale)
        } else {
            keycap(part.to_string(), theme, scale)
        };
        row = row.child(cap);
    }
    row
}

fn span_highlight(kind: SpanKind, muted: bool) -> Option<HighlightStyle> {
    (kind != SpanKind::Plain && (!muted || kind == SpanKind::Hint)).then(|| HighlightStyle {
        color: Some(span_color(kind).into()),
        ..Default::default()
    })
}

fn styled_run(spans: impl Iterator<Item = Span>, muted: bool) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = text.len();
        if start == 0 {
            text = span.text;
        } else {
            text.push_str(&span.text);
        }
        if let Some(style) = span_highlight(span.kind, muted) {
            highlights.push((start..text.len(), style));
        }
    }
    let text = StyledText::new(text);
    if highlights.is_empty() {
        text
    } else {
        text.with_highlights(highlights)
    }
}

fn direction_glyph(thin: &str) -> &'static str {
    match thin {
        "↑" => "⬆",
        "↗" => "⬈",
        "→" => "➡",
        "↘" => "⬊",
        "↓" => "⬇",
        "↙" => "⬋",
        "←" => "⬅",
        "↖" => "⬉",
        _ => unreachable!("unexpected direction span: {thin:?}"),
    }
}

fn icon_word_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    let (_, first) = chars.next()?;
    if first.is_whitespace() {
        return None;
    }
    for (preceding, (index, ch)) in (1..).zip(chars) {
        if ch.is_whitespace() {
            return Some(index);
        }
        if preceding == 8 {
            return Some(first.len_utf8());
        }
    }
    Some(text.len())
}

pub(super) fn rich_line(
    spans: Vec<Span>,
    muted: bool,
    sub: bool,
    icons: &IconSet,
    theme: &Theme,
    scale: f32,
) -> Div {
    let font_size = f32::from(theme.font_size) - if sub { 2. } else { 0. };
    let line_height = px(font_size * (LINE_HEIGHT / FONT_SIZE), scale);
    let row = div()
        .min_w_0()
        .when(muted, |row| row.opacity(0.55))
        .when(sub, |row| {
            row.text_size(px(font_size, scale)).line_height(line_height)
        })
        .text_color(if muted { MUTED_TEXT } else { TEXT });
    let is_inline = |span: &Span| {
        matches!(
            span.kind,
            SpanKind::Key | SpanKind::Direction | SpanKind::Icon(_)
        )
    };
    let Some(first_inline) = spans.iter().position(is_inline) else {
        return row.child(styled_run(spans.into_iter(), muted));
    };
    let keep_text_spacing = spans[first_inline..]
        .iter()
        .any(|span| matches!(span.kind, SpanKind::Direction | SpanKind::Icon(_)));
    let gap = if keep_text_spacing {
        Pixels::ZERO
    } else {
        theme.px(4., scale)
    };
    let mut row = row.flex().flex_wrap().items_center().gap_x(gap);
    let mut spans = spans.into_iter().peekable();
    while let Some(next) = spans.peek() {
        match next.kind {
            SpanKind::Key => {
                let key = keycap(spans.next().unwrap().text, theme, scale);
                row = row.child(if keep_text_spacing {
                    key.mx(theme.px(2., scale))
                } else {
                    key
                });
            }
            SpanKind::Direction => {
                let arrow = spans.next().unwrap();
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .font_family("Segoe UI Symbol")
                        .font_weight(FontWeight::BOLD)
                        .text_color(span_color(SpanKind::Direction))
                        .child(direction_glyph(&arrow.text)),
                );
            }
            SpanKind::Icon(icon) => {
                spans.next();
                let Some(image) = icons.inline(icon, line_height) else {
                    continue;
                };
                let image = image.mr(theme.px(2., scale));
                if let Some(span) = spans.peek_mut().filter(|span| !is_inline(span))
                    && let Some(end) = icon_word_end(&span.text)
                {
                    let mut word = StyledText::new(&span.text[..end]);
                    if let Some(style) = span_highlight(span.kind, muted) {
                        word = word.with_highlights([(0..end, style)]);
                    }
                    if end == span.text.len() {
                        spans.next();
                    } else {
                        span.text.replace_range(..end, "");
                    }
                    row = row.child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .max_w_full()
                            .child(image)
                            .child(div().min_w_0().child(word)),
                    );
                } else {
                    row = row.child(image);
                }
            }
            _ => {
                let run = std::iter::from_fn(|| spans.next_if(|span| !is_inline(span)));
                row = row.child(div().min_w_0().child(styled_run(run, muted)));
            }
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::{direction_glyph, icon_word_end};

    #[test]
    fn direction_glyph_preserves_all_eight_headings() {
        for (thin, bold) in [
            ("↑", "⬆"),
            ("↗", "⬈"),
            ("→", "➡"),
            ("↘", "⬊"),
            ("↓", "⬇"),
            ("↙", "⬋"),
            ("←", "⬅"),
            ("↖", "⬉"),
        ] {
            assert_eq!(direction_glyph(thin), bold);
        }
    }

    #[test]
    fn icon_word_ends_at_first_whitespace() {
        assert_eq!(icon_word_end("Go there"), Some(2));
        assert_eq!(icon_word_end("Go"), Some(2));
        assert_eq!(icon_word_end(" Go"), None);
        assert_eq!(icon_word_end(""), None);
    }

    #[test]
    fn long_icon_word_binds_only_its_first_character() {
        assert_eq!(icon_word_end("abcdefghijklmnop"), Some(1));
        assert_eq!(icon_word_end("abcdefghi next"), Some(1));
    }

    #[test]
    fn eight_character_icon_word_binds_in_full() {
        assert_eq!(icon_word_end("abcdefgh next"), Some(8));
        assert_eq!(icon_word_end("abcdefgh"), Some(8));
    }

    #[test]
    fn icon_word_counts_hangul_scalars_but_returns_byte_positions() {
        assert_eq!(icon_word_end("약품 상자"), Some("약품".len()));
        assert_eq!(
            icon_word_end("가나다라마바사아 다음"),
            Some("가나다라마바사아".len())
        );
        assert_eq!(icon_word_end("가나다라마바사아자"), Some("가".len()));
    }
}
