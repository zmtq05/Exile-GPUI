//! 버튼, 탭, 칩, 목록 줄, 체크 칸, 키 모양.

use gpui::{Div, FontWeight, Rgba, SharedString, div, prelude::*};

use super::super::theme::*;

/// 공용 기호(`glyph`) 하나를 기호 글꼴로 그린다. 크기·색은 부르는 쪽이 정한다.
pub(crate) fn symbol(mark: &'static str) -> Div {
    div().flex_shrink_0().font_family(SYMBOL_FONT).child(mark)
}

// ── Selection: one look per kind of control ──
// 탭(창 안에서 보기 전환): 밑줄 — `ledger_tab`.
// 칩(목록을 거르는 필터, 값 고르기): 초록 테두리와 옅은 초록 바탕 — `filter_chip`, `segmented`.
// 목록 항목(세로 목록에서 지금 고른 줄): 왼쪽 막대와 옅은 바탕 — `rail_row`, `settings_choice`.
// 고른 글자는 셋 다 `selected_label`로 같게 쓰고, 초록 글자만으로 선택을 나타내지 않는다.

/// Label of the selected tab, chip or list row.
pub(crate) fn selected_label(el: Div) -> Div {
    el.text_color(BONE).font_weight(FontWeight::SEMIBOLD)
}

/// Left accent rail of the selected list row; its parent must be `relative`.
/// It covers the middle 60% of the row, so short and tall rows show the same proportion.
pub(crate) fn selection_rail(scale: f32) -> Div {
    div()
        .absolute()
        .left_0()
        .top(gpui::relative(0.2))
        .bottom(gpui::relative(0.2))
        .w(px(2., scale))
        .rounded_r(px(1., scale))
        .bg(ACCENT)
}

pub(crate) fn select_box(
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
        .rounded(theme.px(RADIUS, scale))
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
                .text_size(theme.px(TEXT_MD, scale))
                .text_color(TEXT)
                .child(label.into()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.px(TEXT_XS, scale))
                .text_color(DIM_TEXT)
                .child(if open { glyph::DROPUP } else { glyph::DROPDOWN }),
        )
}

pub(crate) fn diamond(active: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(theme.px(12., scale))
        .font_family(SYMBOL_FONT)
        .text_size(theme.px(TEXT_XS, scale))
        .line_height(theme.px(10., scale))
        .text_color(if active { ACCENT } else { DIM_TEXT })
        .child(if active { glyph::MARK } else { glyph::MARK_OFF })
}

pub(crate) fn ledger_tab(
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
        .rounded(theme.px(RADIUS, scale))
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .cursor_pointer()
        .child(label.into());
    if active {
        selected_label(tab.bg(FILL_STRONG))
            .border_b(px(2., scale))
            .border_color(ACCENT)
    } else {
        tab.text_color(DIM_TEXT)
            .hover(|style| style.bg(FILL).text_color(TEXT))
    }
}

