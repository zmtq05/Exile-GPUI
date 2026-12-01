//! 클릭 통과 트리 도식. 자료·입력·배치는 앱의 전경 조정 작업이 소유한다.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    datapack::tree_index::Orbits,
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect, physical_to_logical},
    input::{Action, ActionKey, ActionPhase, Mode},
    state::{
        DEFAULT_TREE_SCALE, TREE_OPACITY_MAX, TREE_OPACITY_MIN, TREE_SCALE_MAX, TREE_SCALE_MIN,
        validate_tree_selection,
    },
    tree::{
        data::{NodeKind, TreeData, is_cluster},
        layout::{Bounds as TreeBounds, EdgeGeometry, LINE_WIDTH, bounds, edge_geometry, position},
        sets::{TreeDiff, ascendancy_views, diff},
        stage::{StagePair, pair, step},
        version::{TreeRef, changed_nodes, resolve},
    },
};
use exile_platform::{
    game,
    hook::{HookHandle, MouseButton},
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::{
    App, AsyncApp, Bounds, Context, Entity, FillOptions, FillRule, PathBuilder, PathStyle, Pixels,
    Point, Render, Rgba, SharedString, TextAlign, TextRun, Window, canvas, div, font, point,
    prelude::*, px,
};

use super::{SessionModel, theme};
use crate::{
    overlay::{
        OverlayWindow, TREE_CANVAS_MARGIN, adopt_overlay, open_hidden_overlay,
        place_overlay_and_measure, tree_anchor_screen, tree_canvas_transform, tree_drag_rect,
        tree_header_rect, tree_physical_scale, tree_rect_for_anchor, tree_rect_for_size,
        tree_window_size,
    },
    session::{NoticeLevel, Session, UiNotice},
    tree_cache::{TreeCache, TreeLoaded},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeScreen {
    Main,
    Ascendancy(u8),
}

impl TreeScreen {
    fn ascendancy_index(n: u8) -> Option<usize> {
        (1..=4).contains(&n).then(|| usize::from(n - 1))
    }
}

const COLORS: [gpui::Rgba; 3] = [theme::TREE_KEEP, theme::TREE_ADD, theme::TREE_REMOVE];
const CHANGE_RING_WIDTH: f32 = 8.;
const STRIP_BACKGROUND: Rgba = Rgba {
    a: 0.72,
    ..theme::BACKGROUND
};
const HEADER_PADDING: f32 = 8.;
const OPACITY_STEP: u8 = 5;
const SCALE_STEP: u8 = 2;

pub(crate) fn step_tree_opacity(current: u8, up: bool) -> u8 {
    if up {
        current.saturating_add(OPACITY_STEP).min(TREE_OPACITY_MAX)
    } else {
        current.saturating_sub(OPACITY_STEP).max(TREE_OPACITY_MIN)
    }
}

pub(crate) fn step_tree_scale(current: u8, up: bool) -> u8 {
    if up {
        current.saturating_add(SCALE_STEP).min(TREE_SCALE_MAX)
    } else {
        current.saturating_sub(SCALE_STEP).max(TREE_SCALE_MIN)
    }
}

struct DrawNode {
    x: f32,
    y: f32,
    radius: f32,
    color: usize,
    changed: bool,
}

struct Diagram {
    nodes: Vec<DrawNode>,
    mastery_labels: Vec<((f32, f32), SharedString)>,
    changed_count: usize,
    edges: Vec<(EdgeGeometry, usize)>,
    bounds: Option<TreeBounds>,
    anchor: Option<(f32, f32)>,
}

impl Diagram {
    fn new(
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
                if x.is_finite() && y.is_finite() {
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
            nodes,
            mastery_labels,
            changed_count,
            edges,
            bounds,
            anchor,
        }
    }

    fn paint(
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
        // 색마다 경로 하나를 만들고, 선을 먼저 그려 노드 원이 선 끝을 덮게 한다.
        let mut lines: [_; 3] = std::array::from_fn(|_| None);
        for (edge, color) in &self.edges {
            let (start, end) = (to_canvas(edge.start), to_canvas(edge.end));
            if start != end {
                let path = lines[*color]
                    .get_or_insert_with(|| PathBuilder::stroke(px(LINE_WIDTH * scale)));
                path.move_to(start);
                if let Some(arc) = edge.arc {
                    let radius = px(arc.radius * scale);
                    // 끝점에 적용한 변환이 arc_to가 복원하는 중심에도 적용된다.
                    // 화면의 y축은 아래로 증가하므로 Lyon의 양의 sweep은 시계 방향이다.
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
        for (path, color) in lines
            .into_iter()
            .zip(COLORS)
            .chain(circles.into_iter().zip(COLORS))
            .chain([(rings, theme::WARNING)])
        {
            if let Some(builder) = path {
                match builder.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(error) => log::warn!("트리 경로를 그리지 못했습니다: {error}"),
                }
            }
        }

        let font_size = px(NodeKind::Mastery.radius() * scale * 1.4);
        if self.mastery_labels.is_empty() || f32::from(font_size) * scale_factor < 8. {
            return;
        }
        let mut run = TextRun {
            len: 0,
            font: font(cx.global::<theme::Theme>().font_family.clone()).bold(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        for &(center, ref text) in &self.mastery_labels {
            run.len = text.len();
            let text_system = window.text_system();
            let line =
                text_system.shape_line(text.clone(), font_size, std::slice::from_ref(&run), None);
            let Some(glyph_run) = line.runs.first() else {
                continue;
            };
            let digit_height = text_system.cap_height(glyph_run.font_id, font_size);
            // 행 상자가 아닌 숫자 높이가 노드 가운데에 오도록 기준선을 맞춘다.
            let origin =
                to_canvas(center) + point(line.width() * -0.5, digit_height * 0.5 - line.ascent);
            if let Err(error) = line.paint(
                origin,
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

fn selected_tree(session: &Session, stage: Option<u32>) -> Result<(StagePair, TreeRef), UiNotice> {
    if session.game() == Game::Poe2 {
        return Err(tree_notice("PoE2에서는 게임 안 빌드 플래너를 사용하세요"));
    }
    let pob = session
        .active_pob()
        .ok_or_else(|| tree_notice("PoB가 없습니다"))?;
    let state = session.active_state();
    validate_tree_selection(&state.tree_selection, pob)
        .map_err(|_| tree_notice("트리 선택이 PoB와 맞지 않습니다"))?;
    let pair = pair(stage.unwrap_or(state.tree_stage), &state.tree_selection)
        .ok_or_else(|| tree_notice("선택한 트리가 없습니다"))?;
    let tref = resolve(&pob.specs[pair.cur].tree_version, session.pack()).map_err(tree_notice)?;
    if pair
        .prev
        .is_some_and(|prev| pob.specs[prev].tree_version != pob.specs[pair.cur].tree_version)
    {
        return Err(tree_notice("이전 트리 스펙의 버전이 현재와 다릅니다"));
    }
    if session.pack().orbits.is_none() {
        return Err(tree_notice("데이터 팩에 트리 각도 자료가 없습니다"));
    }
    Ok((pair, tref))
}

fn tree_notice(text: impl ToString) -> UiNotice {
    UiNotice::new("tree", text.to_string(), NoticeLevel::Error)
}

fn league_label(version: &str) -> impl fmt::Display + '_ {
    fmt::from_fn(move |f| match version.split_once('_') {
        Some((major, minor)) => write!(f, "{major}.{minor}"),
        None => f.write_str(version),
    })
}

fn header_warnings(missing: usize, changed: usize, legacy: bool) -> [Option<SharedString>; 3] {
    [
        (missing > 0).then(|| format!("누락 {missing}").into()),
        (changed > 0).then(|| format!("변경 {changed}").into()),
        (legacy && (changed > 0 || missing > 0)).then(|| "새 PoB 필요".into()),
    ]
}

struct StageDiagram {
    main: Rc<Diagram>,
    title: SharedString,
    counter: SharedString,
    replacement: Option<SharedString>,
    warnings: [Option<SharedString>; 3],
}

struct TreeView {
    data: Arc<TreeData>,
    cur: usize,
    stage: StageDiagram,
    ascendancy: [Option<Rc<Diagram>>; 4],
    held: Vec<TreeScreen>,
    opacity: u8,
    tree_scale: u8,
    client_height: u32,
}

impl TreeView {
    fn new(
        session: &Session,
        pair: StagePair,
        tref: &TreeRef,
        data: Arc<TreeData>,
        opacity: u8,
        tree_scale: u8,
        client_height: u32,
    ) -> Self {
        let changed = changed_nodes(tref, session.pack());
        Self {
            stage: Self::stage(session, pair, tref, &data, changed),
            cur: pair.cur,
            ascendancy: Self::ascendancy(session, pair.cur, &data, changed),
            data,
            held: Vec::new(),
            opacity: opacity.clamp(TREE_OPACITY_MIN, TREE_OPACITY_MAX),
            tree_scale: tree_scale.clamp(TREE_SCALE_MIN, TREE_SCALE_MAX),
            client_height,
        }
    }

    fn set_stage(
        &mut self,
        session: &Session,
        pair: StagePair,
        tref: &TreeRef,
        data: Arc<TreeData>,
    ) {
        let changed = changed_nodes(tref, session.pack());
        self.stage = Self::stage(session, pair, tref, &data, changed);
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let old = std::mem::replace(&mut self.cur, pair.cur);
        if !Arc::ptr_eq(&self.data, &data)
            || specs[old].tree_version != specs[pair.cur].tree_version
        {
            self.ascendancy = Self::ascendancy(session, pair.cur, &data, changed);
            self.held.retain(|screen| match *screen {
                TreeScreen::Ascendancy(n) => self.ascendancy[usize::from(n - 1)].is_some(),
                _ => true,
            });
            self.data = data;
        }
    }

    fn stage(
        session: &Session,
        pair: StagePair,
        tref: &TreeRef,
        data: &TreeData,
        changed: Option<&BTreeSet<u32>>,
    ) -> StageDiagram {
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let orbits = session.pack().orbits.as_ref().expect("검사한 각도 자료");
        let prev = pair.prev.map(|index| &specs[index]);
        let cur = &specs[pair.cur];
        let sets = diff(prev, cur, data);
        let main = Diagram::new(&sets, data, orbits, changed);
        let warnings = header_warnings(sets.missing, main.changed_count, tref.legacy.is_some());
        StageDiagram {
            main: Rc::new(main),
            title: if cur.title.contains(['\r', '\n']) {
                cur.title.replace(['\r', '\n'], " ").into()
            } else {
                cur.title.as_str().into()
            },
            counter: format!("{}/{}", pair.position + 1, pair.count).into(),
            replacement: tref.legacy.as_deref().map(|legacy| {
                format!("{} → {}", league_label(legacy), league_label(&tref.version)).into()
            }),
            warnings,
        }
    }

    fn ascendancy(
        session: &Session,
        cur: usize,
        data: &TreeData,
        changed: Option<&BTreeSet<u32>>,
    ) -> [Option<Rc<Diagram>>; 4] {
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let version = &specs[cur].tree_version;
        let orbits = session.pack().orbits.as_ref().expect("검사한 각도 자료");
        ascendancy_views(specs.iter().filter(|s| &s.tree_version == version), data)
            .map(|view| view.map(|sets| Rc::new(Diagram::new(&sets, data, orbits, changed))))
    }

    fn hold(&mut self, screen: TreeScreen, phase: ActionPhase) -> bool {
        match phase {
            ActionPhase::Press => {
                if let TreeScreen::Ascendancy(n) = screen
                    && TreeScreen::ascendancy_index(n).is_none_or(|i| self.ascendancy[i].is_none())
                {
                    return false;
                }
                self.held.retain(|&held| held != screen);
                self.held.push(screen);
                true
            }
            ActionPhase::Release => {
                let was_visible = self.held.last() == Some(&screen);
                self.held.retain(|&held| held != screen);
                was_visible
            }
            _ => false,
        }
    }

    fn screen(&self) -> TreeScreen {
        self.held.last().copied().unwrap_or(TreeScreen::Main)
    }
}

impl Render for TreeView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let diagram = Rc::clone(match self.screen() {
            TreeScreen::Main => &self.stage.main,
            TreeScreen::Ascendancy(n) => self.ascendancy[usize::from(n - 1)]
                .as_ref()
                .expect("선택한 전직 화면"),
        });
        let phys_scale = Some(tree_physical_scale(self.client_height, self.tree_scale));
        div()
            .size_full()
            .overflow_hidden()
            .opacity(f32::from(self.opacity) / 100.)
            .child(
                canvas(
                    |_, _, _| (),
                    move |area, (), window, cx| diagram.paint(area, window, cx, phys_scale),
                )
                .size_full(),
            )
    }
}

struct TreeHeaderView {
    tree: Entity<TreeView>,
}

impl TreeHeaderView {
    fn gap(tree: &TreeView) -> f32 {
        if tree.stage.replacement.is_some() {
            4.
        } else {
            theme::GAP
        }
    }

    fn labels(tree: &TreeView) -> impl Iterator<Item = (SharedString, Option<Rgba>)> + '_ {
        let mode = match tree.screen() {
            TreeScreen::Main => None,
            TreeScreen::Ascendancy(n) => {
                Some(["전직 1", "전직 2", "전직 3", "전직 4"][usize::from(n - 1)])
            }
        };
        mode.into_iter()
            .map(|text| (text.into(), Some(theme::MUTED_TEXT)))
            .chain([(tree.stage.title.clone(), None)])
            .chain(
                tree.stage
                    .replacement
                    .iter()
                    .chain([&tree.stage.counter])
                    .map(|text| (text.clone(), Some(theme::MUTED_TEXT))),
            )
            .chain(
                tree.stage
                    .warnings
                    .iter()
                    .flatten()
                    .map(|text| (text.clone(), Some(theme::WARNING))),
            )
    }

    fn content_width(tree: &TreeView, window: &Window, cx: &App, scale: f32) -> u32 {
        let theme = cx.global::<theme::Theme>();
        let font_size = theme.px(theme::FONT_SIZE, scale);
        let gap = theme.px(Self::gap(tree), scale);
        let mut width = theme.px(2. * HEADER_PADDING, scale);
        let mut run = TextRun {
            len: 0,
            font: font(theme.font_family.clone()),
            color: theme::TEXT.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        for (index, (text, _)) in Self::labels(tree).enumerate() {
            if index != 0 {
                width += gap;
            }
            if !text.is_empty() {
                run.len = text.len();
                // GPUI의 텍스트 요소와 같이 각 줄의 논리 너비를 올림한다.
                width += window
                    .text_system()
                    .layout_line(text, font_size, std::slice::from_ref(&run), None)
                    .width
                    .ceil();
            }
        }
        (f32::from(width) * scale).ceil() as u32
    }
}

impl Render for TreeHeaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.tree.read(cx);
        let theme = cx.global::<theme::Theme>();
        let scale = window.scale_factor();
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(theme.px(Self::gap(tree), scale))
            .px(theme.px(HEADER_PADDING, scale))
            .bg(STRIP_BACKGROUND)
            .rounded(theme::px(3., scale))
            .opacity(f32::from(tree.opacity) / 100.)
            .font_family(theme.font_family.clone())
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(theme::FONT_SIZE * 1.35, scale))
            .text_color(theme::TEXT)
            .whitespace_nowrap()
            .children(Self::labels(tree).map(|(text, color)| {
                let label = div().child(text);
                match color {
                    Some(color) => label.flex_shrink_0().text_color(color),
                    None => label.flex_1().min_w_0().truncate(),
                }
            }))
    }
}

pub(crate) trait TreeInput {
    fn ticket(&self) -> u64;
    fn enter(&self, ticket: u64) -> bool;
}

impl TreeInput for HookHandle {
    fn ticket(&self) -> u64 {
        self.mode_ticket()
    }
    fn enter(&self, ticket: u64) -> bool {
        self.enter_tree(ticket)
    }
}

pub(crate) struct TreeTarget<'a> {
    pub hook: &'a dyn TreeInput,
    pub pid: u32,
    pub client: PhysicalRect,
    pub scale: f32,
    pub generation: u64,
    pub saved: Option<PhysicalRect>,
    pub opacity: u8,
    pub tree_scale: u8,
    pub font_size: u8,
}

pub(crate) enum TreeButtonAction {
    Moved(PhysicalRect),
    Reset { rect: PhysicalRect, scale: u8 },
}

struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
    next: Instant,
}

impl Drag {
    fn button(
        active: &mut Option<Self>,
        rect: PhysicalRect,
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
        client: PhysicalRect,
        default_size: (u32, u32),
    ) -> Option<TreeButtonAction> {
        match (button, down) {
            (MouseButton::Right, true) => {
                *active = Some(Self {
                    start: point,
                    rect,
                    next: Instant::now() + Duration::from_millis(16),
                });
                None
            }
            (MouseButton::Right, false) => {
                let drag = active.take()?;
                Some(TreeButtonAction::Moved(tree_drag_rect(
                    drag.rect, drag.start, point,
                )))
            }
            (MouseButton::Middle, true) => {
                *active = None;
                Some(TreeButtonAction::Reset {
                    rect: tree_rect_for_size(client, None, default_size),
                    scale: DEFAULT_TREE_SCALE,
                })
            }
            (MouseButton::Middle, false) => None,
        }
    }
}

struct TreeWindow {
    window: OverlayWindow<TreeView>,
    header: OverlayWindow<TreeHeaderView>,
    header_rect: Option<PhysicalRect>,
    header_width: Option<u32>,
    header_font: (u8, f32),
    rect: PhysicalRect,
    bounds: Option<TreeBounds>,
    anchor: Option<(f32, f32)>,
    client_height: u32,
    tree_scale: u8,
    visible: bool,
    hide_keys: u8,
    drag: Option<Drag>,
}

impl TreeWindow {
    // 모든 native 호출은 창 조정 작업의 App 대여 밖에서 실행한다.
    fn open(
        cx: &mut AsyncApp,
        view: TreeView,
        target: &TreeTarget<'_>,
        ticket: u64,
    ) -> anyhow::Result<Option<Self>> {
        let bounds = view.stage.main.bounds;
        let anchor = view.stage.main.anchor;
        let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
        let size = tree_window_size(bounds, phys_scale);
        let rect = tree_rect_for_size(target.client, target.saved, size);
        let opened = cx.update(|cx| open_hidden_overlay(cx, rect, target.scale, |_, _| view))?;
        let header = opened
            .handle()
            .update(cx, |tree, window, cx| {
                (
                    cx.entity(),
                    TreeHeaderView::content_width(tree, window, cx, target.scale),
                )
            })
            .and_then(|(tree, width)| {
                let rect = tree_header_rect(target.client, width, target.font_size);
                cx.update(|cx| {
                    open_hidden_overlay(cx, rect, target.scale, |_, _| TreeHeaderView { tree })
                })
                .map(|header| (header, width, rect))
            });
        let (header, header_width, header_rect) = match header {
            Ok(header) => header,
            Err(error) => {
                opened.close(cx);
                return Err(error);
            }
        };
        let mut tree = Self {
            window: opened,
            header,
            header_rect: None,
            header_width: Some(header_width),
            header_font: (target.font_size, target.scale),
            rect,
            bounds,
            anchor,
            client_height: target.client.height,
            tree_scale: target.tree_scale,
            visible: false,
            hide_keys: 0,
            drag: None,
        };
        let hwnd = tree.window.hwnd();
        let header_hwnd = tree.header.hwnd();
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive)
            .and_then(|()| adopt_overlay(header_hwnd, WindowMode::Passive))
        {
            tree.close(cx);
            return Err(error);
        }
        if place_overlay_and_measure(hwnd, rect) != Some(rect) {
            tree.close(cx);
            anyhow::bail!("트리 도식 창을 요청한 위치에 배치하지 못했습니다");
        }
        if game::foreground_pid() != Some(target.pid) || target.hook.ticket() != ticket {
            tree.close(cx);
            return Ok(None);
        }
        tree.show();
        tree.place_header(header_rect);
        if !target.hook.enter(ticket) {
            tree.close(cx);
            return Ok(None);
        }
        Ok(Some(tree))
    }

    fn show(&mut self) {
        window::show(self.window.hwnd());
        self.visible = true;
    }

    fn place_header(&mut self, rect: PhysicalRect) -> bool {
        if self.header_rect == Some(rect) {
            return false;
        }
        let hwnd = self.header.hwnd();
        let hidden = self.header_rect.is_none();
        let result = window::place_now(hwnd, rect).and_then(|()| {
            if hidden {
                window::try_show(hwnd)
            } else {
                Ok(())
            }
        });
        if let Err(error) = result {
            log::warn!("트리 도식 헤더를 배치하거나 표시하지 못했습니다: {error}");
            window::hide(hwnd);
            self.header_rect = None;
            return false;
        }
        self.header_rect = Some(rect);
        hidden
    }

    fn sync_header(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>) -> bool {
        let header_font = (target.font_size, target.scale);
        let width = match self.header_width {
            Some(width) if self.header_font == header_font => width,
            _ => match self.header.handle().update(cx, |header, window, cx| {
                TreeHeaderView::content_width(header.tree.read(cx), window, cx, target.scale)
            }) {
                Ok(width) => {
                    self.header_width = Some(width);
                    self.header_font = header_font;
                    width
                }
                Err(error) => {
                    log::warn!("트리 도식 헤더 너비를 갱신하지 못했습니다: {error}");
                    self.hide_header();
                    return false;
                }
            },
        };
        self.place_header(tree_header_rect(target.client, width, target.font_size))
    }

    fn hide_header(&mut self) {
        if self.header_rect.take().is_some() {
            window::hide(self.header.hwnd());
        }
    }

    fn hide(&mut self) {
        self.hide_header();
        if std::mem::replace(&mut self.visible, false) {
            window::hide(self.window.hwnd());
        }
    }

    fn update_layout(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>, scale: u8) -> bool {
        if self.client_height == target.client.height && self.tree_scale == scale {
            return false;
        }
        self.client_height = target.client.height;
        self.tree_scale = scale;
        if let Err(error) = self.window.handle().update(cx, |view, _, cx| {
            view.client_height = target.client.height;
            view.tree_scale = scale;
            cx.notify();
        }) {
            log::warn!("트리 도식 크기를 갱신하지 못했습니다: {error}");
        }
        true
    }

    fn place_final(
        &mut self,
        cx: &mut AsyncApp,
        target: &TreeTarget<'_>,
        rect: PhysicalRect,
        scale: u8,
    ) -> Option<PhysicalRect> {
        // 숨김 중에는 1×1 HWND를 건드리지 않고, 재표시할 사각형을 기록한다.
        let place = self.visible && self.hide_keys == 0;
        let actual = if place {
            place_overlay_and_measure(self.window.hwnd(), rect)?
        } else {
            rect
        };
        if let Some(drag) = &mut self.drag {
            // 끄는 중 단계가 바뀌었다면 다음 드래그 샘플이 변경된 크기와 위치를 유지한다.
            drag.rect = tree_drag_rect(
                PhysicalRect {
                    width: actual.width,
                    height: actual.height,
                    ..drag.rect
                },
                PhysicalPoint {
                    x: self.rect.x,
                    y: self.rect.y,
                },
                PhysicalPoint {
                    x: actual.x,
                    y: actual.y,
                },
            );
        }
        self.rect = actual;
        self.update_layout(cx, target, scale);
        Some(actual)
    }

    fn sync(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>) -> anyhow::Result<bool> {
        let layout_changed = self.update_layout(cx, target, target.tree_scale);
        let now = Instant::now();
        let rect = if let Some(drag) = &mut self.drag {
            if now >= drag.next {
                drag.next = now + Duration::from_millis(16);
                cursor_physical().map_or(self.rect, |cursor| {
                    tree_drag_rect(drag.rect, drag.start, cursor)
                })
            } else {
                self.rect
            }
        } else {
            let size = if layout_changed {
                let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
                tree_window_size(self.bounds, phys_scale)
            } else {
                // 최종 배치에서 실측한 크기를 주기적인 sync가 덮어쓰지 않는다.
                (self.rect.width, self.rect.height)
            };
            tree_rect_for_size(target.client, target.saved, size)
        };
        let moved = self.rect != rect;
        self.rect = rect;
        if self.hide_keys > 0 {
            self.hide();
            return Ok(false);
        }
        let hwnd = self.window.hwnd();
        let raised = !self.visible;
        if raised {
            let Some(actual) = place_overlay_and_measure(hwnd, rect) else {
                anyhow::bail!("트리 도식 창의 복원 위치를 확인하지 못했습니다");
            };
            self.rect = actual;
            if game::foreground_pid() != Some(target.pid) {
                return Ok(false);
            }
            self.show();
        } else if moved {
            window::place(hwnd, rect);
            window::flush_deferred();
        }
        Ok(self.sync_header(cx, target) || raised)
    }

    fn close(mut self, cx: &mut AsyncApp) {
        self.hide();
        self.header.close(cx);
        self.window.close(cx);
    }
}

struct PendingTree {
    stage: Option<u32>,
    pair: StagePair,
    tref: TreeRef,
    generation: u64,
    ticket: u64,
}

/// 도식·헤더 창 한 쌍과 요청 하나를 전경 작업과 함께 소유한다.
pub(crate) struct TreeOverlay {
    cache: TreeCache,
    pending: Option<PendingTree>,
    window: Option<TreeWindow>,
    raised: bool,
}

impl TreeOverlay {
    pub(crate) fn new(notify: impl Fn(TreeLoaded) + Send + Sync + 'static) -> Self {
        Self {
            cache: TreeCache::new(notify),
            pending: None,
            window: None,
            raised: false,
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.window.is_some() || self.pending.is_some()
    }

    pub(crate) fn displayed(&self) -> bool {
        self.window.is_some()
    }

    pub(crate) fn open(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        target: &TreeTarget<'_>,
        ticket: u64,
    ) -> Result<(), UiNotice> {
        self.request(cx, model, None, target, ticket).map(|_| ())
    }

    fn request(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        stage: Option<u32>,
        target: &TreeTarget<'_>,
        ticket: u64,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        if target.hook.ticket() != ticket {
            return Ok(None);
        }
        let (pair, tref) = model.read_with(cx, |m, _| selected_tree(&m.session, stage))?;
        let request = PendingTree {
            stage,
            pair,
            tref,
            generation: target.generation,
            ticket,
        };
        if let Some(data) = self.cache.get_or_load(&request.tref, cx) {
            self.pending = None;
            self.apply(cx, model, request, data, target)
        } else {
            self.pending = Some(request);
            Ok(None)
        }
    }

    pub(crate) fn loaded(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        loaded: TreeLoaded,
        target: &TreeTarget<'_>,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| p.generation == target.generation && p.ticket == target.hook.ticket())
        {
            self.cancel_load();
            return Ok(None);
        }
        let Some(data) = self.cache.finish(loaded) else {
            return Ok(None);
        };
        let request = self.pending.take().expect("기다리는 트리 요청");
        self.apply(cx, model, request, data.map_err(tree_notice)?, target)
    }

    fn apply(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        request: PendingTree,
        data: Arc<TreeData>,
        target: &TreeTarget<'_>,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        let PendingTree {
            stage,
            pair,
            tref,
            ticket,
            ..
        } = request;
        if let Some(stage) = stage {
            let Some(window) = &mut self.window else {
                return Ok(None);
            };
            let old_bounds = window.bounds;
            let old_anchor = window.anchor;
            let (new_bounds, new_anchor) = window
                .window
                .handle()
                .update(cx, |view, _, cx| {
                    model.update(cx, |m, cx| {
                        m.session.set_tree_stage(stage)?;
                        view.set_stage(&m.session, pair, &tref, data);
                        cx.notify();
                        Ok(())
                    })?;
                    cx.notify();
                    Ok((view.stage.main.bounds, view.stage.main.anchor))
                })
                .map_err(tree_notice)??;
            window.bounds = new_bounds;
            window.anchor = new_anchor;
            window.header_width = None;
            let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
            let old_rect = window.rect;
            let next_rect = match (old_bounds, old_anchor, new_bounds, new_anchor) {
                (Some(ob), Some(oa), Some(nb), Some(na))
                    if (oa.0 - na.0).abs() < 1e-2 && (oa.1 - na.1).abs() < 1e-2 =>
                {
                    let screen = tree_anchor_screen(old_rect, ob, phys_scale, oa);
                    tree_rect_for_anchor(nb, phys_scale, na, screen)
                }
                _ => {
                    let size = tree_window_size(new_bounds, phys_scale);
                    tree_rect_for_size(old_rect, None, size)
                }
            };
            Ok(window.place_final(cx, target, next_rect, target.tree_scale))
        } else {
            let view = model.read_with(cx, |m, _| {
                TreeView::new(
                    &m.session,
                    pair,
                    &tref,
                    data,
                    target.opacity,
                    target.tree_scale,
                    target.client.height,
                )
            });
            self.window = TreeWindow::open(cx, view, target, ticket).map_err(tree_notice)?;
            self.raised = self.window.is_some();
            Ok(None)
        }
    }

    pub(crate) fn handles(key: ActionKey) -> bool {
        matches!(
            key,
            ActionKey::TreePrev
                | ActionKey::TreeNext
                | ActionKey::TreeAscendancy(_)
                | ActionKey::TreeHide
                | ActionKey::TreeClose
        )
    }

    pub(crate) fn action(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        action: Action,
        target: &TreeTarget<'_>,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        let Some(window) = &mut self.window else {
            return Ok(None);
        };
        let screen = match action.key {
            ActionKey::TreeAscendancy(n) => TreeScreen::Ascendancy(n),
            ActionKey::TreeHide => {
                match action.phase {
                    ActionPhase::Press => window.hide_keys = window.hide_keys.saturating_add(1),
                    ActionPhase::Release => window.hide_keys = window.hide_keys.saturating_sub(1),
                    _ => {}
                }
                return Ok(None);
            }
            ActionKey::TreePrev | ActionKey::TreeNext if action.phase == ActionPhase::Press => {
                let stage = model.read_with(cx, |m, _| {
                    let state = m.session.active_state();
                    let base = self
                        .pending
                        .as_ref()
                        .and_then(|p| p.stage)
                        .unwrap_or(state.tree_stage);
                    step(
                        base,
                        &state.tree_selection,
                        action.key == ActionKey::TreeNext,
                    )
                });
                if let Some(stage) = stage {
                    return self.request(cx, model, Some(stage), target, target.hook.ticket());
                }
                return Ok(None);
            }
            // Esc·게임 트리 키는 훅이 ModeEnded를 먼저 보낸다.
            _ => return Ok(None),
        };
        let changed = window
            .window
            .handle()
            .update(cx, |view, _, cx| {
                let changed = view.hold(screen, action.phase);
                if changed {
                    cx.notify();
                }
                changed
            })
            .map_err(tree_notice)?;
        if changed {
            window.header_width = None;
        }
        Ok(None)
    }

    pub(crate) fn button(
        &mut self,
        cx: &mut AsyncApp,
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
        target: &TreeTarget<'_>,
    ) -> Option<TreeButtonAction> {
        let window = self.window.as_mut()?;
        let default_phys = tree_physical_scale(target.client.height, DEFAULT_TREE_SCALE);
        let default_size = tree_window_size(window.bounds, default_phys);
        let result = Drag::button(
            &mut window.drag,
            window.rect,
            button,
            down,
            point,
            target.client,
            default_size,
        )?;
        match result {
            TreeButtonAction::Moved(rect) => {
                let phys = tree_physical_scale(target.client.height, target.tree_scale);
                let (width, height) = tree_window_size(window.bounds, phys);
                window
                    .place_final(
                        cx,
                        target,
                        PhysicalRect {
                            width,
                            height,
                            ..rect
                        },
                        target.tree_scale,
                    )
                    .map(TreeButtonAction::Moved)
            }
            TreeButtonAction::Reset { rect, scale } => {
                let rect = window.place_final(cx, target, rect, scale)?;
                Some(TreeButtonAction::Reset { rect, scale })
            }
        }
    }

    pub(crate) fn zoom(
        &mut self,
        cx: &mut AsyncApp,
        target: &TreeTarget<'_>,
        up: bool,
    ) -> Option<(u8, PhysicalRect)> {
        let window = self.window.as_mut()?;
        if window.drag.is_some() {
            return None;
        }
        let next_scale = step_tree_scale(target.tree_scale, up);
        if next_scale == target.tree_scale {
            return None;
        }
        let old_phys = tree_physical_scale(target.client.height, target.tree_scale);
        let new_phys = tree_physical_scale(target.client.height, next_scale);
        let old_rect = window.rect;
        let new_rect = if let (Some(bounds), Some(anchor)) = (window.bounds, window.anchor) {
            let screen = tree_anchor_screen(old_rect, bounds, old_phys, anchor);
            tree_rect_for_anchor(bounds, new_phys, anchor, screen)
        } else {
            let new_size = tree_window_size(window.bounds, new_phys);
            tree_rect_for_size(target.client, target.saved, new_size)
        };
        let rect = window.place_final(cx, target, new_rect, next_scale)?;
        Some((next_scale, rect))
    }

    pub(crate) fn set_opacity(&self, cx: &mut AsyncApp, current: u8, up: bool) -> Option<u8> {
        let window = self.window.as_ref()?;
        let next = step_tree_opacity(current, up);
        if next == current {
            return None;
        }
        if let Err(error) = window.window.handle().update(cx, |view, _, cx| {
            view.opacity = next;
            cx.notify();
        }) {
            log::warn!("트리 투명도를 갱신하지 못했습니다: {error}");
            return None;
        }
        Some(next)
    }

    pub(crate) fn sync(
        &mut self,
        cx: &mut AsyncApp,
        target: &TreeTarget<'_>,
    ) -> anyhow::Result<bool> {
        let raised = match &mut self.window {
            Some(window) => window.sync(cx, target)?,
            None => false,
        };
        Ok(std::mem::take(&mut self.raised) || raised)
    }

    pub(crate) fn drag_delay(&self) -> Option<Duration> {
        Some(
            self.window
                .as_ref()?
                .drag
                .as_ref()?
                .next
                .saturating_duration_since(Instant::now()),
        )
    }

    fn cancel_load(&mut self) {
        self.pending = None;
        self.cache.cancel();
    }

    pub(crate) fn close(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        self.cancel_load();
        if let Some(window) = self.window.take() {
            if let Some(hook) = hook.filter(|hook| hook.mode() == Mode::Tree) {
                hook.set_mode(Mode::Default);
            }
            window.close(cx);
        }
        self.raised = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::pob::TreeSpec;

    fn spec(nodes: &[u32]) -> TreeSpec {
        TreeSpec {
            title: String::new(),
            tree_version: "3_29".into(),
            nodes: nodes.iter().copied().collect(),
            mastery_effects: Default::default(),
            class_id: 0,
            ascendancy_id: 0,
        }
    }

    fn session_for(case: &str) -> Session {
        use exile_core::{
            datapack::{DataPack, TreeIndex, TreeIndexEntry},
            guide::{guide_files_in, read_guide_files},
            pob::xml,
        };
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap();
        pack.dir = fixtures.clone();
        pack.tree_index = Some(TreeIndex {
            versions: [(
                "3_29".into(),
                TreeIndexEntry {
                    tag: "3.29.1".into(),
                    file: if case == "load" {
                        "absent.json"
                    } else {
                        "data-3.29.1.json"
                    }
                    .into(),
                },
            )]
            .into(),
        });
        pack.orbits = (case != "orbits").then(|| Orbits {
            o16: vec![0.; 16],
            o40: vec![0.; 40],
        });
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let mut bank = crate::slots::SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        if case != "pob" {
            let mut pob = xml::parse_xml(
                include_bytes!("../../../core/tests/fixtures/pob/fixed_build.xml"),
                &pack,
            )
            .unwrap();
            let mut foreign = spec(&[1, 2]);
            foreign.tree_version = "3_29_ruthless".into();
            pob.specs = vec![foreign, spec(&[])];
            if case == "version" {
                pob.specs[1].tree_version = "3_28".into();
            }
            let slot = bank.entries.get_mut(&1).unwrap();
            slot.pob = Some(pob);
            slot.state.tree_stage = 1;
            slot.state.tree_selection = match case {
                "selection" => vec![true],
                "empty" => vec![false, false],
                "mixed" => vec![true, true],
                _ => vec![false, true],
            };
        }
        Session::new(Arc::new(pack), guide, bank, &Default::default()).unwrap()
    }

    #[test]
    fn foreign_ascendancy_candidate_does_not_activate_hold() {
        let session = session_for("asc");
        let (pair, tref) = selected_tree(&session, None).unwrap();
        let data = TreeData::from_json(br#"{"nodes":{"1":{"group":1,"ascendancyName":"A"},"2":{"group":1,"ascendancyName":"A"}},"groups":{"1":{"x":0,"y":0}},"constants":{"orbitRadii":[],"skillsPerOrbit":[]}}"#).unwrap();
        let mut view = TreeView::new(&session, pair, &tref, Arc::new(data), 100, 100, 2160);
        assert!(!view.hold(TreeScreen::Ascendancy(1), ActionPhase::Press));
        assert!(view.held.is_empty());
    }

    #[test]
    fn rejected_open_and_stale_completion_never_publish_window_or_mode() {
        use std::cell::Cell;
        struct Input(Cell<u64>);
        impl TreeInput for Input {
            fn ticket(&self) -> u64 {
                self.0.get()
            }
            fn enter(&self, _: u64) -> bool {
                panic!("거부된 요청이 모드에 진입했습니다")
            }
        }
        for (case, message) in [
            ("pob", "PoB가 없습니다"),
            ("selection", "트리 선택이 PoB와 맞지 않습니다"),
            ("empty", "선택한 트리가 없습니다"),
            ("version", "트리 버전"),
            ("orbits", "각도 자료"),
            ("load", "트리"),
            ("mixed", "이전 트리 스펙의 버전이 현재와 다릅니다"),
            ("closed", ""),
        ] {
            let mut app = gpui::TestAppContext::single();
            let model = app.new(|_| SessionModel {
                session: session_for(case),
                debug: Default::default(),
                force_redraw: false,
            });
            let input = Input(Cell::new(0));
            let target = TreeTarget {
                hook: &input,
                generation: 1,
                pid: 123,
                saved: None,
                opacity: 100,
                tree_scale: 100,
                font_size: 14,
                scale: 1.,
                client: PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 600,
                },
            };
            let (tx, rx) = std::sync::mpsc::channel();
            let mut overlay = TreeOverlay::new(move |result| tx.send(result).unwrap());
            let mut cx = app.to_async();
            let mut notices: Vec<_> = overlay
                .open(&mut cx, &model, &target, 0)
                .err()
                .into_iter()
                .collect();
            if case == "closed" {
                assert!(overlay.active());
                input.0.set(256);
            }
            app.run_until_parked();
            for loaded in rx.try_iter() {
                notices.extend(overlay.loaded(&mut cx, &model, loaded, &target).err());
            }
            assert!(!overlay.active() && app.windows().is_empty(), "{case}");
            if case == "closed" {
                assert!(notices.is_empty());
            } else {
                assert_eq!(notices.len(), 1, "{case}");
                assert!(
                    notices[0].text.contains(message),
                    "{case}: {:?}",
                    notices[0]
                );
            }
        }
    }

    #[test]
    fn queued_drag_uses_button_points_not_later_cursor() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 800,
            height: 600,
        };
        let rect = PhysicalRect {
            x: 100,
            y: 100,
            width: 320,
            height: 320,
        };
        let mut drag = None;
        for (down, x, y) in [(true, 10, 50), (false, 40, 110)] {
            let result = Drag::button(
                &mut drag,
                rect,
                MouseButton::Right,
                down,
                PhysicalPoint { x, y },
                client,
                (320, 320),
            );
            if down {
                assert!(result.is_none());
            } else {
                assert!(matches!(
                    result,
                    Some(TreeButtonAction::Moved(PhysicalRect {
                        x: 130,
                        y: 160,
                        width: 320,
                        height: 320,
                    }))
                ));
            }
        }
    }

    #[test]
    fn only_drawable_changed_nodes_get_rings_and_count_toward_the_warning() {
        let data = TreeData::from_json(
            br#"{
                "nodes":{
                    "1":{"group":1},"2":{"group":2},"3":{},
                    "4":{"group":1,"expansionJewel":{"parent":1}},"6":{"group":1}
                },
                "groups":{"1":{"x":0,"y":0},"2":{"x":100,"y":0}},
                "constants":{"orbitRadii":[],"skillsPerOrbit":[]}
            }"#,
        )
        .unwrap();
        let sets = TreeDiff {
            keep: [1, 2, 3, 4, 5].into(),
            ..Default::default()
        };
        let orbits = Orbits {
            o16: vec![],
            o40: vec![],
        };
        let diagram = Diagram::new(&sets, &data, &orbits, Some(&[1, 3, 4, 5, 6].into()));
        let marked: Vec<_> = diagram
            .nodes
            .iter()
            .filter_map(|node| node.changed.then_some(node.x))
            .collect();
        assert_eq!(marked, [0.]);
        assert_eq!(
            header_warnings(sets.missing, diagram.changed_count, true),
            [None, Some("변경 1".into()), Some("새 PoB 필요".into())]
        );

        let diagram = Diagram::new(&sets, &data, &orbits, Some(&[3, 4, 5, 6].into()));
        assert_eq!(
            header_warnings(sets.missing, diagram.changed_count, true),
            [None, None, None]
        );
    }

    #[test]
    fn missing_nodes_need_a_new_pob_only_when_showing_a_replacement_tree() {
        assert_eq!(
            header_warnings(2, 0, true),
            [Some("누락 2".into()), None, Some("새 PoB 필요".into())]
        );
        assert_eq!(
            header_warnings(2, 0, false),
            [Some("누락 2".into()), None, None]
        );
    }

    #[test]
    fn opacity_and_scale_step_and_clamp_within_bounds() {
        assert_eq!(step_tree_opacity(100, true), 100);
        assert_eq!(step_tree_opacity(100, false), 95);
        assert_eq!(step_tree_opacity(95, true), 100);
        assert_eq!(step_tree_opacity(22, false), TREE_OPACITY_MIN);
        assert_eq!(step_tree_opacity(TREE_OPACITY_MIN, false), TREE_OPACITY_MIN);
        assert_eq!(step_tree_opacity(98, true), TREE_OPACITY_MAX);

        assert_eq!(step_tree_scale(100, true), 102);
        assert_eq!(step_tree_scale(100, false), 98);
        assert_eq!(step_tree_scale(TREE_SCALE_MIN, false), TREE_SCALE_MIN);
        assert_eq!(step_tree_scale(TREE_SCALE_MAX, true), TREE_SCALE_MAX);
    }
}
