use std::fmt::Display;

use gpui::{Bounds, Div, PathBuilder, Pixels, Point, Rgba, Window, canvas, div, point, prelude::*};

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

fn banner(level: NoticeLevel, text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
    let look = notice_look(level);
    div()
        .flex()
        .items_start()
        .gap(theme.px(6., scale))
        .flex_shrink_0()
        .px(theme.px(8., scale))
        .py(theme.px(4., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(border_width(scale))
        .border_color(look.border)
        .bg(look.bg)
        .text_size(theme.px(TEXT_MD, scale))
        .text_color(look.text)
        .child(notice_icon_slot(
            level,
            theme.px(TEXT_MD, scale),
            theme.px(16., scale),
        ))
        .child(div().flex_1().min_w_0().child(keep_all(text.as_ref())))
}

pub(crate) fn warning_banner(text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
    banner(NoticeLevel::Warning, text, theme, scale)
}

pub(crate) fn error_banner(text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
    banner(NoticeLevel::Error, text, theme, scale)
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
        .border_l(px(2., scale))
        .border_color(look.rail)
        .child(notice_icon_slot(
            level,
            theme.px(14., scale),
            theme.px(19., scale),
        ))
        .child(div().flex_1().min_w_0().child(keep_all(text.as_ref())))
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
}
