use std::fmt::Display;

use gpui::{
    Context, Div, ElementId, Pixels, Rgba, SharedString, Stateful, Window, div, prelude::*,
};

use super::{
    super::{keep_all::keep_all, theme::*},
    icons::{Icon, icon},
};
use crate::{download::UpdateText, session::NoticeLevel};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NoticeLook {
    pub(crate) settings_border: Rgba,
    pub(crate) icon: Rgba,
    pub(crate) text: Rgba,
    pub(crate) bg: Rgba,
    pub(crate) border: Rgba,
}

pub(crate) fn notice_look(level: NoticeLevel, theme: &Theme) -> NoticeLook {
    match level {
        NoticeLevel::Success => NoticeLook {
            settings_border: theme.colors.positive,
            icon: theme.colors.overlay_foreground(theme.colors.positive),
            text: theme.colors.positive_text,
            bg: Rgba {
                a: 0.12,
                ..theme.colors.positive
            },
            border: Rgba {
                a: 0.34,
                ..theme.colors.positive
            },
        },
        NoticeLevel::Info => NoticeLook {
            settings_border: theme.colors.line_strong,
            icon: theme.colors.overlay_foreground(theme.colors.info),
            text: theme.colors.info_text,
            bg: Rgba {
                a: 0.11,
                ..theme.colors.info
            },
            border: Rgba {
                a: 0.30,
                ..theme.colors.info
            },
        },
        NoticeLevel::Warning => NoticeLook {
            settings_border: theme.colors.warning,
            icon: theme.colors.overlay_foreground(theme.colors.warning),
            text: theme.colors.warning_text,
            bg: theme.colors.warning_bg,
            border: theme.colors.warning_border,
        },
        NoticeLevel::Error => NoticeLook {
            settings_border: theme.colors.danger,
            icon: theme.colors.overlay_foreground(theme.colors.danger),
            text: theme.colors.danger_text,
            bg: theme.colors.danger_bg,
            border: theme.colors.danger_border,
        },
    }
}

fn notice_icon_selector(level: NoticeLevel) -> &'static str {
    match level {
        NoticeLevel::Success => "notice-icon:success",
        NoticeLevel::Info => "notice-icon:info",
        NoticeLevel::Warning => "notice-icon:warning",
        NoticeLevel::Error => "notice-icon:error",
    }
}

pub(crate) fn notice_icon(level: NoticeLevel, size: Pixels, theme: &Theme) -> Div {
    let color = notice_look(level, theme).icon;
    let selector = notice_icon_selector(level);
    let shape = match level {
        NoticeLevel::Success => Icon::Check,
        NoticeLevel::Info => Icon::Info,
        NoticeLevel::Warning => Icon::Alert,
        NoticeLevel::Error => Icon::Error,
    };
    icon(shape, size)
        .text_color(color)
        .debug_selector(move || selector.into())
}

fn notice_icon_slot(
    level: NoticeLevel,
    icon_size: Pixels,
    slot_height: Pixels,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(slot_height)
        .child(notice_icon(level, icon_size, theme))
}

