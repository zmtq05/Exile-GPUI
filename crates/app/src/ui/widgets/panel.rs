use gpui::{
    App, Bounds, ClickEvent, Div, FontWeight, Pixels, Rgba, SharedString, Stateful, Window, div,
    prelude::*,
};

use super::{
    super::{keep_all::keep_all, theme::*},
    interaction::is_left_click,
};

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
        .rounded(px(RADIUS, scale))
        .border(border_width(scale))
        .border_color(LINE_STRONG)
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .text_color(TEXT)
}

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
        .border_b(border_width(scale))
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
        .child(keep_all(text))
}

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
                .w_full()
                .pt(theme.px(4., scale))
                .text_size(theme.px(TEXT_SM, scale))
                .text_color(DIM_TEXT)
                .debug_selector(move || hint.into())
                .child(keep_all(hint)),
        )
}

pub(crate) fn section_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    let label = label.into();
    div()
        .debug_selector(|| format!("section-title:{label}"))
        .flex_shrink_0()
        .text_size(theme.px(TEXT_MD, scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(MUTED_TEXT)
        .child(label)
}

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
        .h(border_width(scale))
        .flex_shrink_0()
        .bg(LINE)
}

pub fn header_close(theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(22., scale))
        .pb(theme.px(1., scale))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.px(RADIUS, scale))
        .border(border_width(scale))
        .border_color(gpui::transparent_black())
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(12., scale))
        .text_color(DIM_TEXT)
        .cursor_pointer()
        .hover(|style| {
            style
                .border_color(LINE_STRONG)
                .bg(FILL_STRONG)
                .text_color(BONE)
        })
        .child(glyph::CLOSE)
}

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

pub(crate) fn panel_footer(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .px(theme.px(12., scale))
        .py(theme.px(6., scale))
        .border_t(border_width(scale))
        .border_color(LINE)
}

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

#[cfg(test)]
mod tests {
    use gpui::{Context, Modifiers, TestAppContext, Window};

    use super::*;

    struct CloseHarness;

    impl Render for CloseHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scale = window.scale_factor();
            let theme = cx.global::<Theme>();
            div().child(
                header_close(theme, scale)
                    .id("close-btn")
                    .debug_selector(|| "close-btn".into()),
            )
        }
    }

    #[test]
    fn header_close_hover_background_is_visible() {
        let mut app = TestAppContext::single();
        install_test_theme(&app, FONT_FAMILY, 14);
        let (_, cx) = app.add_window_view(|_, _| CloseHarness);
        cx.simulate_scale_factor_change(1.);
        cx.run_until_parked();

        let bounds = cx.debug_bounds("close-btn").expect("close-btn");
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_until_parked();

        let alpha = cx.update(|window, _| {
            let scaled = bounds.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.bounds == scaled)
                .map(|quad| quad.background.as_solid().map_or(0., |c| c.a))
                .fold(0f32, f32::max)
        });
        assert!(
            alpha > 0.,
            "header_close hover background alpha must be > 0, got {alpha}"
        );
    }
}
