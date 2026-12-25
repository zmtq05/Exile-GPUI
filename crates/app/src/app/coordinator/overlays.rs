use std::{cell::Cell, collections::BTreeMap, rc::Rc};

use exile_core::{
    cheatsheets::SheetTab,
    ids::AreaId,
    input::{ActionKey, ActionPhase, scene::Surface},
    item_menu::ItemMenu,
    layouts::{LayoutPick, Orientation},
    map_info::MapReport,
};
use exile_platform::{
    hook::{DigitKeys, DigitTarget, HookHandle, OverlayEscapes},
    window,
};
use gpui::{AsyncApp, Task, WindowId};

use crate::{
    session::{NoticeLevel, Session, UiNotice},
    tray::OverlayMenuState,
};

use super::{
    super::{
        MenuInput, OverlayInput,
        item_menu::OpenItemMenu,
        menu_widget::OpenMenuWidget,
        windows::{Panel, reset_wheel},
    },
    Coordinator,
    hold_view::HoldView,
    lab::{LabState, in_lab},
};
use crate::ui::{
    acquire_popup::AcquireWindow,
    cheatsheets::CheatSheetWindow,
    essence_table::EssenceTableWindow,
    gem_cut::GemCutWindow,
    gem_links::GemLinksWindow,
    guide_hint::{GuideHintWindow, HintTarget, LayoutAction, LayoutRequest, LoadedHints},
    lab::LabWindow,
    map_info::MapInfoWindow,
    map_tracker::MapTrackerWindow,
    tree_view::TreeOverlay,
};

pub(super) fn overlay_open_failed(name: &str) -> UiNotice {
    UiNotice::new(
        "overlay-open",
        format!("{name} 창을 열지 못했습니다. 다시 누르세요"),
        NoticeLevel::Error,
    )
}

#[derive(Debug, Default)]
pub(super) enum OverlaySlot<W> {
    #[default]
    Closed,
    Queued,
    Open(W),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum OverlayToggle {
    Close,
    OpenNow,
    None,
}

impl<W> OverlaySlot<W> {
    pub(super) fn is_open(&self) -> bool {
        matches!(self, Self::Open(_))
    }

    pub(super) fn is_queued(&self) -> bool {
        matches!(self, Self::Queued)
    }

    pub(super) fn as_ref(&self) -> Option<&W> {
        match self {
            Self::Open(window) => Some(window),
            Self::Closed | Self::Queued => None,
        }
    }

    pub(super) fn as_mut(&mut self) -> Option<&mut W> {
        match self {
            Self::Open(window) => Some(window),
            Self::Closed | Self::Queued => None,
        }
    }

    pub(super) fn set_open(&mut self, window: W) {
        *self = Self::Open(window);
    }

    pub(super) fn take_open(&mut self) -> Option<W> {
        self.take_open_if(|_| true)
    }

    pub(super) fn take_open_if(&mut self, matches: impl FnOnce(&W) -> bool) -> Option<W> {
        if self.as_ref().is_some_and(matches)
            && let Self::Open(window) = std::mem::take(self)
        {
            return Some(window);
        }
        None
    }

    pub(super) fn cancel_queued(&mut self) {
        if self.is_queued() {
            *self = Self::Closed;
        }
    }

    pub(super) fn queue(&mut self) {
        if matches!(self, Self::Closed) {
            *self = Self::Queued;
        }
    }

    pub(super) fn menu_state(&self, attached: bool) -> OverlayMenuState {
        if !attached {
            return OverlayMenuState::Idle;
        }
        match self {
            Self::Closed => OverlayMenuState::Idle,
            Self::Queued => OverlayMenuState::Queued,
            Self::Open(_) => OverlayMenuState::Open,
        }
    }

    pub(super) fn request_tray_toggle(
        &mut self,
        foreground: impl FnOnce() -> Option<bool>,
    ) -> OverlayToggle {
        match self {
            Self::Open(_) => OverlayToggle::Close,
            Self::Queued => {
                *self = Self::Closed;
                OverlayToggle::None
            }
            Self::Closed => match foreground() {
                Some(true) => OverlayToggle::OpenNow,
                Some(false) => {
                    *self = Self::Queued;
                    OverlayToggle::None
                }
                None => OverlayToggle::None,
            },
        }
    }

    pub(super) fn take_queued(&mut self, foreground: impl FnOnce() -> bool) -> bool {
        if self.is_queued() && foreground() {
            *self = Self::Closed;
            return true;
        }
        false
    }
}

#[derive(Default)]
pub(super) struct GemLinksSeen(BTreeMap<u8, (u64, Rc<Cell<usize>>)>);

impl GemLinksSeen {
    pub(super) fn get(&self, slot: u8, fingerprint: u64) -> Option<usize> {
        self.0
            .get(&slot)
            .filter(|(seen, _)| *seen == fingerprint)
            .map(|(_, cell)| cell.get())
    }

    pub(super) fn open_with<T, E>(
        &mut self,
        slot: u8,
        fingerprint: u64,
        seen: Rc<Cell<usize>>,
        open: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let opened = open()?;
        self.0.insert(slot, (fingerprint, seen));
        Ok(opened)
    }
}

pub(super) enum MapInfoOrigin {
    Omni,
    Recall,
    Hold,
}

impl MapInfoOrigin {
    /// 키를 누르는 동안만 보이는 창은 이동하려고 바깥을 클릭해도 닫지 않는다.
    pub(super) fn ignores_outside_clicks(&self, recall_hold: bool) -> bool {
        match self {
            Self::Omni => false,
            Self::Recall => recall_hold,
            Self::Hold => true,
        }
    }
}

pub(super) struct TransientOverlays {
    pub(super) acquire: Option<AcquireWindow>,
    pub(super) gem_links: Option<GemLinksWindow>,
    pub(super) gem_links_seen: GemLinksSeen,
    pub(super) gem_cut: Option<GemCutWindow>,
    pub(super) essence_table: Option<EssenceTableWindow>,
    /// Omni 키가 눌려 있는지. 에센스 표는 누르는 동안에만 보인다(상류 `omni-key.ahk:62`).
    pub(super) omni_down: bool,
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) map_info: Option<(MapInfoWindow, MapInfoOrigin)>,
    pub(super) last_map_info: Option<(MapReport, ItemMenu)>,
    pub(super) cheatsheet: OverlaySlot<CheatSheetWindow>,
    pub(super) alarm: OverlaySlot<crate::ui::notepad::AlarmWindow>,
    pub(super) anoints: OverlaySlot<crate::ui::anoints::AnointsWindow>,
    pub(super) map_tracker: OverlaySlot<MapTrackerWindow>,
    pub(super) menu_widget: Option<OpenMenuWidget>,
    pub(super) guide_hint: GuideHint,
    pub(super) hold_view: Option<HoldView>,
    pub(super) tree: TreeOverlay,
}

