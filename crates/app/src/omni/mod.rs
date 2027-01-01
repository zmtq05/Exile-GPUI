use std::{cell::Cell, collections::VecDeque, rc::Rc};

use exile_core::{
    datapack::GemKind,
    detect::CaptureContext,
    essence::EssenceTable,
    game::Game,
    gem_links::LinkTarget,
    geometry::{PhysicalPoint, PhysicalRect},
    ids::GemId,
    input::{Action, ActionKey, ActionPhase},
    item_menu::ItemMenu,
    map_info::MapReport,
    search_strings::{EntryContext, SearchStrings, UNIVERSAL_ID},
};
use exile_platform::hook::{EndedMode, HookEvent};

use crate::{
    copy::notice,
    paste::{PasteRequest, WheelSession},
    session::{NoticeLevel, UiNotice},
};

use self::press::OmniPress;

mod paste;
mod press;
mod search;

#[cfg(test)]
pub(crate) mod join_tests;

pub use paste::{ShownPurchase, UnpublishedPurchase};
pub use press::{Fallback, OmniContext, OmniModifiers, omni_profile};
pub(crate) use press::{gem_link_groups, hook_profile, initial_link_set, skill_set_fingerprint};
pub use search::{
    CalibrationNeed, CalibrationTarget, TemplateCache, calibration_targets, capture_result,
    load_search_strings, open_calibration_targets, reload_search_strings,
};
pub(crate) use search::{TemplateRevision, TemplateStore, TemplateUpdate};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRequest {
    Universal,
    All,
    Detected(String),
    CalibrationTargets(Game),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetectOutcome {
    /// 감지된 목록의 이름.
    List(String),
    NotFound,
    /// 현재 맥락에서 쓸 수 없는 보정 목록의 이름.
    NeedsCalibration(Vec<String>),
    CaptureError,
}

/// 결과가 반영된 시각(로컬 자정부터의 밀리초)을 붙인 [`DetectOutcome`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastDetect {
    pub at_ms_of_day: u32,
    pub outcome: DetectOutcome,
}

#[derive(Default)]
pub struct MenuState {
    game: Game,
    pub open: Option<MenuRequest>,
    next_capture_id: u64,
    pub exit: CursorExit,
    omni: Option<OmniPress>,
    pub last_context: Option<CaptureContext>,
    outcome: Option<DetectOutcome>,
    notices: Vec<UiNotice>,
}

#[derive(Default)]
pub struct CursorExit {
    entered: bool,
    opening_id: Option<u64>,
    dismissal: Option<SearchDismissal>,
}

struct SearchDismissal {
    id: u64,
    active: bool,
    disarm: Box<dyn FnMut()>,
}

impl Drop for SearchDismissal {
    fn drop(&mut self) {
        (self.disarm)();
    }
}

impl CursorExit {
    pub fn reset(&mut self) {
        self.entered = false;
        self.opening_id = None;
        self.dismissal = None;
    }

    /// 들어온 적이 있는 커서가 `window` 밖에 있으면 참이다. 좌표를 얻지 못하면 상태를 바꾸지 않는다.
    pub fn left(&mut self, cursor: Option<PhysicalPoint>, window: PhysicalRect) -> bool {
        let Some(cursor) = cursor else {
            return false;
        };
        if window.contains(cursor) {
            self.entered = true;
            false
        } else {
            let left = std::mem::take(&mut self.entered);
            if left {
                self.dismissal = None;
            }
            left
        }
    }
}
pub enum MenuEffect {
    None,
    Open(MenuRequest),
    Purchase,
    Tree,
    /// 배신 화면에서 치트시트의 배신 탭을 연다.
    BetrayalSheet,
    RuneNinja {
        id: u64,
        capture: crate::capture_worker::RuneCapture,
    },
    /// 보관함 칸 이름과 누른 곳(화면 물리 좌표).
    StashNinja {
        name: String,
        cursor: Option<PhysicalPoint>,
    },
    GemLinks {
        target: LinkTarget,
        cursor: Option<PhysicalPoint>,
    },
    EssenceTable {
        table: EssenceTable,
        cursor: Option<PhysicalPoint>,
    },
    GemCut {
        kind: GemKind,
        level: Option<u32>,
        cursor: Option<PhysicalPoint>,
    },
    ItemMenu(ItemMenu),
    OpenAnoints,
    AnointsStock {
        tier: usize,
        count: u32,
    },
    MapInfo {
        report: MapReport,
        links: ItemMenu,
    },
    GuideSelect,
    Close,
    PasteNow {
        list_id: String,
        entry_index: usize,
    },
    Notice(UiNotice),
}

