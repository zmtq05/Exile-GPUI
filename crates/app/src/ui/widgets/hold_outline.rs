use std::f32::consts::TAU;

use gpui::{Bounds, Path, PathBuilder, Pixels, Rgba, Window, point};

pub(super) fn paint(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    width: Pixels,
    progress: f32,
    color: Rgba,
    window: &mut Window,
) {
    if let Some(path) = outline(bounds, radius, width, progress) {
        window.paint_path(path, color);
    }
}

fn outline(bounds: Bounds<Pixels>, radius: Pixels, width: Pixels, progress: f32) -> Option<Path> {
    let short = bounds.size.width.min(bounds.size.height);
    let width = width.min(short * 0.5);
    if width <= Pixels::ZERO || !progress.is_finite() || progress <= 0. {
        return None;
    }

    // 선의 중심선을 안으로 옮겨 모서리와 직선 모두 키캡 안에서 그린다.
    let rect = bounds.inset(width * 0.5);
    let r = (radius.min(short * 0.5) - width * 0.5).max(Pixels::ZERO);
    let mut path = PathBuilder::stroke(width);
    if progress < 1. {
        // 네 모서리의 직선 8r을 원 한 바퀴로 바꾼다. 두 번째 선은 둘레 밖에서 시작한다.
        let perimeter = (rect.half_perimeter() - r * 4.) * 2. + r * TAU;
        path = path.dash_array(&[perimeter * progress, perimeter]);
    }
    let (left, right) = (rect.left(), rect.right());
    let (top, bottom) = (rect.top(), rect.bottom());
    path.move_to(rect.top_center());
    for (start, end) in [
        (point(right - r, top), point(right, top + r)),
        (point(right, bottom - r), point(right - r, bottom)),
        (point(left + r, bottom), point(left, bottom - r)),
        (point(left, top + r), point(left + r, top)),
    ] {
        path.line_to(start);
        if r > Pixels::ZERO {
            path.arc_to(point(r, r), Pixels::ZERO, false, true, end);
        }
    }
    path.close();
    path.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ContentMask, PaintedPath, ScaledPixels, px, size};

    fn painted_bounds(path: Path, bounds: Bounds<Pixels>, scale: f32) -> Bounds<ScaledPixels> {
        let mask = ContentMask {
            bounds: bounds.dilate(px(8.)),
        };
        let painted = PaintedPath::new(path, scale, mask, gpui::white().into());
        assert!(painted.tile_count() > 0);
        let mut paints = Vec::new();
        painted.append_to(&mut paints, &mut Vec::new(), &mut Vec::new());
        paints[0].bounds
    }

    #[test]
    fn hold_outline_advances_clockwise_from_top_center_at_each_scale() {
        for scale in [1., 1.25, 1.5, 2.] {
            let logical = |n: f32| px(n / scale);
            for (w, h) in [(64., 20.), (20., 20.), (16., 32.)] {
                let bounds = Bounds::new(point(px(7.), px(4.)), size(logical(w), logical(h)));
                let outer = bounds.scale(scale);
                let draw = |progress| {
                    let path = outline(bounds, logical(6.), logical(2.), progress).unwrap();
                    painted_bounds(path, bounds, scale)
                };
                let quarter = draw(0.25);
                let half = draw(0.5);
                let full = draw(1.);
                for (actual, expected) in [
                    (quarter.left(), outer.center().x),
                    (quarter.top(), outer.top()),
                    (quarter.right(), outer.right()),
                    (quarter.bottom(), outer.center().y),
                    (half.left(), outer.center().x),
                    (half.bottom(), outer.bottom()),
                    (full.left(), outer.left()),
                    (full.top(), outer.top()),
                    (full.right(), outer.right()),
                    (full.bottom(), outer.bottom()),
                ] {
                    assert!(
                        (actual.0 - expected.0).abs() < 0.5,
                        "{w}×{h} at {scale}: {quarter:?} {half:?} {full:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn hold_outline_handles_empty_and_tiny_caps() {
        let bounds = Bounds::new(point(px(4.), px(6.)), size(px(1.), px(3.)));
        let path = |progress| outline(bounds, px(6.), px(2.), progress);
        for progress in [-1., 0., f32::NAN] {
            assert!(path(progress).is_none());
        }
        assert!(outline(Bounds::default(), px(6.), px(2.), 1.).is_none());
        assert!(outline(bounds, px(6.), px(0.), 1.).is_none());
        let full = painted_bounds(path(1.).unwrap(), bounds, 2.);
        assert_eq!(painted_bounds(path(1.5).unwrap(), bounds, 2.), full);
        let safe = bounds.dilate(px(0.01)).scale(2.);
        assert!(safe.left() <= full.left() && full.right() <= safe.right());
        assert!(safe.top() <= full.top() && full.bottom() <= safe.bottom());
    }
}