impl TransientOverlays {
    pub(super) fn surfaces(&self, out: &mut Vec<Surface>) {
        let Self {
            acquire,
            gem_links,
            gem_cut,
            essence_table,
            item_menu,
            map_info,
            cheatsheet,
            alarm,
            anoints,
            map_tracker,
            menu_widget,
            guide_hint,
            // 트리 도식은 전용 모드가 휠을 처리한다.
            tree: _,
            gem_links_seen: _,
            omni_down: _,
            last_map_info: _,
            hold_view: _,
        } = self;
        out.extend(acquire.as_ref().and_then(AcquireWindow::surface));
        out.extend(gem_links.as_ref().and_then(GemLinksWindow::surface));
        out.extend(gem_cut.as_ref().and_then(GemCutWindow::surface));
        out.extend(essence_table.as_ref().and_then(EssenceTableWindow::surface));
        out.extend(item_menu.as_ref().and_then(OpenItemMenu::surface));
        out.extend(map_info.as_ref().and_then(|(w, _)| w.surface()));
        out.extend(cheatsheet.as_ref().and_then(CheatSheetWindow::surface));
        out.extend(alarm.as_ref().and_then(|w| w.surface()));
        if let Some(w) = anoints.as_ref() {
            out.extend(w.surfaces());
        }
        out.extend(map_tracker.as_ref().and_then(MapTrackerWindow::surface));
        out.extend(menu_widget.as_ref().and_then(OpenMenuWidget::surface));
        for hold in [&guide_hint.hint, &guide_hint.layout]
            .into_iter()
            .filter_map(|p| p.hold.as_ref())
        {
            out.extend(hold.windows.iter().filter_map(GuideHintWindow::surface));
            if let HintStage::Lab(lab) = &hold.stage {
                out.extend(lab.surface());
            }
        }
    }

    pub(super) fn new(tree: TreeOverlay) -> Self {
        Self {
            acquire: None,
            gem_links: None,
            gem_links_seen: GemLinksSeen::default(),
            gem_cut: None,
            essence_table: None,
            omni_down: false,
            item_menu: None,
            map_info: None,
            last_map_info: None,
            cheatsheet: OverlaySlot::Closed,
            alarm: OverlaySlot::Closed,
            anoints: OverlaySlot::Closed,
            map_tracker: OverlaySlot::Closed,
            menu_widget: None,
            guide_hint: GuideHint::default(),
            hold_view: None,
            tree,
        }
    }

    /// 열려 있는 창을 ESC로 닫을 순서대로 늘어놓는다. `slots`는 화면에 보이는 슬롯 선택이다.
    fn escape_targets(
        &self,
        slots: Option<u64>,
        stash: Option<u64>,
    ) -> impl Iterator<Item = EscapeTarget> + Clone + use<> {
        let links = self.gem_links.as_ref().filter(|popup| popup.is_visible());
        let anoints = self.anoints.as_ref().map(|popup| popup.id());
        let sheet = self.cheatsheet.as_ref().map(CheatSheetWindow::id);
        [
            links.map(|popup| EscapeTarget::GemLinks(popup.id())),
            anoints.map(EscapeTarget::Anoints),
            sheet.map(EscapeTarget::CheatSheet),
            slots.map(EscapeTarget::GuideSelect),
            stash.map(EscapeTarget::Stash),
        ]
        .into_iter()
        .flatten()
    }

    /// 획득 창만 가변으로 빌리고 실제 표시 전환이 있을 때 나머지 창의 키를 읽는다.
    pub(super) fn acquire_with_digits<'a>(
        &'a mut self,
        hook: Option<&'a HookHandle>,
        stash_id: Option<u64>,
    ) -> (&'a mut Option<AcquireWindow>, impl Fn(u8, u64) + Copy + 'a) {
        let hint = &self.guide_hint;
        let map = &self.map_info;
        let sheet = &self.cheatsheet;
        let publish = move |count, generation| {
            if let Some(hook) = hook {
                let keys = shared_digits(
                    stash_id,
                    hint.digit_keys(),
                    map.as_ref().and_then(|(popup, _)| popup.digit_keys()),
                    sheet.as_ref().and_then(CheatSheetWindow::digit_keys),
                    (count, generation),
                );
                hook.set_digits(keys);
            }
        };
        (&mut self.acquire, publish)
    }

    fn publish_shared_digits(&mut self, hook: Option<&HookHandle>, stash_id: Option<u64>) {
        let (popup, publish) = self.acquire_with_digits(hook, stash_id);
        let (count, id) = popup
            .as_ref()
            .and_then(AcquireWindow::digit_keys)
            .unwrap_or_default();
        publish(count, id);
        if let Some(hook) = hook {
            hook.set_text_keys(
                self.cheatsheet
                    .as_ref()
                    .and_then(CheatSheetWindow::text_keys)
                    .or_else(|| self.anoints.as_ref()?.text_keys()),
            );
        }
    }

    pub(super) fn cancel_all_queued(&mut self) {
        self.cheatsheet.cancel_queued();
        self.anoints.cancel_queued();
        self.map_tracker.cancel_queued();
        self.alarm.cancel_queued();
    }

    pub(super) fn close_map_info(
        &mut self,
        cx: &mut AsyncApp,
        hook: Option<&HookHandle>,
        stash_id: Option<u64>,
    ) {
        if let Some((popup, _)) = self.map_info.take() {
            popup.close(cx);
            self.publish_shared_digits(hook, stash_id);
        }
    }

    pub(super) fn close_essence_table(&mut self, cx: &mut AsyncApp) {
        if let Some(popup) = self.essence_table.take() {
            popup.close(cx);
        }
    }

    pub(super) fn close_gem_cut(
        &mut self,
        cx: &mut AsyncApp,
        window: gpui::WindowId,
        hook: Option<&HookHandle>,
    ) {
        if let Some(popup) = self.gem_cut.take_if(|popup| popup.id() == window) {
            popup.close(cx, hook);
        }
    }

    pub(super) fn close_gem_links(&mut self, cx: &mut AsyncApp, window: gpui::WindowId) {
        if let Some(popup) = self.gem_links.take_if(|popup| popup.id() == window) {
            popup.close(cx);
        }
    }

    fn close_cheatsheet(&mut self, cx: &mut AsyncApp) -> Option<SheetTab> {
        let popup = self.cheatsheet.take_open()?;
        let tab = popup.active_tab(cx);
        popup.close(cx);
        tab
    }

    pub(super) fn close_transient(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if let Some(alarm) = self.alarm.take_open() {
            alarm.close(cx);
        }
        self.close_map_info(cx, None, None);
        if let Some(popup) = self.map_tracker.take_open() {
            popup.close(cx);
        }
        self.close_essence_table(cx);
        let Self {
            tree,
            gem_cut,
            gem_links,
            item_menu,
            menu_widget,
            ..
        } = self;
        self.guide_hint.close(cx);
        self.hold_view = None;
        tree.close(cx, hook);
        reset_wheel(hook);
        if let Some(popup) = gem_links.take() {
            popup.close(cx);
        }
        if let Some(popup) = gem_cut.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = item_menu.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = menu_widget.take() {
            popup.close(cx, hook);
        }
    }
}

/// ESC 한 번에 하나씩 닫는 창과 그 창을 연 회차. 맵 기록, 알람, 젬 획득은 플레이 중에도 떠 있어 넣지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscapeTarget {
    Anoints(WindowId),
    Stash(u64),
    CheatSheet(WindowId),
    GuideSelect(u64),
    GemLinks(WindowId),
}

