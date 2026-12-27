use exile_core::cheatsheets::RewardRank;
use gpui::{
    Background, Bounds, Div, PathBuilder, Pixels, Point, Rgba, Window, canvas, div, point,
    prelude::*,
};

use super::MousePart;

/// 16×16 단위 격자. 모든 선·도형 아이콘이 이 격자 위에서 그려진다.
pub(crate) struct IconGrid {
    u: f32,
    ox: f32,
    oy: f32,
}

impl IconGrid {
    pub(crate) fn from_bounds(bounds: Bounds<Pixels>) -> Option<Self> {
        let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
        if side <= 0. {
            return None;
        }
        Some(Self {
            u: side / 16.,
            ox: f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - side) * 0.5,
            oy: f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - side) * 0.5,
        })
    }

    pub(crate) fn p(&self, x: f32, y: f32) -> Point<Pixels> {
        point(
            gpui::px(self.ox + x * self.u),
            gpui::px(self.oy + y * self.u),
        )
    }

    pub(crate) fn stroke(&self) -> PathBuilder {
        let mut path = PathBuilder::stroke(gpui::px(1.5 * self.u));
        if let gpui::PathStyle::Stroke(options) = &mut path.style {
            options.line_cap = gpui::LineCap::Round;
            options.line_join = gpui::LineJoin::Round;
        }
        path
    }

    fn arrow(&self, path: &mut PathBuilder, dx: f32, dy: f32) {
        let length = dx.hypot(dy);
        let (x, y) = (dx / length, dy / length);
        let point =
            |along: f32, across: f32| (8. + along * x - across * y, 8. + along * y + across * x);
        let tip = point(5.8, 0.);
        self.line(path, point(-5.8, 0.), tip);
        self.poly(path, &[point(1.3, -4.5), tip, point(1.3, 4.5)], false);
    }

    pub(crate) fn line(&self, path: &mut PathBuilder, a: (f32, f32), b: (f32, f32)) {
        path.move_to(self.p(a.0, a.1));
        path.line_to(self.p(b.0, b.1));
    }

    pub(crate) fn poly(&self, path: &mut PathBuilder, pts: &[(f32, f32)], closed: bool) {
        if let Some((&(x0, y0), rest)) = pts.split_first() {
            path.move_to(self.p(x0, y0));
            for &(x, y) in rest {
                path.line_to(self.p(x, y));
            }
            if closed {
                path.close();
            }
        }
    }

    pub(crate) fn circle(&self, path: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
        let rad = point(gpui::px(r * self.u), gpui::px(r * self.u));
        path.move_to(self.p(cx - r, cy));
        path.arc_to(rad, gpui::px(0.), false, true, self.p(cx + r, cy));
        path.arc_to(rad, gpui::px(0.), false, true, self.p(cx - r, cy));
        path.close();
    }

    /// 지금 자리에서 `to`까지 반지름 `r`인 짧은 호. `clockwise`는 도는 방향이다.
    pub(crate) fn arc(&self, path: &mut PathBuilder, r: f32, clockwise: bool, to: (f32, f32)) {
        let rad = point(gpui::px(r * self.u), gpui::px(r * self.u));
        path.arc_to(rad, gpui::px(0.), false, clockwise, self.p(to.0, to.1));
    }

    pub(crate) fn round_rect(
        &self,
        path: &mut PathBuilder,
        (x, y): (f32, f32),
        (w, h): (f32, f32),
        r: f32,
    ) {
        path.move_to(self.p(x + r, y));
        path.line_to(self.p(x + w - r, y));
        self.arc(path, r, true, (x + w, y + r));
        path.line_to(self.p(x + w, y + h - r));
        self.arc(path, r, true, (x + w - r, y + h));
        path.line_to(self.p(x + r, y + h));
        self.arc(path, r, true, (x, y + h - r));
        path.line_to(self.p(x, y + r));
        self.arc(path, r, true, (x + r, y));
        path.close();
    }

    pub(crate) fn fill_circle(
        &self,
        cx: f32,
        cy: f32,
        r: f32,
        color: impl Into<Background>,
        window: &mut Window,
    ) {
        let mut fill = PathBuilder::fill();
        self.circle(&mut fill, cx, cy, r);
        if let Ok(path) = fill.build() {
            window.paint_path(path, color);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Close,
    Search,
    Check,
    Plus,
    Minus,
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
    Expand,
    Collapse,
    Forward,
    Alert,
    Info,
    Error,
    Skull,
    Trash,
    Copy,
    More,
    Browser,
    Grip,
    Play,
    Pause,
    Mark,
    Calibrate,
    Restart,
    Power,
    User,
    Pencil,
    Avoid,
    Dot,
    Star,
}

impl Icon {
    fn path(self, grid: &IconGrid) -> PathBuilder {
        let mut path = if matches!(
            self,
            Self::More | Self::Grip | Self::Mark | Self::Dot | Self::Star
        ) {
            PathBuilder::fill()
        } else {
            grid.stroke()
        };
        let p = &mut path;
        match self {
            Self::Close => {
                grid.line(p, (3.5, 3.5), (12.5, 12.5));
                grid.line(p, (3.5, 12.5), (12.5, 3.5));
            }
            Self::Search => {
                grid.circle(p, 6.8, 6.8, 4.8);
                grid.line(p, (10.2, 10.2), (14., 14.));
            }
            Self::Check => grid.poly(p, &[(3., 8.3), (6.5, 11.8), (13., 4.5)], false),
            Self::Plus | Self::Minus => {
                grid.line(p, (3., 8.), (13., 8.));
                if self == Self::Plus {
                    grid.line(p, (8., 3.), (8., 13.));
                }
            }
            Self::Up => grid.arrow(p, 0., -1.),
            Self::UpRight => grid.arrow(p, 1., -1.),
            Self::Right => grid.arrow(p, 1., 0.),
            Self::DownRight => grid.arrow(p, 1., 1.),
            Self::Down => grid.arrow(p, 0., 1.),
            Self::DownLeft => grid.arrow(p, -1., 1.),
            Self::Left => grid.arrow(p, -1., 0.),
            Self::UpLeft => grid.arrow(p, -1., -1.),
            Self::Expand => grid.poly(p, &[(3.5, 6.), (8., 10.5), (12.5, 6.)], false),
            Self::Collapse => grid.poly(p, &[(3.5, 10.), (8., 5.5), (12.5, 10.)], false),
            Self::Forward => grid.poly(p, &[(6., 3.5), (10.5, 8.), (6., 12.5)], false),
            Self::Info => {
                grid.circle(p, 8., 8., 6.1);
                grid.line(p, (8., 7.3), (8., 11.4));
                grid.line(p, (8., 4.8), (8., 5.));
            }
            Self::Alert => {
                grid.poly(p, &[(8., 1.9), (14.3, 13.5), (1.7, 13.5)], true);
                grid.line(p, (8., 5.5), (8., 8.6));
                grid.line(p, (8., 11.1), (8., 11.3));
            }
            Self::Error => {
                grid.circle(p, 8., 8., 6.1);
                grid.line(p, (5.5, 5.5), (10.5, 10.5));
                grid.line(p, (10.5, 5.5), (5.5, 10.5));
            }
            Self::Skull => {
                p.move_to(grid.p(5., 12.));
                grid.arc(p, 5.6, true, (8., 1.7));
                grid.arc(p, 5.6, true, (11., 12.));
                p.line_to(grid.p(11., 14.));
                p.line_to(grid.p(5., 14.));
                p.close();
                grid.circle(p, 5.7, 7.6, 0.9);
                grid.circle(p, 10.3, 7.6, 0.9);
                grid.line(p, (8., 12.), (8., 14.));
            }
            Self::Trash => {
                grid.line(p, (3., 4.6), (13., 4.6));
                grid.poly(p, &[(6.3, 4.6), (6.3, 3.1), (9.7, 3.1), (9.7, 4.6)], false);
                grid.poly(
                    p,
                    &[(4.4, 4.6), (5., 13.3), (11., 13.3), (11.6, 4.6)],
                    false,
                );
                grid.line(p, (6.8, 7.1), (6.8, 10.9));
                grid.line(p, (9.2, 7.1), (9.2, 10.9));
            }
            Self::Copy => {
                grid.round_rect(p, (5.6, 5.6), (7.6, 7.6), 1.);
                grid.poly(
                    p,
                    &[
                        (10.4, 5.4),
                        (10.4, 2.8),
                        (2.8, 2.8),
                        (2.8, 10.4),
                        (5.4, 10.4),
                    ],
                    false,
                );
            }
            Self::More => {
                for x in [3.2, 8., 12.8] {
                    grid.circle(p, x, 8., 1.3);
                }
            }
            Self::Browser => {
                grid.poly(
                    p,
                    &[
                        (6.4, 3.6),
                        (2.4, 3.6),
                        (2.4, 13.6),
                        (12.4, 13.6),
                        (12.4, 9.6),
                    ],
                    false,
                );
                grid.line(p, (7.4, 8.6), (13.6, 2.4));
                grid.poly(p, &[(9.4, 2.4), (13.6, 2.4), (13.6, 6.6)], false);
            }
            Self::Grip => {
                for x in [5.5, 10.5] {
                    for y in [3., 8., 13.] {
                        grid.circle(p, x, y, 1.1);
                    }
                }
            }
            Self::Play => grid.poly(p, &[(5., 3.2), (12.5, 8.), (5., 12.8)], true),
            Self::Pause => {
                grid.line(p, (5.5, 3.5), (5.5, 12.5));
                grid.line(p, (10.5, 3.5), (10.5, 12.5));
            }
            Self::Calibrate => {
                for (x, y, dx, dy) in [
                    (2., 2., 3.5, 3.5),
                    (14., 2., -3.5, 3.5),
                    (14., 14., -3.5, -3.5),
                    (2., 14., 3.5, -3.5),
                ] {
                    grid.poly(p, &[(x + dx, y), (x, y), (x, y + dy)], false);
                }
                grid.line(p, (5.5, 8.), (10.5, 8.));
                grid.line(p, (8., 5.5), (8., 10.5));
            }
            Self::Restart => {
                p.move_to(grid.p(13., 8.));
                grid.arc(p, 5., true, (3., 8.));
                grid.arc(p, 5., true, (11.5, 4.4));
                grid.poly(p, &[(13., 2.), (13., 5.), (10., 5.)], false);
            }
            Self::Power => {
                grid.line(p, (8., 1.8), (8., 7.5));
                p.move_to(grid.p(4.7, 4.));
                grid.arc(p, 5.2, false, (8., 13.2));
                grid.arc(p, 5.2, false, (11.3, 4.));
            }
            Self::User => {
                grid.circle(p, 8., 5., 2.7);
                p.move_to(grid.p(2.8, 14.));
                grid.arc(p, 5.2, true, (13.2, 14.));
            }
            Self::Pencil => {
                grid.poly(
                    p,
                    &[
                        (2.5, 13.5),
                        (3.3, 10.5),
                        (10.8, 3.),
                        (13., 5.2),
                        (5.5, 12.7),
                    ],
                    true,
                );
                grid.line(p, (9.3, 4.5), (11.5, 6.7));
            }
            Self::Mark => grid.poly(p, &[(8., 2.), (14., 8.), (8., 14.), (2., 8.)], true),
            Self::Avoid => {
                grid.circle(p, 8., 8., 5.6);
                grid.line(p, (4.1, 4.1), (11.9, 11.9));
            }
            Self::Dot => grid.circle(p, 8., 8., 4.6),
            Self::Star => {
                let mut pts = [(0.0f32, 0.0f32); 10];
                for (i, slot) in pts.iter_mut().enumerate() {
                    let angle =
                        -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                    let r = if i % 2 == 0 { 6.6 } else { 2.9 };
                    *slot = (8. + r * angle.cos(), 8. + r * angle.sin());
                }
                grid.poly(p, &pts, true);
            }
        }
        path
    }
}

/// 부모 또는 이 요소에 지정된 현재 글자색으로 그린다.
pub(crate) fn icon(kind: Icon, size: Pixels) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if let Some(grid) = IconGrid::from_bounds(bounds)
                    && let Ok(path) = kind.path(&grid).build()
                {
                    window.paint_path(path, window.text_style().color);
                }
            },
        )
        .size_full(),
    )
}

