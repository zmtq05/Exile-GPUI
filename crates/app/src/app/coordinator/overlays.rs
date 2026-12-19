use std::{cell::Cell, collections::BTreeMap, rc::Rc};

use exile_core::{
    cheatsheets::SheetTab,
    ids::AreaId,
    input::{ActionKey, ActionPhase},
    item_menu::ItemMenu,
    layouts::{LayoutPick, Orientation},
    map_info::MapReport,
};
use exile_platform::{hook::HookHandle, window};
use gpui::{AsyncApp, Task, WindowId};

use crate::{
    session::{NoticeLevel, Session, UiNotice},
    tray::OverlayMenuState,
};

use super::{
    super::{
        MenuInput,
        item_menu::OpenItemMenu,
        menu_widget::OpenMenuWidget,
        windows::{PANEL_GUIDE, reset_wheel},
    },
    Coordinator,
    lab::{LabState, in_lab},
};
use crate::ui::{
    acquire_popup::AcquireWindow,
    cheatsheets::CheatSheetWindow,
    essence_table::EssenceTableWindow,
    gem_cut::GemCutWindow,
    gem_links::GemLinksWindow,
    guide_hint::{
        GuideHintWindow, HintTarget, LAYOUT_DIGITS, LayoutAction, LayoutRequest, LoadedHints,
    },
    lab::LabWindow,
    map_info::MapInfoWindow,
    map_tracker::MapTrackerWindow,
    tree_view::TreeOverlay,
};

