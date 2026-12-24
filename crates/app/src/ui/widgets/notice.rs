use std::fmt::Display;

use gpui::{
    Bounds, Context, Div, ElementId, PathBuilder, Pixels, Point, Rgba, SharedString, Stateful,
    Window, canvas, div, point, prelude::*,
};

use super::super::{keep_all::keep_all, theme::*};
use crate::session::NoticeLevel;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NoticeLook {
    pub(crate) rail: Rgba,
    pub(crate) icon: Rgba,
    pub(crate) text: Rgba,
    pub(crate) bg: Rgba,
    pub(crate) border: Rgba,
}

pub(crate) fn notice_look(level: NoticeLevel) -> NoticeLook {
    match level {
        NoticeLevel::Success => NoticeLook {
            rail: POSITIVE,
            icon: POSITIVE,
            text: POSITIVE_TEXT,
            bg: Rgba {
                a: 0.12,
                ..POSITIVE
            },
            border: Rgba {
                a: 0.34,
                ..POSITIVE
            },
        },
        NoticeLevel::Info => NoticeLook {
            rail: LINE_STRONG,
            icon: INFO,
            text: INFO_TEXT,
            bg: Rgba { a: 0.11, ..INFO },
            border: Rgba { a: 0.30, ..INFO },
        },
        NoticeLevel::Warning => NoticeLook {
            rail: WARNING,
            icon: WARNING,
            text: WARNING_TEXT,
            bg: WARNING_BG,
            border: WARNING_BORDER,
        },
        NoticeLevel::Error => NoticeLook {
            rail: DANGER,
            icon: DANGER,
            text: DANGER_TEXT,
            bg: DANGER_BG,
            border: DANGER_BORDER,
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

fn paint_notice_icon(level: NoticeLevel, bounds: Bounds<Pixels>, color: Rgba, window: &mut Window) {
    let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
    if side <= 0. {
        return;
    }
    let u = side / 16.;
    let ox = f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - side) * 0.5;
    let oy = f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - side) * 0.5;
    let p = |x: f32, y: f32| -> Point<Pixels> { point(gpui::px(ox + x * u), gpui::px(oy + y * u)) };
    let line = |path: &mut PathBuilder, a: (f32, f32), b: (f32, f32)| {
        path.move_to(p(a.0, a.1));
        path.line_to(p(b.0, b.1));
    };
    let poly = |path: &mut PathBuilder, pts: &[(f32, f32)], closed: bool| {
        if let Some((&(x0, y0), rest)) = pts.split_first() {
            path.move_to(p(x0, y0));
            for &(x, y) in rest {
                path.line_to(p(x, y));
            }
            if closed {
                path.close();
            }
        }
    };
    let circle = |path: &mut PathBuilder, cx: f32, cy: f32, r: f32| {
        let rad = point(gpui::px(r * u), gpui::px(r * u));
        path.move_to(p(cx - r, cy));
        path.arc_to(rad, gpui::px(0.), false, true, p(cx + r, cy));
        path.arc_to(rad, gpui::px(0.), false, true, p(cx - r, cy));
        path.close();
    };

    let mut stroke = PathBuilder::stroke(gpui::px((1.35 * u).max(1.)));
    let mut dot = None;
    match level {
        NoticeLevel::Success => {
            poly(&mut stroke, &[(3.0, 8.3), (6.5, 11.8), (13.0, 4.5)], false);
        }
        NoticeLevel::Info => {
            circle(&mut stroke, 8.0, 8.0, 6.1);
            line(&mut stroke, (8.0, 7.3), (8.0, 11.4));
            dot = Some((8.0, 5.0, 0.85));
        }
        NoticeLevel::Warning => {
            poly(&mut stroke, &[(8.0, 1.9), (14.3, 13.5), (1.7, 13.5)], true);
            line(&mut stroke, (8.0, 5.5), (8.0, 9.2));
            dot = Some((8.0, 11.2, 0.85));
        }
        NoticeLevel::Error => {
            circle(&mut stroke, 8.0, 8.0, 6.1);
            line(&mut stroke, (5.5, 5.5), (10.5, 10.5));
            line(&mut stroke, (10.5, 5.5), (5.5, 10.5));
        }
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
    if let Some((cx, cy, r)) = dot {
        let mut fill = PathBuilder::fill();
        circle(&mut fill, cx, cy, r);
        if let Ok(path) = fill.build() {
            window.paint_path(path, color);
        }
    }
}

pub(crate) fn notice_icon(level: NoticeLevel, size: Pixels) -> Div {
    let color = notice_look(level).icon;
    let selector = notice_icon_selector(level);
    div()
        .flex_shrink_0()
        .size(size)
        .debug_selector(move || selector.into())
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, (), window, _| {
                    paint_notice_icon(level, bounds, color, window);
                },
            )
            .size_full(),
        )
}

