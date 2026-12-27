use super::{Detail, IconSet, Unit, View, no_price_text, theme, unit_label, widgets};
use crate::copy::{hotkey, stash_history as text};
use exile_core::stash_ninja::{trend_text, view::line_height};
use gpui::{
    Anchor, AnyElement, Bounds, ContentMask, Div, FontWeight, PathBuilder, Pixels, Rgba, Window,
    anchored, canvas, div, fill, point, prelude::*, px, size,
};

impl View {
    pub(super) fn detail(
        &self,
        icons: Option<&IconSet>,
        d: &Detail,
        theme: &theme::Theme,
        window: &Window,
    ) -> AnyElement {
        let f = &self.frame;
        let panel = widgets::panel_frame(theme, self.scale);
        // 창이 낮으면 상세만 줄인다. 조합키는 누르기·떼기·길게 누르기 세 동작과 줄바꿈까지 확보한다.
        let height_in_em = match d.essence_key {
            Some(key) if key.modifiers.0 != 0 => 22.,
            Some(_) => 16.,
            None => 14.,
        };
        let available = f32::from(window.viewport_size().height - px(4.)) * self.scale;
        let font = f.font.min((available / height_in_em).floor().max(8.));
        let small = (font - 3.).max(6.);
        let theme = &theme::Theme {
            font_size: font as u8,
            ..theme.clone()
        };
        let colors = &theme.colors;
        let u = |n| theme.px(n, self.scale);
        let width = u(240.).min(window.viewport_size().width - px(4.));
        let gap = u(5.);
        let row = line_height(font);
        let history = d
            .trend
            .iter()
            .flatten()
            .copied()
            .fold(None, |range, value| {
                let (lo, hi) = range.unwrap_or((value, value));
                Some((lo.min(value), hi.max(value)))
            });
        let mut prices = div()
            .debug_selector(|| "stash-values".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(gap)
            .gap_y(u(2.))
            .when_some(d.missing, |body, reason| {
                body.text_color(colors.muted_text)
                    .child(no_price_text(reason, f.league.failed))
            });
        let active = f.profiles.iter().find(|p| p.active).map(|p| p.unit);
        let primary = d
            .values
            .iter()
            .position(|(unit, _)| Some(*unit) == active)
            .unwrap_or(0);
        let icon_row = row + row / 5;
        for (i, (unit, amount)) in d.values.iter().enumerate() {
            let main = i == primary;
            let h = if main { icon_row } else { row };
            let amount = amount.trim();
            // 카오스에 한 자리 더 배정하고, 선택한 화폐의 그림이 커져도 옆 열은 고정한다.
            let column = match unit {
                Unit::Chaos => 54.,
                Unit::Exalted => 45.,
                Unit::Divine | Unit::Trend => 40.,
            };
            let size = if main { u(17.) } else { self.text(font) };
            prices = prices.child(
                div()
                    .id(("stash-price", i))
                    .role(gpui::Role::Label)
                    .aria_label(format!("{amount} {}", unit_label(*unit)))
                    .debug_selector(|| format!("stash-price:{unit:?}"))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(u(2.))
                    .whitespace_nowrap()
                    .line_height(self.px(h))
                    .text_size(self.text(font))
                    .child(self.number(amount, column, size, main, theme, window))
                    .child(
                        div()
                            .min_w(self.px(icon_row - 2))
                            .flex()
                            .justify_center()
                            .child(self.unit(icons, *unit, h)),
                    ),
            );
        }
        let panel = panel
            .debug_selector(|| "stash-detail".into())
            .max_w(width)
            .when(history.is_some(), |panel| panel.w(width))
            .px(u(10.))
            .py(u(8.))
            .gap(gap)
            .text_size(self.text(small))
            .line_height(self.px(line_height(small)))
            .child(
                div()
                    .debug_selector(|| "stash-name".into())
                    .text_size(u(13.))
                    .line_height(self.px(row))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(d.name.clone()),
            )
            .child(prices)
            .when_some(history, |panel, (lo, hi)| {
                panel
                    .child(widgets::divider(theme, self.scale))
                    .child(self.history(&d.trend, lo, hi, theme, window))
            })
            .when_some(d.essence_key, |panel, key| {
                let label = key.label();
                let hint = hotkey::hold_hint(&label, hotkey::ESSENCE_HOLD, hotkey::HoldKind::Long);
                panel.child(widgets::divider(theme, self.scale)).child(
                    widgets::key_hint("stash-essence", &hint, theme, self.scale)
                        .debug_selector(|| "stash-hint".into()),
                )
            });

        // 오른쪽 여백이 부족하면 배지 왼쪽에 놓고, 맨 아래 칸에서도 안내가 보이게 한다.
        let (left, right) = f
            .badges
            .iter()
            .find(|b| b.x + b.width == d.x && b.y == d.y)
            .map_or((d.x, d.x), |b| (b.x - 2, d.x + 2));
        let badge = Bounds::from_corners(
            point(self.px(left), self.px(d.y)),
            point(self.px(right), self.px(d.y + f.small_line())),
        );
        anchored()
            .attach(badge, Anchor::TopRight)
            .snap_to_window_with_margin(px(2.))
            .child(panel)
            .into_any_element()
    }

    // 소수 자릿수가 바뀌어도 화폐 그림과 변동률 제목은 그대로 두고, 긴 숫자만 줄인다.
    fn number(
        &self,
        label: &str,
        column: f32,
        size: Pixels,
        bold: bool,
        theme: &theme::Theme,
        window: &Window,
    ) -> Div {
        let width = (column * f32::from(theme.font_size) / theme::FONT_SIZE).floor() as i32;
        let mut face = theme.font();
        if bold {
            face.weight = FontWeight::SEMIBOLD;
        }
        div()
            .w(self.px(width))
            .text_right()
            .whitespace_nowrap()
            .text_size(Self::fit_font(size, self.scale, label, width, face, window))
            .when(bold, |v| v.font_weight(FontWeight::SEMIBOLD))
            .child(label.to_owned())
    }

    fn history(
        &self,
        data: &[Option<f64>],
        lo: f64,
        hi: f64,
        theme: &theme::Theme,
        window: &Window,
    ) -> Div {
        let colors = theme.colors;
        let u = |n| theme.px(n, self.scale);
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x(u(5.))
        };
        let metric = |id: &str, title: &'static str, value: Option<f64>| {
            let label = value
                .map(trend_text)
                .unwrap_or_else(|| exile_core::stash_ninja::view::NO_PRICE.into());
            let ink = value.map_or(colors.muted_text, |v| trend_color(v, &colors));
            let latest = title == text::LATEST;
            let (width, size) = if latest {
                (48., u(14.))
            } else {
                (42., u(11.5))
            };
            div()
                .debug_selector(|| format!("stash-{id}:{label}"))
                .flex()
                .items_center()
                .gap(u(5.))
                .child(title)
                .child(
                    self.number(&label, width, size, true, theme, window)
                        .when(latest, |v| v.line_height(u(18.)))
                        .text_color(ink),
                )
        };
        let last = data.last().copied().flatten();
        let header = row()
            .child(div().text_color(colors.text).child(text::TITLE))
            .child(metric("latest", text::LATEST, last));
        let block = div()
            .debug_selector(|| "stash-trend".into())
            .flex()
            .flex_col()
            .gap(u(2.))
            .text_color(colors.muted_text)
            .child(header);
        if lo == hi && data.iter().all(Option::is_some) {
            return block;
        }
        let samples = data.to_vec();
        let peak = lo.abs().max(hi.abs()).max(1.);
        let stroke = u(1.65).max(theme::border_width(self.scale));
        let plot = div()
            .debug_selector(|| "stash-plot".into())
            .h(u(40.))
            .flex()
            .items_center()
            .gap(u(5.))
            .child(div().text_size(u(10.)).child(text::ZERO))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        plot_trend(bounds, &samples, peak, stroke, colors, window);
                    },
                )
                .flex_1()
                .h_full(),
            );
        block.child(plot).child(
            row()
                .child(metric("low", text::LOW, Some(lo)))
                .child(metric("high", text::HIGH, Some(hi))),
        )
    }
}

