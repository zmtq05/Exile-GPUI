//! 외부 이미지 없이 그리는 가이드 15종과 알림 영역 RGBA 아이콘.
use exile_core::guide::Icon;
use gpui::{Bounds, IntoElement, Path, PathBuilder, Pixels, Rgba, Styled, canvas, point};

/// `size`는 논리 픽셀이다. 방향 0은 위쪽이며 45도씩 시계 방향이다.
pub fn icon(kind: Icon, size: Pixels, color: Rgba) -> impl IntoElement {
    canvas(
        move |bounds, _, _| guide_path(kind, bounds),
        move |_, path, window, _| window.paint_path(path, color),
    )
    .size(size)
    .flex_shrink_0()
}

type Vertex = (f32, f32);
const ARROW: &[Vertex] = &[
    (0.5, 0.1),
    (0.85, 0.45),
    (0.62, 0.45),
    (0.62, 0.9),
    (0.38, 0.9),
    (0.38, 0.45),
    (0.15, 0.45),
];

fn direction(kind: Icon) -> Option<usize> {
    match kind {
        Icon::Dir0 => Some(0),
        Icon::Dir1 => Some(1),
        Icon::Dir2 => Some(2),
        Icon::Dir3 => Some(3),
        Icon::Dir4 => Some(4),
        Icon::Dir5 => Some(5),
        Icon::Dir6 => Some(6),
        Icon::Dir7 => Some(7),
        _ => None,
    }
}

fn guide_path(kind: Icon, bounds: Bounds<Pixels>) -> Path<Pixels> {
    let at = |(x, y): Vertex| {
        point(
            bounds.origin.x + bounds.size.width * x,
            bounds.origin.y + bounds.size.height * y,
        )
    };
    if let Some(n) = direction(kind) {
        const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
        const ROTATIONS: [(f32, f32); 8] = [
            (1.0, 0.0),
            (D, D),
            (0.0, 1.0),
            (-D, D),
            (-1.0, 0.0),
            (-D, -D),
            (0.0, -1.0),
            (D, -D),
        ];
        let (cos, sin) = ROTATIONS[n];
        let mut builder = PathBuilder::fill();
        for (i, &(x, y)) in ARROW.iter().enumerate() {
            let (x, y) = (x - 0.5, y - 0.5);
            let vertex = at((0.5 + x * cos - y * sin, 0.5 + x * sin + y * cos));
            if i == 0 {
                builder.move_to(vertex);
            } else {
                builder.line_to(vertex);
            }
        }
        builder.close();
        return builder.build().expect("valid direction arrow");
    }
    let mut builder = PathBuilder::stroke(bounds.size.width * 0.075);
    let paths: &[&[Vertex]] = match kind {
        Icon::Waypoint => &[
            &[(0.5, 0.1), (0.9, 0.5), (0.5, 0.9), (0.1, 0.5), (0.5, 0.1)],
            &[(0.5, 0.3), (0.7, 0.5), (0.5, 0.7), (0.3, 0.5), (0.5, 0.3)],
        ],
        Icon::Portal => &[
            &[
                (0.3, 0.9),
                (0.2, 0.65),
                (0.2, 0.35),
                (0.3, 0.1),
                (0.7, 0.1),
                (0.8, 0.35),
                (0.8, 0.65),
                (0.7, 0.9),
                (0.3, 0.9),
            ],
            &[
                (0.4, 0.7),
                (0.35, 0.4),
                (0.45, 0.25),
                (0.65, 0.4),
                (0.6, 0.7),
            ],
        ],
        Icon::Town => &[
            &[(0.1, 0.45), (0.5, 0.1), (0.9, 0.45)],
            &[(0.2, 0.4), (0.2, 0.9), (0.8, 0.9), (0.8, 0.4)],
            &[(0.4, 0.9), (0.4, 0.6), (0.6, 0.6), (0.6, 0.9)],
        ],
        Icon::Quest => &[
            &[(0.4, 0.1), (0.6, 0.1), (0.55, 0.6), (0.45, 0.6), (0.4, 0.1)],
            &[
                (0.45, 0.8),
                (0.55, 0.8),
                (0.55, 0.9),
                (0.45, 0.9),
                (0.45, 0.8),
            ],
        ],
        Icon::Logout => &[
            &[(0.55, 0.15), (0.2, 0.15), (0.2, 0.85), (0.55, 0.85)],
            &[(0.4, 0.5), (0.9, 0.5), (0.7, 0.3)],
            &[(0.9, 0.5), (0.7, 0.7)],
        ],
        Icon::Trial => &[
            &[(0.15, 0.9), (0.15, 0.2), (0.85, 0.2), (0.85, 0.9)],
            &[(0.35, 0.9), (0.35, 0.5), (0.65, 0.5), (0.65, 0.9)],
            &[(0.1, 0.1), (0.9, 0.1)],
        ],
        Icon::Crafting => &[
            &[
                (0.2, 0.15),
                (0.4, 0.15),
                (0.75, 0.5),
                (0.55, 0.7),
                (0.2, 0.35),
                (0.2, 0.15),
            ],
            &[(0.5, 0.45), (0.15, 0.85), (0.25, 0.95), (0.6, 0.55)],
        ],
        Icon::Dir0
        | Icon::Dir1
        | Icon::Dir2
        | Icon::Dir3
        | Icon::Dir4
        | Icon::Dir5
        | Icon::Dir6
        | Icon::Dir7 => unreachable!("directions handled above"),
    };
    for vertices in paths {
        for (i, &vertex) in vertices.iter().enumerate() {
            if i == 0 {
                builder.move_to(at(vertex));
            } else {
                builder.line_to(at(vertex));
            }
        }
    }
    builder.build().expect("valid guide icon path")
}

/// 32×32의 투명 배경, 강조색 원과 흰 위쪽 화살표. 이미지 파일은 배포하지 않는다.
pub fn tray_rgba() -> (Vec<u8>, u32, u32) {
    let mut rgba = vec![0; 32 * 32 * 4];
    for y in 0_i32..32 {
        for x in 0_i32..32 {
            let dx = x as f32 + 0.5 - 16.0;
            let dy = y as f32 + 0.5 - 16.0;
            if dx * dx + dy * dy <= 14.0 * 14.0 {
                let arrow = ((7..=16).contains(&y) && (x - 16).abs() <= y - 7)
                    || ((13..=19).contains(&x) && (16..=25).contains(&y));
                let color = if arrow {
                    [255, 255, 255, 255]
                } else {
                    [255, 204, 102, 255]
                };
                let offset = (y as usize * 32 + x as usize) * 4;
                rgba[offset..offset + 4].copy_from_slice(&color);
            }
        }
    }
    (rgba, 32, 32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;
    #[test]
    fn every_icon_tessellates() {
        for kind in [
            Icon::Waypoint,
            Icon::Portal,
            Icon::Town,
            Icon::Quest,
            Icon::Logout,
            Icon::Trial,
            Icon::Crafting,
            Icon::Dir0,
            Icon::Dir1,
            Icon::Dir2,
            Icon::Dir3,
            Icon::Dir4,
            Icon::Dir5,
            Icon::Dir6,
            Icon::Dir7,
        ] {
            let _ = guide_path(
                kind,
                Bounds::new(point(px(0.0), px(0.0)), gpui::size(px(24.0), px(24.0))),
            );
        }
    }
}
