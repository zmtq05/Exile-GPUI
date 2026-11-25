//! 클릭 통과 트리 도식. 자료·입력·배치는 앱의 전경 조정 작업이 소유한다.
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    datapack::tree_index::Orbits,
    geometry::{PhysicalPoint, PhysicalRect},
    input::{Action, ActionKey, ActionPhase, Mode},
    pob::TreeSpec,
    state::validate_tree_selection,
    tree::{
        data::{TreeData, is_cluster},
        layout::{Bounds as TreeBounds, LINE_WIDTH, bounds, fit, position},
        sets::{TreeDiff, ascendancy_views, diff},
        stage::{StagePair, pair, step},
        version::{TreeRef, resolve},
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
    Render, SharedString, Window, WindowHandle, canvas, div, point, prelude::*, px,
};

use super::{SessionModel, theme};
use crate::{
    overlay::{adopt_overlay, close_overlay, open_hidden_overlay, tree_drag_rect, tree_rect},
    session::{NoticeLevel, Session, UiNotice},
    tree_cache::{TreeCache, TreeLoaded},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeScreen {
    Main,
    Overview,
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
    prev: Option<&TreeSpec>,
    cur: &TreeSpec,
) -> Option<TreeDiff> {
    let comparison = match screen {
        TreeScreen::Ascendancy(n) => asc[TreeScreen::ascendancy_index(n)?].as_ref()?,
        _ => main,
    };
    let mut visible = TreeDiff {
        keep: comparison.keep.clone(),
        add: comparison.add.clone(),
        remove: comparison.remove.clone(),
        missing: comparison.missing,
    };
    if screen == TreeScreen::Overview {
        // 본 화면의 색(특화 변경 포함)은 유지하고, 두 스펙의 나머지 노드를 더한다.
        for &id in &cur.nodes {
            if !visible.keep.contains(&id) && !visible.add.contains(&id) {
                if prev.is_some_and(|prev| prev.nodes.contains(&id)) {
                    visible.keep.insert(id);
                } else {
                    visible.add.insert(id);
                }
            }
        }
        if let Some(prev) = prev {
            visible
                .remove
                .extend(prev.nodes.difference(&cur.nodes).copied());
        }
    }
    Some(visible)
}

const COLORS: [gpui::Rgba; 3] = [theme::TREE_KEEP, theme::TREE_ADD, theme::TREE_REMOVE];

struct DrawNode {
    x: f32,
    y: f32,
    radius: f32,
    color: usize,
}

struct Diagram {
    nodes: Vec<DrawNode>,
    edges: Vec<(usize, usize)>,
    bounds: Option<TreeBounds>,
}

impl Diagram {
    fn new(sets: &TreeDiff, data: &TreeData, orbits: &Orbits) -> Self {
        let mut nodes = Vec::with_capacity(sets.keep.len() + sets.add.len() + sets.remove.len());
        let mut indices = BTreeMap::new();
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
                    indices.insert(id, nodes.len());
                    nodes.push(DrawNode {
                        x,
                        y,
                        radius: node.kind.radius(),
                        color,
                    });
                }
            }
        }
        let bounds = bounds(nodes.iter().flat_map(|node| {
            [
                (node.x - node.radius, node.y - node.radius),
                (node.x + node.radius, node.y + node.radius),
            ]
        }));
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
            edges,
            bounds,
        }
    }

    fn paint(&self, area: Bounds<Pixels>, window: &mut Window) {
        let Some(bounds) = self.bounds else { return };
        let fit = fit(bounds, area.size.width.into(), area.size.height.into(), 0.);
        if fit.scale <= 0. {
            return;
        }
        let center = |node: &DrawNode| {
            area.origin
                + point(
                    px(node.x * fit.scale + fit.offset_x),
                    px(node.y * fit.scale + fit.offset_y),
                )
        };
        // 색마다 경로 하나를 만들고, 선을 먼저 그려 노드 원이 선 끝을 덮게 한다.
        let mut lines: [_; 3] = std::array::from_fn(|_| None);
        for &(a, b) in &self.edges {
            let (a, b) = (&self.nodes[a], &self.nodes[b]);
            let (start, end) = (center(a), center(b));
            if start != end {
                let path = lines[a.color.max(b.color)]
                    .get_or_insert_with(|| PathBuilder::stroke(px(LINE_WIDTH * fit.scale)));
                path.move_to(start);
                path.line_to(end);
            }
        }
        let mut circles: [_; 3] = std::array::from_fn(|_| None);
        for node in &self.nodes {
            let path = circles[node.color].get_or_insert_with(|| {
                PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                    fill_rule: FillRule::NonZero,
                }))
            });
            let p = center(node);
            let radius = px(node.radius * fit.scale);
            let radii = point(radius, radius);
            let left = point(p.x - radius, p.y);
            let right = point(p.x + radius, p.y);
            path.move_to(left);
            path.arc_to(radii, px(0.), false, true, right);
            path.arc_to(radii, px(0.), false, true, left);
            path.close();
        }
        for (path, color) in lines
            .into_iter()
            .zip(COLORS)
            .chain(circles.into_iter().zip(COLORS))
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
    if session.pack().orbits.is_none() {
        return Err(tree_notice("데이터 팩에 트리 각도 자료가 없습니다"));
    }
    Ok((pair, tref))
}