/// 누르는 곳을 채운 마우스(규칙 R9).
pub(super) fn paint_mouse_icon(
    part: MousePart,
    bounds: Bounds<Pixels>,
    fill_color: Rgba,
    stroke_color: Rgba,
    window: &mut Window,
) {
    let Some(grid) = IconGrid::from_bounds(bounds) else {
        return;
    };
    let arc = |path: &mut PathBuilder, radius: f32, x: f32, y: f32| {
        let radius = gpui::px(radius * grid.u);
        path.arc_to(
            point(radius, radius),
            gpui::px(0.),
            false,
            true,
            grid.p(x, y),
        );
    };
    let mut fill = PathBuilder::fill();
    match part {
        MousePart::Left => {
            fill.move_to(grid.p(2.8, 7.));
            fill.line_to(grid.p(2.8, 6.));
            arc(&mut fill, 5.2, 8., 0.8);
            fill.line_to(grid.p(8., 7.));
        }
        MousePart::Right => {
            fill.move_to(grid.p(8., 7.));
            fill.line_to(grid.p(8., 0.8));
            arc(&mut fill, 5.2, 13.2, 6.);
            fill.line_to(grid.p(13.2, 7.));
        }
        MousePart::Wheel => {
            fill.move_to(grid.p(6.5, 7.4));
            fill.line_to(grid.p(6.5, 4.6));
            arc(&mut fill, 1.5, 9.5, 4.6);
            fill.line_to(grid.p(9.5, 7.4));
            arc(&mut fill, 1.5, 6.5, 7.4);
        }
    }
    fill.close();
    if let Ok(path) = fill.build() {
        window.paint_path(path, fill_color);
    }
    let mut stroke = grid.stroke();
    stroke.move_to(grid.p(2.8, 6.));
    arc(&mut stroke, 5.2, 13.2, 6.);
    stroke.line_to(grid.p(13.2, 10.));
    arc(&mut stroke, 5.2, 2.8, 10.);
    stroke.close();
    match part {
        MousePart::Left | MousePart::Right => {
            grid.line(&mut stroke, (2.8, 7.), (13.2, 7.));
            grid.line(&mut stroke, (8., 0.8), (8., 7.));
        }
        MousePart::Wheel => {}
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, stroke_color);
    }
}

