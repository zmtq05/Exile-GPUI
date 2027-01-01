use crate::session::NoticeLevel;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, FontWeight, MouseButton, Pixels, Rgba,
    ScrollHandle, SharedString, Stateful, Window, div, prelude::*,
};

use super::{
    super::{keep_all::keep_all, theme::*},
    disabled::Disable,
    interaction::Pressable,
    notice::{notice_icon, notice_look},
    overlay_text::{EmptyLabel, OverlayLine},
    scroll::{
        TRACK_WIDTH, scroll_area_bare, scroll_area_with, vertical_scrollbar,
        vertical_scrollbar_in_gutter,
    },
};

pub fn panel(theme: &Theme, scale: f32) -> Div {
    padded(panel_frame(theme, scale), theme, scale)
}

fn tooltip_wrap_width(
    text_width: Pixels,
    max_width: f32,
    theme: &Theme,
    scale: f32,
) -> Option<Pixels> {
    let width = theme.px(max_width, scale);
    (text_width > width - theme.px(PADDING * 2., scale)).then_some(width)
}

pub(crate) fn text_hint(
    panel: Div,
    text: &str,
    max_width: f32,
    theme: &Theme,
    window: &Window,
) -> Div {
    let scale = window.scale_factor();
    let text = keep_all(text);
    let mut style = window.text_style();
    style.font_family = theme.font_family.clone();
    let text_width = window
        .text_system()
        .shape_line(
            text.clone(),
            theme.px(TEXT_SUB, scale),
            &[style.to_run(text.len())],
            None,
        )
        .width;
    let panel = panel.child(text);
    match tooltip_wrap_width(text_width, max_width, theme, scale) {
        Some(width) => panel.w(width),
        None => panel.whitespace_nowrap(),
    }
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
        .rounded(theme.radius(Radius::Card, scale))
        .border(border_width(scale))
        .border_color(theme.colors.line_strong)
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .text_color(theme.colors.text)
}

pub(crate) const TITLE_INSET: f32 = 14.;

pub(crate) fn title_inset(row_inset: f32, theme: &Theme, scale: f32) -> Pixels {
    theme.px(TITLE_INSET - row_inset, scale)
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
        .gap(theme.px(6., scale))
        .h(theme.px(OVERLAY_HEADER_HEIGHT, scale))
        .pt(theme.px(4., scale))
        .pl(theme.px(TITLE_INSET, scale))
        .pr(theme.px(6., scale))
        .children(level.map(|level| notice_icon(level, theme.px(FONT_SIZE, scale), theme)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme.px(TEXT_HEAD, scale))
                .font_weight(FontWeight::BOLD)
                .text_color(title_color)
                .child(title),
        )
        .when_some(sub, |header, subtitle| {
            header.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text)
                    .child(subtitle),
            )
        })
}

pub(crate) fn empty_state(label: EmptyLabel, theme: &Theme, scale: f32) -> Div {
    empty_status(label.text(), theme, scale)
}

pub(crate) fn empty_status(text: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    let text = text.into();
    div()
        .flex_shrink_0()
        .py(theme.px(16., scale))
        .text_center()
        .text_color(theme.colors.muted_text)
        .child(keep_all(&text))
        .debug_selector(move || text.into())
}

pub(crate) fn empty_state_with_hint(
    label: EmptyLabel,
    hint: OverlayLine,
    theme: &Theme,
    scale: f32,
) -> Div {
    empty_state(label, theme, scale)
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .w_full()
                .pt(theme.px(4., scale))
                .text_size(theme.px(TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .debug_selector(move || hint.text().into())
                .child(keep_all(hint.text())),
        )
}

pub(crate) fn section_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    let label = label.into();
    div()
        .debug_selector(|| format!("section-title:{label}"))
        .flex_shrink_0()
        .text_size(theme.px(TEXT_SUB, scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.colors.muted_text)
        .child(label)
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
                .text_size(theme.px(TEXT_HEAD, scale))
                .line_height(theme.px(26., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(match tone {
                    StatTone::Normal => theme.colors.muted_text,
                    StatTone::Highlight => theme.colors.text,
                    StatTone::Met => theme.colors.positive_text,
                    StatTone::Below => theme.colors.warning_text,
                })
                .child(value.into()),
        )
        .when_some(unit, |row, u| {
            row.child(
                div()
                    .pt(theme.px(2., scale))
                    .ml(theme.px(1., scale))
                    .text_size(theme.px(TEXT_SUB, scale))
                    .line_height(theme.px(14., scale))
                    .text_color(theme.colors.muted_text)
                    .child(u.to_string()),
            )
        })
}

pub(crate) fn divider(theme: &Theme, scale: f32) -> Div {
    div()
        .w_full()
        .h(border_width(scale))
        .flex_shrink_0()
        .bg(theme.colors.line)
}

fn header_close(theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(22., scale))
        .pb(theme.px(1., scale))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.radius(Radius::Key, scale))
        .border(border_width(scale))
        .border_color(gpui::transparent_black())
        .text_size(theme.px(TEXT_SUB, scale))
        .line_height(theme.px(12., scale))
        .text_color(theme.colors.muted_text)
        .cursor_pointer()
        .hover(|style| {
            style
                .border_color(theme.colors.line_strong)
                .bg(theme.colors.fill_strong)
                .text_color(theme.colors.text)
        })
        .child(super::icon(super::Icon::Close, theme.px(14., scale)))
}

