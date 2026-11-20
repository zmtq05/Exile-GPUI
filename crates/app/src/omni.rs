//! 화면 감지·검색 메뉴와 최신 캡처/붙여넣기 세션을 GPUI 없이 판정한다.
use crate::{
    calibration_store::{LoadedTemplates, load_templates, save_template},
    capture_worker::{CaptureResult, DetectTarget},
    paste::{PasteOutcome, PasteRequest, PasteSelection, WheelSession},
    session::{NoticeLevel, Session, UiNotice},
    ui::regex_menu::{RegexMenuEvent, RegexMenuState},
};
use exile_core::{
    acquire::BuildPlan,
    datapack::{Names, is_hideout},
    detect::{CalibrationEntry, CaptureContext, Image},
    ids::AreaId,
    input::{Action, ActionKey, ActionPhase, OmniProfile},
    regex::RegexError,
    search_strings::{
        Cursor, DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, PASSIVE_TREE_ID, SearchStrings,
        TooLong, UNIVERSAL_ID,
    },
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    path::{Path, PathBuf},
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
}
#[derive(Default)]
pub struct MenuState {
    pub open: Option<MenuRequest>,
    pub regex: Option<RegexMenuState>,
    pub capture: CaptureState,
    notices: Vec<UiNotice>,
    next_regex_generation: u64,
}
pub enum MenuEffect {
    None,
    Open(MenuRequest),
    OpenRegex,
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

    pub fn open_regex(&mut self, session: &Session) -> Result<(), RegexError> {
        self.next_regex_generation += 1;
        let empty = BuildPlan::default();
        self.regex = Some(RegexMenuState::for_plan(
            session.displayed_act(),
            session.active_plan().unwrap_or(&empty),
            session.pack(),
            self.next_regex_generation,
        )?);
        Ok(())
    }

    pub fn on_regex_event(
        &mut self,
        event: RegexMenuEvent,
        paste: &mut PasteState,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        match event {
            RegexMenuEvent::Close => {
                self.regex = None;
                None
            }
            RegexMenuEvent::Paste { generation } => {
                let menu = self.regex.as_ref()?;
                if menu.generation != generation || menu.patterns.is_empty() {
                    return None;
                }
                let menu = self.regex.take().expect("선택한 정규식 메뉴");
                paste.pick_generated(format!("{}막 상인 정규식", menu.act), menu.patterns)
            }
        }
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
        self.regex = None;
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
            state.regex = None;
            MenuEffect::OpenRegex
        }
        (ActionKey::Omni, ActionPhase::Press | ActionPhase::Short) => {
            state.regex = None;
            state.capture.clear();
            if state.open.take().is_some() {
                return MenuEffect::Close;
            }
            let current = match context() {
                Ok(context) => context,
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
                invalid_notice(state, invalid);
                return capture_result(state, CaptureResult::NoMatch, search);
            }
            MenuEffect::Detect { targets, invalid }
        }
        (ActionKey::Universal, ActionPhase::Press) => {
            state.regex = None;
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
            state.invalidate(paste);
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
    MenuEffect::Open(request)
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
    if request_context != current {
        let invalid = search
            .detect_lists()
            .filter(|list| list.id != PASSIVE_TREE_ID)
            .filter(|list| {
                templates.get_for(&list.id, &request_context).is_some()
                    && templates.get_for(&list.id, &current).is_none()
            })
            .map(|list| list.name.clone())
            .collect();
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
            state.notices.push(UiNotice::new(
                "detect-failed",
                "감지 실패",
                NoticeLevel::Error,
            ));
            open(state, MenuRequest::All)
        }
        CaptureResult::Error(error) => MenuEffect::Notice(UiNotice::new(
            "capture-error",
            format!("화면 캡처 실패: {error}"),
            NoticeLevel::Error,
        )),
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

struct Pending {
    id: u64,
    view_generation: u64,
    snapshot: WheelSession,
}
#[derive(Default)]
pub struct PasteState {
    next_id: u64,
    view_generation: u64,
    pending: Option<Pending>,
    pub wheel: Option<WheelSession>,
}
impl PasteState {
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
        self.next_id += 1;
        let id = self.next_id;
        let label = snapshot.selection.label.clone();
        self.pending = Some(Pending {
            id,
            view_generation: self.view_generation,
            snapshot,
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
        let id = match &outcome {
            PasteOutcome::Done { id, .. }
            | PasteOutcome::ModifiersHeld { id }
            | PasteOutcome::Cancelled { id }
            | PasteOutcome::Failed { id, .. } => *id,
        };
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