fn trend_color(value: f64, colors: &theme::Palette) -> Rgba {
    let tenths = (value * 10.).round();
    if tenths > 0. {
        colors.faster_text
    } else if tenths < 0. {
        colors.danger_text
    } else {
        colors.text
    }
}

fn plot_trend(
    bounds: Bounds<Pixels>,
    data: &[Option<f64>],
    peak: f64,
    stroke: Pixels,
    colors: theme::Palette,
    window: &mut Window,
) {
    let radius = stroke * 2.;
    let rect = bounds.inset(radius);
    if rect.size.width <= px(0.) || rect.size.height <= px(0.) {
        return;
    }
    let zero = rect.center().y;
    let step = rect.size.width / data.len().saturating_sub(1).max(1) as f32;
    let at = |i: usize, v: f64| {
        point(
            rect.left() + step * i as f32,
            zero - rect.size.height * (v / peak * 0.5) as f32,
        )
    };
    let mut axis = PathBuilder::stroke(stroke * 0.6).dash_array(&[stroke * 2., stroke * 2.]);
    axis.move_to(point(bounds.left(), zero));
    axis.line_to(point(bounds.right(), zero));
    if let Ok(path) = axis.build() {
        window.paint_path(
            path,
            Rgba {
                a: 0.7,
                ..colors.muted_text
            },
        );
    }

    // 기록이 없는 날은 선과 면을 모두 끊고 시간 간격은 유지한다.
    let mut line = PathBuilder::stroke(stroke);
    let mut area = PathBuilder::fill();
    for (i, sample) in data.iter().enumerate() {
        let Some(v) = sample else { continue };
        let p = at(i, *v);
        if i == 0 || data[i - 1].is_none() {
            line.move_to(p);
            area.move_to(point(p.x, zero));
        } else {
            line.line_to(p);
        }
        area.line_to(p);
        if i + 1 == data.len() || data[i + 1].is_none() {
            area.line_to(point(p.x, zero));
            area.close();
        }
    }
    let area = area.build().ok();
    let line = line.build().ok();
    for (mask, ink) in [
        (
            Bounds::from_corners(bounds.origin, point(bounds.right(), zero)),
            colors.faster_text,
        ),
        (
            Bounds::from_corners(point(bounds.left(), zero), bounds.bottom_right()),
            colors.danger_text,
        ),
    ] {
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            if let Some(path) = &area {
                window.paint_path(path.clone(), Rgba { a: 0.14, ..ink });
            }
            if let Some(path) = &line {
                window.paint_path(path.clone(), ink);
            }
        });
    }
    for (i, sample) in data.iter().enumerate() {
        let Some(v) = sample else { continue };
        let p = at(i, *v);
        let color = trend_color(*v, &colors);
        let dot = |diameter| Bounds::centered_at(p, size(diameter, diameter));
        let latest = i + 1 == data.len();
        let diameter = if latest { radius * 2. } else { stroke * 1.9 };
        window.paint_quad(fill(dot(diameter), color).corner_radii(radius));
        if latest {
            window.paint_quad(fill(dot(stroke * 1.6), colors.settings_chrome).corner_radii(radius));
        }
    }
}