impl EscapeTarget {
    /// 훅에 게시할 ID. 위 8비트가 종류라 다른 창이나 닫았다 다시 연 창과 겹치지 않는다.
    fn id(self) -> u64 {
        let (kind, opening) = match self {
            Self::Anoints(window) => (1, window.as_u64()),
            Self::Stash(id) => (2, id),
            Self::CheatSheet(window) => (3, window.as_u64()),
            Self::GuideSelect(opening) => (4, opening),
            Self::GemLinks(window) => (5, window.as_u64()),
        };
        (kind << 56) | (opening & ((1 << 56) - 1))
    }

    /// 트리 도식이나 아이템 메뉴가 열려 있으면 그쪽이 ESC를 먼저 받는지.
    fn yields(self) -> bool {
        match self {
            Self::Anoints(_) | Self::Stash(_) => false,
            Self::CheatSheet(_) | Self::GuideSelect(_) | Self::GemLinks(_) => true,
        }
    }
}

/// 닫을 순서대로 늘어놓은 창에서 훅이 볼 둘을 고른다.
fn overlay_escapes(open: impl Iterator<Item = EscapeTarget> + Clone) -> OverlayEscapes {
    OverlayEscapes {
        top: open.clone().next().map(EscapeTarget::id),
        over_menus: open
            .clone()
            .find(|target| !target.yields())
            .map(EscapeTarget::id),
    }
}

/// 키를 누른 대상과 영역을 함께 게시한다. 같은 수의 키를 쓰는 새 창도 구별한다.
fn shared_digits(
    stash_id: Option<u64>,
    layout: Option<(u8, u64)>,
    map: Option<DigitKeys>,
    cheatsheet: Option<DigitKeys>,
    purchase: (u8, u64),
) -> Option<DigitKeys> {
    let (count, target) = if let Some(id) = stash_id {
        (5, DigitTarget::Stash(id))
    } else if let Some((count, window)) = layout.filter(|(count, _)| *count != 0) {
        (count, DigitTarget::Layout(window))
    } else if map.or(cheatsheet).is_some() {
        return map.or(cheatsheet);
    } else {
        (purchase.0, DigitTarget::Purchase(purchase.1))
    };
    (count != 0).then_some(DigitKeys {
        count,
        target,
        region: None,
    })
}

#[derive(Default)]
pub(super) struct GuideHint {
    hint: PictureHold,
    layout: PictureHold,
    picks: LayoutPicks,
    /// 지난 동기화 때 게시한 키 수와 배치도 창이다.
    digits: Option<(u8, u64)>,
}

#[derive(Default)]
struct LayoutPicks {
    entries: std::collections::VecDeque<(LayoutKey, LayoutPick)>,
}

type LayoutKey = (String, Option<u64>);

const KEPT_PICKS: usize = 8;

impl LayoutPicks {
    fn get(&self, key: &LayoutKey) -> LayoutPick {
        self.entries
            .iter()
            .find(|(entry, _)| entry == key)
            .map(|(_, pick)| pick.clone())
            .unwrap_or_default()
    }

    fn update(&mut self, key: LayoutKey, change: impl FnOnce(&mut LayoutPick) -> bool) -> bool {
        let mut pick = self.get(&key);
        if !change(&mut pick) {
            return false;
        }
        self.entries.retain(|(entry, _)| *entry != key);
        if pick != LayoutPick::default() {
            if self.entries.len() >= KEPT_PICKS {
                self.entries.pop_front();
            }
            self.entries.push_back((key, pick));
        }
        true
    }
}

#[derive(Default)]
struct PictureHold {
    request: u64,
    hold: Option<HintHold>,
}

struct HintHold {
    generation: u64,
    source: Option<PictureSource>,
    stage: HintStage,
    windows: Vec<GuideHintWindow>,
}

enum PictureSource {
    Layout { area: AreaId, seed: Option<u64> },
    Hint { page: u64, area: u64 },
}

impl PictureSource {
    fn capture(session: &Session, layout: bool, lab: &LabState) -> Option<Self> {
        if layout {
            let area = session.last_area_for_omni()?.clone();
            let seed = lab.area_seed(area.as_str());
            return Some(Self::Layout { area, seed });
        }
        Some(Self::Hint {
            page: session.guide_page_generation(),
            area: session.area_generation(),
        })
    }

    fn matches(&self, session: &Session, lab: &LabState) -> bool {
        match self {
            Self::Layout { area, seed } => {
                session.last_area_for_omni() == Some(area) && lab.area_seed(area.as_str()) == *seed
            }
            Self::Hint { page, area } => {
                *page == session.guide_page_generation() && *area == session.area_generation()
            }
        }
    }
}

enum HintStage {
    Requested,
    Loading { _task: Task<()> },
    Ready(LoadedHints),
    Shown,
    Lab(LabWindow),
}

impl HintHold {
    fn close_pictures(&mut self, cx: &mut AsyncApp) {
        for window in self.windows.drain(..) {
            window.close(cx);
        }
    }

    fn layout_window(&self) -> Option<&GuideHintWindow> {
        match &self.stage {
            HintStage::Shown => self
                .windows
                .iter()
                .find(|window| window.layout_keys().is_some()),
            HintStage::Requested
            | HintStage::Loading { .. }
            | HintStage::Ready(_)
            | HintStage::Lab(_) => None,
        }
    }

    // 이전 그림이 보이는 동안 숫자키를 다른 창에 넘기지 않는다.
    // 새 그림이 표시되기 전까지 추가 선택은 무시한다.
    fn visible_layout_keys(&self) -> Option<(u8, u64)> {
        self.windows.iter().find_map(GuideHintWindow::layout_keys)
    }

    fn reload(&mut self) {
        self.stage = HintStage::Requested;
        // 교체할 배치도가 남아 있으면 새 그림을 기다리는 동안에도 지역을 확인한다.
        if let Some(PictureSource::Hint { .. }) = self.source {
            self.source = None;
        }
    }

    fn close(mut self, cx: &mut AsyncApp) {
        self.close_pictures(cx);
        if let HintStage::Lab(window) = self.stage {
            window.close(cx);
        }
    }
}

impl GuideHint {
    fn slot(&mut self, layout: bool) -> &mut PictureHold {
        if layout {
            &mut self.layout
        } else {
            &mut self.hint
        }
    }

    pub(super) fn key(
        &mut self,
        cx: &mut AsyncApp,
        key: ActionKey,
        phase: ActionPhase,
        generation: u64,
    ) {
        self.slot(key == ActionKey::ZoneLayout)
            .key(cx, phase, generation);
    }

    pub(super) fn loaded(
        &mut self,
        cx: &mut AsyncApp,
        layout: bool,
        request: u64,
        result: Option<LoadedHints>,
    ) {
        self.slot(layout).loaded(cx, request, result);
    }

    pub(super) fn close(&mut self, cx: &mut AsyncApp) {
        self.hint.close(cx);
        self.layout.close(cx);
    }

    pub(super) fn lab_window(&self) -> Option<WindowId> {
        self.layout.lab_window().or_else(|| self.hint.lab_window())
    }

    fn holds(&mut self) -> impl Iterator<Item = &mut HintHold> {
        [&mut self.hint, &mut self.layout]
            .into_iter()
            .filter_map(|slot| slot.hold.as_mut())
    }

    /// 지금 보이는 배치도의 숫자키 수. 닫힌 창은 세지 않는다.
    fn digit_keys(&self) -> Option<(u8, u64)> {
        [&self.hint, &self.layout]
            .into_iter()
            .filter_map(|slot| slot.hold.as_ref()?.visible_layout_keys())
            .max_by_key(|(count, _)| *count)
    }
}

