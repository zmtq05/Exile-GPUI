use crate::datapack::tree_index::Orbits;

use super::data::{Node, TreeData};

pub const LINE_WIDTH: f32 = 10.0;

pub fn position(node: &Node, data: &TreeData, orbits: &Orbits) -> Option<(f32, f32)> {
    let group = data.groups.get(&node.group?)?;
    if node.orbit == 0 {
        return Some((group.x, group.y));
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
    Some((group.x + radius * sin, group.y - radius * cos))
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