pub(super) fn overlay_open_failed(name: &str) -> UiNotice {
    UiNotice::new(
        "overlay-open",
        format!("{name} 창을 열지 못했습니다. 다시 눌러 보세요"),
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
            _ => None,
        }
    }

    pub(super) fn as_mut(&mut self) -> Option<&mut W> {
        match self {
            Self::Open(window) => Some(window),
            _ => None,
        }
    }

    pub(super) fn set_open(&mut self, window: W) {
        *self = Self::Open(window);
    }

    pub(super) fn take_open(&mut self) -> Option<W> {
        if self.is_open()
            && let Self::Open(window) = std::mem::take(self)
        {
            return Some(window);
        }
        None
    }

    pub(super) fn take_open_if(&mut self, matches: impl FnOnce(&W) -> bool) -> Option<W> {
        if self.as_ref().is_some_and(matches) {
            return self.take_open();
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
                self.cancel_queued();
                OverlayToggle::None
            }
            Self::Closed => match foreground() {
                Some(true) => OverlayToggle::OpenNow,
                Some(false) => {
                    self.queue();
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

pub(super) struct TransientOverlays {
    pub(super) acquire: Option<AcquireWindow>,
    pub(super) gem_links: Option<GemLinksWindow>,
    pub(super) gem_links_seen: GemLinksSeen,
    pub(super) gem_cut: Option<GemCutWindow>,
    pub(super) essence_table: Option<EssenceTableWindow>,
    /// Omni 키가 눌려 있는지. 에센스 표는 누르는 동안에만 보인다(상류 `omni-key.ahk:62`).
    pub(super) omni_down: bool,
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) map_info: Option<(MapInfoWindow, ItemMenu)>,
    pub(super) last_map_info: Option<(MapReport, ItemMenu)>,
    pub(super) map_info_recalled: bool,
    pub(super) cheatsheet: OverlaySlot<CheatSheetWindow>,
    pub(super) alarm: OverlaySlot<crate::ui::notepad::AlarmWindow>,
    pub(super) anoints: OverlaySlot<crate::ui::anoints::AnointsWindow>,
    pub(super) map_tracker: OverlaySlot<MapTrackerWindow>,
    pub(super) menu_widget: Option<OpenMenuWidget>,
    pub(super) guide_hint: GuideHint,
    pub(super) tree: TreeOverlay,
}

impl TransientOverlays {
    pub(super) fn cancel_all_queued(&mut self) {
        self.cheatsheet.cancel_queued();
        self.anoints.cancel_queued();
        self.map_tracker.cancel_queued();
        self.alarm.cancel_queued();
    }

    /// 숫자키 소유권은 되돌리지 않는다. 호출자가 닫은 뒤 `publish_shared_digits`로 다시 게시한다.
    pub(super) fn close_map_info(&mut self, cx: &mut AsyncApp) -> Option<ItemMenu> {
        self.map_info_recalled = false;
        let (popup, links) = self.map_info.take()?;
        popup.close(cx);
        Some(links)
    }

    pub(super) fn close_essence_table(&mut self, cx: &mut AsyncApp) {
        if let Some(popup) = self.essence_table.take() {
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
        tree.close(cx, hook);
        reset_wheel(hook);
        if let Some(popup) = gem_links.take() {
            popup.close(cx, hook);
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

#[derive(Debug, PartialEq, Eq)]
enum DigitsOwner {
    StashNinja,
    Layouts,
    MapRank,
    CheatSheet,
    Acquire,
}

fn digits_owner(
    stash_ninja: bool,
    layout_keys: bool,
    map_rank_hovered: bool,
    cheatsheet_digits: bool,
) -> DigitsOwner {
    if stash_ninja {
        DigitsOwner::StashNinja
    } else if layout_keys {
        DigitsOwner::Layouts
    } else if map_rank_hovered {
        DigitsOwner::MapRank
    } else if cheatsheet_digits {
        DigitsOwner::CheatSheet
    } else {
        DigitsOwner::Acquire
    }
}

#[derive(Default)]
pub(super) struct GuideHint {
    hint: PictureHold,
    layout: PictureHold,
    picks: LayoutPicks,
    /// 마지막으로 게시한 배치도 숫자키 수. 바뀔 때만 다시 게시하려고 둔다.
    digits: u8,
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
    replacing: Vec<GuideHintWindow>,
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
    Shown(Vec<GuideHintWindow>),
    Lab(LabWindow),
}

impl HintHold {
    fn close_replaced(&mut self, cx: &mut AsyncApp) {
        for window in self.replacing.drain(..) {
            window.close(cx);
        }
    }

    fn layout_window(&self) -> Option<&GuideHintWindow> {
        match &self.stage {
            HintStage::Shown(windows) => {
                windows.iter().find(|window| window.layout_keys().is_some())
            }
            HintStage::Requested
            | HintStage::Loading { .. }
            | HintStage::Ready(_)
            | HintStage::Lab(_) => None,
        }
    }

    fn reload(&mut self) {
        if let HintStage::Shown(windows) = std::mem::replace(&mut self.stage, HintStage::Requested)
        {
            self.replacing.extend(windows);
        }
        // 교체할 배치도가 남아 있으면 새 그림을 기다리는 동안에도 지역을 확인한다.
        if let Some(PictureSource::Hint { .. }) = self.source {
            self.source = None;
        }
    }

    fn close(mut self, cx: &mut AsyncApp) {
        self.close_replaced(cx);
        match self.stage {
            HintStage::Shown(windows) => {
                for window in windows {
                    window.close(cx);
                }
            }
            HintStage::Lab(window) => window.close(cx),
            HintStage::Requested | HintStage::Loading { .. } | HintStage::Ready(_) => {}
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
    fn digit_keys(&self) -> u8 {
        [&self.hint, &self.layout]
            .into_iter()
            .filter_map(|slot| slot.hold.as_ref()?.layout_window()?.layout_keys())
            .max()
            .unwrap_or(0)
    }

    pub(super) fn holds_guide(&self, guide_shown: bool) -> bool {
        guide_shown && self.hint.hold.is_some()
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
                    replacing: Vec::new(),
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
            | HintStage::Shown(_) => None,
        }
    }
}

impl Coordinator {
    pub(super) fn close_cheatsheet(&mut self, cx: &mut AsyncApp) {
        let held_digits = self
            .overlays
            .cheatsheet
            .as_ref()
            .is_some_and(|popup| popup.digits != 0 || popup.rank_hover().is_some());
        if let Some(tab) = self.overlays.close_cheatsheet(cx) {
            self.qol.last_cheatsheet_tab = tab;
            self.app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        }
        if held_digits {
            self.publish_shared_digits();
        }
    }

    /// 지도 정보 창을 닫고 숫자키를 남은 창의 공통 소유권 판정으로 다시 게시한다.
    pub(super) fn close_map_info(&mut self, cx: &mut AsyncApp) -> Option<ItemMenu> {
        let links = self.overlays.close_map_info(cx)?;
        self.publish_shared_digits();
        Some(links)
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
        self.publish_layout_digits();
        raised
    }

    fn publish_layout_digits(&mut self) {
        let keys = self.overlays.guide_hint.digit_keys();
        if keys == 0 && self.overlays.guide_hint.digits == 0 {
            return;
        }
        self.overlays.guide_hint.digits = keys;
        self.publish_shared_digits();
    }

    pub(super) fn publish_shared_digits(&self) {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) else {
            return;
        };
        let layouts = self.overlays.guide_hint.digit_keys();
        let map_rank = self
            .overlays
            .map_info
            .as_ref()
            .and_then(|(popup, _)| popup.rank_hover());
        let cheatsheet = self.overlays.cheatsheet.as_ref();
        let cheatsheet_digits = cheatsheet.map_or(0, |popup| popup.digits);
        let cheatsheet_ranks = cheatsheet.and_then(CheatSheetWindow::rank_hover);
        match digits_owner(
            self.stash.is_open(),
            layouts != 0,
            map_rank.is_some(),
            cheatsheet_digits != 0 || cheatsheet_ranks.is_some(),
        ) {
            DigitsOwner::StashNinja => {
                hook.set_acquire_digits(5, crate::stash_ninja::DIGITS, None);
            }
            DigitsOwner::Layouts => {
                hook.set_acquire_digits(layouts, LAYOUT_DIGITS, None);
            }
            DigitsOwner::MapRank => {
                hook.set_acquire_digits(
                    crate::ui::map_info::RANK_KEYS.len() as u8,
                    map_rank.expect("map owns the rank keys"),
                    None,
                );
            }
            DigitsOwner::CheatSheet => {
                use crate::ui::cheatsheets::CHEATSHEET_DIGITS;
                let (count, id) = match cheatsheet_ranks {
                    Some(id) => (exile_core::cheatsheets::RewardRank::ALL.len() as u8, id),
                    None => (cheatsheet_digits, CHEATSHEET_DIGITS),
                };
                match cheatsheet.and_then(CheatSheetWindow::placed) {
                    Some(rect) => hook.set_acquire_digits(count, id, Some(rect)),
                    None => hook.set_acquire_digits(0, CHEATSHEET_DIGITS, None),
                }
            }
            DigitsOwner::Acquire => {
                hook.set_acquire_digits(0, 0, None);
                if let Some(acquire) = &self.overlays.acquire {
                    acquire.restore_digits();
                }
            }
        }
    }

    pub(super) fn handle_layout_action(&mut self, cx: &mut AsyncApp, action: LayoutAction) {
        let guide_hint = &mut self.overlays.guide_hint;
        let lab = &self.lab;
        self.model.read_with(cx, |model, _| {
            let session = &model.session;
            let Some(area) = session.last_area_for_omni() else {
                return;
            };
            let current = |hold: &HintHold| {
                hold.source
                    .as_ref()
                    .is_some_and(|source| source.matches(session, lab))
            };
            let Some(files) = guide_hint
                .holds()
                .filter(|hold| current(hold))
                .find_map(|hold| hold.layout_window()?.layout_files().map(<[_]>::to_vec))
            else {
                return;
            };
            let zone = area.as_str();
            let key = (zone.to_ascii_lowercase(), lab.area_seed(zone));
            let changed = guide_hint.picks.update(key, |pick| match action {
                LayoutAction::Key(key) => pick.press(&files, key),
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
        let include_layout = layout || self.settings.hotkeys.shared_guide_key();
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
            let hwnd = self.windows.hwnds[PANEL_GUIDE];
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
        let mut raised = false;
        let mut replacing = std::mem::take(&mut hold.replacing);
        let next = 'stage: {
            Some(match hold.stage {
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
                            let _ = tx.try_send(MenuInput::LabAction { window, action });
                        },
                    ) {
                        Ok(Some(window)) => {
                            raised = true;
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
                        .settings_wiring
                        .settings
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
                            (!layout && guide_visible)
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
                            move |action| {
                                let _ = tx.try_send(MenuInput::LayoutAction(action));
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
                    for window in replacing.drain(..) {
                        window.close(cx);
                    }
                    if windows.is_empty() {
                        break 'stage None;
                    }
                    raised = true;
                    HintStage::Shown(windows)
                }
                HintStage::Shown(windows) => {
                    let target = target();
                    let mut kept = Vec::new();
                    for mut window in windows {
                        if window.place(cx, target) {
                            kept.push(window);
                        } else {
                            window.close(cx);
                        }
                    }
                    if kept.is_empty() {
                        break 'stage None;
                    }
                    HintStage::Shown(kept)
                }
            })
        };
        let Some(stage) = next else {
            for window in replacing {
                window.close(cx);
            }
            return false;
        };
        hold.stage = stage;
        hold.replacing = replacing;
        self.overlays.guide_hint.slot(layout).hold = Some(hold);
        raised
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn layouts_keep_digits_while_shown_and_hand_them_back_on_release() {
        use super::{DigitsOwner, digits_owner};
        assert_eq!(digits_owner(false, true, true, false), DigitsOwner::Layouts);
        assert_eq!(digits_owner(false, true, false, true), DigitsOwner::Layouts);
        assert_eq!(
            digits_owner(false, true, false, false),
            DigitsOwner::Layouts
        );
        assert_eq!(
            digits_owner(false, false, true, false),
            DigitsOwner::MapRank
        );
        assert_eq!(digits_owner(false, false, true, true), DigitsOwner::MapRank);
        assert_eq!(
            digits_owner(false, false, false, true),
            DigitsOwner::CheatSheet
        );
        assert_eq!(
            digits_owner(false, false, false, false),
            DigitsOwner::Acquire
        );
        assert_eq!(
            digits_owner(true, true, true, true),
            DigitsOwner::StashNinja
        );
    }

    #[gpui::test]
    fn closing_a_numbered_layout_hands_the_digit_keys_on(cx: &mut gpui::TestAppContext) {
        use super::{DigitsOwner, GuideHint, digits_owner};
        // 번호 있는 배치도가 숫자키 3개를 게시한 뒤 지도 정보·치트시트와 함께 닫힌다.
        let mut hint = GuideHint {
            digits: 3,
            ..Default::default()
        };
        hint.close(&mut cx.to_async());
        assert_eq!(hint.digit_keys(), 0);
        assert_eq!(
            digits_owner(false, hint.digit_keys() != 0, false, true),
            DigitsOwner::CheatSheet
        );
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
        assert_eq!(
            notice.text,
            "치트시트 창을 열지 못했습니다. 다시 눌러 보세요"
        );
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
    use std::time::{Duration, Instant};

    use exile_core::guide_fade::GuideFade;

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

    #[test]
    fn reloading_a_layout_keeps_its_guard_until_the_old_window_is_closed() {
        let mut session = crate::app::tests::reconnect_session(Default::default());
        let home = tempfile::tempdir().unwrap();
        let mut lab = LabState::new(home.path());
        enter_layout_area(&mut session, &mut lab, "1_1_1", Some(1), 0);
        let hold = |layout| HintHold {
            generation: 1,
            source: PictureSource::capture(&session, layout, &lab),
            stage: HintStage::Shown(Vec::new()),
            replacing: Vec::new(),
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

    #[test]
    fn held_hint_keeps_the_visible_guide_until_a_full_idle_period_after_release() {
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        let mut hint = GuideHint::default();
        let mut fade = GuideFade::default();
        let start = Instant::now();
        let timeout = Duration::from_secs(5);
        let expired = start + timeout;
        assert!(fade.update(start, Some(timeout), false, false).0);

        hint.key(&mut cx, ActionKey::GuideHint, ActionPhase::Long, 0);
        assert!(!hint.holds_guide(false));
        assert_eq!(
            fade.update(expired, Some(timeout), hint.holds_guide(true), false),
            (true, None)
        );

        hint.key(&mut cx, ActionKey::GuideHint, ActionPhase::Release, 0);
        assert_eq!(
            fade.update(expired, Some(timeout), hint.holds_guide(true), false),
            (true, Some(expired + timeout))
        );
        assert!(
            !fade
                .update(
                    expired + timeout,
                    Some(timeout),
                    hint.holds_guide(true),
                    false
                )
                .0
        );
    }
}
