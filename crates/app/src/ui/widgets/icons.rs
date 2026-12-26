use exile_core::cheatsheets::RewardRank;
use gpui::{
    Background, Bounds, Div, PathBuilder, Pixels, Point, Rgba, Window, canvas, div, point,
    prelude::*,
};

use super::MousePart;
use crate::session::NoticeLevel;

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
        PathBuilder::stroke(gpui::px((1.35 * self.u).max(1.)))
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

pub(super) fn paint_notice_icon(
    level: NoticeLevel,
    bounds: Bounds<Pixels>,
    color: Rgba,
    window: &mut Window,
) {
    let Some(grid) = IconGrid::from_bounds(bounds) else {
        return;
    };
    let mut stroke = grid.stroke();
    let mut dot = None;
    match level {
        NoticeLevel::Success => {
            grid.poly(&mut stroke, &[(3.0, 8.3), (6.5, 11.8), (13.0, 4.5)], false);
        }
        NoticeLevel::Info => {
            grid.circle(&mut stroke, 8.0, 8.0, 6.1);
            grid.line(&mut stroke, (8.0, 7.3), (8.0, 11.4));
            dot = Some((8.0, 5.0, 0.85));
        }
        NoticeLevel::Warning => {
            grid.poly(&mut stroke, &[(8.0, 1.9), (14.3, 13.5), (1.7, 13.5)], true);
            grid.line(&mut stroke, (8.0, 5.5), (8.0, 9.2));
            dot = Some((8.0, 11.2, 0.85));
        }
        NoticeLevel::Error => {
            grid.circle(&mut stroke, 8.0, 8.0, 6.1);
            grid.line(&mut stroke, (5.5, 5.5), (10.5, 10.5));
            grid.line(&mut stroke, (10.5, 5.5), (5.5, 10.5));
        }
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
    if let Some((cx, cy, r)) = dot {
        grid.fill_circle(cx, cy, r, color, window);
    }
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
    let mut stroke = PathBuilder::stroke(gpui::px((1.1 * grid.u).max(1.)));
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

fn paint_browser_icon(bounds: Bounds<Pixels>, color: Rgba, window: &mut Window) {
    let Some(grid) = IconGrid::from_bounds(bounds) else {
        return;
    };
    let mut stroke = grid.stroke();
    // 상자 밖으로 나가는 화살표(규칙 R8: 브라우저를 여는 링크에만 쓴다).
    grid.poly(
        &mut stroke,
        &[
            (6.4, 3.6),
            (2.4, 3.6),
            (2.4, 13.6),
            (12.4, 13.6),
            (12.4, 9.6),
        ],
        false,
    );
    grid.line(&mut stroke, (7.4, 8.6), (13.6, 2.4));
    grid.poly(&mut stroke, &[(9.4, 2.4), (13.6, 2.4), (13.6, 6.6)], false);
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
}

/// 브라우저를 여는 외부 링크 아이콘(규칙 R8).
pub(crate) fn browser_icon(size: Pixels, color: Rgba) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                paint_browser_icon(bounds, color, window);
            },
        )
        .size_full(),
    )
}

/// 한 줄을 지우는 휴지통(규칙 R8). 색은 둘레 글자색을 따른다.
pub(super) fn trash_icon(size: Pixels) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                let Some(grid) = IconGrid::from_bounds(bounds) else {
                    return;
                };
                let mut stroke = grid.stroke();
                let path = &mut stroke;
                grid.line(path, (3.0, 4.6), (13.0, 4.6));
                grid.poly(
                    path,
                    &[(6.3, 4.6), (6.3, 3.1), (9.7, 3.1), (9.7, 4.6)],
                    false,
                );
                grid.poly(
                    path,
                    &[(4.4, 4.6), (5.0, 13.3), (11.0, 13.3), (11.6, 4.6)],
                    false,
                );
                grid.line(path, (6.8, 7.1), (6.8, 10.9));
                grid.line(path, (9.2, 7.1), (9.2, 10.9));
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, window.text_style().color);
                }
            },
        )
        .size_full(),
    )
}

/// 겹친 두 장으로 그린 복사(규칙 R8). 색은 둘레 글자색을 따른다.
pub(super) fn copy_icon(size: Pixels) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                let Some(grid) = IconGrid::from_bounds(bounds) else {
                    return;
                };
                let mut stroke = grid.stroke();
                let path = &mut stroke;
                grid.poly(
                    path,
                    &[(5.6, 5.6), (13.2, 5.6), (13.2, 13.2), (5.6, 13.2)],
                    true,
                );
                grid.poly(
                    path,
                    &[
                        (10.4, 5.4),
                        (10.4, 2.8),
                        (2.8, 2.8),
                        (2.8, 10.4),
                        (5.4, 10.4),
                    ],
                    false,
                );
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, window.text_style().color);
                }
            },
        )
        .size_full(),
    )
}

/// 메뉴를 여는 점 세 개(규칙 R8). 색은 둘레 글자색을 따른다.
pub(super) fn more_icon(size: Pixels) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                let Some(grid) = IconGrid::from_bounds(bounds) else {
                    return;
                };
                let color = window.text_style().color;
                for x in [3.2, 8.0, 12.8] {
                    grid.fill_circle(x, 8.0, 1.3, color, window);
                }
            },
        )
        .size_full(),
    )
}

/// 메뉴에서 지금 고른 값(규칙 R4).
pub(crate) fn check_icon(color: Rgba, size: Pixels) -> Div {
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                paint_notice_icon(NoticeLevel::Success, bounds, color, window);
            },
        )
        .size_full(),
    )
}

fn paint_rank_icon(rank: RewardRank, bounds: Bounds<Pixels>, color: Rgba, window: &mut Window) {
    let Some(grid) = IconGrid::from_bounds(bounds) else {
        return;
    };
    match rank {
        RewardRank::First => {
            // 5각 별(1순위).
            let mut pts = [(0.0f32, 0.0f32); 10];
            for (i, slot) in pts.iter_mut().enumerate() {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { 6.6 } else { 2.9 };
                *slot = (8.0 + r * angle.cos(), 8.0 + r * angle.sin());
            }
            let mut fill = PathBuilder::fill();
            grid.poly(&mut fill, &pts, true);
            if let Ok(path) = fill.build() {
                window.paint_path(path, color);
            }
        }
        RewardRank::Second => {
            // 마름모(2순위).
            let mut fill = PathBuilder::fill();
            grid.poly(
                &mut fill,
                &[(8.0, 2.0), (14.0, 8.0), (8.0, 14.0), (2.0, 8.0)],
                true,
            );
            if let Ok(path) = fill.build() {
                window.paint_path(path, color);
            }
        }
        RewardRank::Third => {
            // 원(3순위).
            grid.fill_circle(8.0, 8.0, 4.6, color, window);
        }
        RewardRank::Avoid => {
            // 사선 원(기피).
            let mut stroke = grid.stroke();
            grid.circle(&mut stroke, 8.0, 8.0, 5.6);
            grid.line(&mut stroke, (4.1, 4.1), (11.9, 11.9));
            if let Ok(path) = stroke.build() {
                window.paint_path(path, color);
            }
        }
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
    div().flex_shrink_0().size(size).child(
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                paint_rank_icon(rank, bounds, color, window);
            },
        )
        .size_full(),
    )
}