fn notice_icon_slot(level: NoticeLevel, icon_size: Pixels, slot_height: Pixels) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(slot_height)
        .child(notice_icon(level, icon_size))
}

pub(crate) fn warning_banner(text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
    let look = notice_look(NoticeLevel::Warning);
    div()
        .flex()
        .items_start()
        .gap(theme.px(6., scale))
        .flex_shrink_0()
        .px(theme.px(8., scale))
        .py(theme.px(4., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(look.border)
        .bg(look.bg)
        .text_size(theme.px(TEXT_MD, scale))
        .text_color(look.text)
        .child(notice_icon_slot(
            NoticeLevel::Warning,
            theme.px(TEXT_MD, scale),
            theme.px(16., scale),
        ))
        .child(div().flex_1().min_w_0().child(keep_all(text.as_ref())))
}

pub(crate) fn level_label(level: impl Display, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .text_size(theme.px(TEXT_SM, scale))
        .text_color(MUTED_TEXT)
        .child(format!("Lv.{level}"))
}

pub(crate) fn settings_notice(
    level: NoticeLevel,
    text: impl AsRef<str>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = notice_look(level);
    div()
        .flex()
        .items_start()
        .gap(theme.px(8., scale))
        .flex_shrink_0()
        .min_w_0()
        .px(theme.px(10., scale))
        .py(theme.px(6., scale))
        .bg(look.bg)
        .text_color(look.text)
        .border_l(theme.px(2., scale))
        .border_color(look.rail)
        .child(notice_icon_slot(
            level,
            theme.px(14., scale),
            theme.px(19., scale),
        ))
        .child(div().flex_1().min_w_0().child(keep_all(text.as_ref())))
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
            .bg(SETTINGS_CHROME)
            .border_color(SETTINGS_CONTROL_BORDER)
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
    let full = text.clone();
    let look = notice_look(level);
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_end()
        .flex_1()
        .min_w_0()
        .text_size(theme.px(TEXT_SM, scale))
        .line_height(theme.px(16., scale))
        .text_color(look.text)
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(super::single_line(text.as_ref())),
        )
        .tooltip(move |_, cx| cx.new(|_| FieldMessageTooltip(full.clone())).into())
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
        for (banner, level, root, icon, expected_bg, expected_border) in [
            (
                true,
                NoticeLevel::Warning,
                "banner-root",
                "notice-icon:warning",
                WARNING_BG,
                WARNING_BORDER,
            ),
            (
                false,
                NoticeLevel::Warning,
                "notice-root",
                "notice-icon:warning",
                WARNING_BG,
                WARNING,
            ),
            (
                false,
                NoticeLevel::Error,
                "notice-root",
                "notice-icon:error",
                DANGER_BG,
                DANGER,
            ),
        ] {
            let mut app = TestAppContext::single();
            install_test_theme(&app, FONT_FAMILY, 14);
            let (_, cx) = app.add_window_view(|_, _| BannerHarness { level, banner });
            cx.simulate_scale_factor_change(1.);
            cx.run_until_parked();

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
                    .map(|quad| quad.border_color);
                (bg, border)
            });
            assert_eq!(bg, Some(gpui::Background::from(expected_bg)));
            assert_eq!(border, Some(gpui::Hsla::from(expected_border)));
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
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            });
        });
        let (_, cx) = app.add_window_view(|_, _| LongMessage);
        cx.run_until_parked();
        let message = cx.debug_bounds("long").unwrap();
        assert!(message.size.height <= gpui::px(20.), "{message:?}");
        assert!(message.size.width <= gpui::px(101.), "{message:?}");
        cx.simulate_mouse_move(message.center(), None, gpui::Modifiers::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        let full: &'static str = format!("settings-field-message-tooltip:{LONG}").leak();
        assert!(cx.debug_bounds(full).is_some());
    }
}
