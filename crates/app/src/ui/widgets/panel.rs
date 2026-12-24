use crate::session::NoticeLevel;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, FontWeight, MouseButton, MouseDownEvent,
    Pixels, Rgba, ScrollHandle, SharedString, Stateful, Window, div, prelude::*,
};

use super::{
    super::{keep_all::keep_all, theme::*},
    disabled::Disable,
    interaction::is_left_click,
    notice::{notice_icon, notice_look},
    scroll::{
        TRACK_WIDTH, scroll_area_bare, scroll_area_with, vertical_scrollbar,
        vertical_scrollbar_in_gutter,
    },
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
    header_bar(None, title.into(), BONE, sub, theme, scale)
}

fn header_bar(
    level: Option<NoticeLevel>,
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
        .children(level.map(|level| notice_icon(level, theme.px(FONT_SIZE, scale))))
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

fn header_close(theme: &Theme, scale: f32) -> Div {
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

type CloseCallback = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type MouseDownCallback = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// 오버레이 머리줄 오른쪽 끝 `×` 닫기 버튼의 식별자와 동작.
pub(crate) struct CloseAction {
    id: ElementId,
    selector: &'static str,
    on_close: CloseCallback,
    stop_mouse_down: bool,
    disabled: bool,
}

impl CloseAction {
    pub(crate) fn new(
        selector: &'static str,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: ElementId::from(selector),
            selector,
            on_close: Box::new(on_close),
            stop_mouse_down: false,
            disabled: false,
        }
    }

    /// 지금 닫을 수 없으면 흐리게 두고 누름을 받지 않는다.
    pub(crate) fn disabled(mut self, when: bool) -> Self {
        self.disabled = when;
        self
    }

    pub(crate) fn with_id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// 배경 드래그가 붙은 창에서 닫기 버튼 누름이 드래그로 번지지 않게 막는다.
    pub(crate) fn stop_mouse_down(mut self) -> Self {
        self.stop_mouse_down = true;
        self
    }
}

pub(crate) struct OverlayTitleBar {
    title: SharedString,
    level: Option<NoticeLevel>,
    title_color: Rgba,
    subtitle: Option<SharedString>,
    selector: Option<&'static str>,
    gap: Option<f32>,
    middle: Option<AnyElement>,
    trailing: Option<AnyElement>,
    action: CloseAction,
}

impl OverlayTitleBar {
    pub(crate) fn new(title: impl Into<SharedString>, action: CloseAction) -> Self {
        Self {
            title: title.into(),
            level: None,
            title_color: BONE,
            subtitle: None,
            selector: None,
            gap: None,
            middle: None,
            trailing: None,
            action,
        }
    }

    pub(crate) fn title_color(mut self, color: Rgba) -> Self {
        self.title_color = color;
        self
    }

    /// 제목이 알리는 말일 때 수준의 아이콘을 앞에 두고 제목을 그 색으로 쓴다.
    pub(crate) fn level(mut self, level: NoticeLevel) -> Self {
        self.level = Some(level);
        self.title_color = notice_look(level).text;
        self
    }

    pub(crate) fn subtitle(mut self, sub: impl Into<SharedString>) -> Self {
        self.subtitle = Some(sub.into());
        self
    }

    pub(crate) fn selector(mut self, selector: &'static str) -> Self {
        self.selector = Some(selector);
        self
    }

    pub(crate) fn gap(mut self, gap: f32) -> Self {
        self.gap = Some(gap);
        self
    }

    pub(crate) fn middle(mut self, element: impl IntoElement) -> Self {
        self.middle = Some(element.into_any_element());
        self
    }

    pub(crate) fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }
}

/// 제목줄이 있는 창은 닫기 동작 없이 만들 수 없다. 제목줄이 없는 창만 `NoTitleBar`를 쓴다.
pub(crate) enum OverlayClose {
    Closes(Box<OverlayTitleBar>),
    NoTitleBar,
}

impl From<OverlayTitleBar> for OverlayClose {
    fn from(bar: OverlayTitleBar) -> Self {
        Self::Closes(Box::new(bar))
    }
}

pub(crate) enum OverlayScrollbar {
    Overlay,
    InGutter,
    Bare,
}

pub(crate) struct OverlayScroll {
    content: Box<Stateful<Div>>,
    handle: ScrollHandle,
    prefix: &'static str,
    scrollbar: OverlayScrollbar,
    top: Option<Box<Div>>,
    bottom: Option<AnyElement>,
    padding: [f32; 4],
    extra_gutter: bool,
    gap: f32,
    on_scrollbar_mouse_down: Option<MouseDownCallback>,
}

impl OverlayScroll {
    pub(crate) fn new(
        content: Stateful<Div>,
        handle: &ScrollHandle,
        prefix: &'static str,
        scrollbar: OverlayScrollbar,
    ) -> Self {
        Self {
            content: Box::new(content),
            handle: handle.clone(),
            prefix,
            scrollbar,
            top: None,
            bottom: None,
            padding: [0., 0., 0., 0.],
            extra_gutter: false,
            gap: 0.,
            on_scrollbar_mouse_down: None,
        }
    }

