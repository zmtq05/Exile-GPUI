use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect},
    input::{Action, ActionKey, ActionPhase, Mode},
    state::{
        TREE_OPACITY_MAX, TREE_OPACITY_MIN, TREE_SCALE_MAX, TREE_SCALE_MIN, validate_tree_selection,
    },
    tree::{
        data::TreeData,
        layout::Bounds as TreeBounds,
        stage::{StagePair, pair, step},
        version::{TreeRef, resolve},
    },
};
use exile_platform::hook::{HookHandle, MouseButton};
use gpui::{AsyncApp, Entity, Task};

use super::SessionModel;
use crate::{
    copy::notice,
    overlay::{
        tree_anchor_screen, tree_header_height, tree_physical_scale, tree_rect_for_anchor,
        tree_rect_for_size, tree_window_size,
    },
    session::{NoticeLevel, Session, UiNotice},
    tree_cache::TreeLoaded,
};

mod diagram;
mod view;
mod window;

use view::TreeView;
use window::{Drag, TreeWindow, overview_rect, rect_centering_start};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeScreen {
    Main,
    Ascendancy(u8),
    Overview,
}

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

fn selected_tree(session: &Session, stage: Option<u32>) -> Result<(StagePair, TreeRef), UiNotice> {
    if session.game() == Game::Poe2 {
        return Err(tree_notice("PoE2에서는 게임 안 빌드 플래너를 사용하세요"));
    }
    let pob = session
        .active_pob()
        .ok_or_else(|| tree_notice(notice::NO_POB))?;
    let state = session.active_state();
    validate_tree_selection(&state.tree_selection, pob)
        .map_err(|_| tree_notice("트리 선택이 PoB와 맞지 않습니다"))?;
    let mut pair = pair(stage.unwrap_or(state.tree_stage), &state.tree_selection)
        .ok_or_else(|| tree_notice("선택한 트리가 없습니다"))?;
    // 자동 전환에서는 직접 넘길 수만 있는 변형 트리를 비교에서 건너뛴다.
    if stage.is_none()
        && let Some(level) = state.last_level
        && pob.tree_for_level(level, &state.tree_selection) == Some(pair.cur)
        && let Some(start) = pob.specs[pair.cur].start_level
    {
        let scheduled = pob.tree_for_level(start.saturating_sub(1), &state.tree_selection);
        if scheduled
            .is_none_or(|prev| pob.specs[prev].tree_version == pob.specs[pair.cur].tree_version)
        {
            pair.prev = scheduled;
        }
    }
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

#[derive(Clone, Copy)]
struct TreeLayout {
    bounds: Option<TreeBounds>,
    anchor: Option<(f32, f32)>,
    scale: f32,
}

impl TreeLayout {
    fn new(diagram: &diagram::Diagram, scale: f32) -> Self {
        Self {
            bounds: diagram.bounds,
            anchor: diagram.anchor,
            scale,
        }
    }

    fn size(self) -> (u32, u32) {
        tree_window_size(self.bounds, self.scale)
    }

    fn aligned_rect(self, old: Self, rect: PhysicalRect) -> Option<PhysicalRect> {
        let (from, to) = (old.anchor?, self.anchor?);
        if (from.0 - to.0).abs() >= 1e-2 || (from.1 - to.1).abs() >= 1e-2 {
            return None;
        }
        let screen = tree_anchor_screen(rect, old.bounds?, old.scale, from);
        Some(tree_rect_for_anchor(self.bounds?, self.scale, to, screen))
    }

    fn reopen_adjustment(
        self,
        previous: Option<Self>,
        saved: Option<PhysicalRect>,
    ) -> Option<PhysicalRect> {
        let old = previous?;
        let mut rect = saved?;
        // 전체 보기나 해상도 변경 뒤에도 마지막 일반 도식의 크기로 시작점을 구한다.
        (rect.width, rect.height) = old.size();
        let next = self.aligned_rect(old, rect)?;
        ((next.x, next.y) != (rect.x, rect.y)).then_some(next)
    }
}

struct PendingTree {
    stage: Option<u32>,
    pair: StagePair,
    tref: TreeRef,
    generation: u64,
    ticket: u64,
}

struct Load {
    request: PendingTree,
    identity: Arc<()>,
    _task: Task<()>,
}

pub(crate) struct TreeOverlay {
    trees: BTreeMap<PathBuf, Arc<TreeData>>,
    notify: Arc<dyn Fn(TreeLoaded) + Send + Sync>,
    pending: Option<Load>,
    window: Option<TreeWindow>,
    last_layout: Option<TreeLayout>,
    raised: bool,
}

impl TreeOverlay {
    pub(crate) fn new(notify: impl Fn(TreeLoaded) + Send + Sync + 'static) -> Self {
        Self {
            trees: BTreeMap::new(),
            notify: Arc::new(notify),
            pending: None,
            window: None,
            last_layout: None,
            raised: false,
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.window.is_some() || self.pending.is_some()
    }

    pub(crate) fn displayed(&self) -> bool {
        self.window.is_some()
    }

    pub(crate) async fn open(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        target: &TreeTarget<'_>,
        ticket: u64,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        self.request(cx, model, None, target, ticket).await
    }

    pub(crate) async fn on_level_up(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        (slot, previous): (u8, u32),
        target: &TreeTarget<'_>,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        let next = model.read_with(cx, |m, _| {
            let stage = m.session.active_state().tree_stage;
            (m.session.active_slot() == slot && stage > previous).then_some(stage)
        });
        let Some(stage) = next else {
            return Ok(None);
        };
        if self.displayed() {
            return self
                .request(cx, model, Some(stage), target, target.hook.ticket())
                .await;
        }
        // 첫 로드 중이면 기존 열기 요청의 유효 기간을 유지하고 새 단계로 바꾼다.
        let Some(load) = &self.pending else {
            return Ok(None);
        };
        if load.request.generation != target.generation {
            return Ok(None);
        }
        let result = self.open(cx, model, target, load.request.ticket).await;
        if result.is_err() {
            self.pending = None;
        }
        result
    }

    async fn request(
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
        if let Some(data) = self.trees.get(&request.tref.path).cloned() {
            self.pending = None;
            return self.apply(cx, model, request, data, target).await;
        }
        if let Some(load) = &mut self.pending
            && load.request.tref.path == request.tref.path
        {
            load.request = request;
        } else {
            let path = request.tref.path.clone();
            let notify = Arc::clone(&self.notify);
            let identity = Arc::new(());
            self.pending = Some(Load {
                request,
                identity: Arc::clone(&identity),
                _task: cx.background_executor().spawn(async move {
                    let result = TreeData::load(&path).map(Arc::new);
                    notify(TreeLoaded { identity, result });
                }),
            });
        }
        Ok(None)
    }

    pub(crate) async fn loaded(
        &mut self,
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        loaded: TreeLoaded,
        target: &TreeTarget<'_>,
    ) -> Result<Option<PhysicalRect>, UiNotice> {
        let Some(load) = &self.pending else {
            return Ok(None);
        };
        if load.request.generation != target.generation
            || load.request.ticket != target.hook.ticket()
        {
            self.pending = None;
            return Ok(None);
        }
        if !Arc::ptr_eq(&load.identity, &loaded.identity) {
            return Ok(None);
        }
        let Some(pending) = self.pending.take() else {
            return Ok(None);
        };
        let request = pending.request;
        let data = loaded.result.map_err(tree_notice)?;
        self.trees
            .insert(request.tref.path.clone(), Arc::clone(&data));
        if request.stage.is_none() {
            // 읽는 동안 레벨이 오르면 자동 단계와 필요한 트리 파일이 모두 바뀔 수 있다.
            return self.open(cx, model, target, request.ticket).await;
        }
        self.apply(cx, model, request, data, target).await
    }

    async fn apply(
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
        let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
        if let Some(stage) = stage {
            let Some(window) = &mut self.window else {
                return Ok(None);
            };
            let old = window.layout();
            let next = window
                .window
                .handle()
                .update(cx, |view, _, cx| {
                    model.update(cx, |m, cx| {
                        m.session.set_tree_stage(stage)?;
                        view.set_stage(&m.session, pair, &tref, data)
                            .ok_or_else(|| tree_notice("트리 정보를 읽을 수 없습니다"))?;
                        cx.notify();
                        Ok(())
                    })?;
                    cx.notify();
                    Ok(TreeLayout::new(&view.stage.main, phys_scale))
                })
                .map_err(tree_notice)??;
            window.bounds = next.bounds;
            window.anchor = next.anchor;
            window.header_width = None;
            let old_rect = if window.overview {
                target.restored_rect(old.size())
            } else {
                window.rect
            };
            let next_rect = next
                .aligned_rect(old, old_rect)
                .unwrap_or_else(|| tree_rect_for_size(old_rect, None, next.size()));
            if window.overview {
                let shown = overview_rect(target.client, tree_header_height(target.font_size));
                window.place_final(cx, target, shown, target.tree_scale);
                return Ok(Some(next_rect));
            }
            Ok(window.place_final(cx, target, next_rect, target.tree_scale))
        } else {
            let view = model
                .read_with(cx, |m, _| {
                    TreeView::new(
                        &m.session,
                        pair,
                        &tref,
                        data,
                        target.opacity,
                        target.tree_scale,
                        target.client.height,
                    )
                })
                .ok_or_else(|| tree_notice("트리 정보를 읽을 수 없습니다"))?;
            let next = TreeLayout::new(&view.stage.main, phys_scale);
            let adjusted = next.reopen_adjustment(self.last_layout, target.saved);
            let target = TreeTarget {
                saved: adjusted.or(target.saved),
                ..*target
            };
            self.window = TreeWindow::open(cx, view, &target, ticket)
                .await
                .map_err(tree_notice)?;
            self.raised = self.window.is_some();
            Ok(adjusted.filter(|_| self.raised))
        }
    }

    pub(crate) fn handles(key: ActionKey) -> bool {
        matches!(
            key,
            ActionKey::TreePrev
                | ActionKey::TreeNext
                | ActionKey::TreeAscendancy(_)
                | ActionKey::TreeOverview
                | ActionKey::TreeHide
                | ActionKey::TreeClose
        )
    }

    pub(crate) async fn action(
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
            ActionKey::TreeOverview => TreeScreen::Overview,
            ActionKey::TreeHide => {
                match action.phase {
                    ActionPhase::Press => window.alt_held = true,
                    ActionPhase::Release => window.alt_held = false,
                    ActionPhase::Pending | ActionPhase::Short | ActionPhase::Long => {}
                }
                return Ok(None);
            }
            ActionKey::TreePrev | ActionKey::TreeNext if action.phase == ActionPhase::Press => {
                let stage = model.read_with(cx, |m, _| {
                    let state = m.session.active_state();
                    let base = self
                        .pending
                        .as_ref()
                        .and_then(|p| p.request.stage)
                        .unwrap_or(state.tree_stage);
                    step(
                        base,
                        &state.tree_selection,
                        action.key == ActionKey::TreeNext,
                    )
                });
                if let Some(stage) = stage {
                    return self
                        .request(cx, model, Some(stage), target, target.hook.ticket())
                        .await;
                }
                return Ok(None);
            }
            ActionKey::TreeClose
            | ActionKey::GuidePrev
            | ActionKey::GuideNext
            | ActionKey::GuideHint
            | ActionKey::ZoneLayout
            | ActionKey::Omni
            | ActionKey::RuneNinjaDebug
            | ActionKey::Universal
            | ActionKey::ToggleGuide
            | ActionKey::ToggleGuideSelect
            | ActionKey::ToggleSettings
            | ActionKey::MenuWidget
            | ActionKey::ToggleDebug
            | ActionKey::ToggleCheatSheet
            | ActionKey::ToggleAnoints
            | ActionKey::ToggleNotepad
            | ActionKey::QuickNote
            | ActionKey::ToggleAlarm
            | ActionKey::ToggleMapTracker
            | ActionKey::MapInfoRecall
            | ActionKey::PortalReminder
            | ActionKey::ChatMacro(_)
            | ActionKey::TreePrev
            | ActionKey::TreeNext
            | ActionKey::WheelExit => return Ok(None),
        };
        let (changed, overview) = window
            .window
            .handle()
            .update(cx, |view, _, cx| {
                let changed = view.hold(screen, action.phase);
                if changed {
                    cx.notify();
                }
                (changed, view.screen() == TreeScreen::Overview)
            })
            .map_err(tree_notice)?;
        if changed {
            window.header_width = None;
        }
        if overview != window.overview {
            window.overview = overview;
            window.drag = None;
            let rect = if overview {
                overview_rect(target.client, tree_header_height(target.font_size))
            } else {
                let phys = tree_physical_scale(target.client.height, target.tree_scale);
                target.restored_rect(tree_window_size(window.bounds, phys))
            };
            window.place_final(cx, target, rect, target.tree_scale);
        }
        Ok(None)
    }

    pub(crate) fn cancel_drag(&mut self) {
        if let Some(window) = &mut self.window {
            Drag::cancel(&mut window.drag, &mut window.rect);
        }
    }

    pub(crate) fn button(
        &mut self,
        cx: &mut AsyncApp,
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
        target: &TreeTarget<'_>,
    ) -> Option<PhysicalRect> {
        let window = self.window.as_mut()?;
        if window.overview {
            return None;
        }
        let phys = tree_physical_scale(target.client.height, target.tree_scale);
        let rect = match button {
            MouseButton::Right => {
                let moved = Drag::right_button(&mut window.drag, window.rect, down, point)?;
                let (width, height) = tree_window_size(window.bounds, phys);
                PhysicalRect {
                    width,
                    height,
                    ..moved
                }
            }
            MouseButton::Middle if down => {
                let rect =
                    rect_centering_start(target.client, window.bounds, window.anchor, phys, point)?;
                window.drag = None;
                rect
            }
            MouseButton::Middle => return None,
        };
        window.place_final(cx, target, rect, target.tree_scale)
    }

    pub(crate) fn zoom(
        &mut self,
        cx: &mut AsyncApp,
        target: &TreeTarget<'_>,
        up: bool,
    ) -> Option<(u8, PhysicalRect)> {
        let window = self.window.as_mut()?;
        if window.drag.is_some() || window.overview {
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
            target.restored_rect(new_size)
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

    pub(crate) fn close(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        self.pending = None;
        if let Some(window) = self.window.take() {
            self.last_layout = Some(window.layout());
            if let Some(hook) = hook.filter(|hook| hook.mode() == Mode::Tree) {
                hook.set_mode(Mode::Default);
            }
            window.close(cx);
        }
        self.raised = false;
    }
}

#[cfg(test)]
mod tests;