fn tree_notice(text: impl ToString) -> UiNotice {
    UiNotice::new("tree", text.to_string(), NoticeLevel::Error)
}

struct StageDiagram {
    main: Rc<Diagram>,
    overview: Rc<Diagram>,
    title: SharedString,
    counter: SharedString,
    missing: Option<SharedString>,
}

struct TreeView {
    data: Arc<TreeData>,
    stage: StageDiagram,
    ascendancy: [Option<Rc<Diagram>>; 4],
    held: Vec<TreeScreen>,
}

impl TreeView {
    fn new(session: &Session, pair: StagePair, data: Arc<TreeData>) -> Self {
        Self {
            stage: Self::stage(session, pair, &data),
            ascendancy: Self::ascendancy(session, &data),
            data,
            held: Vec::new(),
        }
    }

    fn set_stage(&mut self, session: &Session, pair: StagePair, data: Arc<TreeData>) {
        self.stage = Self::stage(session, pair, &data);
        if !Arc::ptr_eq(&self.data, &data) {
            self.ascendancy = Self::ascendancy(session, &data);
            self.held.retain(|screen| match *screen {
                TreeScreen::Ascendancy(n) => self.ascendancy[usize::from(n - 1)].is_some(),
                _ => true,
            });
            self.data = data;
        }
    }

    fn stage(session: &Session, pair: StagePair, data: &TreeData) -> StageDiagram {
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let orbits = session.pack().orbits.as_ref().expect("검사한 각도 자료");
        let prev = pair.prev.map(|index| &specs[index]);
        let cur = &specs[pair.cur];
        let main = diff(prev, cur, data);
        let overview = visible_sets(
            TreeScreen::Overview,
            &main,
            &[None, None, None, None],
            prev,
            cur,
        )
        .expect("전체 보기");
        StageDiagram {
            main: Rc::new(Diagram::new(&main, data, orbits)),
            overview: Rc::new(Diagram::new(&overview, data, orbits)),
            title: cur.title.as_str().into(),
            counter: format!("{}/{}", pair.position + 1, pair.count).into(),
            missing: (main.missing > 0)
                .then(|| format!("데이터에 없는 노드 {}개", main.missing).into()),
        }
    }

