use crate::datapack::tree_index::Orbits;

use super::data::{Node, TreeData};

pub const LINE_WIDTH: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodePosition {
    pub point: (f32, f32),
    orbit: Option<OrbitPosition>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct OrbitPosition {
    group: u32,
    orbit: u32,
    center: (f32, f32),
    radius: f32,
    angle: f32,
}

pub fn position(node: &Node, data: &TreeData, orbits: &Orbits) -> Option<NodePosition> {
    let group_id = node.group?;
    let group = data.groups.get(&group_id)?;
    let center = (group.x, group.y);
    if node.orbit == 0 {
        return Some(NodePosition {
            point: center,
            orbit: None,
        });
    }
    let orbit = node.orbit as usize;
    let radius = *data.orbit_radii.get(orbit)?;
    let slots = *data.skills_per_orbit.get(orbit)?;
    if node.orbit_index >= slots {
        return None;
    }
    let index = node.orbit_index as usize;
    let angle = match slots {
        16 => *orbits.o16.get(index)?,
        40 => *orbits.o40.get(index)?,
        _ => 360.0 * node.orbit_index as f32 / slots as f32,
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    Some(NodePosition {
        point: (group.x + radius * sin, group.y - radius * cos),
        orbit: Some(OrbitPosition {
            group: group_id,
            orbit: node.orbit,
            center,
            radius,
            angle,
        }),
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeGeometry {
    pub start: (f32, f32),
    pub end: (f32, f32),
    pub arc: Option<OrbitArc>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitArc {
    pub center: (f32, f32),
    pub radius: f32,
    pub clockwise: bool,
}

pub fn edge_geometry(start: &NodePosition, end: &NodePosition) -> EdgeGeometry {
    let arc = match (start.orbit, end.orbit) {
        (Some(a), Some(b)) if a.group == b.group && a.orbit == b.orbit => {
            let delta = b.angle - a.angle;
            // 정확히 반원이면 원본처럼 0°를 지나는 쪽으로 고정한다.
            let clockwise = if delta.abs() < 180.0 {
                delta >= 0.0
            } else {
                delta < 0.0
            };
            Some(OrbitArc {
                center: a.center,
                radius: a.radius,
                clockwise,
            })
        }
        _ => None,
    };
    EdgeGeometry {
        start: start.point,
        end: end.point,
        arc,
    }
}

impl EdgeGeometry {
    /// 호의 획을 감싸는 두 모서리. 직선은 양 끝 노드의 범위를 벗어나지 않는다.
    pub fn arc_extent(&self) -> Option<[(f32, f32); 2]> {
        let OrbitArc {
            center: (cx, cy),
            radius,
            clockwise,
        } = self.arc?;
        if self.start == self.end {
            return None;
        }
        let ((ax, ay), (bx, by)) = if clockwise {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        };
        // 짧은 시계 방향 호가 각 축의 극점을 지나면 그 극점까지 넓힌다.
        let left = if ay >= cy && by <= cy {
            cx - radius
        } else {
            ax.min(bx)
        };
        let top = if ax <= cx && bx >= cx {
            cy - radius
        } else {
            ay.min(by)
        };
        let right = if ay <= cy && by >= cy {
            cx + radius
        } else {
            ax.max(bx)
        };
        let bottom = if ax >= cx && bx <= cx {
            cy + radius
        } else {
            ay.max(by)
        };
        let pad = LINE_WIDTH * 0.5;
        Some([(left - pad, top - pad), (right + pad, bottom + pad)])
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

pub fn bounds(points: impl IntoIterator<Item = (f32, f32)>) -> Option<Bounds> {
    let mut points = points.into_iter();
    let (x, y) = points.next()?;
    let mut bounds = Bounds {
        min_x: x,
        min_y: y,
        max_x: x,
        max_y: y,
    };
    for (x, y) in points {
        bounds.min_x = bounds.min_x.min(x);
        bounds.min_y = bounds.min_y.min(y);
        bounds.max_x = bounds.max_x.max(x);
        bounds.max_y = bounds.max_y.max(y);
    }
    Some(bounds)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub scale: f32,
    pub offset_x: f32,
    pub offset_y: f32,
}

/// 여백 안에 도식을 맞춘다. 화면 좌표는 `트리 좌표 * scale + offset`이다.
pub fn fit(bounds: Bounds, width: f32, height: f32, margin: f32) -> Fit {
    let span_x = bounds.max_x - bounds.min_x;
    let span_y = bounds.max_y - bounds.min_y;
    let scale_x = || (width - 2.0 * margin).max(0.0) / span_x;
    let scale_y = || (height - 2.0 * margin).max(0.0) / span_y;
    let scale = match (span_x > 0.0, span_y > 0.0) {
        (true, true) => scale_x().min(scale_y()),
        (true, false) => scale_x(),
        (false, true) => scale_y(),
        (false, false) => 1.0,
    };
    Fit {
        scale,
        offset_x: (width - span_x * scale) * 0.5 - bounds.min_x * scale,
        offset_y: (height - span_y * scale) * 0.5 - bounds.min_y * scale,
    }
}
