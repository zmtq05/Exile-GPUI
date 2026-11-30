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
    geometry::{PhysicalPoint, PhysicalRect, clamp_into, physical_to_logical},
    input::{Action, ActionKey, ActionPhase, Mode},
    state::{
        DEFAULT_TREE_SCALE, TREE_OPACITY_MAX, TREE_OPACITY_MIN, TREE_SCALE_MAX, TREE_SCALE_MIN,
        validate_tree_selection,
    },
    tree::{
        data::{NodeKind, TreeData, is_cluster},
        layout::{Bounds as TreeBounds, LINE_WIDTH, bounds, position},
        sets::{TreeDiff, ascendancy_views, diff},
        stage::{StagePair, pair, step},
        version::{TreeRef, changed_nodes, resolve},
    },
};
use exile_platform::{
    Hwnd, game,
    hook::{HookHandle, MouseButton},
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, Bounds, Context, Entity, FillOptions, FillRule, PathBuilder, PathStyle, Pixels,
    Point, Render, Rgba, SharedString, Window, WindowHandle, canvas, div, point, prelude::*, px,
};

use super::{SessionModel, theme};
use crate::{
    overlay::{
        TREE_CANVAS_MARGIN, TREE_FOOTER_HEIGHT, TREE_GAP, TREE_HEADER_HEIGHT, TreeChrome,
        adopt_overlay, close_overlay, open_hidden_overlay, place_first_overlay, tree_anchor_screen,
        tree_canvas_transform, tree_drag_rect, tree_physical_scale, tree_rect_for_anchor,
        tree_rect_for_size, tree_window_size,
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

pub fn visible_sets(
    screen: TreeScreen,
    main: &TreeDiff,
    asc: &[Option<TreeDiff>; 4],
) -> Option<TreeDiff> {
    let comparison = match screen {
        TreeScreen::Ascendancy(n) => asc[TreeScreen::ascendancy_index(n)?].as_ref()?,
        TreeScreen::Main => main,
    };
    Some(TreeDiff {
        keep: comparison.keep.clone(),
        add: comparison.add.clone(),
        remove: comparison.remove.clone(),
        missing: comparison.missing,
    })
}

const COLORS: [gpui::Rgba; 3] = [theme::TREE_KEEP, theme::TREE_ADD, theme::TREE_REMOVE];
const CHANGE_RING_WIDTH: f32 = 8.;
const STRIP_BACKGROUND: Rgba = Rgba {
    a: 0.72,
    ..theme::BACKGROUND
};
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
    changed_count: usize,
    edges: Vec<(usize, usize)>,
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
        let mut changed_count = 0;
        let mut indices = BTreeMap::new();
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
                let Some((x, y)) = position(node, data, orbits) else {
                    continue;
                };
                if x.is_finite() && y.is_finite() {
                    if node.kind == NodeKind::ClassStart && class_start.is_none() {
                        class_start = Some((x, y));
                    }
                    let changed = changed.is_some_and(|ids| ids.contains(&id));
                    changed_count += usize::from(changed);
                    indices.insert(id, nodes.len());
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
        let bounds = bounds(nodes.iter().flat_map(|node| {
            let radius = node.radius + if node.changed { CHANGE_RING_WIDTH } else { 0. };
            [
                (node.x - radius, node.y - radius),
                (node.x + radius, node.y + radius),
            ]
        }));
        let anchor = class_start
            .or_else(|| bounds.map(|b| ((b.min_x + b.max_x) * 0.5, (b.min_y + b.max_y) * 0.5)));
        let mut edges = Vec::new();
        for (&id, &from) in &indices {
            for &neighbor in &data.nodes[&id].out {
                if let Some(&to) = indices.get(&neighbor)
                    && (id < neighbor
                        || (id > neighbor && !data.nodes[&neighbor].out.contains(&id)))
                {
                    edges.push((from, to));
                }
            }
        }
        Self {
            nodes,
            changed_count,
            edges,
            bounds,
            anchor,
        }
    }

    fn paint(&self, area: Bounds<Pixels>, window: &mut Window, phys_scale: Option<f32>) {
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
        let center = |node: &DrawNode| {
            area.origin + point(px(node.x * scale + offset_x), px(node.y * scale + offset_y))
        };
        // 색마다 경로 하나를 만들고, 선을 먼저 그려 노드 원이 선 끝을 덮게 한다.
        let mut lines: [_; 3] = std::array::from_fn(|_| None);
        for &(a, b) in &self.edges {
            let (a, b) = (&self.nodes[a], &self.nodes[b]);
            let (start, end) = (center(a), center(b));
            if start != end {
                let path = lines[a.color.max(b.color)]
                    .get_or_insert_with(|| PathBuilder::stroke(px(LINE_WIDTH * scale)));
                path.move_to(start);
                path.line_to(end);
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
            let p = center(node);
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
            title: cur.title.as_str().into(),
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
}

impl Render for TreeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<theme::Theme>();
        let screen = self.held.last().copied().unwrap_or(TreeScreen::Main);
        let (diagram, mode) = match screen {
            TreeScreen::Main => (&self.stage.main, None),
            TreeScreen::Ascendancy(n) => {
                let i = usize::from(n - 1);
                (
                    self.ascendancy[i].as_ref().expect("선택한 전직 화면"),
                    Some(["전직 1", "전직 2", "전직 3", "전직 4"][i]),
                )
            }
        };
        let diagram = Rc::clone(diagram);
        let phys_scale = Some(tree_physical_scale(self.client_height, self.tree_scale));
        let alpha = f32::from(self.opacity) / 100.;
        let strip = |height| {
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .h(theme.px(height, scale))
                .gap(theme.px(theme::GAP, scale))
                .px(theme.px(8., scale))
                .bg(STRIP_BACKGROUND)
                .rounded(theme::px(3., scale))
        };
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(theme.px(TREE_GAP, scale))
            .opacity(alpha)
            .font_family(theme.font_family.clone())
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(theme::FONT_SIZE * 1.35, scale))
            .text_color(theme::TEXT)
            .child(
                strip(TREE_HEADER_HEIGHT)
                    .when(self.stage.replacement.is_some(), |header| {
                        header.gap(theme.px(4., scale)).whitespace_nowrap()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.stage.title.clone()),
                    )
                    .children(self.stage.replacement.iter().map(|text| {
                        div()
                            .flex_shrink_0()
                            .text_color(theme::MUTED_TEXT)
                            .child(text.clone())
                    }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(theme::MUTED_TEXT)
                            .child(self.stage.counter.clone()),
                    )
                    .children(self.stage.warnings.iter().flatten().map(|text| {
                        div()
                            .flex_shrink_0()
                            .text_color(theme::WARNING)
                            .child(text.clone())
                    })),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |area, (), window, _| diagram.paint(area, window, phys_scale),
                )
                .w_full()
                .flex_1()
                .min_h_0(),
            )
            .child(
                strip(TREE_FOOTER_HEIGHT)
                    .text_size(theme.px(11., scale))
                    .line_height(theme.px(15., scale))
                    .text_color(theme::MUTED_TEXT)
                    .whitespace_nowrap()
                    .when_some(mode, |footer, mode| {
                        footer.child(div().flex_shrink_0().child(mode))
                    })
                    .children(
                        ["● 유지", "● 추가", "● 제거"].into_iter().zip(COLORS).map(
                            |(label, color)| div().flex_shrink_0().text_color(color).child(label),
                        ),
                    )
                    .child(div().ml_auto().flex_shrink_0().child(format!(
                        "배율 {}% · 투명 {}%",
                        self.tree_scale, self.opacity
                    ))),
            )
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
                    client, drag.rect, drag.start, point,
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
    handle: WindowHandle<TreeView>,
    hwnd: Hwnd,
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
        let chrome = TreeChrome::for_font(target.font_size);
        let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
        let size = tree_window_size(target.client, bounds, phys_scale, chrome);
        let rect = tree_rect_for_size(target.client, target.saved, size);
        let (handle, hwnd) =
            cx.update(|cx| open_hidden_overlay(cx, rect, target.scale, |_, _| view))?;
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive) {
            close_overlay(cx, &handle, Some(hwnd));
            return Err(error);
        }
        if !place_first_overlay(hwnd, rect) {
            close_overlay(cx, &handle, Some(hwnd));
            anyhow::bail!("트리 도식 창을 요청한 위치에 배치하지 못했습니다");
        }
        if game::foreground_pid() != Some(target.pid) || target.hook.ticket() != ticket {
            close_overlay(cx, &handle, Some(hwnd));
            return Ok(None);
        }
        window::show(hwnd);
        if !target.hook.enter(ticket) {
            window::hide(hwnd);
            close_overlay(cx, &handle, Some(hwnd));
            return Ok(None);
        }
        Ok(Some(Self {
            handle,
            hwnd,
            rect,
            bounds,
            anchor,
            client_height: target.client.height,
            tree_scale: target.tree_scale,
            visible: true,
            hide_keys: 0,
            drag: None,
        }))
    }

    fn sync(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>) -> bool {
        if self.client_height != target.client.height || self.tree_scale != target.tree_scale {
            self.client_height = target.client.height;
            self.tree_scale = target.tree_scale;
            let _ = self.handle.update(cx, |view, _, cx| {
                view.client_height = target.client.height;
                view.tree_scale = target.tree_scale;
                cx.notify();
            });
        }
        let now = Instant::now();
        let rect = if let Some(drag) = &mut self.drag {
            if now >= drag.next {
                drag.next = now + Duration::from_millis(16);
                cursor_physical().map_or(self.rect, |cursor| {
                    tree_drag_rect(target.client, drag.rect, drag.start, cursor)
                })
            } else {
                self.rect
            }
        } else {
            let chrome = TreeChrome::for_font(target.font_size);
            let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
            let size = tree_window_size(target.client, self.bounds, phys_scale, chrome);
            tree_rect_for_size(target.client, target.saved, size)
        };
        let moved = self.rect != rect;
        self.rect = rect;
        if self.hide_keys > 0 {
            if std::mem::replace(&mut self.visible, false) {
                window::hide(self.hwnd);
            }
            return false;
        }
        if moved || !self.visible {
            window::place(self.hwnd, rect);
            window::flush_deferred();
        }
        if !self.visible && game::foreground_pid() == Some(target.pid) {
            window::show(self.hwnd);
            self.visible = true;
            return true;
        }
        false
    }

    fn close(self, cx: &mut AsyncApp) {
        if self.visible {
            window::hide(self.hwnd);
        }
        close_overlay(cx, &self.handle, Some(self.hwnd));
    }
}