type CloseCallback = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 오버레이 머리줄 오른쪽 끝 `×` 닫기 버튼의 식별자와 동작.
pub(crate) struct CloseAction {
    id: ElementId,
    selector: &'static str,
    on_close: CloseCallback,
    stop_mouse_down: bool,
    disabled: bool,
    hover_group: Option<&'static str>,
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
            hover_group: None,
        }
    }

    pub(crate) fn subdued_until_hover(mut self, group: &'static str) -> Self {
        self.hover_group = Some(group);
        self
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
    title_color: Option<Rgba>,
    subtitle: Option<SharedString>,
    selector: Option<&'static str>,
    gap: Option<f32>,
    middle: Option<AnyElement>,
    trailing: Option<AnyElement>,
    drag: Option<Box<dyn FnOnce(Div) -> Div>>,
    action: CloseAction,
}

impl OverlayTitleBar {
    pub(crate) fn new(title: impl Into<SharedString>, action: CloseAction) -> Self {
        Self {
            title: title.into(),
            level: None,
            title_color: None,
            subtitle: None,
            selector: None,
            gap: None,
            middle: None,
            trailing: None,
            drag: None,
            action,
        }
    }

    pub(crate) fn draggable(
        mut self,
        enabled: bool,
        bind: impl FnOnce(Div) -> Div + 'static,
    ) -> Self {
        if !enabled {
            return self;
        }
        self.action = self.action.stop_mouse_down();
        self.drag = Some(Box::new(move |bar| bind(bar.cursor_grab())));
        self
    }

    pub(crate) fn title_color(mut self, color: Rgba) -> Self {
        self.title_color = Some(color);
        self
    }

    /// 제목이 알리는 말일 때 수준의 아이콘을 앞에 두고 제목을 그 색으로 쓴다.
    pub(crate) fn level(mut self, level: NoticeLevel) -> Self {
        self.level = Some(level);
        self.title_color = None;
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

    pub(crate) fn align_to_title(self, row_inset: f32, top: f32, bottom: f32) -> Self {
        self.frame_padding(TITLE_INSET - row_inset, top, bottom)
    }

    pub(crate) fn frame_padding(mut self, x: f32, top: f32, bottom: f32) -> Self {
        self.padding = [x, x, top, bottom];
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
}

pub(crate) enum OverlayBody {
    Fixed(Div),
    Scroll(OverlayScroll),
}

pub(crate) struct OverlayFooter(Div);

impl OverlayFooter {
    pub(crate) fn with_body(self, body: Div) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(body)
            .child(self.0)
    }

    pub(crate) fn row(theme: &Theme, scale: f32, build: impl FnOnce(Div) -> Div) -> Self {
        let base = div()
            .w_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .px(theme.px(TITLE_INSET, scale))
            .py(theme.px(6., scale))
            .border_t(border_width(scale))
            .border_color(theme.colors.line);
        Self(build(base))
    }
}

pub(crate) fn close_button(action: CloseAction, theme: &Theme, scale: f32) -> impl IntoElement {
    let CloseAction {
        id,
        selector,
        on_close,
        stop_mouse_down,
        disabled,
        hover_group,
    } = action;
    header_close(theme, scale)
        .when_some(hover_group, |button, group| {
            button
                .opacity(0.35)
                .group_hover(group, |style| style.opacity(1.))
        })
        .debug_selector(move || selector.into())
        .pressable(id, true, on_close)
        .when(stop_mouse_down, |btn| {
            btn.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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

pub(crate) fn titled_panel_height(font_size: u8, padding_y: f32) -> u32 {
    2 * BORDER_WIDTH as u32
        + whole_px(OVERLAY_HEADER_HEIGHT, font_size)
        + 2 * whole_px(padding_y, font_size)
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
                drag,
                action,
            } = *bar;
            let selector = selector.unwrap_or("overlay-header");
            let title_color = title_color.unwrap_or_else(|| {
                level.map_or(theme.colors.text, |level| notice_look(level, theme).text)
            });
            let mut bar = header_bar(level, title, title_color, subtitle, theme, scale)
                .debug_selector(move || selector.into());
            if let Some(drag) = drag {
                bar = drag(bar);
            }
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
            Some(bar.child(close_button(action, theme, scale)))
        }
        OverlayClose::NoTitleBar => None,
    };
    let body = match body {
        OverlayBody::Fixed(content) => content,
        OverlayBody::Scroll(scroll) => build_scroll_body(scroll, theme, scale),
    };
    let footer = footer.map(|OverlayFooter(content)| content);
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

    #[test]
    fn tooltip_wraps_only_when_text_exceeds_the_padded_width() {
        let theme = Theme::new(FONT_FAMILY.into(), &Default::default());
        for (max_width, scale) in [(280., 1.), (320., 1.5)] {
            let width = theme.px(max_width, scale);
            let limit = width - theme.px(PADDING * 2., scale);
            let wrap = |text_width| tooltip_wrap_width(text_width, max_width, &theme, scale);
            assert_eq!(wrap(limit - gpui::px(0.5)), None);
            assert_eq!(wrap(limit), None);
            assert_eq!(wrap(limit + gpui::px(0.5)), Some(width));
        }
    }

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
        let (_, mut cx) = app.add_window_view(|_, _| CloseHarness);
        cx.simulate_scale_factor_change(1.);
        cx.run_until_parked_with_frame();

        let bounds = cx.debug_bounds("close-btn").expect("close-btn");
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();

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