/// 창을 열 때부터 있거나 쓸 수 없는 줄의 자리에 놓는 경고. 뒤늦게 뜨는 말은 [`footer_line`]에 둔다.
pub(crate) fn warning_banner(text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
    let look = notice_look(NoticeLevel::Warning, theme);
    div()
        .flex()
        .items_start()
        .gap(theme.px(6., scale))
        .flex_shrink_0()
        .px(theme.px(8., scale))
        .py(theme.px(4., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .border(border_width(scale))
        .border_color(look.border)
        .bg(look.bg)
        .text_size(theme.px(TEXT_SUB, scale))
        .text_color(theme.fg_on(theme.over_white().blend(look.bg), look.text))
        .child(notice_icon_slot(
            NoticeLevel::Warning,
            theme.px(TEXT_SUB, scale),
            theme.px(16., scale),
            theme,
        ))
        .child(div().flex_1().min_w_0().child(keep_all(text.as_ref())))
}

/// 창을 연 뒤에 오버레이가 알리는 말.
pub(crate) struct OverlayMessage {
    pub(crate) level: NoticeLevel,
    pub(crate) text: SharedString,
}

/// 바닥줄의 남는 자리. `message`가 있으면 `hint` 대신 한 줄로 보이고 전체 글은 툴팁으로 띄운다.
///
/// 오버레이의 메시지는 여기에만 보인다. 본문에 끼우면 아래 줄이 밀린다(R7). 단추가 없는 바닥줄도
/// 단추가 있을 때와 높이가 같다.
pub(crate) fn footer_line(
    message: Option<OverlayMessage>,
    hint: impl IntoElement,
    theme: &Theme,
    scale: f32,
) -> Div {
    let Some(message) = message else {
        return footer_slot(theme, scale).child(hint);
    };
    let text = div().truncate().child(super::single_line(&message.text));
    footer_message(message, text, theme, scale)
}

fn footer_slot(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_1()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .min_h(theme.px(BUTTON_HEIGHT, scale))
}

pub(crate) fn footer_message(
    OverlayMessage { level, text }: OverlayMessage,
    body: Div,
    theme: &Theme,
    scale: f32,
) -> Div {
    let content = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(theme.px(6., scale))
        .child(notice_icon(level, theme.px(TEXT_SUB, scale), theme))
        .child(
            body.min_w_0()
                .debug_selector(|| "overlay-message-text".into()),
        );
    footer_slot(theme, scale).child(
        field_message(
            "overlay-message",
            level,
            text.clone(),
            content,
            theme,
            scale,
        )
        .role(gpui::Role::Label)
        .aria_label(text)
        .justify_start()
        .debug_selector(|| "overlay-message".into()),
    )
}

pub(crate) fn level_label(level: impl Display, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .text_size(theme.px(TEXT_SUB, scale))
        .text_color(theme.colors.muted_text)
        .child(format!("Lv.{level}"))
}

pub(crate) fn settings_notice(
    level: NoticeLevel,
    text: impl AsRef<str>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_notice_body(level, keep_all(text.as_ref()), theme, scale)
}

pub(crate) fn settings_notice_body(
    level: NoticeLevel,
    body: impl IntoElement,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = notice_look(level, theme);
    div()
        .flex()
        .items_start()
        .gap(theme.px(8., scale))
        .flex_shrink_0()
        .min_w_0()
        .px(theme.px(10., scale))
        .py(theme.px(6., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .border(border_width(scale))
        .border_color(look.border)
        .bg(look.bg)
        .text_color(look.text)
        .child(notice_icon_slot(
            level,
            theme.px(14., scale),
            theme.px(19., scale),
            theme,
        ))
        .child(div().flex_1().min_w_0().child(body))
}

#[derive(gpui::IntoElement)]
struct FieldMessageTooltipTarget {
    full: SharedString,
}

impl RenderOnce for FieldMessageTooltipTarget {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        // GPUI는 포인터를 옮길 때까지 열린 툴팁을 재사용한다. 같은 칸의 본문과 함께 갱신한다.
        let tooltip = window.use_state(cx, |_, _| FieldMessageTooltip(self.full.clone()));
        tooltip.update(cx, |tip, _| tip.0 = self.full);
        div()
            .id("field-message-tooltip-target")
            .absolute()
            .inset_0()
            .tooltip(move |_, _| tooltip.clone().into())
    }
}

struct FieldMessageTooltip(SharedString);

impl gpui::Render for FieldMessageTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let text = keep_all(self.0.as_ref());
        let mut style = window.text_style();
        style.font_family = theme.font_family.clone();
        let text_width = window
            .text_system()
            .shape_line(
                text.clone(),
                theme.px(FONT_SIZE, scale),
                &[style.to_run(text.len())],
                None,
            )
            .width;
        let max_width = theme.px(280., scale);
        // 툴팁은 루트 뷰 바깥 레이어에서 그려지므로 글꼴과 줄바꿈 폭을 직접 지정한다.
        let wraps = text_width > max_width - theme.px(PADDING * 2., scale);
        super::panel(theme, scale)
            .font(theme.font())
            .debug_selector({
                let full = self.0.clone();
                move || format!("settings-field-message-tooltip:{full}")
            })
            .bg(theme.colors.settings_chrome)
            .border_color(theme.colors.line_strong)
            .map(|panel| {
                if wraps {
                    panel.w(max_width)
                } else {
                    panel.whitespace_nowrap()
                }
            })
            .child(text)
    }
}

/// 칸 옆 빈 자리에 한 줄로 잘라 보여 주고, 전체 문구는 툴팁으로 띄우는 공용 필드 메시지.
pub(crate) fn settings_field_message(
    id: impl Into<ElementId>,
    level: NoticeLevel,
    text: impl Into<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let text = text.into();
    let line = super::single_line(text.as_ref());
    field_message(
        id,
        level,
        text,
        div().min_w_0().truncate().child(line),
        theme,
        scale,
    )
}

pub(crate) fn download_line(
    id: &'static str,
    received: &str,
    total: &str,
    theme: &Theme,
    scale: f32,
) -> Div {
    let digits = total.find('.').unwrap_or(total.len());
    div()
        .flex()
        .items_center()
        .whitespace_nowrap()
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("{id}-download-label"))
                .child(crate::copy::notice::DOWNLOADING),
        )
        .child(
            super::decimal_slot(digits, div().justify_end().child(received.to_owned()))
                .ml(theme.px(4., scale)),
        )
        .child(
            div()
                .flex_shrink_0()
                .debug_selector(move || format!("{id}-download-total"))
                .child(format!("/{total} MB")),
        )
}