pub(crate) fn rank_icon_shape_name(rank: RewardRank) -> &'static str {
    match rank {
        RewardRank::First => "star",
        RewardRank::Second => "diamond",
        RewardRank::Third => "circle",
        RewardRank::Avoid => "avoid",
    }
}

/// 배신 보상 순위 도형(1 별, 2 마름모, 3 원, 기피 사선 원).
pub(crate) fn rank_icon(rank: RewardRank, size: Pixels, color: Rgba) -> Div {
    let shape = match rank {
        RewardRank::First => Icon::Star,
        RewardRank::Second => Icon::Mark,
        RewardRank::Third => Icon::Dot,
        RewardRank::Avoid => Icon::Avoid,
    };
    icon(shape, size).text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ContentMask, PaintedPath, px, size};

    #[test]
    fn icons_fit_their_physical_bounds_at_each_display_scale() {
        let icons = [
            Icon::Close,
            Icon::Search,
            Icon::Check,
            Icon::Plus,
            Icon::Minus,
            Icon::Up,
            Icon::UpRight,
            Icon::Right,
            Icon::DownRight,
            Icon::Down,
            Icon::DownLeft,
            Icon::Left,
            Icon::UpLeft,
            Icon::Expand,
            Icon::Collapse,
            Icon::Forward,
            Icon::Alert,
            Icon::Info,
            Icon::Error,
            Icon::Skull,
            Icon::Trash,
            Icon::Copy,
            Icon::More,
            Icon::Browser,
            Icon::Grip,
            Icon::Play,
            Icon::Pause,
            Icon::Mark,
            Icon::Calibrate,
            Icon::Restart,
            Icon::Power,
            Icon::User,
            Icon::Pencil,
            Icon::Avoid,
            Icon::Dot,
            Icon::Star,
        ];
        for scale in [1., 1.25, 1.5] {
            for side in [8., 14., 16., 48.] {
                let length = px(side / scale);
                let bounds = Bounds::new(point(px(4.), px(4.)), size(length, length));
                let grid = IconGrid::from_bounds(bounds).unwrap();
                let outer = bounds.scale(scale);
                let mask = ContentMask {
                    bounds: bounds.dilate(length),
                };
                for icon in icons {
                    let path = icon.path(&grid).build().unwrap();
                    let painted = PaintedPath::new(path, scale, mask, gpui::white().into());
                    assert!(painted.tile_count() > 0, "{icon:?} {scale} {side}");
                    let mut paints = Vec::new();
                    painted.append_to(&mut paints, &mut Vec::new(), &mut Vec::new());
                    let shown = paints[0].bounds;
                    assert!(
                        outer.left() <= shown.left()
                            && shown.right() <= outer.right()
                            && outer.top() <= shown.top()
                            && shown.bottom() <= outer.bottom(),
                        "{icon:?} {scale} {side}: {shown:?} outside {outer:?}",
                    );
                }
            }
        }
    }
}