    fn ascendancy(session: &Session, data: &TreeData) -> [Option<Rc<Diagram>>; 4] {
        let specs: Vec<_> = session
            .active_pob()
            .expect("검사한 PoB")
            .specs
            .iter()
            .collect();
        let orbits = session.pack().orbits.as_ref().expect("검사한 각도 자료");
        ascendancy_views(&specs, data)
            .map(|view| view.map(|sets| Rc::new(Diagram::new(&sets, data, orbits))))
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
        let diagram = Rc::clone(
            match self.held.last().copied().unwrap_or(TreeScreen::Main) {
                TreeScreen::Main => &self.stage.main,
                TreeScreen::Overview => &self.stage.overview,
                TreeScreen::Ascendancy(n) => self.ascendancy[usize::from(n - 1)]
                    .as_ref()
                    .expect("선택한 전직 화면"),
            },
        );
        theme::panel(theme, scale)
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(theme.px(theme::GAP, scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.stage.title.clone()),
                    )
                    .child(
                        div()
                            .text_color(theme::MUTED_TEXT)
                            .child(self.stage.counter.clone()),
                    )
                    .children(
                        self.stage
                            .missing
                            .iter()
                            .map(|text| div().text_color(theme::WARNING).child(text.clone())),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |area, (), window, _| diagram.paint(area, window),
                )
                .w_full()
                .flex_1()
                .min_h_0(),
            )
    }
}

pub(crate) struct TreeTarget<'a> {
    pub hook: &'a HookHandle,
    pub pid: u32,
    pub client: PhysicalRect,
    pub scale: f32,
    pub generation: u64,
    pub saved: Option<PhysicalRect>,
}

struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
    next: Instant,
}