impl PictureHold {
    fn key(&mut self, cx: &mut AsyncApp, phase: ActionPhase, generation: u64) {
        match phase {
            ActionPhase::Long => {
                self.close(cx);
                self.request = self.request.wrapping_add(1);
                self.hold = Some(HintHold {
                    generation,
                    source: None,
                    stage: HintStage::Requested,
                    windows: Vec::new(),
                });
            }
            ActionPhase::Release => self.close(cx),
            ActionPhase::Press | ActionPhase::Pending | ActionPhase::Short => {}
        }
    }

    fn loaded(&mut self, cx: &mut AsyncApp, request: u64, result: Option<LoadedHints>) {
        if request == self.request
            && let Some(hold) = self.hold.as_mut()
            && matches!(hold.stage, HintStage::Loading { .. })
        {
            match result {
                Some(loaded) => hold.stage = HintStage::Ready(loaded),
                None => {
                    if let Some(hold) = self.hold.take() {
                        hold.close(cx);
                    }
                }
            }
        }
    }

    fn close(&mut self, cx: &mut AsyncApp) {
        if let Some(hold) = self.hold.take() {
            hold.close(cx);
        }
    }

    fn lab_window(&self) -> Option<WindowId> {
        match &self.hold.as_ref()?.stage {
            HintStage::Lab(window) => Some(window.id()),
            HintStage::Requested
            | HintStage::Loading { .. }
            | HintStage::Ready(_)
            | HintStage::Shown => None,
        }
    }
}

impl Coordinator {
    fn open_escape_targets(&self) -> impl Iterator<Item = EscapeTarget> + Clone + use<> {
        let slots = self.slots.borrow().open_id();
        self.overlays.escape_targets(
            slots.filter(|_| self.shown.guide_select),
            self.stash.open_id(),
        )
    }

    pub(super) fn overlay_escapes(&self) -> OverlayEscapes {
        overlay_escapes(self.open_escape_targets())
    }