impl MenuEffect {
    pub fn closes_tree(&self) -> bool {
        matches!(
            self,
            Self::Open(_)
                | Self::PasteNow { .. }
                | Self::GuideSelect
                | Self::Tree
                | Self::RuneNinja { .. }
                | Self::StashNinja { .. }
                | Self::OpenAnoints
                | Self::BetrayalSheet
                | Self::AnointsStock { .. }
        )
    }
}

impl MenuState {
    pub fn new(game: Game) -> Self {
        Self {
            game,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn arm_search_dismissal(&mut self, id: u64, disarm: impl FnMut() + 'static) {
        self.exit.dismissal = Some(SearchDismissal {
            id,
            active: true,
            disarm: Box::new(disarm),
        });
    }

    pub(crate) fn prepare_search_dismissal(&mut self, id: u64, disarm: impl FnMut() + 'static) {
        self.exit.dismissal = Some(SearchDismissal {
            id,
            active: false,
            disarm: Box::new(disarm),
        });
    }

    pub(crate) fn search_dismissal(&self) -> Option<(u64, bool)> {
        self.exit
            .dismissal
            .as_ref()
            .map(|dismissal| (dismissal.id, dismissal.active))
    }

    /// 배치에 실패해도 표시 요청이 남아 있으면 훅 준비를 유지한다.
    /// 보이는 메뉴가 훅 설치를 기다리는 동안만 true.
    pub(crate) fn sync_search_dismissal(
        &mut self,
        requested: bool,
        shown: bool,
        prepared: impl FnOnce(u64) -> Option<bool>,
        set_active: impl FnOnce(u64, bool),
    ) -> bool {
        if !requested {
            self.disarm_search_dismissal();
            return false;
        }
        let Some(watch) = &mut self.exit.dismissal else {
            return false;
        };
        if !watch.active {
            match prepared(watch.id) {
                None => return shown,
                Some(false) => {
                    self.disarm_search_dismissal();
                    return false;
                }
                Some(true) => {}
            }
        }
        if watch.active != shown {
            set_active(watch.id, shown);
            watch.active = shown;
        }
        false
    }

    pub(crate) fn disarm_search_dismissal(&mut self) {
        self.exit.dismissal = None;
    }

    pub(crate) fn dismiss_search(&mut self, id: u64) -> bool {
        if self
            .exit
            .dismissal
            .as_ref()
            .is_some_and(|dismissal| dismissal.active && dismissal.id == id)
        {
            return self.close_search();
        }
        false
    }

    pub(crate) fn search_opening(&self) -> Option<u64> {
        self.exit.opening_id
    }

    pub(crate) fn set_search_opening(&mut self, id: u64) {
        self.exit.opening_id = Some(id);
    }

    pub(crate) fn close_search_opening(&mut self, id: u64) -> bool {
        self.exit.opening_id == Some(id) && self.close_search()
    }

    pub(crate) fn pick_search_opening(
        &mut self,
        opening_id: u64,
        paste: &mut PasteState,
        context: Option<EntryContext<'_>>,
        search: &SearchStrings,
        (list_id, entry_index): (&str, usize),
        mode_ticket: Option<u64>,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        if !self.close_search_opening(opening_id) {
            return None;
        }
        let request = paste.pick(context?, search, list_id, entry_index)?;
        if let (Ok(request), Some(ticket)) = (&request, mode_ticket) {
            paste.set_mode_ticket(request, ticket);
        }
        Some(request)
    }

    pub(crate) fn close_search(&mut self) -> bool {
        self.exit.reset();
        self.open.take().is_some()
    }

    pub(crate) fn close_for_omni(
        &mut self,
        paste: &mut PasteState,
        close_links: impl FnOnce() -> bool,
    ) -> bool {
        self.clear_omni();
        let menu = self.close_search();
        let links = close_links();
        paste.clear();
        menu || links
    }

    pub fn take_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.notices)
    }