struct TreeWindow {
    handle: WindowHandle<TreeView>,
    hwnd: Hwnd,
    rect: PhysicalRect,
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
    ) -> anyhow::Result<Option<Self>> {
        let rect = tree_rect(target.client, target.saved);
        let (handle, hwnd) =
            cx.update(|cx| open_hidden_overlay(cx, rect, target.scale, |_, _| view))?;
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive) {
            close_overlay(cx, &handle, Some(hwnd));
            return Err(error);
        }
        window::place(hwnd, rect);
        window::flush_deferred();
        if game::foreground_pid() != Some(target.pid) {
            close_overlay(cx, &handle, Some(hwnd));
            return Ok(None);
        }
        window::show(hwnd);
        target.hook.set_mode(Mode::Tree);
        Ok(Some(Self {
            handle,
            hwnd,
            rect,
            visible: true,
            hide_keys: 0,
            drag: None,
        }))
    }

    fn sync(&mut self, target: &TreeTarget<'_>) -> bool {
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
            tree_rect(target.client, target.saved)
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

    fn button(
        &mut self,
        button: MouseButton,
        down: bool,
        client: PhysicalRect,
    ) -> Option<PhysicalRect> {
        match (button, down) {
            (MouseButton::Right, true) => {
                self.drag = cursor_physical().map(|start| Drag {
                    start,
                    rect: self.rect,
                    next: Instant::now() + Duration::from_millis(16),
                });
                None
            }
            (MouseButton::Right, false) => {
                let drag = self.drag.take()?;
                Some(cursor_physical().map_or_else(
                    || tree_rect(client, Some(self.rect)),
                    |cursor| tree_drag_rect(client, drag.rect, drag.start, cursor),
                ))
            }
            (MouseButton::Middle, true) => {
                self.drag = None;
                Some(tree_rect(client, None))
            }
            (MouseButton::Middle, false) => None,
        }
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
    generation: u64,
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

    pub(crate) fn open(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        target: &TreeTarget<'_>,
    ) -> Result<(), UiNotice> {
        self.request(cx, model, None, target)
    }

    fn request(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        stage: Option<u32>,
        target: &TreeTarget<'_>,
    ) -> Result<(), UiNotice> {
        let (pair, tref) = model.read_with(cx, |m, _| selected_tree(&m.session, stage))?;
        if let Some(data) = self.cache.get_or_load(&tref, cx) {
            self.pending = None;
            self.apply(cx, model, stage, pair, data, target)
        } else {
            self.pending = Some(PendingTree {
                stage,
                pair,
                generation: target.generation,
            });
            Ok(())
        }
    }

    pub(crate) fn loaded(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        loaded: TreeLoaded,
        target: &TreeTarget<'_>,
    ) -> Result<(), UiNotice> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| p.generation == target.generation)
        {
            self.cancel_load();
            return Ok(());
        }
        let Some(data) = self.cache.finish(loaded) else {
            return Ok(());
        };
        let PendingTree { stage, pair, .. } = self.pending.take().expect("기다리는 트리 요청");
        self.apply(cx, model, stage, pair, data.map_err(tree_notice)?, target)
    }

    fn apply(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        stage: Option<u32>,
        pair: StagePair,
        data: Arc<TreeData>,
        target: &TreeTarget<'_>,
    ) -> Result<(), UiNotice> {
        if let Some(stage) = stage {
            let Some(window) = &self.window else {
                return Ok(());
            };
            window
                .handle
                .update(cx, |view, _, cx| {
                    model.update(cx, |m, cx| {
                        m.session.set_tree_stage(stage)?;
                        view.set_stage(&m.session, pair, data);
                        cx.notify();
                        Ok(())
                    })?;
                    cx.notify();
                    Ok(())
                })
                .map_err(tree_notice)?
        } else {
            let view = model.read_with(cx, |m, _| TreeView::new(&m.session, pair, data));
            self.window = TreeWindow::open(cx, view, target).map_err(tree_notice)?;
            self.raised = self.window.is_some();
            Ok(())
        }
    }

    pub(crate) fn handles(key: ActionKey) -> bool {
        matches!(
            key,
            ActionKey::TreePrev
                | ActionKey::TreeNext
                | ActionKey::TreeOverview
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
    ) -> Result<(), UiNotice> {
        let Some(window) = &mut self.window else {
            return Ok(());
        };
        let screen = match action.key {
            ActionKey::TreeOverview => TreeScreen::Overview,
            ActionKey::TreeAscendancy(n) => TreeScreen::Ascendancy(n),
            ActionKey::TreeHide => {
                match action.phase {
                    ActionPhase::Press => window.hide_keys = window.hide_keys.saturating_add(1),
                    ActionPhase::Release => window.hide_keys = window.hide_keys.saturating_sub(1),
                    _ => {}
                }
                return Ok(());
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
                    self.request(cx, model, Some(stage), target)?;
                }
                return Ok(());
            }
            // Esc·게임 트리 키는 훅이 ModeEnded를 먼저 보낸다.
            _ => return Ok(()),
        };
        window
            .handle
            .update(cx, |view, _, cx| {
                if view.hold(screen, action.phase) {
                    cx.notify();
                }
            })
            .map_err(tree_notice)
    }

    pub(crate) fn button(
        &mut self,
        button: MouseButton,
        down: bool,
        client: PhysicalRect,
    ) -> Option<PhysicalRect> {
        self.window.as_mut()?.button(button, down, client)
    }

    pub(crate) fn sync(&mut self, target: &TreeTarget<'_>) -> bool {
        let raised = self.window.as_mut().is_some_and(|w| w.sync(target));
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

    #[test]
    fn overview_shows_union_of_prev_and_cur() {
        let main = TreeDiff {
            keep: [2].into(),
            add: [3].into(),
            remove: [1].into(),
            missing: 0,
        };
        let asc = std::array::from_fn(|_| None);
        let visible = visible_sets(
            TreeScreen::Overview,
            &main,
            &asc,
            Some(&spec(&[1, 2, 4])),
            &spec(&[2, 3, 5]),
        )
        .unwrap();
        assert_eq!(visible.all(), [1, 2, 3, 4, 5].into());
        assert_eq!(visible.keep, [2].into());
        assert_eq!(visible.add, [3, 5].into());
        assert_eq!(visible.remove, [1, 4].into());
    }

    #[test]
    fn ascendancy_screen_without_view_is_none() {
        let main = TreeDiff {
            keep: [2].into(),
            ..Default::default()
        };
        let asc = std::array::from_fn(|_| None);
        assert!(visible_sets(TreeScreen::Ascendancy(3), &main, &asc, None, &spec(&[2])).is_none());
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
        let visible = visible_sets(TreeScreen::Main, &main, &asc, Some(&prev), &cur).unwrap();
        assert_eq!(
            visible,
            TreeDiff {
                keep: [1].into(),
                ..Default::default()
            }
        );
    }
}
