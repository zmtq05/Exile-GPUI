use std::{cell::Cell, rc::Rc};

use exile_core::{
    datapack::GemKind,
    detect::CaptureContext,
    game::Game,
    gem_links::LinkTarget,
    geometry::{PhysicalPoint, PhysicalRect},
    ids::GemId,
    input::{Action, ActionKey, ActionPhase},
    item_menu::ItemMenu,
    map_info::{MapInfoSettings, MapReport},
    search_strings::{SearchStrings, UNIVERSAL_ID},
};
use exile_platform::hook::{EndedMode, HookEvent};

use crate::{
    paste::WheelSession,
    session::{NoticeLevel, UiNotice},
};

use self::press::OmniPress;

mod paste;
mod press;
mod search;

#[cfg(test)]
mod join_tests;

pub use paste::ShownPurchase;
pub(crate) use press::gem_link_groups;
pub use press::{Fallback, omni_profile};
pub use search::{
    CachedTemplate, CalibrationNeed, CalibrationTarget, TemplateCache, cache_templates,
    calibration_targets, capture_result, load_search_strings, open_calibration_targets,
    reload_search_strings,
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
    map_info_settings: MapInfoSettings,
    pub open: Option<MenuRequest>,
    pub capture: CaptureState,
    pub exit: CursorExit,
    omni: Option<OmniPress>,
    pub last_context: Option<CaptureContext>,
    outcome: Option<DetectOutcome>,
    notices: Vec<UiNotice>,
}

#[derive(Default)]
pub struct CursorExit {
    entered: bool,
}

impl CursorExit {
    pub fn reset(&mut self) {
        self.entered = false;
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
            std::mem::take(&mut self.entered)
        }
    }
}
pub enum MenuEffect {
    None,
    Open(MenuRequest),
    Purchase,
    Tree,
    GemLinks {
        target: LinkTarget,
        cursor: Option<PhysicalPoint>,
    },
    GemCut {
        kind: GemKind,
        cursor: Option<PhysicalPoint>,
    },
    ItemMenu(ItemMenu),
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
            Self::Open(_) | Self::PasteNow { .. } | Self::GuideSelect | Self::Tree
        )
    }
}

impl MenuState {
    pub fn new(game: Game) -> Self {
        Self::with_map_info_settings(game, MapInfoSettings::default())
    }

    pub(crate) fn with_map_info_settings(game: Game, map_info_settings: MapInfoSettings) -> Self {
        Self {
            game,
            map_info_settings,
            ..Self::default()
        }
    }

    pub(crate) fn close_menu_for_omni(&mut self) -> bool {
        self.clear_omni();
        self.open.take().is_some()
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
        self.open = None;
        self.exit.reset();
        paste.popup = None;
        self.clear_omni();
        self.capture.clear();
        paste.clear();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CaptureKind {
    Detect(CaptureContext),
    FullClient,
}
#[derive(Default)]
pub struct CaptureState {
    next_id: u64,
    pending: Option<(u64, CaptureKind, u64)>,
}
impl CaptureState {
    pub fn begin(&mut self, kind: CaptureKind, generation: u64) -> u64 {
        let id = self.reserve_id();
        self.pending = Some((id, kind, generation));
        id
    }

    fn reserve_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    pub fn clear(&mut self) {
        self.pending = None;
    }
    pub fn pending_id(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.0)
    }
    pub fn finish(&mut self, id: u64, generation: u64) -> Option<CaptureKind> {
        let pending = self.pending.as_ref()?;
        if id != pending.0 {
            return None;
        }
        let (_, kind, epoch) = self.pending.take().expect("기다리는 캡처 요청");
        (epoch == generation).then_some(kind)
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
            state.capture.clear();
            if state.open == Some(MenuRequest::Universal) {
                state.open = None;
                return MenuEffect::Close;
            }
            state.open = None;
            let Some(list) = search
                .universal()
                .filter(|l| l.entries.iter().any(|e| e.enabled()))
            else {
                return MenuEffect::Notice(UiNotice::new(
                    "universal",
                    "범용 목록이 없습니다. search_strings.toml에 id = \"universal\" 목록을 만드세요",
                    NoticeLevel::Error,
                ));
            };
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
            if editor_open && matches!(action.key, ActionKey::Omni | ActionKey::Universal) {
                return MenuEffect::None;
            }
            on_action(state, action, search)
        }
        HookEvent::Foreground(false) => {
            state.open = None;
            state.clear_omni();
            state.capture.clear();
            paste.clear();
            MenuEffect::None
        }
        HookEvent::ModeEnded(EndedMode::Wheel { epoch }) => {
            paste.end_wheel(epoch);
            MenuEffect::None
        }
        _ => MenuEffect::None,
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
    pub rows: Vec<PurchaseRow>,
    slot_generation: u64,
    area_generation: u64,
}

struct Pending {
    id: u64,
    view_generation: u64,
    snapshot: WheelSession,
    purchase: Option<Rc<Purchase>>,
}
#[derive(Default)]
pub struct PasteState {
    next_id: u64,
    view_generation: u64,
    pending: Option<Pending>,
    purchase_area: Option<u64>,
    pub wheel: Option<WheelSession>,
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

