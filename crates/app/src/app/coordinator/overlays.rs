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
    lab::in_lab,
};
use crate::ui::{
    acquire_popup::AcquireWindow,
    cheatsheets::CheatSheetWindow,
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

/// 같은 실행에서 슬롯별로 마지막으로 본 젬 링크 세트(원본 `set_index`). 저장하지 않는다.
/// 세트 구성 지문이 달라진(같은 슬롯에 PoB를 다시 가져온) 기억은 쓰지 않는다.
#[derive(Default)]
pub(super) struct GemLinksSeen(BTreeMap<u8, (u64, Rc<Cell<usize>>)>);

impl GemLinksSeen {
    pub(super) fn get(&self, slot: u8, fingerprint: u64) -> Option<usize> {
        self.0
            .get(&slot)
            .filter(|(seen, _)| *seen == fingerprint)
            .map(|(_, cell)| cell.get())
    }

    /// `open`이 성공했을 때만 그 창의 세트 기억으로 바꾼다. 실패하면 이전 기억을 둔다.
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
    pub(super) item_menu: Option<OpenItemMenu>,
    pub(super) map_info: Option<(MapInfoWindow, ItemMenu)>,
    /// 마지막으로 Omni 키로 확인한 지도. 다시 보기 키가 이것을 다시 연다.
    pub(super) last_map_info: Option<(MapReport, ItemMenu)>,
    /// 지금 열린 지도 정보 창을 다시 보기 키가 열었는지.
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

    pub(super) fn close_map_info(&mut self, cx: &mut AsyncApp) -> Option<ItemMenu> {
        self.map_info_recalled = false;
        let (popup, links) = self.map_info.take()?;
        popup.close(cx);
        if let Some(acquire) = &self.acquire {
            acquire.restore_digits();
        }
        Some(links)
    }

    fn close_cheatsheet(&mut self, cx: &mut AsyncApp) -> Option<SheetTab> {
        let popup = self.cheatsheet.take_open()?;
        let tab = popup.active_tab(cx);
        popup.close(cx);
        if let Some(acquire) = &self.acquire {
            acquire.restore_digits();
        }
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

/// 공용 숫자 키 슬롯을 가질 창.
#[derive(Debug, PartialEq, Eq)]
enum DigitsOwner {
    Layouts,
    MapRank,
    CheatSheet,
    /// 아이템 획득 창이 없으면 아무도 받지 않는다.
    Acquire,
}

/// 배치도는 키를 누르고 있는 동안만 보이므로 다른 창이 키를 바꾸거나 놓아도 계속 가진다.
/// 그다음은 커서를 올린 지도 위험도 행, 치트시트, 획득 창 순이다.
fn digits_owner(layout_keys: bool, map_rank_hovered: bool, cheatsheet_digits: bool) -> DigitsOwner {
    if layout_keys {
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
    /// 훅에 알린 배치도 숫자 키 수.
    digits: u8,
}

/// 지역 인스턴스(지역, 시드)마다 고른 단서. 마을에 다녀와도 같은 인스턴스면 남는다.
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
    /// 단서를 고른 뒤 새 창이 뜰 때까지 남겨 두는 이전 창.
    replacing: Vec<GuideHintWindow>,
}

enum PictureSource {
    Layout(AreaId),
    Hint { page: u64, area: u64 },
}

impl PictureSource {
    fn capture(session: &Session, layout: bool) -> Option<Self> {
        if layout {
            return session.last_area_for_omni().cloned().map(Self::Layout);
        }
        Some(Self::Hint {
            page: session.guide_page_generation(),
            area: session.area_generation(),
        })
    }

    fn matches(&self, session: &Session) -> bool {
        match self {
            Self::Layout(area) => session.last_area_for_omni() == Some(area),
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

    /// 보이는 창은 새 그림이 뜰 때까지 두고 그림을 다시 읽는다.
    fn reload(&mut self) {
        if let HintStage::Shown(windows) = std::mem::replace(&mut self.stage, HintStage::Requested)
        {
            self.replacing.extend(windows);
        }
        self.source = None;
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

    /// 보이는 배치도 창이 받는 숫자 키 수.
    fn layout_keys(&mut self) -> u8 {
        self.holds()
            .filter_map(|hold| hold.layout_window()?.layout_keys())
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
        if let Some(popup) = self
            .overlays
            .cheatsheet
            .as_mut()
            .filter(|popup| popup.digits != 0 || popup.rank_hover().is_some())
        {
            popup.hover_rank(None);
            self.publish_cheatsheet_digits(0);
        }
        if let Some(tab) = self.overlays.close_cheatsheet(cx) {
            self.last_cheatsheet_tab = tab;
            self.app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        }
    }

    /// 치트시트가 빌린 숫자 키 수를 훅에 알린다. 0이면 성유 창이 쓰던 키를 되살린다.
    /// 훅은 키를 누르는 순간 커서가 창 영역 안에 있는지 다시 확인한다.
    /// 배신 보상 칸 위에서는 이미지 고르기 대신 그 칸의 순위 키(1~3)를 건다.
    pub(super) fn publish_cheatsheet_digits(&self, count: u8) {
        use crate::ui::cheatsheets::CHEATSHEET_DIGITS;
        use exile_core::cheatsheets::RewardRank;
        if self.overlays.guide_hint.digits != 0 {
            // 배치도가 보이는 동안은 배치도가 키를 가진다. 닫힐 때 다시 나눈다.
            return;
        }
        let popup = self.overlays.cheatsheet.as_ref();
        let rect = popup.and_then(|popup| popup.placed());
        let (count, id) = match popup.and_then(|popup| popup.rank_hover()) {
            Some(cell) => (RewardRank::ALL.len() as u8, cell.digit_id()),
            None => (count, CHEATSHEET_DIGITS),
        };
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_ref()) {
            match rect.filter(|_| count != 0) {
                // 영역을 먼저 정해야 개수를 올린 순간에도 창 밖의 숫자 키가 게임으로 간다.
                Some(rect) => {
                    hook.set_acquire_digits_rect(Some(rect));
                    hook.set_acquire_digits(count, id);
                }
                None => {
                    hook.set_acquire_digits(0, CHEATSHEET_DIGITS);
                    hook.set_acquire_digits_rect(None);
                }
            }
        }
        if count == 0
            && let Some(acquire) = &self.overlays.acquire
        {
            acquire.restore_digits();
        }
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

    /// 배치도가 보이는 동안 숫자 키를 받는다. 닫히면 그 전에 숫자 키를 쓰던 창에 돌려준다.
    fn publish_layout_digits(&mut self) {
        let keys = self.overlays.guide_hint.layout_keys();
        // 보이는 동안에는 다른 창이 그사이 키를 바꿨어도 다시 가져온다.
        if keys == 0 && self.overlays.guide_hint.digits == 0 {
            return;
        }
        self.overlays.guide_hint.digits = keys;
        self.publish_shared_digits();
    }

    /// 공용 숫자 키 슬롯을 지금 가져야 할 창에 준다. 다른 창이 키를 바꾸거나 놓은 뒤에 부른다.
    pub(super) fn publish_shared_digits(&self) {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) else {
            return;
        };
        let layouts = self.overlays.guide_hint.digits;
        let map_rank = self
            .overlays
            .map_info
            .as_ref()
            .is_some_and(|(popup, _)| popup.rank_hover().is_some());
        let cheatsheet = self
            .overlays
            .cheatsheet
            .as_ref()
            .map_or(0, |popup| popup.digits);
        let cheatsheet_ranks = self
            .overlays
            .cheatsheet
            .as_ref()
            .is_some_and(|popup| popup.rank_hover().is_some());
        match digits_owner(layouts != 0, map_rank, cheatsheet != 0 || cheatsheet_ranks) {
            DigitsOwner::Layouts => {
                // 치트시트가 남긴 창 영역 제한을 풀어야 배치도 위가 아니어도 키를 받는다.
                hook.set_acquire_digits_rect(None);
                hook.set_acquire_digits(layouts, LAYOUT_DIGITS);
            }
            DigitsOwner::MapRank => {
                hook.set_acquire_digits_rect(None);
                hook.set_acquire_digits(
                    crate::ui::map_info::RANK_KEYS.len() as u8,
                    crate::ui::map_info::MAP_RANK_DIGITS,
                );
            }
            DigitsOwner::CheatSheet => self.publish_cheatsheet_digits(cheatsheet),
            DigitsOwner::Acquire => {
                hook.set_acquire_digits_rect(None);
                hook.set_acquire_digits(0, 0);
                if let Some(acquire) = &self.overlays.acquire {
                    acquire.restore_digits();
                }
            }
        }
    }

    pub(super) fn handle_layout_action(&mut self, cx: &mut AsyncApp, action: LayoutAction) {
        let Some(zone) = self.model.read_with(cx, |model, _| {
            model
                .session
                .last_area_for_omni()
                .map(|area| area.as_str().to_owned())
        }) else {
            return;
        };
        let key = (zone.to_ascii_lowercase(), self.lab.area_seed(&zone));
        let guide_hint = &mut self.overlays.guide_hint;
        let Some(files) = guide_hint
            .holds()
            .find_map(|hold| hold.layout_window()?.layout_files().map(<[_]>::to_vec))
        else {
            return;
        };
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
            for hold in guide_hint.holds() {
                if hold.layout_window().is_some() {
                    hold.reload();
                }
            }
        }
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
                .read_with(cx, |model, _| source.matches(&model.session))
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
                        hold.source = PictureSource::capture(session, layout);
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
        // 지도 위험도 행을 가리킨 채 배치도를 열어도, 행에서 벗어나도 배치도가 키를 가진다.
        assert_eq!(digits_owner(true, true, false), DigitsOwner::Layouts);
        assert_eq!(digits_owner(true, false, true), DigitsOwner::Layouts);
        assert_eq!(digits_owner(true, false, false), DigitsOwner::Layouts);
        // 배치도를 닫으면 아직 키를 쓰는 창에 돌려준다.
        assert_eq!(digits_owner(false, true, false), DigitsOwner::MapRank);
        assert_eq!(digits_owner(false, true, true), DigitsOwner::MapRank);
        assert_eq!(digits_owner(false, false, true), DigitsOwner::CheatSheet);
        assert_eq!(digits_owner(false, false, false), DigitsOwner::Acquire);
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
        // 같은 지역이라도 새 인스턴스(다른 시드)는 처음부터 고른다.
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
        // A→B→A: B를 열어도 A 기억은 남는다.
        open(&mut seen, 1, 22, 5).unwrap();
        assert_eq!(seen.get(0, 11), Some(3));
        assert_eq!(seen.get(1, 22), Some(5));
        // 같은 슬롯에 세트 구성이 다른 PoB를 가져오면 이전 위치를 쓰지 않는다.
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
        // 열린 창에서 세트를 넘기면 기억도 따라간다.
        cell.set(6);
        assert_eq!(seen.get(2, 7), Some(6));
    }
    use std::time::{Duration, Instant};

    use exile_core::guide_fade::GuideFade;

    use super::*;

    #[test]
    fn queued_overlay_waits_for_foreground_and_consumes_the_request_once() {
        let mut slot = OverlaySlot::<()>::Queued;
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

    #[test]
    fn held_zone_layout_survives_f4_in_the_same_act_until_area_change() {
        use exile_core::{input::Action, log::LogEvent};
        let mut session = crate::app::tests::reconnect_session(Default::default());
        let enter = |area: &str| LogEvent::AreaGenerated {
            area: area.into(),
            level: 1,
            seed: None,
        };
        session.apply_log(&enter("1_1_1"), 0);
        let app = gpui::TestAppContext::single();
        let mut cx = app.to_async();
        let mut pictures = GuideHint::default();
        pictures.key(&mut cx, ActionKey::ZoneLayout, ActionPhase::Long, 1);
        let hold = pictures.layout.hold.as_mut().unwrap();
        hold.source = PictureSource::capture(&session, true);
        let layout = hold.source.as_ref().unwrap();
        let hint = PictureSource::capture(&session, false).unwrap();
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
        assert!(layout.matches(&session));
        assert!(!hint.matches(&session));
        session.apply_log(&enter("1_1_9a"), 200);
        assert!(!layout.matches(&session));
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
