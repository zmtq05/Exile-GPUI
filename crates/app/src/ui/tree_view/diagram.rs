use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use exile_core::{
    datapack::tree_index::Orbits,
    geometry::physical_to_logical,
    tree::{
        data::{NodeKind, TreeData, is_cluster},
        layout::{Bounds as TreeBounds, EdgeGeometry, LINE_WIDTH, bounds, edge_geometry, position},
        sets::TreeDiff,
    },
};
use gpui::{
    App, Bounds, FillOptions, FillRule, Path, PathBuilder, PathStyle, Pixels, Point, ShapedLine,
    SharedString, TextAlign, TextRun, Window, point, px,
};

use crate::{
    overlay::{TREE_CANVAS_MARGIN, tree_canvas_transform},
    ui::theme,
};

const CHANGE_RING_WIDTH: f32 = 8.;

pub(super) struct DrawNode {
    pub(super) x: f32,
    y: f32,
    radius: f32,
    color: usize,
    pub(super) changed: bool,
}

#[derive(PartialEq)]
struct GeometryKey {
    origin: Point<Pixels>,
    scale: u32,
    offset_x: u32,
    offset_y: u32,
}

struct CachedGeometry {
    key: GeometryKey,
    paths: Vec<(Path, usize)>,
}

struct CachedLabels {
    family: SharedString,
    size: Pixels,
    lines: Vec<((f32, f32), Point<Pixels>, ShapedLine)>,
}

pub(super) struct Diagram {
    geometry: RefCell<Option<CachedGeometry>>,
    labels: RefCell<Option<CachedLabels>>,
    pub(super) nodes: Vec<DrawNode>,
    mastery_labels: Vec<((f32, f32), SharedString)>,
    pub(super) changed_count: usize,
    edges: Vec<(EdgeGeometry, usize)>,
    pub(super) bounds: Option<TreeBounds>,
    pub(super) anchor: Option<(f32, f32)>,
}

impl Diagram {
    pub(super) fn new(
        sets: &TreeDiff,
        data: &TreeData,
        orbits: &Orbits,
        changed: Option<&BTreeSet<u32>>,
    ) -> Self {
        let mut nodes = Vec::with_capacity(sets.keep.len() + sets.add.len() + sets.remove.len());
        let mut mastery_labels = Vec::new();
        let mut changed_count = 0;
        let mut visible = BTreeMap::new();
        let mut class_start = None;
        for (color, ids) in [&sets.keep, &sets.add, &sets.remove]
            .into_iter()
            .enumerate()
        {
            for &id in ids {
                let Some(node) = data.nodes.get(&id) else {
                    continue;
                };
                if is_cluster(id, data) {
                    continue;
                }
                let Some(position) = position(node, data, orbits) else {
                    continue;
                };
                let (x, y) = position.point;
                if !x.is_finite() || !y.is_finite() {
                    continue;
                }
                if node.kind == NodeKind::ClassStart && class_start.is_none() {
                    class_start = Some((x, y));
                }
                let changed = changed.is_some_and(|ids| ids.contains(&id));
                changed_count += usize::from(changed);
                visible.insert(id, (position, color));
                if node.kind == NodeKind::Mastery
                    && let Some(ordinal) = sets.mastery_ordinals.get(&id)
                {
                    mastery_labels.push(((x, y), ordinal.to_string().into()));
                }
                nodes.push(DrawNode {
                    x,
                    y,
                    radius: node.kind.radius(),
                    color,
                    changed,
                });
            }
        }
        let mut edges = Vec::new();
        for (&id, (start, start_color)) in &visible {
            for &neighbor in &data.nodes[&id].out {
                if let Some((end, end_color)) = visible.get(&neighbor)
                    && (id < neighbor
                        || (id > neighbor && !data.nodes[&neighbor].out.contains(&id)))
                {
                    edges.push((edge_geometry(start, end), (*start_color).max(*end_color)));
                }
            }
        }
        let node_extents = nodes.iter().flat_map(|node| {
            let radius = node.radius + if node.changed { CHANGE_RING_WIDTH } else { 0. };
            [
                (node.x - radius, node.y - radius),
                (node.x + radius, node.y + radius),
            ]
        });
        let arc_extents = edges
            .iter()
            .filter_map(|(edge, _)| edge.arc_extent())
            .flatten();
        let bounds = bounds(node_extents.chain(arc_extents));
        let anchor = class_start
            .or_else(|| bounds.map(|b| ((b.min_x + b.max_x) * 0.5, (b.min_y + b.max_y) * 0.5)));
        Self {
            geometry: RefCell::default(),
            labels: RefCell::default(),
            nodes,
            mastery_labels,
            changed_count,
            edges,
            bounds,
            anchor,
        }
    }

