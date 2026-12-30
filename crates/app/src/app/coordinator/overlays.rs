use std::{cell::Cell, collections::BTreeMap, rc::Rc};

use exile_core::{
    cheatsheets::SheetTab,
    ids::AreaId,
    input::{
        ActionKey, ActionPhase,
        scene::{DigitRow, Surface},
    },
    item_menu::ItemMenu,
    layouts::LayoutPick,
    map_info::MapReport,
    settings::Settings,
};
use exile_platform::{hook::HookHandle, window};
use gpui::{AsyncApp, Task, WindowId};

use crate::{
    session::{NoticeLevel, Session, UiNotice},
    tray::OverlayMenuState,
};

use super::{
    super::{
        MenuInput, OmniInput, OverlayInput,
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
    guide_hint::{GuideHintWindow, HintTarget, LayoutRequest, LoadedHints},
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

    pub(super) fn record_open<T, E>(
        &mut self,
        slot: u8,
        fingerprint: u64,
        seen: Rc<Cell<usize>>,
        open: Result<T, E>,
    ) -> Result<T, E> {
        let opened = open?;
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
    /// 스마트키를 누른 입력과 시각. 에센스 표는 누르는 동안에만 보인다(상류 `omni-key.ahk:62`).
    pub(super) omni_down: Option<OmniInput>,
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
        for (owner, slot) in [
            (ActionKey::GuideHint, &guide_hint.hint),
            (ActionKey::ZoneLayout, &guide_hint.layout),
        ] {
            let Some(hold) = &slot.hold else { continue };
            out.extend(
                hold.windows
                    .iter()
                    .filter_map(|window| window.surface(owner)),
            );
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
            omni_down: None,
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

    pub(super) fn cancel_all_queued(&mut self) {
        self.cheatsheet.cancel_queued();
        self.anoints.cancel_queued();
        self.map_tracker.cancel_queued();
        self.alarm.cancel_queued();
    }

    pub(super) fn close_map_info(&mut self, cx: &mut AsyncApp) {
        if let Some((popup, _)) = self.map_info.take() {
            popup.close(cx);
        }
    }

    pub(super) fn track_omni(&mut self, input: OmniInput, cx: &mut AsyncApp) {
        // 에센스 표는 Omni를 누르는 동안만 보인다. 새로 누르거나 떼면 닫는다.
        match input.phase {
            ActionPhase::Press | ActionPhase::Pending => {
                self.close_essence_table(cx);
                self.omni_down = Some(input);
            }
            ActionPhase::Release | ActionPhase::Short => {
                self.end_omni(cx);
            }
            ActionPhase::Long => {
                if let Some(press) = &mut self.omni_down
                    && press.generation == input.generation
                {
                    press.phase = ActionPhase::Long;
                }
            }
        }
    }

    pub(super) fn cancel_pending_omni(&mut self) {
        // 휠 모드에 들어가면 훅은 판정 전인 스마트키의 해제 이벤트를 보내지 않는다.
        self.omni_down
            .take_if(|press| press.phase == ActionPhase::Pending);
    }

    pub(super) fn end_omni(&mut self, cx: &mut AsyncApp) {
        self.omni_down = None;
        self.close_essence_table(cx);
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
        self.close_map_info(cx);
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

#[derive(Default)]
pub(super) struct GuideHint {
    hint: PictureHold,
    layout: PictureHold,
    picks: LayoutPicks,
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
            let area = session.area_for_layout()?.clone();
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
                session.area_for_layout() == Some(area) && lab.area_seed(area.as_str()) == *seed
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
            HintStage::Shown => self.windows.iter().find(|window| window.is_layout()),
            HintStage::Requested
            | HintStage::Loading { .. }
            | HintStage::Ready(_)
            | HintStage::Lab(_) => None,
        }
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
    pub(super) fn displayed(&self) -> bool {
        [&self.layout, &self.hint]
            .into_iter()
            .filter_map(|slot| slot.hold.as_ref())
            .any(|hold| !hold.windows.is_empty() || matches!(hold.stage, HintStage::Lab(_)))
    }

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

    pub(super) fn owns_lab_window(&self, id: WindowId) -> bool {
        self.layout.lab_window() == Some(id) || self.hint.lab_window() == Some(id)
    }

    fn holds(&mut self) -> impl Iterator<Item = &mut HintHold> {
        [&mut self.hint, &mut self.layout]
            .into_iter()
            .filter_map(|slot| slot.hold.as_mut())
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

/// 배치도를 여는 두 키 때문에 조작에 쓸 수 없는 번호.
fn opener_rows(settings: &Settings, layout: bool) -> DigitRow {
    let hotkeys = &settings.hotkeys;
    let hint = (hotkeys.guide_hint, ActionKey::GuideHint);
    let zone = (hotkeys.zone_layout, ActionKey::ZoneLayout);
    let (held, (other, action)) = if layout {
        (zone.0, hint)
    } else {
        (hint.0, zone)
    };
    // 누르고 있는 키는 수정키와 무관하게 다시 누를 수 없고, 다른 키는 등록된 그 조합일 때만 먼저 받는다.
    let other = other.filter(|hotkey| hotkey.modifiers.0 == 0 && action.enabled(settings));
    held.into_iter()
        .chain(other)
        .filter_map(|hotkey| exile_platform::keys::resolve(&hotkey).ok())
        .filter_map(|key| DigitRow::from_scan(key.index()))
        .collect()
}

impl Coordinator {
    pub(super) fn close_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if let Some(tab) = self.overlays.close_cheatsheet(cx) {
            self.qol.last_cheatsheet_tab = tab;
            self.app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        }
    }

    pub(super) async fn sync_guide_hint(
        &mut self,
        cx: &mut AsyncApp,
        guide_was_shown: bool,
    ) -> bool {
        if self.settings.guide.enabled {
            let hint = self.sync_picture(cx, guide_was_shown, false).await;
            let layout = self.sync_picture(cx, guide_was_shown, true).await;
            hint || layout
        } else {
            self.overlays.guide_hint.close(cx);
            false
        }
    }

    pub(super) fn close_gem_links_for_replacement(&mut self, cx: &mut AsyncApp) {
        if let Some(popup) = self.overlays.gem_links.take() {
            self.publish_scene(cx);
            popup.close(cx);
        }
    }

    pub(super) fn close_acquire(&mut self, cx: &mut AsyncApp) {
        if let Some(popup) = self.overlays.acquire.take() {
            self.publish_scene(cx);
            popup.close(cx);
        }
    }

    pub(super) fn hide_acquire(&mut self, cx: &AsyncApp) {
        if let Some(mut popup) = self.overlays.acquire.take_if(|p| p.visible()) {
            self.publish_scene(cx);
            popup.hide();
            self.overlays.acquire = Some(popup);
        }
    }

    pub(super) fn handle_layout_key(&mut self, cx: &mut AsyncApp, window: u64, row: u8) {
        let guide_hint = &mut self.overlays.guide_hint;
        let lab = &self.lab;
        self.model.read_with(cx, |model, _| {
            let session = &model.session;
            let Some(area) = session.area_for_layout() else {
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
            let changed = guide_hint.picks.update(key, |pick| pick.press(files, row));
            if changed {
                for hold in guide_hint.holds().filter(|hold| current(hold)) {
                    if hold.layout_window().is_some() {
                        hold.reload();
                    }
                }
            }
        });
    }

    async fn sync_picture(
        &mut self,
        cx: &mut AsyncApp,
        guide_was_shown: bool,
        layout: bool,
    ) -> bool {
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
                in_lab(model.session.area_for_layout().map(|area| area.as_str()))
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
                    )
                    .await
                    {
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
                            .then(|| session.area_for_layout())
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
                    let openers = opener_rows(&self.settings, layout);
                    let mut windows = Vec::new();
                    for pictures in [loaded.layouts, loaded.hint].into_iter().flatten() {
                        let tx = self.menu_tx.clone();
                        match GuideHintWindow::open(
                            cx,
                            pictures,
                            target,
                            openers,
                            current.scale,
                            || current.in_foreground(),
                            move |window, row| {
                                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::Layout(
                                    window, generation, row,
                                )));
                            },
                        )
                        .await
                        {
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

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/gem_links.rs"]
mod race_stress;

#[cfg(test)]
mod tests {
    use exile_core::geometry::PhysicalRect;
    use exile_core::input::scene::{DigitRow, DigitTarget, Digits, Scene, SurfaceId, SurfaceKind};

    #[test]
    fn only_held_map_recall_ignores_outside_clicks() {
        use super::MapInfoOrigin::{Hold, Omni, Recall};
        assert!(Recall.ignores_outside_clicks(true));
        assert!(!Recall.ignores_outside_clicks(false));
        assert!(Hold.ignores_outside_clicks(false));
        assert!(!Omni.ignores_outside_clicks(true));
        assert!(!Omni.ignores_outside_clicks(false));
    }

    fn surface(kind: SurfaceKind, opening: u64, raised: u64) -> Surface {
        Surface::new(
            SurfaceId { kind, opening },
            PhysicalRect {
                x: 10,
                y: 32,
                width: 120,
                height: 60,
            },
            raised,
            true,
        )
    }

    #[test]
    fn escape_ids_tell_windows_and_reopened_windows_apart() {
        use SurfaceKind::*;
        let targets = [
            (Anoints, 1),
            (Stash, 1),
            (CheatSheet, 1 | (1 << 32)),
            (CheatSheet, 1 | (3 << 32)),
            (GuideSelect, 1),
            (GuideSelect, 2),
            (GemLinks, 1),
        ]
        .map(|(kind, opening)| surface(kind, opening, opening));
        for (i, target) in targets.iter().enumerate() {
            let scene = Scene::new(vec![*target]);
            assert_eq!(scene.escape(false), Some(target.id));
            assert_ne!(target.id.opening, 0);
            for (j, other) in targets.iter().enumerate() {
                assert_eq!(scene.contains(other.id), i == j);
            }
        }
        let scene = Scene::new(vec![surface(Stash, 1, 1), surface(CheatSheet, 2, 2)]);
        assert_eq!(scene.escape(false).unwrap().kind, CheatSheet);
        assert_eq!(scene.escape(true).unwrap().kind, Stash);
        assert_eq!(
            Scene::new(vec![surface(GuideSelect, 2, 1)]).escape(true),
            None
        );
        assert_eq!(Scene::default().escape(false), None);
    }

    #[test]
    fn escape_closes_open_windows_one_by_one_and_leaves_the_rest_to_the_game() {
        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        overlays
            .map_tracker
            .set_open(MapTrackerWindow::test_open(&mut app));
        overlays
            .alarm
            .set_open(crate::ui::notepad::AlarmWindow::test_open(&mut app));
        use crate::overlay::TestHwnd;
        use exile_platform::window::WindowMode;
        let native = |kind| {
            let window = TestHwnd::hidden();
            window::adopt(window.hwnd(), WindowMode::Passive, Some(kind)).unwrap();
            window::place_now(window.hwnd(), LINKS_RECT).unwrap();
            window
        };
        let stash = native(SurfaceKind::Stash);
        let slots = native(SurfaceKind::GuideSelect);
        let sheet = native(SurfaceKind::CheatSheet);
        let oils = native(SurfaceKind::Anoints);
        let links = native(SurfaceKind::GemLinks);
        let scene = |overlays: &TransientOverlays| {
            let mut shown = vec![
                surface(SurfaceKind::Alarm, 1, 0),
                surface(SurfaceKind::MapTracker, 2, 0),
            ];
            overlays.surfaces(&mut shown);
            shown.extend(window::surface(stash.hwnd()));
            shown.extend(window::surface(slots.hwnd()));
            Scene::new(shown)
        };
        assert_eq!(scene(&overlays).escape(false), None);
        let (popup, _model) = links_popup(&mut app, links.hwnd(), |_| {});
        let id = popup.id();
        overlays.gem_links = Some(popup);
        assert_eq!(
            scene(&overlays).escape(false),
            None,
            "숨은 젬 링크는 ESC를 받지 않는다"
        );
        overlays
            .anoints
            .set_open(crate::ui::anoints::AnointsWindow::test_open(
                &mut app,
                oils.hwnd(),
            ));
        overlays
            .cheatsheet
            .set_open(CheatSheetWindow::test_open(&mut app, sheet.hwnd()));
        for w in [&stash, &slots, &sheet, &oils, &links] {
            window::try_show(w.hwnd()).unwrap();
        }
        let front = |overlays: &TransientOverlays| scene(overlays).escape(false).unwrap().kind;
        assert_eq!(front(&overlays), SurfaceKind::GemLinks);
        overlays.close_gem_links(&mut app.to_async(), id);
        assert!(overlays.gem_links.is_none());
        assert_eq!(front(&overlays), SurfaceKind::Anoints);
        let saved = overlays
            .anoints
            .take_open()
            .unwrap()
            .close(&mut app.to_async());
        assert!(saved.is_some());
        assert_eq!(front(&overlays), SurfaceKind::CheatSheet);
        assert!(overlays.close_cheatsheet(&mut app.to_async()).is_some());
        assert_eq!(front(&overlays), SurfaceKind::GuideSelect);
        window::hide(slots.hwnd());
        assert_eq!(front(&overlays), SurfaceKind::Stash);
        window::hide(stash.hwnd());
        assert!(overlays.map_tracker.is_open() && overlays.alarm.is_open());
        assert_eq!(scene(&overlays).escape(false), None);
    }

    fn digit_surface(kind: SurfaceKind, raised: u64, count: u8, target: DigitTarget) -> Surface {
        Surface {
            digits: Some(Digits {
                keys: DigitRow::first(count),
                target,
                needs_cursor: matches!(kind, SurfaceKind::CheatSheet | SurfaceKind::MapInfo),
            }),
            ..surface(kind, raised, raised)
        }
    }

    #[test]
    fn layouts_keep_digits_while_shown_and_hand_them_back_on_release() {
        use DigitTarget::*;
        let sheet = digit_surface(SurfaceKind::CheatSheet, 2, 3, CheatSheet(12));
        let map = digit_surface(SurfaceKind::MapInfo, 3, 5, Rank(12));
        let layout = digit_surface(SurfaceKind::Layout, 4, 2, Layout(12, ActionKey::ZoneLayout));
        let digit = |stack| Scene::new(stack).digit(1, false, || Some(sheet.rect.center()));
        for (count, owner) in [(0, 0), (2, 12), (0, 12)] {
            let purchase = digit_surface(SurfaceKind::Acquire, 1, count, Purchase(owner));
            for id in [12, 13] {
                let stash = digit_surface(SurfaceKind::Stash, 5, 5, Stash(id));
                assert_eq!(
                    digit(vec![stash, layout, map, sheet, purchase]),
                    Some(Stash(id))
                );
                let front_sheet = Surface { raised: 6, ..sheet };
                assert_eq!(
                    digit(vec![stash, layout, map, front_sheet, purchase]),
                    Some(CheatSheet(12))
                );
            }
            for rank in [None, Some(map)] {
                for popup in [None, Some(sheet)] {
                    let stack = [Some(purchase), popup, rank, Some(layout)]
                        .into_iter()
                        .flatten()
                        .collect();
                    assert_eq!(digit(stack), Some(Layout(12, ActionKey::ZoneLayout)));
                }
            }
            assert_eq!(digit(vec![map, purchase]), Some(Rank(12)));
            assert_eq!(
                digit(vec![
                    digit_surface(SurfaceKind::Layout, 4, 0, Layout(12, ActionKey::ZoneLayout)),
                    map,
                    sheet,
                    purchase
                ]),
                Some(Rank(12))
            );
            assert_eq!(digit(vec![sheet, purchase]), Some(CheatSheet(12)));
            assert_eq!(
                digit(vec![purchase]),
                (count != 0).then_some(Purchase(owner))
            );
        }
    }

    #[test]
    fn digit_ownership_ignores_the_cached_count_of_a_layout_that_is_not_open() {
        let mut app = layout_test_app();
        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        let hint = &mut overlays.guide_hint;
        hint.key(
            &mut app.to_async(),
            ActionKey::ZoneLayout,
            ActionPhase::Long,
            1,
        );
        let hold = hint.layout.hold.as_mut().unwrap();
        hold.windows.push(GuideHintWindow::test_layout(&mut app));
        assert_eq!(
            hold.windows[0]
                .layout_keys(ActionKey::ZoneLayout)
                .unwrap()
                .keys,
            DigitRow::from_iter([1, DigitRow::E, DigitRow::R])
        );
        let mut shown = Vec::new();
        overlays.surfaces(&mut shown);
        assert_eq!(Scene::new(shown).digit(1, false, || None), None);
    }

    #[test]
    fn both_opening_keys_are_kept_out_of_the_layout_keys() {
        use exile_core::settings::{HoldViewSettings, Hotkey, Hotkeys, Settings};
        let rows_in = |hold_view, hint, zone, layout| {
            let key = |text: &str| (!text.is_empty()).then(|| Hotkey::parse(text).unwrap());
            let hotkeys = Hotkeys {
                guide_hint: key(hint),
                zone_layout: key(zone),
                ..Hotkeys::default()
            };
            let settings = Settings {
                hold_view,
                hotkeys,
                ..Settings::default()
            };
            super::opener_rows(&settings, layout)
        };
        let rows = |hint, zone, layout| rows_in(HoldViewSettings::default(), hint, zone, layout);
        let only = |row| DigitRow::from_iter([row]);
        assert_eq!(rows("Tab", "", false), DigitRow::default());
        assert_eq!(rows("Tab", "R", false), only(DigitRow::R));
        assert_eq!(rows("Tab", "R", true), only(DigitRow::R));
        assert_eq!(
            rows("E", "R", true),
            DigitRow::from_iter([DigitRow::E, DigitRow::R])
        );
        // 수정키가 붙은 다른 키는 글자만 누를 때 겹치지 않는다.
        assert_eq!(rows("Tab", "Ctrl+R", false), DigitRow::default());
        assert_eq!(rows("Tab", "Ctrl+R", true), only(DigitRow::R));
        // 볼 창을 모두 끈 퀵뷰 키는 등록되지 않으므로 겹치지 않는다.
        let nothing = HoldViewSettings {
            guide_hint: false,
            zone_layout: false,
            faded_guide: false,
            notepad: false,
            alarm: false,
            map_info: false,
            map_tracker: false,
        };
        assert_eq!(rows_in(nothing, "R", "F8", true), DigitRow::default());
    }

    #[test]
    fn layout_picks_are_kept_per_area_instance_and_the_oldest_is_dropped() {
        use exile_core::layouts::{LayoutPick, Turning, ZoneFile};
        let files: Vec<_> = ["1", "2"]
            .into_iter()
            .map(|variant| ZoneFile {
                variant: variant.to_owned(),
                turning: Turning::Free,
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
            seen.record_open(slot, print, Rc::new(Cell::new(index)), Ok::<_, ()>(()))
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
        seen.record_open(2, 7, Rc::clone(&cell), Ok::<_, ()>(()))
            .unwrap();
        let failed = Rc::new(Cell::new(0));
        assert!(seen.record_open(2, 7, failed, Err::<(), _>(())).is_err());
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
        app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
        app
    }

    #[cfg(windows)]
    #[test]
    fn user_window_tab_layout_respects_faded_guide_setting() {
        use super::super::user_window_tests::{attached, coordinator};
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };
        for reveal in [false, true] {
            let mut app = gpui::TestAppContext::single();
            let mut c = coordinator(&mut app);
            let mut cx = app.to_async();
            c.attached = Some(attached());
            c.app_state.saved.value.guide_open = true;
            let settings = Arc::make_mut(&mut c.settings);
            settings.hold_view.faded_guide = reveal;
            settings.hold_view.zone_layout = true;
            let start = Instant::now();
            let expired = start + Duration::from_secs(2);
            assert!(c.guide_fade(&cx, start).0);
            assert!(!c.guide_fade(&cx, expired).0);
            app.foreground_executor()
                .block_on(c.hold_view_key(&mut cx, ActionPhase::Long, 1));
            c.overlays
                .guide_hint
                .key(&mut cx, ActionKey::GuideHint, ActionPhase::Long, 1);
            let hold = c.overlays.guide_hint.holds().next().unwrap();
            hold.stage = HintStage::Shown;
            hold.windows.push(GuideHintWindow::test_layout(&mut app));
            assert!(c.any_user_window(&cx, true));
            assert_eq!(c.guide_fade(&cx, expired).0, reveal);
            if !reveal {
                c.overlays.alarm.queue();
                c.overlays
                    .alarm
                    .set_open(crate::ui::notepad::AlarmWindow::test_open(&mut app));
                assert!(!c.guide_fade(&cx, expired).0, "함께 뜬 알람");
                c.overlays.alarm.take_open().unwrap().close(&mut cx);
                // 전경을 잃은 바로 그 바퀴에는 퀵뷰만 먼저 끝난다.
                let hold = c.overlays.hold_view.take();
                assert!(!c.guide_fade(&cx, expired).0, "아직 닫지 않은 배치도");
                c.overlays.hold_view = hold;
            }
            c.shown.guide = true;
            assert!(c.guide_fade(&cx, expired).0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn user_window_hint_counts_only_while_displayed() {
        for key in [ActionKey::GuideHint, ActionKey::ZoneLayout] {
            let mut app = gpui::TestAppContext::single();
            let mut c = super::super::user_window_tests::coordinator(&mut app);
            let mut cx = app.to_async();
            c.attached = Some(super::super::user_window_tests::attached());
            c.app_state.saved.value.guide_open = true;
            let start = app.background_executor().now();
            let expired = start + std::time::Duration::from_secs(2);
            assert!(c.guide_fade(&cx, start).0);
            assert!(!c.guide_fade(&cx, expired).0);
            c.overlays
                .guide_hint
                .key(&mut cx, key, ActionPhase::Long, 1);
            assert!(!c.any_user_window(&cx, true));
            let hold = c.overlays.guide_hint.holds().next().unwrap();
            hold.stage = HintStage::Shown;
            hold.windows.push(GuideHintWindow::test_layout(&mut app));
            assert!(c.any_user_window(&cx, true));
            assert!(!c.guide_fade(&cx, expired).0, "{key:?}");
            c.shown.guide = true;
            assert!(c.guide_fade(&cx, expired).0);
            c.overlays.guide_hint.holds().next().unwrap().reload();
            assert!(c.any_user_window(&cx, true));
            c.overlays
                .guide_hint
                .key(&mut cx, key, ActionPhase::Release, 1);
            assert!(!c.any_user_window(&cx, true));
        }
    }

    #[cfg(windows)]
    #[test]
    fn user_window_each_popup_blocks_on_its_own() {
        use crate::ui::{anoints::AnointsWindow, notepad::AlarmWindow};
        use exile_platform::Hwnd;
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let mut cx = app.to_async();
        c.shown.guide = true;
        c.shown.notepad = true;
        c.overlays.alarm.queue();
        assert!(!c.any_user_window(&cx, true));
        c.overlays.alarm.set_open(AlarmWindow::test_open(&mut app));
        assert!(c.any_user_window(&cx, true));
        c.overlays.alarm.take_open().unwrap().close(&mut cx);
        c.overlays
            .anoints
            .set_open(AnointsWindow::test_open(&mut app, Hwnd(0)));
        assert!(c.any_user_window(&cx, true));
        c.overlays.anoints.take_open().unwrap().close(&mut cx);
        c.overlays
            .cheatsheet
            .set_open(CheatSheetWindow::test_open(&mut app, Hwnd(0)));
        assert!(c.any_user_window(&cx, true));
        c.close_cheatsheet(&mut cx);
        c.overlays.gem_links = Some(links_popup(&mut app, Hwnd(0), |_| {}).0);
        assert!(c.any_user_window(&cx, true));
        c.overlays.gem_links.take().unwrap().close(&mut cx);
        let native = crate::overlay::TestHwnd::hidden();
        let (cut_app, cut) = crate::ui::gem_cut::tests::native_cut_window(native.hwnd());
        c.overlays.gem_cut = Some(cut);
        assert!(c.any_user_window(&cx, true));
        c.overlays
            .gem_cut
            .take()
            .unwrap()
            .close(&mut cut_app.to_async(), None);
        c.menu_state.open = Some(crate::omni::MenuRequest::All);
        assert!(c.any_user_window(&cx, true));
        c.slots
            .borrow_mut()
            .open(&mut c.menu_state, &mut c.paste_state);
        assert!(c.menu_state.open.is_none());
        assert!(c.any_user_window(&cx, true));
        c.model
            .update(&mut app, |m, _| c.slots.borrow_mut().close(&mut m.session));
        assert!(!c.any_user_window(&cx, true));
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
            hold.windows[0].layout_keys(ActionKey::ZoneLayout).unwrap()
        };
        let before = reopen();
        let after = reopen();
        assert_eq!(before.keys, after.keys);
        let (
            DigitTarget::Layout(old, ActionKey::ZoneLayout),
            DigitTarget::Layout(new, ActionKey::ZoneLayout),
        ) = (before.target, after.target)
        else {
            panic!("배치도 키 대상")
        };
        assert_ne!(old, new);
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
            let mut shown = vec![digit_surface(
                SurfaceKind::Acquire,
                1,
                3,
                DigitTarget::Purchase(72),
            )];
            if let Some(hold) = &pictures.layout.hold {
                shown.extend(hold.windows.iter().map(|w| Surface {
                    digits: w.layout_keys(ActionKey::ZoneLayout),
                    ..surface(SurfaceKind::Layout, 2, 2)
                }));
            }
            let scene = Scene::new(shown);
            (
                scene.digit(1, false, || None),
                scene.digit(2, false, || None),
            )
        };
        let layout = owner(&pictures);
        assert!(matches!(
            layout.0,
            Some(DigitTarget::Layout(_, ActionKey::ZoneLayout))
        ));
        assert_eq!(layout.1, None, "배치도에 없는 번호는 게임으로 간다");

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
            (
                Some(DigitTarget::Purchase(72)),
                Some(DigitTarget::Purchase(72))
            )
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
    fn both_held_lab_windows_accept_clicks_until_released() {
        let mut app = layout_test_app();
        let mut cx = app.to_async();
        let mut pictures = GuideHint::default();
        let mut open = |key| {
            pictures.key(&mut cx, key, ActionPhase::Long, 1);
            let window = LabWindow::test_open(&mut app);
            let id = window.id();
            pictures
                .slot(key == ActionKey::ZoneLayout)
                .hold
                .as_mut()
                .unwrap()
                .stage = HintStage::Lab(window);
            id
        };
        let layout = open(ActionKey::ZoneLayout);
        let tab = open(ActionKey::GuideHint);
        assert!(pictures.owns_lab_window(layout));
        assert!(pictures.owns_lab_window(tab));
        pictures.key(&mut cx, ActionKey::GuideHint, ActionPhase::Release, 1);
        assert!(!pictures.owns_lab_window(tab));
        assert!(pictures.owns_lab_window(layout));
        pictures.close(&mut cx);
        assert!(!pictures.owns_lab_window(layout));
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

    pub(super) const LINKS_RECT: PhysicalRect = PhysicalRect {
        x: 100,
        y: 120,
        width: 360,
        height: 240,
    };

    pub(super) fn links_popup(
        app: &mut gpui::TestAppContext,
        hwnd: exile_platform::Hwnd,
        on_close: impl Fn(gpui::WindowId) + 'static,
    ) -> (GemLinksWindow, gpui::Entity<crate::ui::SessionModel>) {
        use exile_core::{
            gem_links::LinkTarget,
            state::{PobRaw, SlotState},
        };
        use gpui::AppContext as _;

        let session = crate::app::tests::reconnect_session(SlotState {
            character_name: "FixtureWitch".into(),
            last_level: Some(17),
            pob: Some(PobRaw {
                raw: r#"<PathOfBuilding><Build className="Witch"/><Skills>
                    <SkillSet id="1"><Skill><Gem nameSpec="Arcane Surge Support"/></Skill></SkillSet>
                    <SkillSet id="2"><Skill>
                        <Gem nameSpec="Arcane Surge Support"/>
                        <Gem nameSpec="Power Charge On Critical Support"/>
                        <Gem nameSpec="Inspiration Support"/>
                    </Skill></SkillSet>
                </Skills></PathOfBuilding>"#.into(),
                imported_at: "synthetic".into(),
            }),
            skill_set_selection: vec![true, true],
            ..SlotState::default()
        });
        let pack = session.pack();
        let target = LinkTarget::Cut("Metadata/Items/Gems/SupportGemArcaneSurge".into());
        let sets = crate::omni::gem_link_groups(
            session.active_pob(),
            &target,
            pack,
            session.guide_enabled(),
        )
        .unwrap();
        let view = crate::ui::gem_links::GemLinksView::new(pack, &target, sets)
            .with_width(LINKS_RECT.width)
            .with_level(session.active_state().last_level);
        let model = app.new(|_| crate::ui::SessionModel {
            session,
            debug: Default::default(),
            force_redraw: false,
        });
        let popup = GemLinksWindow::test_popup(app, hwnd, view, &model, LINKS_RECT, on_close);
        (popup, model)
    }

    #[test]
    fn gem_links_clears_required_level_in_the_open_window_on_level_up() {
        use exile_core::log::LogEvent;
        use gpui::{Modifiers, VisualTestContext, px, size};

        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let (popup, model) = links_popup(&mut app, exile_platform::Hwnd(0), |_| {});
        let handle = popup.test_handle();
        let mut visual = VisualTestContext::from_window(handle, &app);
        visual.simulate_resize(size(px(360.), px(240.)));
        visual.run_until_parked_with_frame();
        let second = visual.debug_bounds("gem-links-set-1").unwrap();
        visual.simulate_click(second.center(), Modifiers::default());
        visual.run_until_parked_with_frame();
        assert!(visual.debug_bounds("gem-links-required-18").is_some());

        model.update(&mut app, |model, cx| {
            model.session.pause_guide();
            cx.notify();
        });
        visual.run_until_parked_with_frame();
        assert!(visual.debug_bounds("gem-links-required-18").is_none());
        assert!(visual.debug_bounds("gem-links-required-31").is_none());
        model.update(&mut app, |model, cx| {
            model.session.select_slot(1).unwrap();
            cx.notify();
        });
        visual.run_until_parked_with_frame();
        assert!(visual.debug_bounds("gem-links-required-18").is_some());

        model.update(&mut app, |model, cx| {
            let event = LogEvent::LevelUp {
                character: "FixtureWitch".into(),
                level: 18,
            };
            crate::app::pumps::apply_log_event(&mut model.session, &event, 1, None);
            cx.notify();
        });
        visual.run_until_parked_with_frame();
        assert_eq!(app.windows(), [handle]);
        assert!(
            visual
                .debug_bounds("gem-links-gem-치명타 시 권능 충전 보조")
                .is_some()
        );
        assert!(visual.debug_bounds("gem-links-required-18").is_none());
        assert!(visual.debug_bounds("gem-links-required-31").is_some());

        // 코디네이터가 기존 창을 닫기 전에도 새 슬롯의 레벨을 보여 주면 안 된다.
        model.update(&mut app, |model, cx| {
            model.session.select_slot(2).unwrap();
            cx.notify();
        });
        visual.run_until_parked_with_frame();
        assert!(visual.debug_bounds("gem-links-required-31").is_some());
    }

    #[test]
    fn wheel_cancels_only_an_undecided_omni_hold() {
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        let input = |phase, at| OmniInput {
            debug_chord: false,
            phase,
            at,
            alt: false,
            generation: 1,
        };
        overlays.track_omni(input(ActionPhase::Pending, 42), &mut cx);
        overlays.cancel_pending_omni();
        assert!(overlays.omni_down.is_none());

        overlays.track_omni(input(ActionPhase::Pending, 66), &mut cx);
        overlays.track_omni(input(ActionPhase::Long, 266), &mut cx);
        overlays.cancel_pending_omni();
        assert_eq!(overlays.omni_down.unwrap().at, 66);
        overlays.track_omni(input(ActionPhase::Release, 330), &mut cx);
        assert!(overlays.omni_down.is_none());
    }

    #[test]
    fn focus_round_trip_closes_essence_even_when_release_is_stale() {
        use crate::overlay::TestHwnd;
        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let native = TestHwnd::hidden();
        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        overlays.omni_down = Some(crate::app::OmniInput {
            debug_chord: false,
            phase: exile_core::input::ActionPhase::Press,
            at: 0,
            alt: false,
            generation: 1,
        });
        overlays.essence_table = Some(EssenceTableWindow::test_popup(&mut app, native.hwnd()));
        let mut surfaces = Vec::new();
        overlays.surfaces(&mut surfaces);
        assert_eq!(surfaces.len(), 1);
        assert!(native.is_visible());

        overlays.end_omni(&mut app.to_async());
        assert!(overlays.omni_down.is_none());
        assert!(overlays.essence_table.is_none());
        assert!(!native.is_visible());
        assert!(window::surface(native.hwnd()).is_none());
        surfaces.clear();
        overlays.surfaces(&mut surfaces);
        assert!(surfaces.is_empty());
    }

    #[test]
    fn collapsed_pob_notes_leave_the_wheel_to_gem_links() {
        use crate::{app::windows::PanelMap, overlay::TestHwnd};
        use exile_core::input::scene::WheelTo;
        use exile_platform::{Hwnd, window::WindowMode};
        use gpui::{Modifiers, VisualTestContext};
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let links = TestHwnd::hidden();
        let notes = TestHwnd::hidden();
        let button = PhysicalRect {
            x: 600,
            width: 48,
            height: 32,
            ..LINKS_RECT
        };
        for (hwnd, mode, kind, rect) in [
            (
                links.hwnd(),
                WindowMode::Passive,
                SurfaceKind::GemLinks,
                LINKS_RECT,
            ),
            (
                notes.hwnd(),
                WindowMode::Interactive,
                SurfaceKind::PobNotes,
                button,
            ),
        ] {
            window::adopt(hwnd, mode, Some(kind)).unwrap();
            window::place_now(hwnd, rect).unwrap();
            window::try_show(hwnd).unwrap();
        }
        c.windows.hwnds = PanelMap::new(|p| {
            if p == Panel::PobNotes {
                notes.hwnd()
            } else {
                Hwnd(0)
            }
        });
        let (popup, _model) = links_popup(&mut app, links.hwnd(), |_| {});
        c.overlays.gem_links = Some(popup);
        let cx = app.to_async();
        let wheel = || c.scene(&cx).wheel(button.center());
        assert!(matches!(wheel(), WheelTo::Sets(_)));
        let mut visual = VisualTestContext::from_window(c.guide_window, &app);
        visual.run_until_parked_with_frame();
        let toggle = visual.debug_bounds("pob-notes-toggle").unwrap().center();
        visual.simulate_click(toggle, Modifiers::default());
        visual.run_until_parked();
        assert_eq!(wheel(), WheelTo::Pass);
    }

    #[test]
    fn removed_gem_links_release_the_wheel_while_still_visible() {
        use crate::overlay::TestHwnd;
        use exile_core::{geometry::PhysicalPoint, input::scene::WheelTo};
        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let native = TestHwnd::hidden();
        window::adopt(
            native.hwnd(),
            window::WindowMode::Passive,
            Some(SurfaceKind::GemLinks),
        )
        .unwrap();
        window::place_now(native.hwnd(), LINKS_RECT).unwrap();
        let (links, _model) = links_popup(&mut app, native.hwnd(), |_| {});
        let mut overlays = TransientOverlays::new(TreeOverlay::new(|_| {}));
        overlays.gem_links = Some(links);
        window::try_show(native.hwnd()).unwrap();
        let game = PhysicalPoint { x: 10, y: 10 };
        let wheel = |overlays: &TransientOverlays| {
            let mut shown = Vec::new();
            overlays.surfaces(&mut shown);
            Scene::new(shown).wheel(game)
        };
        assert!(matches!(wheel(&overlays), WheelTo::Sets(_)));
        let popup = overlays.gem_links.take().unwrap();
        assert!(native.is_visible());
        assert_eq!(wheel(&overlays), WheelTo::Pass);
        popup.close(&mut app.to_async());
        assert!(!native.is_visible());
    }

    #[test]
    fn gem_links_close_button_closes_through_coordinator() {
        use gpui::{Modifiers, VisualTestContext, px, size};

        let mut app = gpui::TestAppContext::single();
        crate::ui::theme::install_test_theme(&app, crate::ui::theme::FONT_FAMILY, 14);
        let (tx, rx) = async_channel::unbounded();
        let (popup, _model) = links_popup(&mut app, exile_platform::Hwnd(0), move |id| {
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
        visual.run_until_parked_with_frame();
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
            (None, &[]),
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
        visual.run_until_parked_with_frame();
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