    pub fn take_detect_outcome(&mut self) -> Option<DetectOutcome> {
        self.outcome.take()
    }

    pub fn sync_view_generation(&mut self, paste: &mut PasteState, generation: u64) -> bool {
        if paste.view_generation == generation {
            return false;
        }
        paste.view_generation = generation;
        self.invalidate(paste);
        true
    }

    pub(crate) fn invalidate(&mut self, paste: &mut PasteState) {
        self.close_search();
        paste.popup = None;
        self.clear_omni();
        paste.clear();
    }

    pub(crate) fn reserve_capture_id(&mut self) -> u64 {
        self.next_capture_id += 1;
        self.next_capture_id
    }
}

#[derive(Default)]
pub struct ForegroundEpoch(Cell<u64>);

impl ForegroundEpoch {
    pub fn current(&self) -> u64 {
        self.0.get()
    }

    pub fn foreground(&self, on: bool) {
        if !on {
            self.0.set(self.current().wrapping_add(1));
        }
    }

    pub fn accepts(&self, generation: u64) -> bool {
        generation == self.current()
    }
}

pub fn on_action(state: &mut MenuState, action: Action, search: &SearchStrings) -> MenuEffect {
    match (action.key, action.phase) {
        (ActionKey::Universal, ActionPhase::Press) => {
            state.clear_omni();
            if state.open == Some(MenuRequest::Universal) {
                state.close_search();
                return MenuEffect::Close;
            }
            state.close_search();
            let unavailable =
                |text| MenuEffect::Notice(UiNotice::new(UNIVERSAL_ID, text, NoticeLevel::Error));
            let Some(list) = search.lists.iter().find(|list| list.id == UNIVERSAL_ID) else {
                return unavailable(notice::NO_UNIVERSAL_REGEX);
            };
            if !list.enabled {
                return unavailable(notice::UNIVERSAL_DISABLED);
            }
            if !list.entries.iter().any(|entry| entry.enabled()) {
                return unavailable(notice::NO_UNIVERSAL_REGEX);
            }
            if list.entries.len() == 1 {
                return MenuEffect::PasteNow {
                    list_id: UNIVERSAL_ID.into(),
                    entry_index: 0,
                };
            }
            open(state, MenuRequest::Universal)
        }
        _ => MenuEffect::None,
    }
}

pub fn on_hook_event(
    state: &mut MenuState,
    paste: &mut PasteState,
    event: HookEvent,
    search: &SearchStrings,
    editor_open: bool,
) -> MenuEffect {
    match event {
        HookEvent::Action { action, .. } => {
            if editor_open
                && matches!(
                    action.key,
                    ActionKey::Omni | ActionKey::RuneNinjaDebug | ActionKey::Universal
                )
            {
                return MenuEffect::None;
            }
            on_action(state, action, search)
        }
        HookEvent::Foreground(false) => {
            state.close_search();
            state.clear_omni();
            paste.clear();
            MenuEffect::None
        }
        HookEvent::ModeEnded(EndedMode::Wheel { epoch }) => {
            paste.end_wheel(epoch);
            MenuEffect::None
        }
        HookEvent::Digit { .. }
        | HookEvent::DismissItemMenu { .. }
        | HookEvent::EscapeLongPress
        | HookEvent::Calibration { .. }
        | HookEvent::ClickOutsideWidget { .. }
        | HookEvent::Close(_)
        | HookEvent::StashKey { .. }
        | HookEvent::Text { .. }
        | HookEvent::GemCutAlt { .. }
        | HookEvent::Foreground(_)
        | HookEvent::Mouse(_)
        | HookEvent::ModeEnded(_) => MenuEffect::None,
    }
}

fn open(state: &mut MenuState, request: MenuRequest) -> MenuEffect {
    state.open = Some(request.clone());
    state.exit.reset();
    MenuEffect::Open(request)
}

