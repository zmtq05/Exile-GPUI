use crate::{
    calibration_store::{LoadedTemplates, load_templates, save_template},
    capture_worker::{CaptureResult, DetectTarget},
    paste::{PasteOutcome, PasteRequest, PasteSelection, WheelSession},
    session::{NoticeLevel, Session, UiNotice},
};
use exile_core::{
    datapack::{DataPack, GemKind, Names, is_hideout},
    detect::{CalibrationEntry, CaptureContext, Image},
    game::Game,
    gem_links::{LinkGroup, LinkTarget, LinksError, links_for},
    geometry::{PhysicalPoint, PhysicalRect},
    ids::{AreaId, GemId},
    input::{Action, ActionKey, ActionPhase, OmniProfile, elapsed_ticks},
    item_menu::{self, ItemMenu},
    item_text::{GemItem, ItemText, NotParsed},
    pob::Pob,
    regex::vendor_regex,
    search_strings::{
        Cursor, DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, PASSIVE_TREE_ID, SearchStrings,
        TooLong, UNIVERSAL_ID,
    },
};
use exile_platform::hook::{EndedMode, HookEvent};
use std::{
    cell::Cell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

/// 표시 중인 가이드 단계가 아니라 마지막 지역 진입 로그의 ID를 사용한다.
pub fn omni_profile(game: Game, area: Option<&AreaId>, names: &Names) -> OmniProfile {
    if game == Game::Poe1
        && area.is_some_and(|area| {
            area.as_str() == "1_3_17_1"
                || is_hideout(area)
                || names.areas.get(area).is_some_and(|entry| entry.is_town)
        })
    {
        OmniProfile::ShortLong
    } else {
        OmniProfile::Immediate
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Down,
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    Search,
    GuideSelect,
}

struct OmniJoin {
    id: u64,
    generation: u64,
    profile: OmniProfile,
    copy: Option<Option<String>>,
    capture: Option<CaptureResult>,
    hold: Hold,
}

enum Decision<C> {
    Wait,
    WaitForGemHold,
    Gem(LinkTarget),
    GemCut(GemKind),
    ItemMenu(ItemMenu),
    None,
    Tree,
    Purchase,
    Search(C),
    GuideSelect,
}

fn decide_by<'p, C>(
    game: Game,
    join: &OmniJoin,
    parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
    fallback: Fallback,
    search_result: impl FnOnce(&CaptureResult) -> C,
) -> Decision<C> {
    let Some(copy) = &join.copy else {
        return Decision::Wait;
    };
    if let Some(clip) = copy.as_deref() {
        match parse(clip) {
            Ok((item, pack)) => {
                if let Some(gem) = item.gem.as_ref() {
                    match join.hold {
                        Hold::Down => return Decision::WaitForGemHold,
                        Hold::Long => {
                            return match gem {
                                GemItem::Cut(Some(gem)) => {
                                    Decision::Gem(LinkTarget::Cut(gem.clone()))
                                }
                                GemItem::Cut(None) => Decision::None,
                                GemItem::Uncut(kind) => Decision::Gem(LinkTarget::Uncut(*kind)),
                            };
                        }
                        Hold::Short if let GemItem::Uncut(kind) = gem => {
                            return Decision::GemCut(*kind);
                        }
                        Hold::Short => {}
                    }
                }
                if game == Game::Poe2 {
                    return Decision::None;
                }
                let menu = item_menu::build(&item, clip, pack);
                return if menu.entries.is_empty() {
                    Decision::None
                } else {
                    Decision::ItemMenu(menu)
                };
            }
            Err(NotParsed::Unresolved) => return Decision::None,
            Err(NotParsed::NotItem) => {}
        }
    }
    decide_screen(game, join, fallback, search_result)
}

fn decide_screen<C>(
    game: Game,
    join: &OmniJoin,
    fallback: Fallback,
    search_result: impl FnOnce(&CaptureResult) -> C,
) -> Decision<C> {
    let Some(capture) = &join.capture else {
        return Decision::Wait;
    };
    if matches!(capture, CaptureResult::Detected { list_id } if list_id == PASSIVE_TREE_ID) {
        return if game == Game::Poe1 {
            Decision::Tree
        } else {
            Decision::None
        };
    }
    if game == Game::Poe1 && join.profile == OmniProfile::ShortLong {
        match join.hold {
            Hold::Down => return Decision::Wait,
            Hold::Long => return Decision::Purchase,
            Hold::Short => {}
        }
    }
    match (fallback, capture) {
        (_, CaptureResult::FullClient(_)) => unreachable!("omni 감지에 보정 이미지가 들어왔습니다"),
        (Fallback::Search, _) => Decision::Search(search_result(capture)),
        (Fallback::GuideSelect, _) => Decision::GuideSelect,
    }
}

fn hold_after(pressed_at: u32, now: u32, released: bool, long_ms: u32) -> Hold {
    if elapsed_ticks(pressed_at, now) >= long_ms {
        Hold::Long
    } else if released {
        Hold::Short
    } else {
        Hold::Down
    }
}

pub(crate) fn gem_link_groups(
    pob: Option<&Pob>,
    selection: &[bool],
    target: &LinkTarget,
    pack: &DataPack,
) -> Result<Vec<LinkGroup>, UiNotice> {
    let notice = |text: &str| UiNotice::new("gem-links", text, NoticeLevel::Info);
    let pob = pob.ok_or_else(|| notice("PoB가 없습니다"))?;
    match links_for(pob, selection, target, pack) {
        Ok(groups) if groups.is_empty() => Err(match target {
            LinkTarget::Cut(gem) => UiNotice::new(
                "gem-links",
                format!("PoB 링크에 없는 젬입니다: {}", pack.names.gems[gem].ko),
                NoticeLevel::Info,
            ),
            LinkTarget::Uncut(_) => notice("선택한 스킬 세트에 이 종류의 젬 링크가 없습니다"),
        }),
        Ok(groups) => Ok(groups),
        Err(LinksError::SelectionMismatch { .. }) => {
            Err(notice("스킬 세트 선택이 PoB와 맞지 않습니다"))
        }
        Err(LinksError::NoneSelected) => Err(notice("선택한 스킬 세트가 없습니다")),
    }
}

struct OmniPress {
    join: OmniJoin,
    pressed_at: u32,
    cursor: Option<PhysicalPoint>,
    fallback: Fallback,
    timer_armed: bool,
    screen: ScreenState,
    invalid: Vec<String>,
}

enum ScreenState {
    Normal,
    Captured(CaptureContext),
    NoTargets,
    HdrUnknown,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationNeed {
    Ready,
    NotCalibrated,
    ContextMismatch,
    FileMissing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalibrationTarget {
    pub id: String,
    pub name: String,
}

pub fn calibration_targets(search: &SearchStrings, game: Game) -> Vec<CalibrationTarget> {
    search
        .detect_lists()
        .map(|list| CalibrationTarget {
            id: list.id.clone(),
            name: list.name.clone(),
        })
        .chain((game == Game::Poe1).then(|| CalibrationTarget {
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

    pub(crate) fn reload_templates(&self) -> TemplateUpdate {
        let mut revision = self.revision.lock().expect("보정 저장소 잠금");
        self.read_locked(&mut revision)
    }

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
    pub fn new(game: Game) -> Self {
        Self {
            game,
            ..Self::default()
        }
    }

    pub(crate) fn close_menu_for_omni(&mut self) -> bool {
        self.clear_omni();
        self.open.take().is_some()
    }

    /// 복사와 감지가 번호를 공유한다. 캡처 없이도 번호는 재사용하지 않는다.
    pub fn begin_omni(
        &mut self,
        generation: u64,
        profile: OmniProfile,
        pressed_at: u32,
        fallback: Fallback,
        cursor: Option<PhysicalPoint>,
    ) -> u64 {
        self.capture.clear();
        let id = self.capture.reserve_id();
        self.omni = Some(OmniPress {
            join: OmniJoin {
                id,
                generation,
                profile,
                copy: None,
                capture: None,
                hold: Hold::Down,
            },
            pressed_at,
            cursor,
            fallback,
            timer_armed: false,
            screen: ScreenState::Normal,
            invalid: Vec::new(),
        });
        id
    }

    pub fn prepare_detection(
        &mut self,
        current: Result<CaptureContext, String>,
        search: &SearchStrings,
        templates: &TemplateCache,
    ) -> Option<Vec<DetectTarget>> {
        let press = self.omni.as_mut().expect("omni 누름");
        let Ok(current) = current else {
            press.screen = ScreenState::HdrUnknown;
            press.join.capture = Some(CaptureResult::NoMatch);
            return None;
        };
        self.last_context = Some(current.clone());
        let mut targets = Vec::new();
        for (id, name) in detection_lists(self.game, search) {
            if let Some(template) = templates.get_for(id, &current) {
                targets.push(DetectTarget {
                    list_id: id.to_owned(),
                    rect: template.entry.rect.clone().into(),
                    template: Arc::clone(&template.image),
                });
            } else if templates.has_entries(id) {
                press.invalid.push(name.to_owned());
            }
        }
        if targets.is_empty() {
            press.screen = ScreenState::NoTargets;
            press.join.capture = Some(CaptureResult::NoMatch);
            None
        } else {
            self.capture.pending = Some((
                press.join.id,
                CaptureKind::Detect(current),
                press.join.generation,
            ));
            Some(targets)
        }
    }

    pub fn omni_copy(&mut self, id: u64, generation: u64, text: Option<String>) -> bool {
        let Some(join) = self.waiting_copy(id, generation) else {
            return false;
        };
        join.copy = Some(text);
        true
    }

    pub fn omni_copy_outcome(&mut self, outcome: PasteOutcome, generation: u64) -> bool {
        let (id, error) = match outcome {
            PasteOutcome::Copied { id, text } => return self.omni_copy(id, generation, text),
            PasteOutcome::CopyFailed { id, error } => (id, Some(error)),
            PasteOutcome::CopyCancelled { id } => (id, None),
            _ => return false,
        };
        if self.waiting_copy(id, generation).is_none() {
            return false;
        }
        self.clear_omni();
        if let Some(error) = error {
            self.notices
                .push(UiNotice::new("paste", error, NoticeLevel::Error));
        }
        true
    }

    fn waiting_copy(&mut self, id: u64, generation: u64) -> Option<&mut OmniJoin> {
        self.omni
            .as_mut()
            .map(|press| &mut press.join)
            .filter(|join| join.id == id && join.generation == generation && join.copy.is_none())
    }

    pub fn complete_capture(&mut self, id: u64, generation: u64, result: CaptureResult) -> bool {
        let Some(press) = self
            .omni
            .as_mut()
            .filter(|press| press.join.id == id && press.join.generation == generation)
        else {
            return false;
        };
        let Some(CaptureKind::Detect(request)) = self.capture.finish(id, generation) else {
            return false;
        };
        if !matches!(result, CaptureResult::Error(_)) {
            press.screen = ScreenState::Captured(request);
        }
        press.join.capture = Some(result);
        true
    }

    pub fn omni_hold(
        &mut self,
        generation: u64,
        phase: ActionPhase,
        now: u32,
        long_ms: u32,
    ) -> bool {
        let Some(press) = self.waiting_hold(generation) else {
            return false;
        };
        press.join.hold = match (press.join.profile, phase) {
            (OmniProfile::ShortLong, ActionPhase::Short) => Hold::Short,
            (OmniProfile::ShortLong, ActionPhase::Long) => Hold::Long,
            (OmniProfile::Immediate, ActionPhase::Release) => {
                hold_after(press.pressed_at, now, true, long_ms)
            }
            _ => return false,
        };
        press.timer_armed = false;
        true
    }

    pub(crate) fn omni_timer(&mut self, generation: u64, now: u32, long_ms: u32) -> bool {
        let Some(press) = self
            .waiting_hold(generation)
            .filter(|press| press.timer_armed)
        else {
            return false;
        };
        press.join.hold = hold_after(press.pressed_at, now, false, long_ms);
        press.timer_armed = press.join.hold == Hold::Down;
        !press.timer_armed
    }

    fn waiting_hold(&mut self, generation: u64) -> Option<&mut OmniPress> {
        self.omni
            .as_mut()
            .filter(|press| press.join.generation == generation && press.join.hold == Hold::Down)
    }

    pub(crate) fn omni_delay(&self, generation: u64, now: u32, long_ms: u32) -> Option<u32> {
        let press = self
            .omni
            .as_ref()
            .filter(|press| press.timer_armed && press.join.generation == generation)?;
        Some(long_ms.saturating_sub(elapsed_ticks(press.pressed_at, now)))
    }

    pub fn omni_effect<'p>(
        &mut self,
        generation: u64,
        parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
        search: &SearchStrings,
        current: impl FnOnce() -> Result<CaptureContext, String>,
        templates: &TemplateCache,
    ) -> MenuEffect {
        let Some(press) = self
            .omni
            .as_mut()
            .filter(|press| press.join.generation == generation)
        else {
            return MenuEffect::None;
        };
        let decision = decide_by(self.game, &press.join, parse, press.fallback, |_| ());
        if matches!(decision, Decision::Wait | Decision::WaitForGemHold) {
            press.timer_armed = press.join.profile == OmniProfile::Immediate
                && matches!(decision, Decision::WaitForGemHold);
            return MenuEffect::None;
        }

        if matches!(
            decision,
            Decision::Tree | Decision::Purchase | Decision::Search(()) | Decision::GuideSelect
        ) && let ScreenState::Captured(request) = &press.screen
        {
            let live = current();
            let valid = live.as_ref().is_ok_and(|current| current == request);
            if let Ok(current) = live {
                if !valid {
                    let invalid: Vec<_> = detection_lists(self.game, search)
                        .filter(|(id, _)| {
                            templates.get_for(id, request).is_some()
                                && templates.get_for(id, &current).is_none()
                        })
                        .map(|(_, name)| name.to_owned())
                        .collect();
                    if !invalid.is_empty() {
                        self.outcome = Some(DetectOutcome::NeedsCalibration(invalid));
                    }
                }
                self.last_context = Some(current);
            }
            if !valid {
                self.clear_omni();
                return MenuEffect::None;
            }
            press.screen = ScreenState::Normal;
        }

        let mut press = self.omni.take().expect("판정한 omni 요청");
        self.capture.clear();
        match decision {
            Decision::Gem(target) => MenuEffect::GemLinks {
                target,
                cursor: press.cursor,
            },
            Decision::GemCut(kind) => MenuEffect::GemCut {
                kind,
                cursor: press.cursor,
            },
            Decision::ItemMenu(menu) => MenuEffect::ItemMenu(menu),
            Decision::None => MenuEffect::None,
            Decision::Tree => {
                self.outcome = Some(DetectOutcome::List("패시브 트리".into()));
                MenuEffect::Tree
            }
            Decision::Purchase => MenuEffect::Purchase,
            Decision::GuideSelect => MenuEffect::GuideSelect,
            Decision::Search(()) => {
                let result = press.join.capture.take().expect("검색에 사용할 감지 결과");
                self.search_effect(result, press, search)
            }
            Decision::Wait | Decision::WaitForGemHold => unreachable!(),
        }
    }

    fn search_effect(
        &mut self,
        result: CaptureResult,
        press: OmniPress,
        search: &SearchStrings,
    ) -> MenuEffect {
        match press.screen {
            ScreenState::HdrUnknown => hdr_unknown(self),
            ScreenState::Normal | ScreenState::NoTargets => {
                let needs_calibration =
                    !press.invalid.is_empty() && matches!(press.screen, ScreenState::NoTargets);
                invalid_notice(self, &press.invalid);
                let effect = capture_result(self, result, search);
                if needs_calibration {
                    self.outcome = Some(DetectOutcome::NeedsCalibration(press.invalid));
                }
                effect
            }
            ScreenState::Captured(_) => unreachable!("검사하지 않은 검색 결과"),
        }
    }

    pub(crate) fn clear_omni(&mut self) {
        if self.omni.take().is_some() {
            self.capture.clear();
        }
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

    pub(crate) fn disconnect(
        &mut self,
        paste: &mut PasteState,
        generation: u64,
        calibrating: bool,
    ) -> Option<UiNotice> {
        let live =
            self.capture.pending.as_ref().is_some_and(|(_, kind, g)| {
                *g == generation && matches!(kind, CaptureKind::Detect(_))
            }) || self.omni.as_ref().is_some_and(|p| {
                p.join.generation == generation && matches!(p.screen, ScreenState::Captured(_))
            });
        self.invalidate(paste);
        (calibrating || live).then(|| {
            UiNotice::new(
                "capture-error",
                "화면 캡처 실패: 게임 연결이 끊겼습니다",
                NoticeLevel::Error,
            )
        })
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

fn detection_lists(game: Game, search: &SearchStrings) -> impl Iterator<Item = (&str, &str)> {
    (game == Game::Poe1)
        .then_some((PASSIVE_TREE_ID, "패시브 트리"))
        .into_iter()
        .chain(
            search
                .detect_lists()
                .filter(|list| list.id != PASSIVE_TREE_ID)
                .map(|list| (list.id.as_str(), list.name.as_str())),
        )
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

fn invalid_notice(state: &mut MenuState, names: &[String]) {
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

pub fn open_calibration_targets(state: &mut MenuState) -> MenuEffect {
    state.clear_omni();
    state.capture.clear();
    let request = MenuRequest::CalibrationTargets(state.game);
    open(state, request)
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
    purchase_area: Option<u64>,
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
        self.purchase_area = Some(session.area_generation());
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
        let id = outcome.id()?;
        if outcome.is_copy() || self.pending_id() != Some(id) {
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

    pub fn sync_popup(&mut self, session: &Session) -> bool {
        if self.popup.as_ref().is_some_and(|p| !p.current(session)) {
            self.popup = None;
        }
        if self
            .purchase_area
            .is_some_and(|area| area != session.area_generation())
        {
            let had_wheel = self.wheel.is_some();
            self.clear();
            return had_wheel;
        }
        false
    }

    pub(crate) fn is_purchase_sequence(&self) -> bool {
        self.purchase_area.is_some()
    }

    pub fn pending_id(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.id)
    }
    pub fn clear(&mut self) {
        self.pending = None;
        self.wheel = None;
        self.purchase_area = None;
    }

    fn end_wheel(&mut self, epoch: u32) {
        let ended = |active| epoch.wrapping_sub(active) < (1 << 31);
        if self
            .wheel
            .as_ref()
            .is_some_and(|wheel| wheel.epoch.is_some_and(ended))
        {
            self.wheel = None;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.snapshot.epoch.is_some_and(ended))
        {
            self.pending = None;
        }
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
        self.purchase_area = None;
        self.request(
            WheelSession {
                selection: Arc::new(selection),
                cursor,
                epoch: None,
            },
            text,
        )
    }

    fn request(&mut self, snapshot: WheelSession, text: String) -> PasteRequest {
        self.popup = None;
        self.next_id = (self.next_id + 1) & (u64::MAX >> 4);
        let id = self.next_id;
        self.pending = Some(Pending {
            id,
            view_generation: self.view_generation,
            snapshot,
            purchase: None,
        });
        PasteRequest { id, text }
    }

    pub(crate) fn step_for_epoch(
        &mut self,
        up: bool,
        epoch: u32,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        if self.wheel.as_ref()?.epoch != Some(epoch) {
            return None;
        }
        self.step(up)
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
        if outcome.is_copy() {
            return None;
        }
        let id = outcome.id()?;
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
            PasteOutcome::Cancelled { .. }
            | PasteOutcome::Copied { .. }
            | PasteOutcome::CopyFailed { .. }
            | PasteOutcome::CopyCancelled { .. }
            | PasteOutcome::ChatFailed { .. }
            | PasteOutcome::WriteFailed { .. }
            | PasteOutcome::InputBlocked { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

#[cfg(test)]
mod join_tests {
    use super::*;
    use exile_core::{detect::CaptureMethod, guide::Bandit, item_menu::MenuEntry, item_text};
    use std::sync::LazyLock;

    fn decide_for_test<'p>(
        join: &OmniJoin,
        parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
        fallback: Fallback,
    ) -> Decision<CaptureResult> {
        decide_by(Game::Poe1, join, parse, fallback, |capture| match capture {
            CaptureResult::Detected { list_id } => CaptureResult::Detected {
                list_id: list_id.clone(),
            },
            CaptureResult::NoMatch => CaptureResult::NoMatch,
            CaptureResult::Error(error) => CaptureResult::Error(error.clone()),
            CaptureResult::FullClient(_) => unreachable!("omni 감지에 보정 이미지가 들어왔습니다"),
        })
    }

    static PACK: LazyLock<DataPack> = LazyLock::new(|| {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        DataPack::load(&root, Game::Poe1).unwrap()
    });
    const GEM: &str = include_str!("../../core/tests/fixtures/item_text/gem_active.txt");
    const CURRENCY: &str = include_str!("../../core/tests/fixtures/item_text/currency.txt");
    const CHAT: &str = include_str!("../../core/tests/fixtures/item_text/chat.txt");
    const RING: &str = "아이템 종류: 반지\n아이템 희귀도: 일반\n견본 반지\n--------\n";
    const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";

    fn join(
        profile: OmniProfile,
        text: Option<&str>,
        capture: CaptureResult,
        hold: Hold,
    ) -> OmniJoin {
        OmniJoin {
            id: 1,
            generation: 2,
            profile,
            copy: Some(text.map(str::to_owned)),
            capture: Some(capture),
            hold,
        }
    }

    fn item(text: &str) -> Result<(ItemText, &'static DataPack), NotParsed> {
        item_text::parse(text, &PACK).map(|item| (item, &*PACK))
    }

    fn tree() -> CaptureResult {
        CaptureResult::Detected {
            list_id: PASSIVE_TREE_ID.into(),
        }
    }

    fn stash() -> CaptureResult {
        CaptureResult::Detected {
            list_id: "stash".into(),
        }
    }

    #[test]
    fn poe2_item_never_opens_link_menu_but_gem_hold_still_links() {
        let request = join(OmniProfile::ShortLong, Some(RING), stash(), Hold::Short);
        assert!(matches!(
            decide_by(Game::Poe2, &request, item, Fallback::Search, |_| ()),
            Decision::None
        ));

        let request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
        assert!(matches!(
            decide_by(Game::Poe2, &request, item, Fallback::Search, |_| ()),
            Decision::Gem(LinkTarget::Cut(gem)) if gem.as_str() == FIREBALL
        ));
    }

    #[test]
    fn gem_cut_is_selected_on_release_but_not_long_hold() {
        let mut pack = PACK.clone();
        pack.meta.game = Game::Poe2;
        pack.names.item_classes.insert(
            "UncutReservationGemStackable".into(),
            exile_core::datapack::NameEntry {
                en: "Sample Spirit".into(),
                ko: "견본 정신력".into(),
            },
        );
        let clip = CURRENCY.replacen("화폐", "견본 정신력", 1);
        let parse = |clip: &str| item_text::parse(clip, &pack).map(|item| (item, &pack));
        let mut request = join(OmniProfile::Immediate, Some(&clip), tree(), Hold::Down);
        assert!(matches!(
            decide_by(Game::Poe2, &request, parse, Fallback::Search, |_| ()),
            Decision::WaitForGemHold
        ));
        request.hold = hold_after(100, 299, true, 200);
        assert!(matches!(
            decide_by(Game::Poe2, &request, parse, Fallback::Search, |_| ()),
            Decision::GemCut(GemKind::Spirit)
        ));
        request.hold = hold_after(100, 300, true, 200);
        assert!(matches!(
            decide_by(Game::Poe2, &request, parse, Fallback::Search, |_| ()),
            Decision::Gem(LinkTarget::Uncut(GemKind::Spirit))
        ));
    }

    #[test]
    fn poe2_passive_tree_detection_does_not_open_diagram() {
        let request = join(OmniProfile::Immediate, None, tree(), Hold::Short);
        assert!(matches!(
            decide_by(Game::Poe2, &request, item, Fallback::Search, |_| ()),
            Decision::None
        ));
    }

    #[test]
    fn poe2_long_hold_never_buys() {
        let request = join(OmniProfile::ShortLong, None, stash(), Hold::Long);
        assert!(matches!(
            decide_by(Game::Poe2, &request, item, Fallback::Search, |_| ()),
            Decision::Search(())
        ));
    }

    #[test]
    fn omni_profile_special_cases_are_poe1_only() {
        let names = &PACK.names;
        let town = AreaId("1_1_town".into());
        let library = AreaId("1_3_17_1".into());
        assert_eq!(
            omni_profile(Game::Poe1, Some(&town), names),
            OmniProfile::ShortLong
        );
        assert_eq!(
            omni_profile(Game::Poe1, Some(&library), names),
            OmniProfile::ShortLong
        );
        assert_eq!(
            omni_profile(Game::Poe2, Some(&town), names),
            OmniProfile::Immediate
        );
        assert_eq!(
            omni_profile(Game::Poe2, Some(&library), names),
            OmniProfile::Immediate
        );
    }

    fn pending_capture(menu: &mut MenuState, id: u64) {
        let ctx = CaptureContext {
            hdr: false,
            client_size: (1920, 1080),
            scale: 1.0,
            method: CaptureMethod::GraphicsCapture,
        };
        menu.capture.pending = Some((id, CaptureKind::Detect(ctx), 1));
    }

    #[test]
    fn waits_until_copy_result() {
        let mut request = join(OmniProfile::Immediate, None, tree(), Hold::Down);
        request.copy = None;
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Wait
        ));
    }

    #[test]
    fn gem_waits_for_hold() {
        for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
            let request = join(profile, Some(GEM), tree(), Hold::Down);
            assert!(matches!(
                decide_for_test(&request, item, Fallback::Search),
                Decision::WaitForGemHold
            ));
        }
    }

    #[test]
    fn gem_long_press_still_gem_links() {
        let mut request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Gem(LinkTarget::Cut(gem)) if gem.as_str() == FIREBALL
        ));
        request.capture = None;
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Gem(_)
        ));
    }

    #[test]
    fn gem_short_press_opens_menu() {
        for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
            let request = join(profile, Some(GEM), tree(), Hold::Short);
            assert!(matches!(
                decide_for_test(&request, item, Fallback::Search),
                Decision::ItemMenu(ItemMenu { entries }) if entries == [MenuEntry {
                    label: "wiki: skill gems".into(),
                    urls: vec!["https://www.poewiki.net/wiki/Skill_Gems".into()],
                    clipboard_after: None,
                }]
            ));
        }
    }

    #[test]
    fn gem_not_in_pob_is_notice_not_fallthrough() {
        let request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
        let Decision::Gem(target) = decide_for_test(&request, item, Fallback::Search) else {
            panic!("길게 누른 젬이 다른 동작으로 넘어감");
        };
        let pob = Pob {
            game: Game::Poe1,
            class: "Witch".into(),
            ascendancy: None,
            bandit: Bandit::None,
            active_skill_set: None,
            skill_sets: vec![exile_core::pob::SkillSet {
                id: 1,
                title: "기본".into(),
                groups: Vec::new(),
            }],
            active_spec: None,
            specs: Vec::new(),
            warnings: Vec::new(),
        };
        assert_eq!(
            gem_link_groups(Some(&pob), &[true], &target, &PACK)
                .unwrap_err()
                .text,
            "PoB 링크에 없는 젬입니다: 화염구"
        );
    }

    #[test]
    fn item_copy_opens_menu_without_waiting_for_capture() {
        let mut menu = MenuState::default();
        let search = SearchStrings { lists: Vec::new() };
        let templates = TemplateCache::default();
        let id = menu.begin_omni(1, OmniProfile::ShortLong, 100, Fallback::Search, None);
        pending_capture(&mut menu, id);
        assert!(menu.omni_copy(id, 1, Some(RING.into())));
        let effect = menu.omni_effect(1, item, &search, || unreachable!(), &templates);
        assert!(matches!(
            effect,
            MenuEffect::ItemMenu(menu) if menu.entries.first().is_some_and(|entry|
                entry.urls == ["https://www.poewiki.net/wiki/Rings"])
        ));
        assert_eq!(menu.capture.pending_id(), None);
        assert!(!menu.complete_capture(id, 1, stash()));
        assert!(!menu.omni_hold(1, ActionPhase::Long, 300, 200));
    }

    #[test]
    fn item_with_no_entries_does_nothing() {
        let request = join(OmniProfile::Immediate, Some(CURRENCY), stash(), Hold::Down);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::None
        ));
    }

    #[test]
    fn gem_class_without_id_waits_then_menu_or_nothing() {
        let text = GEM.replace("화염구", "미등록 젬");
        for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
            let decision = |hold| {
                decide_for_test(
                    &join(profile, Some(&text), tree(), hold),
                    item,
                    Fallback::Search,
                )
            };
            assert!(matches!(decision(Hold::Down), Decision::WaitForGemHold));
            assert!(matches!(
                decision(Hold::Short),
                Decision::ItemMenu(ItemMenu { entries }) if entries[0].label == "wiki: skill gems"
            ));
            assert!(matches!(decision(Hold::Long), Decision::None));
        }
    }

    const UNKNOWN_CLASS: &str =
        "아이템 종류: 견본 새 종류\n아이템 희귀도: 일반\n견본 아이템\n--------\n";

    #[test]
    fn unknown_class_item_on_stash_short_press_does_nothing() {
        let request = join(
            OmniProfile::ShortLong,
            Some(UNKNOWN_CLASS),
            stash(),
            Hold::Short,
        );
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::None
        ));
    }

    #[test]
    fn unknown_class_item_long_press_in_town_never_purchases() {
        let request = join(
            OmniProfile::ShortLong,
            Some(UNKNOWN_CLASS),
            CaptureResult::NoMatch,
            Hold::Long,
        );
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::None
        ));
    }

    #[test]
    fn stash_item_short_press_never_searches() {
        let mut menu = MenuState::default();
        let search = SearchStrings { lists: Vec::new() };
        let templates = TemplateCache::default();
        let id = menu.begin_omni(1, OmniProfile::ShortLong, 100, Fallback::Search, None);
        pending_capture(&mut menu, id);
        assert!(menu.complete_capture(id, 1, stash()));
        assert!(menu.omni_hold(1, ActionPhase::Short, 150, 200));
        assert!(menu.omni_copy(id, 1, Some(RING.into())));
        let effect = menu.omni_effect(
            1,
            item,
            &search,
            || panic!("아이템에 화면 감지 맥락을 검사함"),
            &templates,
        );
        assert!(matches!(effect, MenuEffect::ItemMenu(_)));
        assert_eq!(menu.take_detect_outcome(), None);
    }

    #[test]
    fn non_item_copy_goes_to_screen_branch() {
        let request = join(OmniProfile::Immediate, Some(CHAT), stash(), Hold::Down);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Search(CaptureResult::Detected { list_id }) if list_id == "stash"
        ));
    }

    #[test]
    fn item_long_press_in_town_no_purchase() {
        let request = join(
            OmniProfile::ShortLong,
            Some(RING),
            CaptureResult::NoMatch,
            Hold::Long,
        );
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::ItemMenu(_)
        ));
    }

    #[test]
    fn empty_copy_goes_to_screen_branch() {
        for clip in [None, Some("")] {
            let mut request = join(
                OmniProfile::Immediate,
                clip,
                CaptureResult::NoMatch,
                Hold::Down,
            );
            assert!(matches!(
                decide_for_test(&request, item, Fallback::Search),
                Decision::Search(CaptureResult::NoMatch)
            ));
            request.capture = None;
            assert!(matches!(
                decide_for_test(&request, item, Fallback::Search),
                Decision::Wait
            ));
        }
    }

    #[test]
    fn tree_detected_beats_long_purchase() {
        let request = join(OmniProfile::ShortLong, None, tree(), Hold::Long);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Tree
        ));
    }

    #[test]
    fn shortlong_waits_for_short_or_long_when_not_item_or_tree() {
        let mut request = join(
            OmniProfile::ShortLong,
            None,
            CaptureResult::NoMatch,
            Hold::Down,
        );
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Wait
        ));
        request.hold = Hold::Long;
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Purchase
        ));
        request.hold = Hold::Short;
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Search(CaptureResult::NoMatch)
        ));
    }

    #[test]
    fn coast_fallback_opens_guide_select() {
        let request = join(
            OmniProfile::Immediate,
            None,
            CaptureResult::NoMatch,
            Hold::Down,
        );
        assert!(matches!(
            decide_for_test(&request, item, Fallback::GuideSelect),
            Decision::GuideSelect
        ));
    }

    #[test]
    fn capture_error_is_search_error() {
        let request = join(
            OmniProfile::Immediate,
            None,
            CaptureResult::Error("오류".into()),
            Hold::Down,
        );
        assert!(
            matches!(decide_for_test(&request, item, Fallback::Search), Decision::Search(CaptureResult::Error(error)) if error == "오류")
        );
    }

    #[test]
    fn hold_after_boundaries() {
        assert_eq!(hold_after(1000, 1199, false, 200), Hold::Down);
        assert_eq!(hold_after(1000, 1200, false, 200), Hold::Long);
        assert_eq!(hold_after(1000, 1150, true, 200), Hold::Short);
        assert_eq!(hold_after(1000, 1200, true, 200), Hold::Long);
        assert_eq!(hold_after(u32::MAX - 50, 148, false, 200), Hold::Down);
        assert_eq!(hold_after(u32::MAX - 50, 149, false, 200), Hold::Long);
        assert_eq!(hold_after(1000, 999, false, 200), Hold::Down);
        assert_eq!(hold_after(1000, 999, true, 200), Hold::Short);
    }

    #[test]
    fn omni_timer_delay_handles_wrapped_and_reversed_ticks() {
        let mut menu = MenuState::default();
        let pressed = u32::MAX - 50;
        let id = menu.begin_omni(1, OmniProfile::Immediate, pressed, Fallback::Search, None);
        assert!(menu.omni_copy(id, 1, Some(GEM.into())));
        assert!(matches!(
            menu.omni_effect(
                1,
                item,
                &SearchStrings { lists: Vec::new() },
                || unreachable!(),
                &TemplateCache::default(),
            ),
            MenuEffect::None
        ));
        assert_eq!(menu.omni_delay(1, pressed - 1, 200), Some(200));
        assert!(!menu.omni_timer(1, pressed - 1, 200));
        assert_eq!(menu.omni_delay(1, 148, 200), Some(1));
        assert!(menu.omni_timer(1, 149, 200));
    }

    #[test]
    fn immediate_timer_arms_only_while_a_gem_is_held() {
        let mut menu = MenuState::default();
        let search = SearchStrings { lists: Vec::new() };
        for (text, expected) in [(None, None), (Some(CURRENCY), None), (Some(GEM), Some(150))] {
            let id = menu.begin_omni(1, OmniProfile::Immediate, 100, Fallback::Search, None);
            assert_eq!(menu.omni_delay(1, 150, 200), None);
            assert!(menu.omni_copy(id, 1, text.map(str::to_owned)));
            assert!(matches!(
                menu.omni_effect(
                    1,
                    item,
                    &search,
                    || unreachable!(),
                    &TemplateCache::default()
                ),
                MenuEffect::None
            ));
            assert_eq!(menu.omni_delay(1, 150, 200), expected);
            assert_eq!(menu.omni_delay(2, 150, 200), None);
        }
        assert!(!menu.omni_timer(1, 299, 200));
        assert!(menu.omni_timer(1, 300, 200));
        assert!(matches!(
            menu.omni_effect(
                1,
                item,
                &search,
                || unreachable!(),
                &TemplateCache::default()
            ),
            MenuEffect::GemLinks { .. }
        ));
        assert_eq!(menu.omni_delay(1, 300, 200), None);
    }

    #[test]
    fn immediate_release_before_copy_never_arms_long_hold() {
        let mut menu = MenuState::default();
        let search = SearchStrings { lists: Vec::new() };
        let id = menu.begin_omni(1, OmniProfile::Immediate, 100, Fallback::GuideSelect, None);
        assert!(menu.omni_hold(1, ActionPhase::Release, 299, 200));
        assert!(
            menu.prepare_detection(Err("HDR".into()), &search, &TemplateCache::default(),)
                .is_none()
        );
        assert!(menu.omni_copy(id, 1, Some(GEM.into())));
        assert!(matches!(
            menu.omni_effect(
                1,
                item,
                &search,
                || unreachable!(),
                &TemplateCache::default()
            ),
            MenuEffect::ItemMenu(_)
        ));
        assert!(!menu.omni_timer(1, 301, 200));
    }

    #[test]
    fn stale_join_results_cannot_replace_or_reopen_a_request() {
        let mut state = MenuState::default();
        let search = SearchStrings { lists: Vec::new() };
        let mut paste = PasteState::default();
        let first = state.begin_omni(1, OmniProfile::ShortLong, 100, Fallback::Search, None);
        let latest = state.begin_omni(2, OmniProfile::ShortLong, 200, Fallback::Search, None);
        assert!(!state.omni_copy(first, 2, Some(GEM.into())));
        assert!(!state.omni_copy(latest, 1, Some(GEM.into())));
        assert!(!state.omni_copy_outcome(PasteOutcome::CopyCancelled { id: first }, 2));
        assert!(!state.omni_copy_outcome(
            PasteOutcome::CopyFailed {
                id: latest,
                error: "clipboard unavailable".into(),
            },
            1
        ));
        assert!(state.take_notices().is_empty());
        assert!(!state.omni_hold(1, ActionPhase::Long, 400, 200));
        assert!(state.omni_copy(latest, 2, Some(GEM.into())));
        assert!(state.omni_hold(2, ActionPhase::Long, 400, 200));
        assert!(matches!(
            state.omni_effect(
                2,
                item,
                &search,
                || unreachable!(),
                &TemplateCache::default()
            ),
            MenuEffect::GemLinks { .. }
        ));
        assert!(!state.omni_copy(latest, 2, None));
        assert!(!state.omni_hold(2, ActionPhase::Short, 410, 200));
        assert!(matches!(
            state.omni_effect(
                2,
                item,
                &search,
                || unreachable!(),
                &TemplateCache::default()
            ),
            MenuEffect::None
        ));

        let next = state.begin_omni(2, OmniProfile::Immediate, 500, Fallback::Search, None);
        assert!(state.sync_view_generation(&mut paste, 1));
        assert!(!state.omni_copy(next, 2, Some(GEM.into())));
    }
}