    /// ESC로 닫을 창을 훅에 게시한다. 입력을 하나 처리할 때마다, 그리고 창을 놓은 뒤에 부른다.
    pub(super) fn publish_overlay_escape(&self) {
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            hook.watch_overlay_escape(self.overlay_escapes());
        }
    }

    pub(super) fn handle_overlay_escape(&mut self, cx: &mut AsyncApp, id: u64) {
        let target = self.open_escape_targets().find(|target| target.id() == id);
        match target {
            Some(EscapeTarget::Anoints(_)) => self.close_anoints(cx),
            Some(EscapeTarget::Stash(_)) => self.close_stash(cx),
            Some(EscapeTarget::CheatSheet(_)) => self.close_cheatsheet(cx),
            Some(EscapeTarget::GemLinks(window)) => self.overlays.close_gem_links(cx, window),
            Some(EscapeTarget::GuideSelect(_)) => self.model.update(cx, |model, cx| {
                self.slots.borrow_mut().close(&mut model.session);
                cx.notify();
            }),
            None => {}
        }
    }

    pub(super) fn close_cheatsheet(&mut self, cx: &mut AsyncApp) {
        let held_keys = self
            .overlays
            .cheatsheet
            .as_ref()
            .is_some_and(|popup| popup.digit_keys().is_some() || popup.text_keys().is_some());
        if let Some(tab) = self.overlays.close_cheatsheet(cx) {
            self.qol.last_cheatsheet_tab = tab;
            self.app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        }
        if held_keys {
            self.publish_shared_digits();
        }
    }

    pub(super) fn close_map_info(&mut self, cx: &mut AsyncApp) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays.close_map_info(cx, hook, self.stash.open_id());
    }

    pub(super) fn sync_guide_hint(&mut self, cx: &mut AsyncApp, guide_was_shown: bool) -> bool {
        let raised = if self.settings.guide.enabled {
            let hint = self.sync_picture(cx, guide_was_shown, false);
            let layout = self.sync_picture(cx, guide_was_shown, true);
            hint || layout
        } else {
            self.overlays.guide_hint.close(cx);
            false
        };
        let keys = self.overlays.guide_hint.digit_keys();
        if keys != self.overlays.guide_hint.digits {
            self.overlays.guide_hint.digits = keys;
            self.publish_shared_digits();
        }
        raised
    }

    /// 숫자 키와 치트시트 성유 창의 검색칸이 받을 글쇠를 훅에 게시한다.
    pub(super) fn publish_shared_digits(&mut self) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays
            .publish_shared_digits(hook, self.stash.open_id());
    }

    pub(super) fn close_acquire(&mut self, cx: &mut AsyncApp) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        let (popup, publish) = self
            .overlays
            .acquire_with_digits(hook, self.stash.open_id());
        if let Some(popup) = popup.take() {
            popup.close(cx, &publish);
        }
    }

    pub(super) fn handle_layout_action(
        &mut self,
        cx: &mut AsyncApp,
        window: u64,
        action: LayoutAction,
    ) {
        let guide_hint = &mut self.overlays.guide_hint;
        let lab = &self.lab;
        self.model.read_with(cx, |model, _| {
            let session = &model.session;
            let Some(area) = session.last_area_for_omni() else {
                return;
            };
            let current = |hold: &HintHold| {
                self.foreground_epoch.accepts(hold.generation)
                    && hold
                        .source
                        .as_ref()
                        .is_some_and(|source| source.matches(session, lab))
            };
            let Some(files) = [&guide_hint.hint, &guide_hint.layout]
                .into_iter()
                .filter_map(|slot| slot.hold.as_ref())
                .filter(|hold| current(hold))
                .find_map(|hold| hold.layout_window()?.layout_files(window))
            else {
                return;
            };
            let zone = area.as_str();
            let key = (zone.to_ascii_lowercase(), lab.area_seed(zone));
            let changed = guide_hint.picks.update(key, |pick| match action {
                LayoutAction::Key(key) => pick.press(files, key),
                LayoutAction::Rotate { variant, clockwise } => {
                    pick.turn(&variant, |turn| turn.rotated(clockwise));
                    true
                }
                LayoutAction::Mirror { variant } => {
                    pick.turn(&variant, Orientation::mirrored);
                    true
                }
                LayoutAction::Reset => std::mem::take(pick) != LayoutPick::default(),
            });
            if changed {
                for hold in guide_hint.holds().filter(|hold| current(hold)) {
                    if hold.layout_window().is_some() {
                        hold.reload();
                    }
                }
            }
        });
    }

    fn sync_picture(&mut self, cx: &mut AsyncApp, guide_was_shown: bool, layout: bool) -> bool {
        let Some(mut hold) = self.overlays.guide_hint.slot(layout).hold.take() else {
            return false;
        };
        let Some(current) = self.attached.as_ref().filter(|current| {
            self.foreground_epoch.accepts(hold.generation) && current.in_foreground()
        }) else {
            hold.close(cx);
            return false;
        };
        let include_layout = layout || self.settings.hold_views().zone_layout;
        let lab_area = include_layout
            && self.lab.enabled
            && self.model.read_with(cx, |model, _| {
                in_lab(model.session.last_area_for_omni().map(|area| area.as_str()))
            });
        if let Some(source) = &hold.source
            && !self
                .model
                .read_with(cx, |model, _| source.matches(&model.session, &self.lab))
        {
            hold.close(cx);
            return false;
        }
        let guide_visible = guide_was_shown && self.shown.guide;
        let target = || {
            let hwnd = self.windows.hwnds[Panel::Guide];
            let guide = guide_visible
                .then(|| {
                    window::flush_deferred();
                    window::outer_rect(hwnd)
                })
                .flatten();
            HintTarget {
                layout_scale: self.settings.guide.layout_scale,
                hint_scale: self.settings.guide.hint_scale,
                client: current.rect,
                guide,
            }
        };
        // 숨은 가이드를 이번에 다시 띄웠으면 자리를 잡은 다음 차례에 그림을 붙인다.
        if !layout
            && self.shown.guide
            && !guide_was_shown
            && matches!(hold.stage, HintStage::Requested)
        {
            self.overlays.guide_hint.slot(layout).hold = Some(hold);
            return false;
        }
        let mut raised = false;
        let generation = hold.generation;
        let stage = std::mem::replace(&mut hold.stage, HintStage::Requested);
        let next = 'stage: {
            Some(match stage {
                HintStage::Requested if lab_area => {
                    let tx = self.menu_tx.clone();
                    match LabWindow::open(
                        cx,
                        current.rect,
                        current.scale,
                        self.lab.stamp(),
                        self.lab.snapshot(),
                        || current.in_foreground(),
                        move |window, action| {
                            let _ =
                                tx.try_send(MenuInput::Overlay(OverlayInput::Lab(window, action)));
                        },
                    ) {
                        Ok(Some(window)) => {
                            raised = true;
                            hold.close_pictures(cx);
                            HintStage::Lab(window)
                        }
                        Ok(None) => break 'stage None,
                        Err(_) => {
                            log::warn!("미궁 배치 오버레이를 열지 못했습니다");
                            self.windows.notices.push(overlay_open_failed("미궁 배치"));
                            break 'stage None;
                        }
                    }
                }
                HintStage::Lab(mut window) => {
                    if lab_area
                        && window.sync(cx, current.rect, self.lab.stamp(), || self.lab.snapshot())
                    {
                        HintStage::Lab(window)
                    } else {
                        window.close(cx);
                        break 'stage None;
                    }
                }
                HintStage::Requested => {
                    let layouts_on = self
                        .settings_store
                        .read_with(cx, |settings, _| settings.live().guide.zone_layouts);
                    let (zone, layouts_dir, hint) = self.model.read_with(cx, |model, _| {
                        let session = &model.session;
                        hold.source = PictureSource::capture(session, layout, &self.lab);
                        let zone = (include_layout && layouts_on && !session.in_town())
                            .then(|| session.last_area_for_omni())
                            .flatten()
                            .map(|area| area.as_str().to_owned());
                        (
                            zone,
                            session.pack().dir.join(exile_core::layouts::DIR),
                            (!layout && self.settings.hold_views().guide_hint && guide_visible)
                                .then(|| session.displayed_hint())
                                .flatten(),
                        )
                    });
                    if zone.is_none() && hint.is_none() {
                        break 'stage None;
                    }
                    let pick = zone.as_ref().map(|zone| {
                        let key = (zone.to_ascii_lowercase(), self.lab.area_seed(zone));
                        self.overlays.guide_hint.picks.get(&key)
                    });
                    let slot = self.overlays.guide_hint.slot(layout);
                    let request = slot.request;
                    let tx = self.menu_tx.clone();
                    HintStage::Loading {
                        _task: cx.background_executor().spawn(async move {
                            let layouts = zone.zip(pick).map(|(zone, pick)| {
                                let files = exile_core::layouts::zone_files(&layouts_dir, &zone);
                                LayoutRequest {
                                    view: pick.view(&files),
                                    files,
                                }
                            });
                            let result = LoadedHints::load(layouts.as_ref(), hint.as_deref());
                            let _ = tx.try_send(MenuInput::GuideHintLoaded {
                                layout,
                                request,
                                result,
                            });
                        }),
                    }
                }
                stage @ HintStage::Loading { .. } => stage,
                HintStage::Ready(loaded) => {
                    let target = target();
                    let mut windows = Vec::new();
                    for pictures in [loaded.layouts, loaded.hint].into_iter().flatten() {
                        let tx = self.menu_tx.clone();
                        match GuideHintWindow::open(
                            cx,
                            pictures,
                            target,
                            current.scale,
                            || current.in_foreground(),
                            move |window, action| {
                                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::Layout(
                                    window, generation, action,
                                )));
                            },
                        ) {
                            Ok(Some(window)) => windows.push(window),
                            Ok(None) => {}
                            Err(_) => {
                                log::warn!("그림 창을 열지 못했습니다");
                                self.windows.notices.push(overlay_open_failed("그림"));
                            }
                        }
                    }
                    hold.close_pictures(cx);
                    if windows.is_empty() {
                        break 'stage None;
                    }
                    raised = true;
                    hold.windows = windows;
                    HintStage::Shown
                }
                HintStage::Shown => {
                    let target = target();
                    let mut kept = Vec::new();
                    for mut window in hold.windows.drain(..) {
                        if window.place(cx, target) {
                            kept.push(window);
                        } else {
                            window.close(cx);
                        }
                    }
                    if kept.is_empty() {
                        break 'stage None;
                    }
                    hold.windows = kept;
                    HintStage::Shown
                }
            })
        };
        let Some(stage) = next else {
            hold.close_pictures(cx);
            return false;
        };
        hold.stage = stage;
        self.overlays.guide_hint.slot(layout).hold = Some(hold);
        raised
    }
}

#[cfg(test)]
mod tests {
    use exile_core::geometry::PhysicalRect;

    #[test]
    fn only_held_map_recall_ignores_outside_clicks() {
        use super::MapInfoOrigin::{Hold, Omni, Recall};
        assert!(Recall.ignores_outside_clicks(true));
        assert!(!Recall.ignores_outside_clicks(false));
        assert!(Hold.ignores_outside_clicks(false));
        assert!(!Omni.ignores_outside_clicks(true));
        assert!(!Omni.ignores_outside_clicks(false));
    }