struct PendingTree {
    stage: Option<u32>,
    pair: StagePair,
    tref: TreeRef,
    generation: u64,
    ticket: u64,
}

/// 한 창과 요청 하나를 전경 작업과 함께 소유한다.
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
                .handle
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
            let chrome = TreeChrome::for_font(target.font_size);
            let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
            let old_size = tree_window_size(target.client, old_bounds, phys_scale, chrome);
            let old_rect = tree_rect_for_size(target.client, target.saved, old_size);
            let next_rect = match (old_bounds, old_anchor, new_bounds, new_anchor) {
                (Some(ob), Some(oa), Some(nb), Some(na))
                    if (oa.0 - na.0).abs() < 1e-2 && (oa.1 - na.1).abs() < 1e-2 =>
                {
                    let screen = tree_anchor_screen(old_rect, ob, phys_scale, chrome, oa);
                    tree_rect_for_anchor(target.client, nb, phys_scale, chrome, na, screen)
                }
                _ => {
                    let (width, height) =
                        tree_window_size(target.client, new_bounds, phys_scale, chrome);
                    let center = old_rect.center();
                    clamp_into(
                        PhysicalRect {
                            x: center.x.saturating_sub((width / 2) as i32),
                            y: center.y.saturating_sub((height / 2) as i32),
                            width,
                            height,
                        },
                        target.client,
                    )
                }
            };
            Ok(Some(next_rect))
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
        window
            .handle
            .update(cx, |view, _, cx| {
                if view.hold(screen, action.phase) {
                    cx.notify();
                }
            })
            .map_err(tree_notice)?;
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
        let chrome = TreeChrome::for_font(target.font_size);
        let default_phys = tree_physical_scale(target.client.height, DEFAULT_TREE_SCALE);
        let default_size = tree_window_size(target.client, window.bounds, default_phys, chrome);
        let result = Drag::button(
            &mut window.drag,
            window.rect,
            button,
            down,
            point,
            target.client,
            default_size,
        )?;
        if let TreeButtonAction::Reset { scale, .. } = result {
            window.tree_scale = scale;
            let _ = window.handle.update(cx, |view, _, cx| {
                view.tree_scale = scale;
                cx.notify();
            });
        }
        Some(result)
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
        let chrome = TreeChrome::for_font(target.font_size);
        let old_phys = tree_physical_scale(target.client.height, target.tree_scale);
        let new_phys = tree_physical_scale(target.client.height, next_scale);
        let old_size = tree_window_size(target.client, window.bounds, old_phys, chrome);
        let old_rect = tree_rect_for_size(target.client, target.saved, old_size);
        let new_rect = if let (Some(bounds), Some(anchor)) = (window.bounds, window.anchor) {
            let screen = tree_anchor_screen(old_rect, bounds, old_phys, chrome, anchor);
            tree_rect_for_anchor(target.client, bounds, new_phys, chrome, anchor, screen)
        } else {
            let new_size = tree_window_size(target.client, window.bounds, new_phys, chrome);
            tree_rect_for_size(target.client, target.saved, new_size)
        };
        window.tree_scale = next_scale;
        if let Err(error) = window.handle.update(cx, |view, _, cx| {
            view.tree_scale = next_scale;
            cx.notify();
        }) {
            log::warn!("트리 배율을 갱신하지 못했습니다: {error}");
        }
        Some((next_scale, new_rect))
    }

    pub(crate) fn set_opacity(&self, cx: &mut AsyncApp, current: u8, up: bool) -> Option<u8> {
        let window = self.window.as_ref()?;
        let next = step_tree_opacity(current, up);
        if next == current {
            return None;
        }
        if let Err(error) = window.handle.update(cx, |view, _, cx| {
            view.opacity = next;
            cx.notify();
        }) {
            log::warn!("트리 투명도를 갱신하지 못했습니다: {error}");
            return None;
        }
        Some(next)
    }

    pub(crate) fn sync(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>) -> bool {
        let raised = self.window.as_mut().is_some_and(|w| w.sync(cx, target));
        std::mem::take(&mut self.raised) || raised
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
        let mut pack = DataPack::load(&fixtures.join("datapack-mini")).unwrap();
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
    fn ascendancy_screen_without_view_is_none() {
        let main = TreeDiff {
            keep: [2].into(),
            ..Default::default()
        };
        let asc = std::array::from_fn(|_| None);
        assert!(visible_sets(TreeScreen::Ascendancy(3), &main, &asc).is_none());
    }

    #[test]
    fn cluster_only_difference_keeps_non_cluster_nodes() {
        let data = TreeData::from_json(
            br#"{
            "nodes":{"1":{"group":1},"2":{"group":1,"expansionJewel":{"parent":1}}},
            "groups":{"1":{"x":0,"y":0}},"constants":{"orbitRadii":[],"skillsPerOrbit":[]}
        }"#,
        )
        .unwrap();
        let prev = spec(&[1, 2]);
        let cur = spec(&[1, 65536]);
        let main = diff(Some(&prev), &cur, &data);
        let asc = std::array::from_fn(|_| None);
        let visible = visible_sets(TreeScreen::Main, &main, &asc).unwrap();
        assert_eq!(
            visible,
            TreeDiff {
                keep: [1].into(),
                ..Default::default()
            }
        );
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