    pub(crate) fn top(mut self, top: Div) -> Self {
        self.top = Some(Box::new(top));
        self
    }

    pub(crate) fn bottom(mut self, bottom: impl IntoElement) -> Self {
        self.bottom = Some(bottom.into_any_element());
        self
    }

    pub(crate) fn padding(mut self, px_x: f32, py_top: f32, py_bottom: f32) -> Self {
        self.padding = [px_x, px_x, py_top, py_bottom];
        self
    }

    pub(crate) fn extra_gutter(mut self) -> Self {
        self.extra_gutter = true;
        self
    }

    pub(crate) fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub(crate) fn on_scrollbar_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scrollbar_mouse_down = Some(Box::new(handler));
        self
    }
}

pub(crate) enum OverlayBody {
    Fixed(Div),
    Scroll(OverlayScroll),
}

pub(crate) struct OverlayFooter(Div);

impl OverlayFooter {
    pub(crate) fn row(theme: &Theme, scale: f32, build: impl FnOnce(Div) -> Div) -> Self {
        let base = div()
            .w_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .px(theme.px(12., scale))
            .py(theme.px(6., scale))
            .border_t(border_width(scale))
            .border_color(LINE);
        Self(build(base))
    }
}

fn build_close_button(action: CloseAction, theme: &Theme, scale: f32) -> impl IntoElement {
    let CloseAction {
        id,
        selector,
        on_close,
        stop_mouse_down,
        disabled,
    } = action;
    header_close(theme, scale)
        .id(id)
        .debug_selector(move || selector.into())
        .when(stop_mouse_down, |btn| {
            btn.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .on_click(move |event, window, cx| {
            if is_left_click(event) {
                on_close(event, window, cx);
            }
        })
        .disabled(disabled)
}

fn build_scroll_body(scroll: OverlayScroll, theme: &Theme, scale: f32) -> Div {
    let [pl, pr, pt, pb] = scroll.padding;
    let scrollbar = match scroll.scrollbar {
        OverlayScrollbar::Overlay => Some(vertical_scrollbar(&scroll.handle, scroll.prefix, scale)),
        OverlayScrollbar::InGutter => Some(vertical_scrollbar_in_gutter(
            &scroll.handle,
            scroll.prefix,
            scale,
        )),
        OverlayScrollbar::Bare => None,
    };
    let scrollbar = match (scrollbar, scroll.on_scrollbar_mouse_down) {
        (Some(bar), Some(handler)) => Some(bar.capture_any_mouse_down(handler)),
        (bar, _) => bar,
    };
    let area = match scrollbar {
        Some(bar) => scroll_area_with(*scroll.content, &scroll.handle, bar),
        None => scroll_area_bare(*scroll.content, &scroll.handle),
    }
    .flex_1();

    let mut wrapper = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .pl(theme.px(pl, scale))
        .pr(if scroll.extra_gutter {
            theme.px(pr, scale) + px(TRACK_WIDTH, scale)
        } else {
            theme.px(pr, scale)
        })
        .pt(theme.px(pt, scale))
        .pb(theme.px(pb, scale));
    if scroll.gap > 0. {
        wrapper = wrapper.gap(theme.px(scroll.gap, scale));
    }
    if let Some(top) = scroll.top {
        wrapper = wrapper.child((*top).flex_shrink_0());
    }
    wrapper = wrapper.child(area);
    if let Some(bottom) = scroll.bottom {
        wrapper = wrapper.child(div().flex_shrink_0().child(bottom));
    }
    wrapper
}

pub(crate) fn overlay_panel(
    close: impl Into<OverlayClose>,
    body: OverlayBody,
    footer: Option<OverlayFooter>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let header = match close.into() {
        OverlayClose::Closes(bar) => {
            let OverlayTitleBar {
                title,
                level,
                title_color,
                subtitle,
                selector,
                gap,
                middle,
                trailing,
                action,
            } = *bar;
            let selector = selector.unwrap_or("overlay-header");
            let mut bar = header_bar(level, title, title_color, subtitle, theme, scale)
                .h(theme.px(OVERLAY_HEADER_HEIGHT, scale))
                .debug_selector(move || selector.into());
            if let Some(gap) = gap {
                bar = bar.gap(theme.px(gap, scale));
            }
            if let Some(middle) = middle {
                bar = bar.child(middle);
            } else {
                bar = bar.child(div().flex_1());
            }
            if let Some(trailing) = trailing {
                bar = bar.child(trailing);
            }
            Some(bar.child(build_close_button(action, theme, scale)))
        }
        OverlayClose::NoTitleBar => None,
    };
    let body = match body {
        OverlayBody::Fixed(content) => content,
        OverlayBody::Scroll(scroll) => build_scroll_body(scroll, theme, scale),
    };
    let footer = footer.map(|OverlayFooter(content)| {
        content
            .flex_shrink_0()
            .border_t(border_width(scale))
            .border_color(LINE)
    });
    panel_frame(theme, scale)
        .gap_0()
        .overflow_hidden()
        .children(header)
        .child(body)
        .children(footer)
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