    #[test]
    fn escape_ids_tell_windows_and_reopened_windows_apart() {
        use super::{EscapeTarget::*, overlay_escapes};
        let window = gpui::WindowId::from;
        let targets = [
            Anoints(window(1)),
            Stash(1),
            CheatSheet(window(1 | (1 << 32))),
            CheatSheet(window(1 | (3 << 32))),
            GuideSelect(1),
            GuideSelect(2),
            GemLinks(window(1)),
        ];
        let mut ids: Vec<_> = targets.map(super::EscapeTarget::id).into();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), targets.len());
        assert!(!ids.contains(&0), "0은 훅에서 감시하지 않는다는 뜻이다");

        let sheet = CheatSheet(window(1 | (1 << 32)));
        let over_stash = overlay_escapes([sheet, Stash(1)].into_iter());
        assert_eq!(over_stash.top, Some(sheet.id()));
        assert_eq!(over_stash.over_menus, Some(Stash(1).id()));
        let select = overlay_escapes([GuideSelect(2)].into_iter());
        assert_eq!(
            (select.top, select.over_menus),
            (Some(GuideSelect(2).id()), None)
        );
        assert_eq!(overlay_escapes([].into_iter()), Default::default());
    }

    #[test]
    fn escape_closes_open_windows_one_by_one_and_leaves_the_rest_to_the_game() {
        use super::{EscapeTarget::*, overlay_escapes};

        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        // 플레이 중에도 떠 있는 창만 열려 있으면 훅이 볼 창이 없어 ESC가 게임으로 간다.
        overlays
            .map_tracker
            .set_open(MapTrackerWindow::test_open(&mut app));
        overlays
            .alarm
            .set_open(crate::ui::notepad::AlarmWindow::test_open(&mut app));
        assert_eq!(
            overlay_escapes(overlays.escape_targets(None, None)),
            OverlayEscapes::default()
        );

        let mut links = links_popup(&mut app, |_| {});
        let anoints = crate::ui::anoints::AnointsWindow::test_open(&mut app);
        let sheet = CheatSheetWindow::test_open(&mut app);
        let mut expected = vec![
            GemLinks(links.id()),
            Anoints(anoints.id()),
            CheatSheet(sheet.id()),
            GuideSelect(1),
            Stash(1),
        ];
        links.set_visible_for_test(false);
        overlays.gem_links = Some(links);
        assert_eq!(
            overlay_escapes(overlays.escape_targets(None, None)),
            OverlayEscapes::default(),
            "아직 보이지 않는 젬 링크가 게임의 ESC를 막으면 안 된다"
        );
        let links = overlays.gem_links.as_mut().unwrap();
        links.set_visible_for_test(true);
        overlays.anoints.set_open(anoints);
        overlays.cheatsheet.set_open(sheet);
        let (mut slots, mut stash) = (Some(1), Some(1));
        while !expected.is_empty() {
            let open: Vec<_> = overlays.escape_targets(slots, stash).collect();
            assert_eq!(open, expected);
            match expected.remove(0) {
                GemLinks(id) => {
                    overlays.close_gem_links(&mut app.to_async(), id);
                    assert!(overlays.gem_links.is_none());
                }
                Anoints(_) => drop(overlays.anoints.take_open()),
                CheatSheet(_) => drop(overlays.cheatsheet.take_open()),
                GuideSelect(_) => slots = None,
                Stash(_) => stash = None,
            }
        }
        assert!(overlays.map_tracker.is_open() && overlays.alarm.is_open());
        assert_eq!(
            overlay_escapes(overlays.escape_targets(slots, stash)),
            OverlayEscapes::default()
        );
    }

    #[test]
    fn layouts_keep_digits_while_shown_and_hand_them_back_on_release() {
        use DigitTarget::*;
        let rect = PhysicalRect {
            x: 10,
            y: 32,
            width: 120,
            height: 60,
        };
        let sheet = Some(DigitKeys {
            count: 3,
            target: CheatSheet(12),
            region: Some(rect),
        });
        let global = |count, target| {
            Some(DigitKeys {
                count,
                target,
                region: None,
            })
        };
        let layout = Some((2, 12));
        let map = Some(DigitKeys {
            count: 5,
            target: Rank(12),
            region: Some(rect),
        });
        for purchase in [(0, 0), (2, 12), (0, 12)] {
            for id in [12, 13] {
                assert_eq!(
                    shared_digits(Some(id), layout, map, sheet, purchase),
                    global(5, Stash(id))
                );
            }
            for rank in [None, map] {
                for popup in [None, sheet] {
                    assert_eq!(
                        shared_digits(None, layout, rank, popup, purchase),
                        global(2, Layout(12))
                    );
                }
            }
            assert_eq!(shared_digits(None, None, map, None, purchase), map);
            assert_eq!(
                shared_digits(None, Some((0, 12)), map, sheet, purchase),
                map
            );
            assert_eq!(shared_digits(None, None, None, sheet, purchase), sheet);
            assert_eq!(
                shared_digits(None, None, None, None, purchase),
                if purchase.0 != 0 {
                    global(purchase.0, Purchase(purchase.1))
                } else {
                    None
                }
            );
        }
    }

    #[test]
    fn digit_ownership_ignores_the_cached_count_of_a_layout_that_is_not_open() {
        let hint = GuideHint {
            digits: Some((3, 14)),
            ..Default::default()
        };
        assert_eq!(hint.digit_keys(), None);
    }

    #[test]
    fn layout_picks_are_kept_per_area_instance_and_the_oldest_is_dropped() {
        use exile_core::layouts::{LayoutPick, ZoneFile};
        let files: Vec<_> = ["1", "2"]
            .into_iter()
            .map(|variant| ZoneFile {
                variant: variant.to_owned(),
                path: variant.into(),
            })
            .collect();
        let mut picks = super::LayoutPicks::default();
        let key = |seed| ("g1_5".to_owned(), Some(seed));
        assert!(picks.update(key(1), |pick| pick.press(&files, 2)));
        assert_ne!(picks.get(&key(1)), LayoutPick::default());
        assert_eq!(picks.get(&key(2)), LayoutPick::default());
        assert!(!picks.update(key(2), |pick| pick.press(&files, 9)));
        assert_eq!(picks.entries.len(), 1);
        for seed in 2..=super::KEPT_PICKS as u64 + 1 {
            picks.update(key(seed), |pick| pick.press(&files, 1));
        }
        assert_eq!(picks.entries.len(), super::KEPT_PICKS);
        assert_eq!(picks.get(&key(1)), LayoutPick::default());
        assert!(picks.update(key(2), |pick| std::mem::take(pick) != LayoutPick::default()));
        assert_eq!(picks.entries.len(), super::KEPT_PICKS - 1);
    }

    #[test]
    fn overlay_open_failure_prompts_the_user_to_retry() {
        let notice = super::overlay_open_failed("치트시트");
        assert_eq!(notice.key, "overlay-open");
        assert_eq!(notice.level, super::NoticeLevel::Error);
        assert_eq!(notice.text, "치트시트 창을 열지 못했습니다. 다시 누르세요");
    }

    #[test]
    fn gem_links_seen_is_kept_per_slot_and_dropped_when_the_sets_change() {
        let mut seen = GemLinksSeen::default();
        let open = |seen: &mut GemLinksSeen, slot, print, index| {
            seen.open_with(slot, print, Rc::new(Cell::new(index)), || Ok::<_, ()>(()))
        };
        open(&mut seen, 0, 11, 3).unwrap();
        open(&mut seen, 1, 22, 5).unwrap();
        assert_eq!(seen.get(0, 11), Some(3));
        assert_eq!(seen.get(1, 22), Some(5));
        assert_eq!(seen.get(0, 99), None);
        open(&mut seen, 0, 99, 1).unwrap();
        assert_eq!(seen.get(0, 99), Some(1));
        assert_eq!(seen.get(0, 11), None);
    }

    #[test]
    fn gem_links_seen_survives_a_failed_open() {
        let mut seen = GemLinksSeen::default();
        let cell = Rc::new(Cell::new(4));
        seen.open_with(2, 7, Rc::clone(&cell), || Ok::<_, ()>(()))
            .unwrap();
        let failed = Rc::new(Cell::new(0));
        assert!(seen.open_with(2, 7, failed, || Err::<(), _>(())).is_err());
        assert_eq!(seen.get(2, 7), Some(4));
        cell.set(6);
        assert_eq!(seen.get(2, 7), Some(6));
    }
    use super::*;

    #[test]
    fn queued_overlay_waits_for_foreground_and_consumes_the_request_once() {
        let mut slot = OverlaySlot::<()>::default();
        assert!(matches!(slot, OverlaySlot::Closed));
        assert_eq!(
            slot.request_tray_toggle(|| Some(false)),
            OverlayToggle::None
        );
        assert!(slot.is_queued());
        assert!(!slot.take_queued(|| false));
        assert!(slot.is_queued());
        assert!(slot.take_queued(|| true));
        assert!(!slot.take_queued(|| panic!("request already consumed")));
    }

    #[test]
    fn closed_overlay_only_requests_an_immediate_open_when_attached_and_foreground() {
        let mut slot = OverlaySlot::<()>::default();
        assert_eq!(slot.request_tray_toggle(|| None), OverlayToggle::None);
        assert!(matches!(slot, OverlaySlot::Closed));
        assert_eq!(
            slot.request_tray_toggle(|| Some(true)),
            OverlayToggle::OpenNow
        );
        assert!(matches!(slot, OverlaySlot::Closed));
    }

    #[test]
    fn taking_an_open_window_preserves_a_queued_request() {
        let mut slot = OverlaySlot::<()>::Queued;
        assert_eq!(slot.take_open(), None);
        assert!(slot.is_queued());
    }

    #[test]
    fn closing_from_the_window_ignores_stale_ids_and_lets_one_toggle_reopen() {
        let mut slot = OverlaySlot::Closed;
        slot.set_open(7);
        assert_eq!(slot.take_open_if(|&id| id == 3), None);
        assert_eq!(
            slot.request_tray_toggle(|| Some(true)),
            OverlayToggle::Close
        );

        assert_eq!(slot.take_open_if(|&id| id == 7), Some(7));
        assert_eq!(slot.menu_state(true), OverlayMenuState::Idle);
        assert_eq!(
            slot.request_tray_toggle(|| Some(true)),
            OverlayToggle::OpenNow
        );
    }

    #[test]
    fn setting_open_replaces_the_queue_and_canceling_only_clears_queued_requests() {
        let mut slot = OverlaySlot::Queued;
        slot.set_open(42);
        slot.cancel_queued();
        slot.queue();
        assert_eq!(slot.take_open(), Some(42));
        assert!(matches!(slot, OverlaySlot::Closed));

        slot.queue();
        slot.cancel_queued();
        slot.cancel_queued();
        assert!(matches!(slot, OverlaySlot::Closed));
    }

    fn enter_layout_area(
        session: &mut Session,
        lab: &mut LabState,
        area: &str,
        seed: Option<u64>,
        now: u32,
    ) {
        let event = exile_core::log::LogEvent::AreaGenerated {
            area: area.into(),
            level: 1,
            seed,
        };
        session.apply_log(&event, now);
        lab.on_log(&event);
    }

    #[test]
    fn held_zone_layout_survives_f4_in_the_same_act_until_area_change() {
        use exile_core::input::Action;
        let mut session = crate::app::tests::reconnect_session(Default::default());
        let home = tempfile::tempdir().unwrap();
        let mut lab = LabState::new(home.path());
        enter_layout_area(&mut session, &mut lab, "1_1_1", Some(1), 0);
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        let mut pictures = GuideHint::default();
        pictures.key(&mut cx, ActionKey::ZoneLayout, ActionPhase::Long, 1);
        let hold = pictures.layout.hold.as_mut().unwrap();
        hold.source = PictureSource::capture(&session, true, &lab);
        let layout = hold.source.as_ref().unwrap();
        let hint = PictureSource::capture(&session, false, &lab).unwrap();
        let page = session.guide_page_generation();
        let act = session.displayed().act;
        session.apply_action(
            Action {
                key: ActionKey::GuideNext,
                phase: ActionPhase::Short,
            },
            100,
        );
        assert_eq!(session.displayed().act, act);
        assert_ne!(session.guide_page_generation(), page);
        assert!(layout.matches(&session, &lab));
        assert!(!hint.matches(&session, &lab));
        enter_layout_area(&mut session, &mut lab, "1_1_9a", Some(1), 200);
        assert!(!layout.matches(&session, &lab));
    }

    #[test]
    fn held_zone_layout_tracks_its_exact_area_and_seed() {
        let home = tempfile::tempdir().unwrap();
        for (second_area, first_seed, second_seed, expected) in [
            ("1_1_9a", Some(1), Some(1), true),
            ("1_1_9a", Some(1), Some(2), false),
            ("1_1_9a", Some(1), None, false),
            ("1_1_9a", None, Some(1), false),
            ("1_1_9a", None, None, true),
            ("1_1_9A", Some(1), Some(1), false),
            ("1_1_1", None, None, false),
        ] {
            let mut session = crate::app::tests::reconnect_session(Default::default());
            let mut lab = LabState::new(home.path());
            enter_layout_area(&mut session, &mut lab, "1_1_9a", first_seed, 0);
            let source = PictureSource::capture(&session, true, &lab).unwrap();
            enter_layout_area(&mut session, &mut lab, second_area, second_seed, 100);
            assert_eq!(
                source.matches(&session, &lab),
                expected,
                "{second_area}: {first_seed:?} → {second_seed:?}"
            );
        }
    }

    fn layout_test_app() -> gpui::TestAppContext {
        use crate::ui::theme::{self, Theme};
        let app = gpui::TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: theme::FONT_FAMILY.into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            })
        });
        app
    }

    #[test]
    fn reopening_a_layout_with_the_same_key_count_invalidates_queued_digits() {
        let mut app = layout_test_app();
        let mut cx = app.to_async();
        let mut pictures = GuideHint::default();
        let mut reopen = || {
            pictures.key(&mut cx, ActionKey::ZoneLayout, ActionPhase::Long, 1);
            let hold = pictures.layout.hold.as_mut().unwrap();
            hold.stage = HintStage::Shown;
            hold.windows.push(GuideHintWindow::test_layout(&mut app));
            shared_digits(None, pictures.digit_keys(), None, None, (0, 0)).unwrap()
        };
        let before = reopen();
        let after = reopen();
        assert_eq!(before.count, 1);
        assert_eq!(after.count, 1);
        let (DigitTarget::Layout(old), DigitTarget::Layout(new)) = (before.target, after.target)
        else {
            panic!("배치도 키 대상")
        };
        let active = pictures
            .layout
            .hold
            .as_ref()
            .unwrap()
            .layout_window()
            .unwrap();
        assert!(active.layout_files(old).is_none());
        assert!(active.layout_files(new).is_some());
        pictures.close(&mut cx);
    }

    #[test]
    fn visible_layout_keeps_its_digits_until_the_replacement_is_ready_or_closed() {
        let mut app = layout_test_app();
        let mut cx = app.to_async();
        let mut pictures = GuideHint::default();
        pictures.key(&mut cx, ActionKey::ZoneLayout, ActionPhase::Long, 1);
        let hold = pictures.layout.hold.as_mut().unwrap();
        hold.stage = HintStage::Shown;
        hold.windows.push(GuideHintWindow::test_layout(&mut app));
        let owner = |pictures: &GuideHint| {
            shared_digits(None, pictures.digit_keys(), None, None, (3, 72)).unwrap()
        };
        let layout = owner(&pictures);
        assert_eq!(layout.count, 1);
        assert!(matches!(layout.target, DigitTarget::Layout(_)));

        pictures.layout.hold.as_mut().unwrap().reload();
        assert_eq!(owner(&pictures), layout);
        let hold = pictures.layout.hold.as_mut().unwrap();
        hold.stage = HintStage::Loading {
            _task: Task::ready(()),
        };
        assert!(
            hold.layout_window().is_none(),
            "교체 중에는 다음 선택을 적용하지 않는다"
        );
        assert_eq!(owner(&pictures), layout);

        pictures.loaded(&mut cx, true, pictures.layout.request, None);
        assert_eq!(
            owner(&pictures),
            DigitKeys {
                count: 3,
                target: DigitTarget::Purchase(72),
                region: None
            }
        );
    }

    #[test]
    fn reloading_a_layout_keeps_its_guard_until_the_old_window_is_closed() {
        let mut session = crate::app::tests::reconnect_session(Default::default());
        let home = tempfile::tempdir().unwrap();
        let mut lab = LabState::new(home.path());
        enter_layout_area(&mut session, &mut lab, "1_1_1", Some(1), 0);
        let hold = |layout| HintHold {
            generation: 1,
            source: PictureSource::capture(&session, layout, &lab),
            stage: HintStage::Shown,
            windows: Vec::new(),
        };
        let mut layout = hold(true);
        let mut hint = hold(false);
        layout.reload();
        hint.reload();
        assert!(
            layout
                .source
                .as_ref()
                .is_some_and(|source| source.matches(&session, &lab))
        );
        assert!(hint.source.is_none());
        enter_layout_area(&mut session, &mut lab, "1_1_1", Some(2), 100);
        assert!(
            layout
                .source
                .as_ref()
                .is_some_and(|source| !source.matches(&session, &lab))
        );
    }

    #[test]
    fn picture_releases_only_close_their_own_hold() {
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        let mut pictures = GuideHint::default();
        for key in [ActionKey::GuideHint, ActionKey::ZoneLayout] {
            pictures.key(&mut cx, key, ActionPhase::Long, 1);
        }
        pictures.key(&mut cx, ActionKey::GuideHint, ActionPhase::Release, 1);
        assert!(pictures.hint.hold.is_none());
        assert!(pictures.layout.hold.is_some());
        pictures.key(&mut cx, ActionKey::ZoneLayout, ActionPhase::Release, 1);
        assert!(pictures.layout.hold.is_none());
    }

    const LINKS_RECT: PhysicalRect = PhysicalRect {
        x: 100,
        y: 120,
        width: 360,
        height: 240,
    };

    fn links_popup(
        app: &mut gpui::TestAppContext,
        on_close: impl Fn(gpui::WindowId) + 'static,
    ) -> GemLinksWindow {
        use std::path::Path;
        use std::sync::Arc;

        use exile_core::{
            datapack::{DataPack, GemKind},
            game::Game,
            gem_links::{LinkGem, LinkGroup, LinkSet, LinkTarget},
            ids::GemId,
        };

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let pack = DataPack::load(&root, Game::Poe1).unwrap();
        let target = LinkTarget::Uncut(GemKind::Skill);
        let sets = (0..2)
            .map(|set_index| LinkSet {
                set_index,
                set_title: Arc::from(format!("세트 {set_index}")),
                groups: vec![LinkGroup {
                    label: String::new(),
                    gems: vec![LinkGem {
                        gem: Some(GemId::from("Metadata/Items/Gems/SkillGemFlameDash")),
                        name_spec: "Flame Dash".into(),
                        target: true,
                    }],
                }],
            })
            .collect();
        let view = crate::ui::gem_links::GemLinksView::new(&pack, &target, sets).with_width(360);
        GemLinksWindow::test_popup(app, view, LINKS_RECT, on_close)
    }

    #[test]
    fn gem_links_close_button_closes_through_coordinator() {
        use gpui::{Modifiers, VisualTestContext, px, size};

        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let (tx, rx) = async_channel::unbounded();
        let popup = links_popup(&mut app, move |id| {
            let _ = tx.try_send(id);
        });
        assert_eq!(
            popup.wheel(),
            exile_core::input::scene::Wheel::Sets { takes: false }
        );
        let handle = popup.test_handle();
        let expected_id = popup.id();

        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        overlays.gem_links = Some(popup);

        let mut visual = VisualTestContext::from_window(handle, &app);
        visual.simulate_resize(size(px(360.), px(240.)));
        visual.run_until_parked();
        let close = visual
            .debug_bounds("gem-links-close")
            .expect("gem-links-close");
        visual.simulate_click(close.center(), Modifiers::default());
        visual.run_until_parked();
        drop(visual);

        let closed_id = rx
            .try_recv()
            .expect("clicking × must request coordinator close");
        assert_eq!(closed_id, expected_id);

        let mut cx = app.to_async();
        let other = gpui::WindowId::from(closed_id.as_u64().wrapping_add(1));
        overlays.close_gem_links(&mut cx, other);
        assert!(overlays.gem_links.is_some());

        overlays.close_gem_links(&mut cx, closed_id);
        assert!(overlays.gem_links.is_none());
    }

    #[test]
    fn gem_cut_close_button_closes_through_coordinator() {
        use std::path::Path;

        use exile_core::{
            datapack::{DataPack, GemKind},
            game::Game,
            state::SlotState,
        };
        use gpui::{Modifiers, VisualTestContext, px, size};

        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let pack = DataPack::load(&root, Game::Poe1).unwrap();
        let pob = exile_core::pob::parse(
            "<PathOfBuilding><Build className=\"Ranger\"/><Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding>",
            &pack,
        )
        .unwrap();
        let view = crate::ui::gem_cut::GemCutView::new(
            &pob,
            &SlotState::default(),
            GemKind::Skill,
            &pack,
            None,
            |_, _| {},
        )
        .unwrap();
        let rect = PhysicalRect {
            x: 100,
            y: 120,
            width: 360,
            height: 300,
        };
        let (tx, rx) = async_channel::unbounded();
        let popup = GemCutWindow::test_popup(&mut app, view, rect, move |id| {
            let _ = tx.try_send(id);
        });
        let handle = popup.test_handle();
        let expected_id = popup.id();

        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        overlays.gem_cut = Some(popup);

        let mut visual = VisualTestContext::from_window(handle, &app);
        visual.simulate_resize(size(px(360.), px(300.)));
        visual.run_until_parked();
        let close = visual.debug_bounds("gem-cut-close").expect("gem-cut-close");
        visual.simulate_click(close.center(), Modifiers::default());
        visual.run_until_parked();
        drop(visual);

        let closed_id = rx
            .try_recv()
            .expect("clicking × must request coordinator close");
        assert_eq!(closed_id, expected_id);

        let mut cx = app.to_async();
        let other = gpui::WindowId::from(closed_id.as_u64().wrapping_add(1));
        overlays.close_gem_cut(&mut cx, other, None);
        assert!(overlays.gem_cut.is_some());

        overlays.close_gem_cut(&mut cx, closed_id, None);
        assert!(overlays.gem_cut.is_none());
    }
}
