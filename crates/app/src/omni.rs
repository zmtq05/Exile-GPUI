//! 화면 감지·검색 메뉴와 최신 캡처/붙여넣기 세션을 GPUI 없이 판정한다.
use crate::{
    calibration_store::{LoadedTemplates, load_templates, save_template},
    capture_worker::{CaptureResult, DetectTarget},
    paste::{PasteOutcome, PasteRequest, PasteSelection, WheelSession},
    session::{NoticeLevel, Session, UiNotice},
};
use exile_core::{
    datapack::{Names, is_hideout},
    detect::{CalibrationEntry, CaptureContext, Image},
    geometry::{PhysicalPoint, PhysicalRect},
    ids::{AreaId, GemId},
    input::{Action, ActionKey, ActionPhase, OmniProfile},
    regex::vendor_regex,
    search_strings::{
        Cursor, DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, PASSIVE_TREE_ID, SearchStrings,
        TooLong, UNIVERSAL_ID,
    },
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

/// 표시 중인 가이드 단계가 아니라 마지막 지역 진입 로그의 ID를 사용한다.
pub fn omni_profile(area: Option<&AreaId>, names: &Names) -> OmniProfile {
    if area.is_some_and(|area| {
        area.as_str() == "1_3_17_1"
            || is_hideout(area)
            || names.areas.get(area).is_some_and(|entry| entry.is_town)
    }) {
        OmniProfile::ShortLong
    } else {
        OmniProfile::Immediate
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRequest {
    Universal,
    All,
    Detected(String),
    /// 전체 목록의 `화면 보정`을 누른 뒤 같은 자리에 보이는 보정 대상 목록.
    CalibrationTargets,
}

/// 마지막 감지의 결과. 디버그 패널이 읽는다. 오류 문구는 경로 등을 담을 수 있어 담지 않는다.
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
    pub open: Option<MenuRequest>,
    pub capture: CaptureState,
    pub exit: CursorExit,
    /// 감지 때 마지막으로 구한 캡처 맥락.
    pub last_context: Option<CaptureContext>,
    outcome: Option<DetectOutcome>,
    notices: Vec<UiNotice>,
}

/// 창 전체 물리 사각형으로 커서 이탈을 판정한다. 목록은 커서 옆에 열리므로 한 번 들어온 뒤에야 나감이 의미가 있다.
/// 요소 `on_hover(false)`는 창 밖으로 나가도 오지 않을 수 있어 쓰지 않는다(gpui-guide §4.5).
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
        let (x, y) = (i64::from(cursor.x), i64::from(cursor.y));
        let inside = (i64::from(window.x)..i64::from(window.x) + i64::from(window.width))
            .contains(&x)
            && (i64::from(window.y)..i64::from(window.y) + i64::from(window.height)).contains(&y);
        if inside {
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
    Close,
    PasteNow {
        list_id: String,
        entry_index: usize,
    },
    Notice(UiNotice),
    Detect {
        targets: Vec<DetectTarget>,
        invalid: Vec<String>,
    },
}

/// 한 보정 대상이 현재 맥락에서 쓸 수 있는지와, 쓸 수 없다면 그 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationNeed {
    Ready,
    /// 저장된 보정이 하나도 없다.
    NotCalibrated,
    /// 보정은 있으나 해상도·HDR·배율·캡처 방식이 현재와 다르거나 영역이 맞지 않는다.
    ContextMismatch,
    /// 보정은 기록돼 있으나 PNG를 읽을 수 없다.
    FileMissing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalibrationTarget {
    pub id: String,
    pub name: String,
}

/// 검색 문자열 파일의 감지 목록에 Phase 5 트리 도식용 `패시브 트리`를 더한 보정 대상 목록.
pub fn calibration_targets(search: &SearchStrings) -> Vec<CalibrationTarget> {
    search
        .detect_lists()
        .map(|list| CalibrationTarget {
            id: list.id.clone(),
            name: list.name.clone(),
        })
        .chain(std::iter::once(CalibrationTarget {
            id: PASSIVE_TREE_ID.into(),
            name: "패시브 트리".into(),
        }))
        .collect()
}

#[derive(Clone)]
pub struct CachedTemplate {
    pub entry: CalibrationEntry,
    pub image: Arc<Image>,
}
#[derive(Default)]
pub struct TemplateCache(BTreeMap<String, Vec<Result<CachedTemplate, String>>>);

impl TemplateCache {
    /// 현재 맥락의 PNG를 읽을 수 있고 영역이 유효할 때만 반환한다.
    pub fn get_for(&self, id: &str, context: &CaptureContext) -> Option<&CachedTemplate> {
        self.0
            .get(id)?
            .iter()
            .filter_map(|template| template.as_ref().ok())
            .find(|template| template.entry.is_valid(context))
    }

    fn has_entries(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|entries| !entries.is_empty())
    }

    pub(crate) fn needs_calibration(&self, id: &str, context: Option<&CaptureContext>) -> bool {
        match context {
            Some(context) => self.calibration_need(id, context) != CalibrationNeed::Ready,
            None => !self
                .0
                .get(id)
                .is_some_and(|entries| entries.iter().any(Result::is_ok)),
        }
    }

    /// 보정 대상 목록의 `필요` 표시를 위한 판정. 표시는 하나지만 원인은 따로 구분한다.
    pub fn calibration_need(&self, id: &str, context: &CaptureContext) -> CalibrationNeed {
        let entries = match self.0.get(id) {
            Some(entries) if !entries.is_empty() => entries,
            _ => return CalibrationNeed::NotCalibrated,
        };
        if self.get_for(id, context).is_some() {
            CalibrationNeed::Ready
        } else if entries.iter().any(Result::is_ok) {
            CalibrationNeed::ContextMismatch
        } else {
            CalibrationNeed::FileMissing
        }
    }
}

pub fn cache_templates(templates: LoadedTemplates) -> TemplateCache {
    TemplateCache(
        templates
            .into_iter()
            .map(|(id, templates)| {
                let cached = templates
                    .into_iter()
                    .map(|template| {
                        template.map(|template| CachedTemplate {
                            entry: template.entry,
                            image: Arc::new(template.image),
                        })
                    })
                    .collect();
                (id, cached)
            })
            .collect(),
    )
}

pub(crate) struct TemplateUpdate {
    revision: u64,
    templates: TemplateCache,
    notices: Vec<UiNotice>,
}

/// JSON과 PNG의 읽기·교체·삭제를 한 잠금 안에서 끝낸다.
pub(crate) struct TemplateStore {
    state_dir: PathBuf,
    revision: Mutex<u64>,
}

impl TemplateStore {
    pub(crate) fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            revision: Mutex::new(0),
        }
    }

    /// 호출자는 백그라운드 작업에서 실행한다.
    pub(crate) fn reload_templates(&self) -> TemplateUpdate {
        let mut revision = self.revision.lock().expect("보정 저장소 잠금");
        self.read_locked(&mut revision)
    }

    /// 저장과 그 직후 재읽기는 다른 읽기 요청이 끼어들 수 없는 한 작업이다.
    pub(crate) fn save(
        &self,
        entry: CalibrationEntry,
        image: &Image,
    ) -> Result<TemplateUpdate, String> {
        let mut revision = self.revision.lock().expect("보정 저장소 잠금");
        save_template(&self.state_dir, entry, image)?;
        Ok(self.read_locked(&mut revision))
    }

    fn read_locked(&self, revision: &mut u64) -> TemplateUpdate {
        *revision += 1;
        let (templates, notices) = load_templates(&self.state_dir);
        TemplateUpdate {
            revision: *revision,
            templates: cache_templates(templates),
            notices,
        }
    }
}