pub struct PurchaseRow {
    pub gem: GemId,
    pub original_act: u8,
}

pub struct Purchase {
    pub generation: u64,
    pub act: u8,
    /// Hideout Lilly Roth list: every remaining build gem at once, no act carryover.
    pub lilly: bool,
    pub rows: Vec<PurchaseRow>,
    slot_generation: u64,
    area_generation: u64,
}

struct Pending {
    id: u64,
    view_generation: u64,
    mode_ticket: Option<u64>,
    snapshot: WheelSession,
    purchase: Option<Rc<Purchase>>,
}
#[derive(Default)]
pub struct PasteState {
    next_id: u64,
    view_generation: u64,
    pending: VecDeque<Pending>,
    purchase_area: Option<u64>,
    pub wheel: Option<WheelSession>,
    unrenderable: Option<WheelSession>,
    pub popup: Option<Rc<Purchase>>,
    shown_purchase: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{paste::PasteOutcome, session::Session};
    use exile_core::{
        datapack::DataPack,
        search_strings::{Entry, EntryBody},
    };
    use std::{collections::BTreeMap, path::Path, sync::Arc};

    fn start_wheel(paste: &mut PasteState, strings: &[&str]) {
        let first = paste
            .pick_generated(
                "검색".into(),
                strings.iter().map(|&text| text.to_owned()).collect(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(first.text, "a");
        paste.outcome(PasteOutcome::Done {
            id: first.id,
            restored: true,
        });
        paste.wheel.as_mut().unwrap().epoch = Some(1);
    }

    #[test]
    fn rejected_wheel_step_retries_before_advancing_to_third_entry() {
        let mut paste = PasteState::default();
        start_wheel(&mut paste, &["a", "b", "c"]);
        let step = paste
            .step_for_epoch(false, 1, Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(step.text, "b");

        paste.outcome(PasteOutcome::ModifiersHeld { id: step.id });

        assert_eq!(paste.wheel.as_ref().unwrap().cursor.index, 0);
        assert_eq!(
            paste
                .step_for_epoch(false, 1, Default::default())
                .unwrap()
                .unwrap()
                .text,
            "b"
        );
    }

    #[test]
    fn rejected_wheel_step_can_retry_last_entry() {
        let mut paste = PasteState::default();
        start_wheel(&mut paste, &["a", "b"]);
        let step = paste
            .step_for_epoch(false, 1, Default::default())
            .unwrap()
            .unwrap();
        assert_eq!(step.text, "b");

        paste.outcome(PasteOutcome::ModifiersHeld { id: step.id });

        assert_eq!(
            paste
                .step_for_epoch(false, 1, Default::default())
                .unwrap()
                .unwrap()
                .text,
            "b"
        );
    }

    #[test]
    fn rapid_wheel_steps_commit_in_delivery_order() {
        let session = paste_session();
        let mut paste = PasteState {
            view_generation: session.view_generation(),
            ..PasteState::default()
        };
        start_wheel(&mut paste, &["a", "b", "c"]);
        let second = paste
            .step_for_epoch(false, 1, Default::default())
            .unwrap()
            .unwrap();
        paste.set_mode_ticket(&second, 6);
        let third = paste
            .step_for_epoch(false, 1, Default::default())
            .unwrap()
            .unwrap();

        assert_eq!(second.text, "b");
        assert_eq!(third.text, "c");
        assert_eq!(paste.wheel.as_ref().unwrap().cursor.index, 0);
        paste.set_mode_ticket(&third, 7);
        assert_eq!(
            paste.wheel_ticket(&PasteOutcome::Cancelled { id: third.id }),
            None
        );

        for (id, index, restored) in [(second.id, 1, true), (third.id, 2, false)] {
            let outcome = PasteOutcome::Done { id, restored };
            assert_eq!(paste.wheel_ticket(&outcome), (id == third.id).then_some(7));
            assert!(paste.complete(outcome, &session, true).is_some());
            assert_eq!(paste.wheel.as_ref().unwrap().cursor.index, index);
        }
        assert_eq!(paste.pending_id(), None);
        assert_eq!(
            paste
                .step_for_epoch(false, 1, Default::default())
                .unwrap()
                .unwrap()
                .text,
            "a"
        );
    }

    #[test]
    fn rejected_wheel_step_preserves_later_queued_step() {
        let mut paste = PasteState::default();
        start_wheel(&mut paste, &["a", "b", "c"]);
        let second = paste
            .step_for_epoch(false, 1, Default::default())
            .unwrap()
            .unwrap();
        let third = paste
            .step_for_epoch(false, 1, Default::default())
            .unwrap()
            .unwrap();

        paste.outcome(PasteOutcome::ModifiersHeld { id: second.id });
        assert_eq!(paste.wheel.as_ref().unwrap().cursor.index, 0);
        assert_eq!(paste.pending_id(), Some(third.id));

        paste.outcome(PasteOutcome::Done {
            id: third.id,
            restored: true,
        });
        assert_eq!(paste.wheel.as_ref().unwrap().cursor.index, 2);
        assert_eq!(paste.pending_id(), None);
    }

    #[test]
    fn wheel_can_scroll_past_oversized_text_without_advancing_delivered_cursor() {
        let mut paste = PasteState::default();
        let oversized = "a".repeat(251);
        start_wheel(&mut paste, &["a", &oversized, "c"]);

        assert!(
            paste
                .step_for_epoch(false, 1, Default::default())
                .unwrap()
                .is_err()
        );
        assert_eq!(paste.wheel.as_ref().unwrap().cursor.index, 0);
        assert_eq!(
            paste
                .step_for_epoch(false, 1, Default::default())
                .unwrap()
                .unwrap()
                .text,
            "c"
        );
    }

    #[test]
    fn stale_wheel_scroll_preserves_new_wheel_position() {
        let mut paste = PasteState::default();
        let first = paste
            .pick_generated("상인".into(), vec!["a".into(), "b".into()])
            .unwrap()
            .unwrap();
        paste.outcome(PasteOutcome::Done {
            id: first.id,
            restored: true,
        });
        let wheel = paste.wheel.as_mut().unwrap();
        wheel.epoch = Some(2);
        let cursor = wheel.cursor;

        assert!(paste.step_for_epoch(false, 1, Default::default()).is_none());
        assert_eq!(paste.wheel.as_ref().unwrap().cursor, cursor);
        assert_eq!(paste.pending_id(), None);
        assert_eq!(
            paste
                .step_for_epoch(false, 2, Default::default())
                .unwrap()
                .unwrap()
                .text,
            "b"
        );
    }

    #[test]
    fn coalesced_wheel_end_clears_older_but_preserves_newer_wheel_and_paste() {
        let mut menu = MenuState::default();
        let mut paste = PasteState::default();
        let search = SearchStrings { lists: Vec::new() };
        let first = paste
            .pick_generated("상인".into(), vec!["a".into(), "b".into()])
            .unwrap()
            .unwrap();
        paste.outcome(PasteOutcome::Done {
            id: first.id,
            restored: true,
        });
        paste.wheel.as_mut().unwrap().epoch = Some(2);
        let step = paste.step(false).unwrap().unwrap();

        for epoch in [1, 3] {
            assert!(matches!(
                on_hook_event(
                    &mut menu,
                    &mut paste,
                    HookEvent::ModeEnded(EndedMode::Wheel { epoch }),
                    &search,
                    false,
                ),
                MenuEffect::None
            ));
            assert_eq!(
                paste.wheel.as_ref().and_then(|wheel| wheel.epoch),
                (epoch == 1).then_some(2)
            );
            assert_eq!(paste.pending_id(), (epoch == 1).then_some(step.id));
        }
        assert!(
            paste
                .outcome(PasteOutcome::Done {
                    id: step.id,
                    restored: true,
                })
                .is_none()
        );
        assert!(paste.wheel.is_none());
    }

    #[test]
    fn wheel_end_preserves_direct_paste_and_purchase() {
        let search = SearchStrings {
            lists: vec![exile_core::search_strings::List {
                enabled: true,
                id: UNIVERSAL_ID.into(),
                name: "범용".into(),
                entries: vec![Entry {
                    when: Vec::new(),
                    name: "검색".into(),
                    body: EntryBody::Strings(vec!["a".into()]),
                }],
            }],
        };
        let mut paste = PasteState::default();
        let direct = paste
            .pick(Default::default(), &search, UNIVERSAL_ID, 0)
            .unwrap()
            .unwrap();
        paste.end_wheel(1);
        assert_eq!(paste.pending_id(), Some(direct.id));

        let purchase = paste
            .pick_generated("상인".into(), vec!["b".into()])
            .unwrap()
            .unwrap();
        paste.pending.back_mut().unwrap().purchase = Some(Rc::new(Purchase {
            generation: purchase.id,
            slot_generation: 0,
            area_generation: 0,
            act: 1,
            lilly: false,
            rows: Vec::new(),
        }));
        paste.end_wheel(1);
        let pending = paste.pending.back().unwrap();
        assert_eq!(pending.id, purchase.id);
        assert_eq!(pending.purchase.as_ref().unwrap().generation, purchase.id);
    }

    fn paste_session() -> Session {
        use crate::slots::SlotBank;
        use exile_core::{
            guide::{guide_files_in, read_guide_files},
            settings::Settings,
        };

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        Session::new(pack, guide, bank, &Settings::default()).unwrap()
    }

    #[test]
    fn area_change_discards_the_purchase_wheel_and_its_pending_chunk() {
        use exile_core::log::LogEvent;

        let mut session = paste_session();
        let mut paste = PasteState {
            view_generation: session.view_generation(),
            ..PasteState::default()
        };
        let first = paste
            .pick_generated("상인".into(), vec!["a".into(), "b".into()])
            .unwrap()
            .unwrap();
        paste.purchase_area = Some(session.area_generation());
        paste.complete(
            PasteOutcome::Done {
                id: first.id,
                restored: true,
            },
            &session,
            true,
        );
        paste.wheel.as_mut().unwrap().epoch = Some(1);
        assert!(paste.step_for_epoch(false, 1, Default::default()).is_some());
        assert!(paste.is_purchase_sequence());

        session.apply_log(
            &LogEvent::AreaGenerated {
                area: "1_1_2".into(),
                level: 2,
                seed: None,
            },
            1,
        );
        assert!(paste.sync_popup(&session));
        assert!(paste.pending_id().is_none());
        assert!(paste.step_for_epoch(false, 1, Default::default()).is_none());
    }

    #[test]
    fn older_template_read_cannot_replace_newer_calibration_cache() {
        let update = |revision, text: &str| TemplateUpdate {
            revision,
            templates: TemplateCache([(text.into(), vec![])].into()),
            notices: vec![UiNotice::new("template", text, NoticeLevel::Error)],
        };
        let mut revision = TemplateRevision::default();
        let mut templates = TemplateCache::default();
        let old_read = update(1, "옛 캐시");
        let new_calibration = update(2, "새 보정");
        let (_, notices) = revision.apply(new_calibration, &mut templates).unwrap();
        assert_eq!(notices[0].text, "새 보정");
        assert!(revision.apply(old_read, &mut templates).is_none());
        assert!(revision.apply(update(2, "중복"), &mut templates).is_none());
        assert!(templates.0.contains_key("새 보정"));
        assert!(!templates.0.contains_key("옛 캐시"));
        let mut silent = update(3, "알림 없음");
        silent.notices.clear();
        let (previous, notices) = revision.apply(silent, &mut templates).unwrap();
        assert!(previous.0.contains_key("새 보정"));
        assert!(notices.is_empty());
        assert!(templates.0.contains_key("알림 없음"));
    }
}

#[test]
fn screen_search_filters_candidates_and_skips_hidden_wheel_entries() {
    use crate::capture_worker::CaptureResult;
    use crate::ui::search_menu::MenuRow;

    let data = SearchStrings::parse(
        std::path::Path::new("search_strings.toml"),
        r#"
[[list]]
id = "vendor"
name = "상인"
[[list.entry]]
name = "처음"
strings = ["first", "next"]
[[list.entry.when]]
level = { max = 21 }
[[list.entry]]
name = "숨김"
strings = ["hidden"]
[[list.entry.when]]
level = { min = 22 }
[[list.entry]]
name = "마지막"
strings = ["last"]
[[list.entry.when]]
town = ["테스트 마을"]
"#,
    )
    .unwrap();
    let context = EntryContext {
        level: Some(21),
        current_town: Some("테스트 마을"),
        previous_area: None,
    };
    let rows = crate::ui::search_menu::rows_for(
        context,
        &MenuRequest::Detected("vendor".into()),
        &data,
        false,
        &|_| false,
    );
    assert!(matches!(
        rows.as_slice(),
        [
            MenuRow::Item { entry_index: 0, .. },
            MenuRow::Item { entry_index: 2, .. }
        ]
    ));
    let mut menu = MenuState::new(Game::Poe2);
    let detection = || CaptureResult::Detected {
        list_id: "vendor".into(),
    };
    assert!(matches!(
        capture_result(context, &mut menu, detection(), &data),
        MenuEffect::Open(_)
    ));
    assert!(matches!(
        capture_result(
            EntryContext {
                current_town: None,
                ..context
            },
            &mut menu,
            detection(),
            &data
        ),
        MenuEffect::PasteNow { entry_index: 0, .. }
    ));
    let MenuEffect::Notice(notice) =
        capture_result(EntryContext::default(), &mut menu, detection(), &data)
    else {
        panic!("레벨을 확인할 때까지 붙여넣지 않는다");
    };
    assert_eq!(
        notice.text,
        "캐릭터 레벨을 확인할 수 없습니다. 현재 캐릭터의 슬롯을 선택하세요. 레벨 기록이 없으면 다음 레벨업 뒤에 다시 시도하세요."
    );
    assert!(notice.actions.is_empty());

    let mut elsewhere = data.clone();
    for entry in &mut elsewhere.lists[0].entries {
        entry.when[0].town = Some(vec!["다른 마을".into()]);
    }
    assert!(matches!(
        capture_result(EntryContext::default(), &mut menu, detection(), &elsewhere),
        MenuEffect::Notice(notice) if notice.key == "search-empty"
    ));

    let mut paste = PasteState::default();
    assert!(paste.pick(context, &data, "vendor", 1).is_none());
    let changed = EntryContext {
        level: Some(22),
        current_town: None,
        ..context
    };
    assert!(matches!(
        capture_result(changed, &mut menu, detection(), &data),
        MenuEffect::PasteNow { entry_index: 1, .. }
    ));
    assert!(paste.pick(changed, &data, "vendor", 0).is_none());
    assert!(paste.pick(changed, &data, "vendor", 2).is_none());
    assert_eq!(
        paste
            .pick(changed, &data, "vendor", 1)
            .unwrap()
            .unwrap()
            .text,
        "hidden"
    );
    let mut disabled = data.clone();
    disabled.lists[0].enabled = false;
    assert!(matches!(
        capture_result(changed, &mut menu, detection(), &disabled),
        MenuEffect::None
    ));
    assert!(paste.pick(changed, &disabled, "vendor", 1).is_none());
    let outcome = |id| crate::paste::PasteOutcome::Done { id, restored: true };
    let first = paste.pick(context, &data, "vendor", 0).unwrap().unwrap();
    assert_eq!(first.text, "first");
    assert_eq!(
        paste
            .outcome_in_context(outcome(first.id), context)
            .unwrap()
            .text,
        "처음 1/2 1/2"
    );
    paste.wheel.as_mut().unwrap().epoch = Some(1);
    let next = paste.step_for_epoch(false, 1, context).unwrap().unwrap();
    assert_eq!(next.text, "next");
    let last = paste.step_for_epoch(false, 1, context).unwrap().unwrap();
    assert_eq!(last.text, "last");
    assert_eq!(
        paste
            .outcome_in_context(outcome(last.id), context)
            .unwrap()
            .text,
        "마지막 2/2"
    );
    assert_eq!(
        paste
            .step_for_epoch(true, 1, context)
            .unwrap()
            .unwrap()
            .text,
        "next"
    );
}