pub(crate) fn settings_update_message(
    id: &'static str,
    status: &UpdateText,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let field_id = SharedString::from(format!("{id}-status"));
    match status {
        UpdateText::Message(text) => {
            settings_field_message(field_id, NoticeLevel::Info, text.clone(), theme, scale)
        }
        UpdateText::Download { received, total } => {
            let full = SharedString::from(status.to_string());
            field_message(
                field_id,
                NoticeLevel::Info,
                full.clone(),
                download_line(id, received, total, theme, scale),
                theme,
                scale,
            )
            .role(gpui::Role::Label)
            .aria_label(full)
        }
    }
}

/// 좁은 줄에서는 설명을 먼저 줄이고 단축키는 한 줄에 둔다.
pub(crate) fn settings_key_field_message(
    id: impl Into<ElementId>,
    full: SharedString,
    caption: &'static str,
    key: &str,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let content = div()
        .flex()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .gap(theme.px(4., scale))
        .child(super::key_combo(key, theme, scale))
        .child(div().min_w_0().truncate().child(caption));
    field_message(id, NoticeLevel::Info, full.clone(), content, theme, scale)
        .role(gpui::Role::Label)
        .aria_label(full)
}

/// 겹친 단축키의 이름을 따로 돋보이게 하는 필드 메시지. `name` 뒤에 `rest`가 이어진다.
pub(crate) fn settings_named_field_message(
    id: impl Into<ElementId>,
    level: NoticeLevel,
    name: &str,
    rest: &str,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let content = div()
        .flex()
        .items_center()
        .min_w_0()
        .gap(theme.px(2., scale))
        .child(
            div()
                .min_w_0()
                .truncate()
                .px(theme.px(6., scale))
                .rounded(theme.radius(Radius::Key, scale))
                .bg(theme.colors.settings_control)
                .text_color(theme.colors.text)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(name.to_owned()),
        )
        // 좁으면 이름보다 뒷말을 먼저 줄인다.
        .child(
            div()
                .min_w_0()
                .flex_shrink(1000.)
                .truncate()
                .child(rest.to_owned()),
        );
    field_message(
        id,
        level,
        format!("{name}{rest}").into(),
        content,
        theme,
        scale,
    )
}

fn field_message(
    id: impl Into<ElementId>,
    level: NoticeLevel,
    full: SharedString,
    content: Div,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let look = notice_look(level, theme);
    div()
        .id(id.into())
        .relative()
        .flex()
        .items_center()
        .justify_end()
        .flex_1()
        .min_w_0()
        .text_size(theme.px(TEXT_SUB, scale))
        .line_height(theme.px(16., scale))
        .text_color(look.text)
        .child(content)
        .child(FieldMessageTooltipTarget { full })
}

#[cfg(test)]
mod tests {
    use gpui::{Context, TestAppContext, Window};

    use super::*;

    struct BannerHarness {
        level: NoticeLevel,
        banner: bool,
    }