pub(crate) fn rail_row(
    active: bool,
    group_name: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let rail = selection_rail(scale);
    let rail = if active {
        rail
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
        .rounded(theme.px(RADIUS, scale))
        .cursor_pointer()
        .child(rail);
    let row = if let Some(g) = group_name {
        row.group(g)
    } else {
        row
    };
    if active {
        selected_label(row.bg(FILL_STRONG))
    } else {
        row.text_color(BODY_TEXT)
            .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
    }
}

pub(crate) fn ledger_tag(
    label: impl Into<SharedString>,
    text_color: Rgba,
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
        .text_size(theme.px(TEXT_SM, scale))
        .line_height(theme.px(14., scale))
        .font_weight(FontWeight::BOLD)
        .text_color(text_color)
        .child(label)
}

/// Subtle filter chip (Opus Ledger: never blinding solid green; uses soft tint + bone text).
pub(crate) fn filter_chip(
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
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(if active { ACCENT_BORDER } else { LINE })
        .bg(if active { ACCENT_BG } else { FILL })
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .text_color(MUTED_TEXT)
        .when(active, selected_label)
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

/// 버튼 종류. 같은 뜻의 버튼은 어느 창에서나 같은 종류를 쓴다.
///
/// - 주 동작(`Primary`): 창이 하던 일을 끝내는 확정 한 가지(가져오기, 저장, 완료 확인).
///   창마다 많아야 하나이고, 정보만 보여 주는 창에는 두지 않는다.
/// - 보조(`Normal`): 그 밖의 평범한 동작(복사, 반영, 필터 해제, 링크 열기).
/// - 조용한 보조(`Quiet`): 아무것도 지우지 않는 취소·닫기·옮기기.
/// - 위험(`Danger` → `DangerConfirm`): 기록을 지우는 "초기화"는 빨간 글자로 두고, 한 번 더
///   눌러 확정하는 단계에서 빨간 테두리로 바꾼다. 기록을 지우지 않는 되돌리기에는 "초기화"라는
///   이름을 쓰지 않는다. 가이드 삭제와 진행 초기화는 두 번째 클릭 대신 0.5초 길게 눌러 확정한다.
/// - 오버레이 닫기: 머리줄 오른쪽 끝의 [`header_close`] 하나만 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Everyday action: gray outline.
    Normal,
    /// The one confirming action of a window: white fill.
    Primary,
    /// A toggle that is on right now: green border and tint.
    On,
    /// Cancel, close or move, nothing erased: text only.
    Quiet,
    /// Erasing records ("초기화"): red text only.
    Danger,
    /// Final confirmation of an irreversible action: red border and tint.
    DangerConfirm,
    /// A disabled boxed button.
    Disabled,
    /// A disabled `Quiet` or `Danger` button.
    Inert,
}

impl ButtonKind {
    /// The disabled look that matches this kind when `enabled` is false.
    pub fn enabled(self, enabled: bool) -> Self {
        match (enabled, self) {
            (true, kind) => kind,
            (false, Self::Quiet | Self::Danger | Self::Inert) => Self::Inert,
            (false, _) => Self::Disabled,
        }
    }

    pub fn interactive(self) -> bool {
        !matches!(self, Self::Disabled | Self::Inert)
    }

    pub(super) fn bold(self) -> bool {
        matches!(self, Self::Primary | Self::DangerConfirm)
    }

    pub(super) fn hover_text(self) -> Rgba {
        match self {
            Self::Primary => INK,
            Self::On => ACCENT_TEXT,
            Self::Normal
            | Self::Quiet
            | Self::Danger
            | Self::DangerConfirm
            | Self::Disabled
            | Self::Inert => BONE,
        }
    }

    /// Background, border, text and hover background.
    pub(super) fn colors(self, normal_bg: Rgba, disabled_bg: Rgba) -> (Rgba, Rgba, Rgba, Rgba) {
        let clear = Rgba { a: 0., ..BONE };
        match self {
            Self::Normal => (normal_bg, LINE_STRONG, TEXT, FILL_STRONG),
            Self::Primary => (BONE, BONE, INK, color(0xFFFFFF)),
            Self::On => (ACCENT_BG, ACCENT_BORDER, ACCENT_TEXT, ACCENT_BG),
            Self::Quiet => (clear, clear, MUTED_TEXT, FILL_STRONG),
            Self::Danger => (clear, clear, DANGER_TEXT, DANGER_BG),
            Self::DangerConfirm => (
                DANGER_BG,
                DANGER_BORDER,
                DANGER_TEXT,
                Rgba { a: 0.22, ..DANGER },
            ),
            Self::Disabled => (disabled_bg, LINE, DIM_TEXT, disabled_bg),
            Self::Inert => (clear, clear, DIM_TEXT, clear),
        }
    }
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let (bg, border, text, hover) = match kind {
        // 켜진 토글은 오버레이 위에 놓이므로 배경·호버 모두 설정한 불투명도를 따른다.
        ButtonKind::On => (
            theme.accent_fill(0.12),
            ACCENT_BORDER,
            ACCENT_TEXT,
            theme.accent_fill(0.22),
        ),
        ButtonKind::Normal
        | ButtonKind::Primary
        | ButtonKind::Quiet
        | ButtonKind::Danger
        | ButtonKind::DangerConfirm
        | ButtonKind::Disabled
        | ButtonKind::Inert => kind.colors(FILL, SETTINGS_DISABLED),
    };
    let el = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(12., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(bg)
        .text_color(text)
        .when(kind.bold(), |b| b.font_weight(FontWeight::BOLD))
        .child(label.into());
    el.when(kind.interactive(), |el| {
        el.cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(kind.hover_text()))
    })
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
            selected_label(row.bg(ACCENT_BG).border_color(ACCENT_BORDER))
        })
        .when(!selected, |row| {
            row.hover(|style| style.bg(FILL_STRONG).text_color(BONE))
        })
}

pub fn checkbox(checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(15., scale))
        .flex_shrink_0()
        .rounded(theme.px(RADIUS, scale))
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

pub fn keycap(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(22., scale))
        .min_w(theme.px(24., scale))
        .px(theme.px(6., scale))
        .rounded(theme.px(RADIUS, scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(px(BORDER_WIDTH, scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(TEXT_SM, scale))
        .line_height(theme.px(14., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(crate) fn keycap_sm(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(18., scale))
        .min_w(theme.px(20., scale))
        .px(theme.px(5., scale))
        .rounded(theme.px(RADIUS, scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(px(BORDER_WIDTH, scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(TEXT_XS, scale))
        .line_height(theme.px(12., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(crate) fn key_combo(label: &str, small: bool, theme: &Theme, scale: f32) -> Div {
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
                    .text_size(theme.px(if small { TEXT_XS } else { TEXT_SM }, scale))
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
