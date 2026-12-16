//! 오버레이와 창의 껍데기: 테두리, 머리줄, 빈 상태, 구역 제목, 구분선, 큰 수치.

use gpui::{
    App, Bounds, ClickEvent, Div, FontWeight, Pixels, Rgba, SharedString, Stateful, Window, div,
    prelude::*,
};

use super::{super::theme::*, interaction::is_left_click};

pub fn panel(theme: &Theme, scale: f32) -> Div {
    padded(panel_frame(theme, scale), theme, scale)
}

pub(crate) fn padded(content: Div, theme: &Theme, scale: f32) -> Div {
    content
        .px(theme.px(PADDING, scale))
        .py(theme.px(PANEL_PADDING_Y, scale))
}

pub(crate) fn panel_frame(theme: &Theme, scale: f32) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(theme.px(6., scale))
        .bg(theme.background())
        .rounded(px(PANEL_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(LINE_STRONG)
        .font(theme.font())
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .text_color(TEXT)
}

/// Panel header bar (title, optional subtitle, then the caller's controls) separated by a 1px hairline rule.
pub(crate) fn ledger_header_sub(
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    header_bar(title.into(), BONE, sub, theme, scale)
}

fn header_bar(
    title: SharedString,
    title_color: Rgba,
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
                .min_w_0()
                .truncate()
                .text_size(theme.px(FONT_SIZE, scale))
                .text_color(title_color)
                .child(title),
        )
        .when_some(sub, |header, subtitle| {
            header.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(TEXT_SM, scale))
                    .text_color(DIM_TEXT)
                    .child(subtitle),
            )
        })
}

pub(crate) fn overlay_header(
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    ledger_header_sub(title, sub, theme, scale).h(theme.px(OVERLAY_HEADER_HEIGHT, scale))
}

/// `overlay_header` whose title keeps its own color, e.g. a gem name in its attribute color.
pub(crate) fn overlay_header_tinted(
    title: impl Into<SharedString>,
    title_color: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    header_bar(title.into(), title_color, None, theme, scale)
        .h(theme.px(OVERLAY_HEADER_HEIGHT, scale))
}

pub(crate) fn empty_state(text: &'static str, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .py(theme.px(16., scale))
        .text_center()
        .text_color(MUTED_TEXT)
        .debug_selector(move || text.into())
        .child(text)
}

/// Empty state with a second line that tells the user how to fill it.
pub(crate) fn empty_state_with_hint(
    text: &'static str,
    hint: &'static str,
    theme: &Theme,
    scale: f32,
) -> Div {
    empty_state(text, theme, scale)
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .pt(theme.px(4., scale))
                .text_size(theme.px(TEXT_SM, scale))
                .text_color(DIM_TEXT)
                .debug_selector(move || hint.into())
                .child(hint),
        )
}

/// 창 안의 작은 구역 제목("화면과 오버레이", "보유 재고", "최근 기록 2/2").
/// 모든 창이 이 모양 하나만 쓴다. 상태를 알릴 때만 글자색을 바꾼다.
pub(crate) fn section_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .text_size(theme.px(TEXT_MD, scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(MUTED_TEXT)
        .child(label.into())
}

/// 위아래 여백을 둔 구역 제목 줄.
pub(crate) fn section_rule(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .mt(theme.px(10., scale))
        .mb(theme.px(6., scale))
        .child(section_title(label, theme, scale))
        .child(div().flex_1())
}

pub(crate) enum StatTone {
    Normal,
    Highlight,
    Met,
    Below,
}

pub(crate) fn stat_value(
    value: impl Into<SharedString>,
    unit: Option<&str>,
    tone: StatTone,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_start()
        .child(
            div()
                .text_size(theme.px(STAT_VALUE_SIZE, scale))
                .line_height(theme.px(26., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(match tone {
                    StatTone::Normal => BODY_TEXT,
                    StatTone::Highlight => BONE,
                    StatTone::Met => POSITIVE_TEXT,
                    StatTone::Below => WARNING_TEXT,
                })
                .child(value.into()),
        )
        .when_some(unit, |row, u| {
            row.child(
                div()
                    .pt(theme.px(2., scale))
                    .ml(theme.px(1., scale))
                    .text_size(theme.px(TEXT_MD, scale))
                    .line_height(theme.px(14., scale))
                    .text_color(DIM_TEXT)
                    .child(SharedString::from(u.to_string())),
            )
        })
}

pub(crate) fn divider(scale: f32) -> Div {
    div()
        .w_full()
        .h(px(BORDER_WIDTH, scale))
        .flex_shrink_0()
        .bg(LINE)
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
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(gpui::transparent_black())
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(12., scale))
        .text_color(DIM_TEXT)
        .cursor_pointer()
        .hover(|style| style.border_color(LINE_STRONG).bg(FILL).text_color(BONE))
        .child(glyph::CLOSE)
}

/// 머리줄, 본문, 선택적 푸터를 쌓은 오버레이 창 껍데기. 창 크기와 본문 여백은 부르는 쪽이 정한다.
pub(crate) fn overlay_panel(
    header: impl IntoElement,
    body: impl IntoElement,
    footer: Option<Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    panel_frame(theme, scale)
        .gap_0()
        .overflow_hidden()
        .child(header)
        .child(body)
        .children(footer)
}

/// 위쪽에 줄을 그은 오버레이 아래 칸.
pub(crate) fn panel_footer(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .px(theme.px(12., scale))
        .py(theme.px(6., scale))
        .border_t(px(BORDER_WIDTH, scale))
        .border_color(LINE)
}

/// 왼쪽 클릭만 받는 [`header_close`]. `id`는 테스트 선택자로도 쓴다.
pub(crate) fn close_button(
    id: &'static str,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    header_close(theme, scale)
        .id(id)
        .debug_selector(move || id.into())
        .on_click(move |event, window, cx| {
            if is_left_click(event) {
                on_close(event, window, cx);
            }
        })
}

/// 창을 채우는 투명한 칸 위쪽에 `panel`을 놓고, 그릴 때마다 패널이 차지한 자리를 알린다.
/// 내용 높이에 맞춰 OS 창 크기를 정하는 오버레이가 쓴다.
pub(crate) fn measured_viewport(
    panel: impl IntoElement,
    on_measure: impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_children_prepainted(move |bounds, window, cx| {
            if let Some(panel) = bounds.first() {
                on_measure(*panel, window, cx);
            }
        })
        .child(panel)
}