        assert!(paste.step_for_epoch(false, 1).is_none());
        assert_eq!(paste.wheel.as_ref().unwrap().cursor, cursor);
        assert_eq!(paste.pending_id(), None);
        assert_eq!(paste.step_for_epoch(false, 2).unwrap().unwrap().text, "b");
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
                id: UNIVERSAL_ID.into(),
                name: "범용".into(),
                entries: vec![Entry {
                    name: "검색".into(),
                    body: EntryBody::Strings(vec!["a".into()]),
                }],
            }],
        };
        let mut paste = PasteState::default();
        let direct = paste.pick(&search, UNIVERSAL_ID, 0).unwrap().unwrap();
        paste.end_wheel(1);
        assert_eq!(paste.pending_id(), Some(direct.id));

        let purchase = paste
            .pick_generated("상인".into(), vec!["b".into()])
            .unwrap()
            .unwrap();
        paste.pending.as_mut().unwrap().purchase = Some(Rc::new(Purchase {
            generation: purchase.id,
            slot_generation: 0,
            area_generation: 0,
            act: 1,
            rows: Vec::new(),
        }));
        paste.end_wheel(1);
        let pending = paste.pending.as_ref().unwrap();
        assert_eq!(pending.id, purchase.id);
        assert_eq!(pending.purchase.as_ref().unwrap().generation, purchase.id);
    }

    #[test]
    fn area_change_discards_the_purchase_wheel_and_its_pending_chunk() {
        use crate::slots::SlotBank;
        use exile_core::{
            guide::{guide_files_in, read_guide_files},
            log::LogEvent,
            settings::Settings,
        };

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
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
        assert!(paste.step_for_epoch(false, 1).is_some());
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
        assert!(paste.step_for_epoch(false, 1).is_none());
    }

    #[test]
    fn older_template_read_cannot_replace_newer_calibration_cache() {
        let update = |revision, text: &str| TemplateUpdate {
            revision,
            templates: cache_templates([("vendor".into(), vec![Err(text.into())])].into()),
            notices: vec![UiNotice::new("template", text, NoticeLevel::Error)],
        };
        let mut revision = TemplateRevision::default();
        let mut templates = TemplateCache::default();
        let old_read = update(1, "옛 캐시");
        let new_calibration = update(2, "새 보정");
        assert_eq!(
            revision.apply(new_calibration, &mut templates)[0].text,
            "새 보정"
        );
        assert!(revision.apply(old_read, &mut templates).is_empty());
        assert_eq!(templates.0["vendor"][0].as_ref().err().unwrap(), "새 보정");
    }
}