/// 직렬 I/O 완료 결과도 서로 다른 전경 큐를 거치면 순서가 바뀔 수 있다.
#[derive(Default)]
pub(crate) struct TemplateRevision(u64);

impl TemplateRevision {
    pub(crate) fn apply(
        &mut self,
        update: TemplateUpdate,
        templates: &mut TemplateCache,
    ) -> Vec<UiNotice> {
        if update.revision <= self.0 {
            return Vec::new();
        }
        self.0 = update.revision;
        *templates = update.templates;
        update.notices
    }
}

impl MenuState {
    pub fn take_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.notices)
    }

    /// 아직 시각을 붙이지 않은 최신 감지 결과. 반영하는 쪽이 시각을 붙여 한 번만 가져간다.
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
        self.next_id += 1;
        self.pending = Some((self.next_id, kind, generation));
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

/// 전경 상실 전의 입력이 복귀 뒤 새 붙여넣기로 되살아나지 않게 구별한다.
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

pub fn on_action(
    state: &mut MenuState,
    action: Action,
    search: &SearchStrings,
    context: impl FnOnce() -> Result<CaptureContext, String>,
    templates: &TemplateCache,
) -> MenuEffect {
    match (action.key, action.phase) {
        (ActionKey::Omni, ActionPhase::Long) => {
            state.capture.clear();
            state.open = None;
            MenuEffect::Purchase
        }
        (ActionKey::Omni, ActionPhase::Press | ActionPhase::Short) => {
            state.capture.clear();
            if state.open.take().is_some() {
                return MenuEffect::Close;
            }
            let current = match context() {
                Ok(context) => {
                    state.last_context = Some(context.clone());
                    context
                }
                Err(_) => return hdr_unknown(state),
            };
            let mut targets = Vec::new();
            let mut invalid = Vec::new();
            for list in search
                .detect_lists()
                .filter(|list| list.id != PASSIVE_TREE_ID)
            {
                if let Some(template) = templates.get_for(&list.id, &current) {
                    targets.push(DetectTarget {
                        list_id: list.id.clone(),
                        rect: template.entry.rect.clone().into(),
                        template: Arc::clone(&template.image),
                    });
                } else if templates.has_entries(&list.id) {
                    invalid.push(list.name.clone());
                }
            }
            if targets.is_empty() {
                invalid_notice(state, invalid.clone());
                let effect = capture_result(state, CaptureResult::NoMatch, search);
                if !invalid.is_empty() {
                    state.outcome = Some(DetectOutcome::NeedsCalibration(invalid));
                }
                return effect;
            }
            MenuEffect::Detect { targets, invalid }
        }
        (ActionKey::Universal, ActionPhase::Press) => {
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
    event: exile_platform::hook::HookEvent,
    search: &SearchStrings,
    context: impl FnOnce() -> Result<CaptureContext, String>,
    templates: &TemplateCache,
    editor_open: bool,
) -> MenuEffect {
    match event {
        exile_platform::hook::HookEvent::Action(action) => {
            if editor_open && matches!(action.key, ActionKey::Omni | ActionKey::Universal) {
                return MenuEffect::None;
            }
            on_action(state, action, search, context, templates)
        }
        exile_platform::hook::HookEvent::Foreground(false) => {
            state.open = None;
            state.capture.clear();
            paste.clear();
            MenuEffect::None
        }
        exile_platform::hook::HookEvent::ModeEnded(exile_core::input::Mode::Wheel) => {
            paste.clear();
            MenuEffect::None
        }
        _ => MenuEffect::None,
    }
}

pub fn invalid_notice(state: &mut MenuState, names: Vec<String>) {
    if !names.is_empty() {
        state.notices.push(UiNotice::new(
            "calibration-invalid",
            format!("다시 보정 필요: {}", names.join(", ")),
            NoticeLevel::Error,
        ));
    }
}

fn open(state: &mut MenuState, request: MenuRequest) -> MenuEffect {
    state.open = Some(request.clone());
    state.exit.reset();
    MenuEffect::Open(request)
}

/// 전체 목록의 `화면 보정` 줄(또는 트레이 보정)이 같은 선택 경로로 대상 목록을 연다.
pub fn open_calibration_targets(state: &mut MenuState) -> MenuEffect {
    state.capture.clear();
    open(state, MenuRequest::CalibrationTargets)
}

/// 현재 맥락을 확인한 뒤에만 기다리던 감지 결과를 메뉴나 붙여넣기로 바꾼다.
pub fn complete_capture(
    state: &mut MenuState,
    request: CaptureKind,
    result: CaptureResult,
    current: Result<CaptureContext, String>,
    search: &SearchStrings,
    templates: &TemplateCache,
) -> MenuEffect {
    let CaptureKind::Detect(request_context) = request else {
        return MenuEffect::None;
    };
    if matches!(&result, CaptureResult::Error(_)) {
        return capture_result(state, result, search);
    }
    let current = match current {
        Ok(current) => current,
        Err(_) => return hdr_unknown(state),
    };
    state.last_context = Some(current.clone());
    if request_context != current {
        // 맥락이 바뀐 뒤에 도착한 결과는 감지 결과로 남기지 않는다.
        let invalid: Vec<String> = search
            .detect_lists()
            .filter(|list| list.id != PASSIVE_TREE_ID)
            .filter(|list| {
                templates.get_for(&list.id, &request_context).is_some()
                    && templates.get_for(&list.id, &current).is_none()
            })
            .map(|list| list.name.clone())
            .collect();
        if !invalid.is_empty() {
            state.outcome = Some(DetectOutcome::NeedsCalibration(invalid.clone()));
        }
        invalid_notice(state, invalid);
        return MenuEffect::None;
    }
    capture_result(state, result, search)
}

fn hdr_unknown(state: &mut MenuState) -> MenuEffect {
    state.notices.push(UiNotice::new(
        "hdr",
        "HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다",
        NoticeLevel::Error,
    ));
    state.outcome = Some(DetectOutcome::CaptureError);
    open(state, MenuRequest::All)
}
pub fn capture_result(
    state: &mut MenuState,
    result: CaptureResult,
    search: &SearchStrings,
) -> MenuEffect {
    match result {
        CaptureResult::Detected { list_id } => {
            let Some(list) = search.lists.iter().find(|list| list.id == list_id) else {
                return MenuEffect::None;
            };
            state.outcome = Some(DetectOutcome::List(list.name.clone()));
            let mut usable = list
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.enabled());
            let Some((entry_index, _)) = usable.next() else {
                return MenuEffect::Notice(UiNotice::new(
                    "search-empty",
                    format!("{}에 항목이 없습니다", list.name),
                    NoticeLevel::Info,
                ));
            };
            if usable.next().is_none() {
                return MenuEffect::PasteNow {
                    list_id,
                    entry_index,
                };
            }
            open(state, MenuRequest::Detected(list_id))
        }
        CaptureResult::NoMatch => {
            state.outcome = Some(DetectOutcome::NotFound);
            state.notices.push(UiNotice::new(
                "detect-failed",
                "감지 실패",
                NoticeLevel::Error,
            ));
            open(state, MenuRequest::All)
        }
        CaptureResult::Error(error) => {
            state.outcome = Some(DetectOutcome::CaptureError);
            MenuEffect::Notice(UiNotice::new(
                "capture-error",
                format!("화면 캡처 실패: {error}"),
                NoticeLevel::Error,
            ))
        }
        CaptureResult::FullClient(_) => MenuEffect::None,
    }
}

pub fn load_search_strings(path: &Path) -> (SearchStrings, Option<UiNotice>) {
    let parsed = (|| {
        if !path.exists() {
            std::fs::write(path, DEFAULT_SEARCH_STRINGS_TOML)
                .map_err(|e| format!("{}:1: {e}", path.display()))?;
            log::info!("search_strings: 기본 파일 생성");
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("{}:1: {e}", path.display()))?;
        SearchStrings::parse(path, &text)
            .map_err(|d| format!("{}:{}: {}", d.file.display(), d.line, d.message))
    })();
    match parsed {
        Ok(search) => (search, None),
        Err(error) => {
            // 진단에는 사용자 원문을 싣지 않는다.
            log::warn!("search_strings: 읽기 또는 검사 실패, 원본 보존, 기본값과 알림 사용");
            (
                SearchStrings::parse(path, DEFAULT_SEARCH_STRINGS_TOML).expect("내장 검색 목록"),
                Some(UiNotice::new(
                    "search_strings",
                    format!("{error}\n내장 기본값을 씁니다"),
                    NoticeLevel::Error,
                )),
            )
        }
    }
}

/// 외부 편집 결과만 읽는다. 실패해도 파일을 만들거나 고치지 않는다.
pub fn reload_search_strings(path: &Path) -> Result<SearchStrings, UiNotice> {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    std::fs::read_to_string(path)
        .map_err(|error| format!("{name}:1: {error}"))
        .and_then(|text| {
            SearchStrings::parse(path, &text)
                .map_err(|d| format!("{name}:{}: {}", d.line, d.message))
        })
        .map_err(|error| {
            UiNotice::new(
                "search-reload",
                format!("검색 문자열을 다시 읽지 못해 이전 내용을 유지합니다\n{error}"),
                NoticeLevel::Error,
            )
        })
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

impl Purchase {
    fn current(&self, session: &Session) -> bool {
        self.slot_generation == session.view_generation()
            && self.area_generation == session.area_generation()
    }
}

/// Proof of a non-activating show that completed while the game was in front.
pub struct ShownPurchase(u64);

impl ShownPurchase {
    pub fn present(
        generation: u64,
        foreground: impl Fn() -> bool,
        mut set_visible: impl FnMut(bool),
    ) -> Option<Self> {
        if !foreground() {
            return None;
        }
        set_visible(true);
        if foreground() {
            Some(Self(generation))
        } else {
            set_visible(false);
            None
        }
    }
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
    pub wheel: Option<WheelSession>,
    pub popup: Option<Rc<Purchase>>,
    shown_purchase: Option<u64>,
}
impl PasteState {
    pub fn purchase(&mut self, session: &Session) -> Result<PasteRequest, UiNotice> {
        self.clear();
        self.view_generation = session.view_generation();
        let act = session.displayed_act();
        let empty = || {
            UiNotice::new(
                "vendor-empty",
                "이 막에서 살 젬이 없습니다",
                NoticeLevel::Info,
            )
        };
        let plan = session.active_plan().ok_or_else(empty)?;
        let targets = plan.vendor_targets(act);
        let patterns = vendor_regex(&targets, session.pack())
            .map_err(|e| UiNotice::new("vendor-regex", e.to_string(), NoticeLevel::Error))?;
        let request = self
            .pick_generated(format!("{act}막 상인 정규식"), patterns)
            .ok_or_else(empty)??;
        let mut rows: Vec<_> = targets
            .into_iter()
            .map(|gem| PurchaseRow {
                original_act: plan.gems[&gem]
                    .selected
                    .as_ref()
                    .expect("vendor target")
                    .act,
                gem,
            })
            .collect();
        rows.sort_unstable_by(|a, b| {
            (a.original_act != act, &a.gem).cmp(&(b.original_act != act, &b.gem))
        });
        self.pending.as_mut().expect("generated request").purchase = Some(Rc::new(Purchase {
            generation: request.id,
            slot_generation: session.view_generation(),
            area_generation: session.area_generation(),
            act,
            rows,
        }));
        Ok(request)
    }

    pub(crate) fn ready_purchase(
        &self,
        outcome: &PasteOutcome,
        session: &Session,
        foreground: bool,
    ) -> Option<&Rc<Purchase>> {
        let pending = self.pending.as_ref()?;
        let purchase = pending.purchase.as_ref()?;
        (foreground
            && matches!(outcome, PasteOutcome::Done{id,..} if *id == pending.id)
            && purchase.current(session))
        .then_some(purchase)
    }

    pub fn complete(
        &mut self,
        outcome: PasteOutcome,
        session: &Session,
        foreground: bool,
    ) -> Option<UiNotice> {
        if self.pending_id() != Some(outcome.id()) {
            return None;
        }
        if !foreground
            || self.view_generation != session.view_generation()
            || self
                .pending
                .as_ref()?
                .purchase
                .as_ref()
                .is_some_and(|p| !p.current(session))
        {
            self.clear();
            return None;
        }
        let purchase = self.ready_purchase(&outcome, session, foreground).cloned();
        let wheel_notice = self.outcome(outcome);
        if let Some(purchase) = purchase {
            self.popup = Some(purchase);
        }
        wheel_notice
    }

    /// Native presentation, not successful paste or hidden window creation, confirms a purchase.
    pub fn popup_shown(
        &mut self,
        session: &mut Session,
        ShownPurchase(generation): ShownPurchase,
    ) -> Result<bool, UiNotice> {
        let Some(purchase) = self
            .popup
            .as_ref()
            .filter(|p| p.generation == generation && p.current(session))
        else {
            return Ok(false);
        };
        if self.shown_purchase == Some(generation) {
            return Ok(false);
        }
        if purchase.act > 1 {
            session.acquire_purchases(purchase.rows.iter().map(|row| &row.gem))?;
        }
        self.shown_purchase = Some(generation);
        Ok(purchase.act > 1)
    }

    pub fn toggle(
        &self,
        session: &mut Session,
        generation: u64,
        index: usize,
    ) -> Result<bool, UiNotice> {
        let Some(row) = self
            .popup
            .as_ref()
            .filter(|p| {
                self.shown_purchase == Some(generation)
                    && p.generation == generation
                    && p.current(session)
            })
            .and_then(|p| p.rows.get(index))
        else {
            return Ok(false);
        };
        session.toggle_purchase(&row.gem)?;
        Ok(true)
    }

    pub fn sync_popup(&mut self, session: &Session) {
        if self.popup.as_ref().is_some_and(|p| !p.current(session)) {
            self.popup = None;
        }
    }

    pub fn pending_id(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.id)
    }
    pub fn clear(&mut self) {
        self.pending = None;
        self.wheel = None;
    }
    pub fn pick(
        &mut self,
        search: &SearchStrings,
        list_id: &str,
        entry_index: usize,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        let list = search.lists.iter().find(|list| list.id == list_id)?;
        let entry = list.entries.get(entry_index)?;
        if !entry.enabled() {
            return None;
        }
        let label = format!("{}/{}", list.name, entry.name);
        let cursor = entry.first();
        let text = match Self::validate_text(entry.render(cursor), &label) {
            Ok(text) => text,
            Err(notice) => return Some(Err(notice)),
        };
        Some(Ok(self.pick_snapshot(
            PasteSelection {
                label,
                entry: entry.clone(),
            },
            cursor,
            text,
        )))
    }
    pub fn pick_generated(
        &mut self,
        label: String,
        strings: Vec<String>,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        if strings.is_empty() {
            return None;
        }
        let entry = Entry {
            name: label.clone(),
            body: EntryBody::Strings(strings),
        };
        if !entry.enabled() {
            return None;
        }
        let cursor = entry.first();
        let text = match Self::validate_text(entry.render(cursor), &label) {
            Ok(text) => text,
            Err(notice) => return Some(Err(notice)),
        };
        Some(Ok(self.pick_snapshot(
            PasteSelection { label, entry },
            cursor,
            text,
        )))
    }

    fn validate_text(text: Result<String, TooLong>, label: &str) -> Result<String, UiNotice> {
        text.map_err(|error| {
            UiNotice::new(
                "paste",
                format!("{label}: 250자를 넘습니다({}자)", error.chars),
                NoticeLevel::Error,
            )
        })
    }

    fn pick_snapshot(
        &mut self,
        selection: PasteSelection,
        cursor: Cursor,
        text: String,
    ) -> PasteRequest {
        self.wheel = None;
        self.request(
            WheelSession {
                selection: Arc::new(selection),
                cursor,
            },
            text,
        )
    }

    fn request(&mut self, snapshot: WheelSession, text: String) -> PasteRequest {
        self.popup = None;
        // The hook publishes this generation alongside the row count in one 64-bit word.
        self.next_id = (self.next_id + 1) & (u64::MAX >> 4);
        let id = self.next_id;
        let label = snapshot.selection.label.clone();
        self.pending = Some(Pending {
            id,
            view_generation: self.view_generation,
            snapshot,
            purchase: None,
        });
        PasteRequest { id, text, label }
    }

    pub fn step(&mut self, up: bool) -> Option<Result<PasteRequest, UiNotice>> {
        let wheel = self.wheel.as_mut()?;
        let text = match Self::validate_text(wheel.step(up)?, &wheel.selection.label) {
            Ok(text) => text,
            Err(notice) => return Some(Err(notice)),
        };
        let snapshot = wheel.clone();
        Some(Ok(self.request(snapshot, text)))
    }
    pub fn outcome(&mut self, outcome: PasteOutcome) -> Option<UiNotice> {
        let id = outcome.id();
        let pending = self.pending.as_ref()?;
        if pending.id != id || pending.view_generation != self.view_generation {
            return None;
        }
        let pending = self.pending.take().expect("최신 요청");
        match outcome {
            PasteOutcome::Done { .. } => {
                let snapshot = pending.snapshot;
                let entry = &snapshot.selection.entry;
                if !entry.scrollable() {
                    return None;
                }
                let text = format!("{} {}", entry.name, entry.position_label(snapshot.cursor));
                if self.wheel.is_none() {
                    self.wheel = Some(snapshot);
                }
                Some(UiNotice::new("wheel", text, NoticeLevel::Info))
            }
            PasteOutcome::ModifiersHeld { .. } => Some(UiNotice::new(
                "paste",
                "수정키가 눌려 있어 붙여넣지 않았습니다",
                NoticeLevel::Error,
            )),
            PasteOutcome::Failed { error, .. } => Some(UiNotice::new(
                "paste",
                format!("붙여넣기 실패: {error}"),
                NoticeLevel::Error,
            )),
            PasteOutcome::Cancelled { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