    impl Render for BannerHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scale = window.scale_factor();
            let theme = cx.global::<Theme>();
            if self.banner {
                warning_banner("경고", theme, scale).debug_selector(|| "banner-root".into())
            } else {
                settings_notice(self.level, "안내", theme, scale)
                    .debug_selector(|| "notice-root".into())
            }
        }
    }

    #[test]
    fn settings_notice_and_warning_banner_use_shared_level_look_and_icon() {
        let colors = Palette::of(Default::default());
        for (banner, level, root, icon, expected_bg, expected_border) in [
            (
                true,
                NoticeLevel::Warning,
                "banner-root",
                "notice-icon:warning",
                colors.warning_bg,
                colors.warning_border,
            ),
            (
                false,
                NoticeLevel::Warning,
                "notice-root",
                "notice-icon:warning",
                colors.warning_bg,
                colors.warning_border,
            ),
            (
                false,
                NoticeLevel::Error,
                "notice-root",
                "notice-icon:error",
                colors.danger_bg,
                colors.danger_border,
            ),
        ] {
            let mut app = TestAppContext::single();
            install_test_theme(&app, FONT_FAMILY, 14);
            let (_, mut cx) = app.add_window_view(|_, _| BannerHarness { level, banner });
            cx.simulate_scale_factor_change(1.);
            cx.run_until_parked_with_frame();

            let icon_bounds = cx.debug_bounds(icon).expect(icon);
            assert!(
                icon_bounds.size.width > gpui::px(0.) && icon_bounds.size.height > gpui::px(0.)
            );

            let root_bounds = cx.debug_bounds(root).expect(root);
            let (bg, border) = cx.update(|window, _| {
                let bounds = root_bounds.scale(window.scale_factor());
                let quads: Vec<_> = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| quad.bounds == bounds)
                    .collect();
                let bg = quads
                    .iter()
                    .find(|quad| quad.border_color.a == 0.)
                    .map(|quad| quad.background);
                let border = quads
                    .iter()
                    .find(|quad| quad.border_color.a > 0.)
                    .map(|quad| {
                        let widths = quad.border_widths;
                        assert_eq!(
                            [widths.top.0, widths.right.0, widths.bottom.0, widths.left.0],
                            [1.; 4]
                        );
                        quad.border_color
                    });
                (bg, border)
            });
            assert_eq!(bg, Some(gpui::Background::from(expected_bg)));
            assert_eq!(border, Some(gpui::Hsla::from(expected_border)));
        }
    }

    struct ShortMessage {
        align_start: bool,
    }

    impl Render for ShortMessage {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scale = window.scale_factor();
            let theme = cx.global::<Theme>();
            let content = div()
                .w(theme.px(60., scale))
                .debug_selector(|| "content".into())
                .child("오류");
            let message = field_message(
                "field",
                NoticeLevel::Error,
                "오류".into(),
                content,
                theme,
                scale,
            )
            .when(self.align_start, |field| field.justify_start())
            .debug_selector(|| "field".into());
            div().flex().w(theme.px(300., scale)).child(message)
        }
    }

    #[test]
    fn field_message_respects_start_alignment_and_defaults_to_end() {
        for align_start in [true, false] {
            let mut app = TestAppContext::single();
            install_test_theme(&app, FONT_FAMILY, 14);
            let (_, mut cx) = app.add_window_view(|_, _| ShortMessage { align_start });
            cx.run_until_parked_with_frame();

            let field = cx.debug_bounds("field").unwrap();
            let content = cx.debug_bounds("content").unwrap();
            assert!(content.size.width < field.size.width);
            if align_start {
                assert_eq!(content.left(), field.left());
            } else {
                assert_eq!(content.right(), field.right());
            }
        }
    }

    struct LongMessage;

    impl Render for LongMessage {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scale = window.scale_factor();
            let theme = cx.global::<Theme>();
            div().w(theme.px(100., scale)).flex().items_start().child(
                settings_field_message("long", NoticeLevel::Error, LONG, theme, scale)
                    .debug_selector(|| "long".into()),
            )
        }
    }

    const LONG: &str = "한 줄에 다 들어가지 않는 긴 오류 문구입니다. 끝까지 읽어야 합니다";

    #[test]
    fn field_message_cuts_a_long_text_to_one_line_and_its_tooltip_has_all_of_it() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default()));
        });
        let (_, mut cx) = app.add_window_view(|_, _| LongMessage);
        cx.run_until_parked_with_frame();
        let message = cx.debug_bounds("long").unwrap();
        assert!(message.size.height <= gpui::px(20.), "{message:?}");
        assert!(message.size.width <= gpui::px(101.), "{message:?}");
        cx.simulate_mouse_move(message.center(), None, gpui::Modifiers::default());
        cx.run_frame();
        cx.advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked_with_frame();
        let full: &'static str = format!("settings-field-message-tooltip:{LONG}").leak();
        assert!(cx.debug_bounds(full).is_some());
    }
}