    pub(super) fn paint(
        &self,
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        phys_scale: Option<f32>,
    ) {
        let Some(bounds) = self.bounds else { return };
        let scale_factor = window.scale_factor();
        let margin = physical_to_logical(TREE_CANVAS_MARGIN, scale_factor);
        let desired = phys_scale.map(|scale| scale / scale_factor);
        let (scale, offset_x, offset_y) = tree_canvas_transform(
            bounds,
            area.size.width.into(),
            area.size.height.into(),
            margin,
            desired,
        );
        if scale <= 0. {
            return;
        }
        let to_canvas = |(x, y): (f32, f32)| {
            area.origin + point(px(x * scale + offset_x), px(y * scale + offset_y))
        };
        let key = GeometryKey {
            origin: area.origin,
            scale: scale.to_bits(),
            offset_x: offset_x.to_bits(),
            offset_y: offset_y.to_bits(),
        };
        {
            let mut geometry = self.geometry.borrow_mut();
            if geometry.as_ref().is_none_or(|cached| cached.key != key) {
                *geometry = Some(CachedGeometry {
                    key,
                    paths: self.build_paths(to_canvas, scale),
                });
            }
            let palette = &cx.global::<theme::Theme>().colors;
            let colors = [
                palette.text,
                theme::TREE_ADD,
                palette.danger,
                palette.warning,
            ];
            let Some(geometry) = geometry.as_ref() else {
                return;
            };
            for (path, index) in &geometry.paths {
                window.paint_path(path.clone(), colors[*index]);
            }
        }

        let font_size = px(NodeKind::Mastery.radius() * scale * 1.4);
        if self.mastery_labels.is_empty() || f32::from(font_size) * scale_factor < 8. {
            return;
        }
        let family = &cx.global::<theme::Theme>().font_family;
        let mut labels = self.labels.borrow_mut();
        if labels
            .as_ref()
            .is_none_or(|cached| cached.family != *family || cached.size != font_size)
        {
            let mut run = TextRun {
                len: 0,
                font: cx.global::<theme::Theme>().font().bold(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let text_system = window.text_system();
            let lines = self
                .mastery_labels
                .iter()
                .filter_map(|(center, text)| {
                    run.len = text.len();
                    let line = text_system.shape_line(
                        text.clone(),
                        font_size,
                        std::slice::from_ref(&run),
                        None,
                    );
                    let glyph_run = line.runs.first()?;
                    let digit_height = text_system.cap_height(glyph_run.font_id, font_size);
                    let offset = point(line.width() * -0.5, digit_height * 0.5 - line.ascent);
                    Some((*center, offset, line))
                })
                .collect();
            *labels = Some(CachedLabels {
                family: family.clone(),
                size: font_size,
                lines,
            });
        }
        let Some(labels) = labels.as_ref() else {
            return;
        };
        for (center, offset, line) in &labels.lines {
            if let Err(error) = line.paint(
                to_canvas(*center) + *offset,
                line.ascent + line.descent,
                TextAlign::Left,
                None,
                window,
                cx,
            ) {
                log::warn!("숙련 효과 번호를 그리지 못했습니다: {error}");
            }
        }
    }

    fn build_paths(
        &self,
        to_canvas: impl Fn((f32, f32)) -> Point<Pixels>,
        scale: f32,
    ) -> Vec<(Path, usize)> {
        let mut lines: [_; 3] = std::array::from_fn(|_| None);
        for (edge, color) in &self.edges {
            let (start, end) = (to_canvas(edge.start), to_canvas(edge.end));
            if start != end {
                let path = lines[*color]
                    .get_or_insert_with(|| PathBuilder::stroke(px(LINE_WIDTH * scale)));
                path.move_to(start);
                if let Some(arc) = edge.arc {
                    let radius = px(arc.radius * scale);
                    path.arc_to(point(radius, radius), px(0.), false, arc.clockwise, end);
                } else {
                    path.line_to(end);
                }
            }
        }
        let mut circles: [_; 3] = std::array::from_fn(|_| None);
        let mut rings = None;
        let ring_width = px(CHANGE_RING_WIDTH * scale);
        for node in &self.nodes {
            let path = circles[node.color].get_or_insert_with(|| {
                PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                    fill_rule: FillRule::NonZero,
                }))
            });
            let p = to_canvas((node.x, node.y));
            let radius = px(node.radius * scale);
            circle(path, p, radius);
            if node.changed {
                let ring = rings.get_or_insert_with(|| PathBuilder::stroke(ring_width));
                circle(ring, p, radius + ring_width * 0.5);
            }
        }
        let mut paths = Vec::new();
        for (color, path) in lines
            .into_iter()
            .enumerate()
            .chain(circles.into_iter().enumerate())
            .chain([(3, rings)])
        {
            if let Some(builder) = path {
                match builder.build() {
                    Ok(path) => paths.push((path, color)),
                    Err(error) => log::warn!("트리 경로를 그리지 못했습니다: {error}"),
                }
            }
        }

        paths
    }
}

fn circle(path: &mut PathBuilder, center: Point<Pixels>, radius: Pixels) {
    let radii = point(radius, radius);
    let left = point(center.x - radius, center.y);
    let right = point(center.x + radius, center.y);
    path.move_to(left);
    path.arc_to(radii, px(0.), false, true, right);
    path.arc_to(radii, px(0.), false, true, left);
    path.close();
}
