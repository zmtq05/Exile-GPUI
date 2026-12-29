mod coordinator;
mod item_menu;
mod lab_import;
mod menu_widget;
mod pack_startup;
mod pumps;
mod settings_door;
mod slots;
mod startup;
mod windows;

#[cfg(test)]
mod tests;

pub use crate::pack_loader::load_local_pack;
pub use slots::{ImportOrigin, SlotImportError, SlotOverlay, read_slot_clipboard};
pub use startup::PublicStartupError;
pub use windows::{PanelVisibility, PanelVisibilityInput, panel_visibility};

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io,
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result};
use exile_core::{
    app_release::AppFolder,
    datapack::DataPack,
    detect::CaptureContext,
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize},
    guide::{
        Guide,
        sources::{SourceDirs, file_hash, load_guide},
    },
    guide_fade::GuideFade,
    http_identity,
    input::{Action, ActionKey, ActionPhase, OmniProfile},
    log::LogEvent,
    map_tracker::MapNote,
    search_strings::SearchStrings,
    settings::{QolSettings, Settings},
    state::store::utc_civil,
    state::{AppState, Loaded, to_json_bytes},
};
use exile_platform::{
    game::find_game,
    hook::{HookEvent, HookHandle},
    instance::{create_wake_receiver, message_box, single_instance},
    log_reader::LogStatus,
    mouse_pos::cursor_physical,
    process::wait_process_instance_exit,
};
use gpui::WindowId;

use crate::{
    app_update::{self, APP_NOTICE, AppSource, ReadyUpdate},
    capture_worker::{CaptureResult, DetectTarget},
    datapack_update,
    dirs::AppDirs,
    logging,
    omni::{self, MenuState, TemplateCache, TemplateUpdate},
    overlay::open_startup_window,
    paste::PasteOutcome,
    restart,
    save_queue::{SaveQueue, SaveTarget, SaveTracker},
    session::{CopyNoticeAction, DisplayedStep, NoticeLevel, Session, UiNotice},
    slots::{ImportToken, ImportedPob},
    startup_messages::{GuideErrorSource, guide_startup_notice},
    tree_cache::TreeLoaded,
    ui::{
        acquire_popup::Input as AcquireInput,
        calibrate::CalibrateEvent,
        drag_handle::HandleEvent,
        fonts,
        guide_panel::GuidePanelEvent,
        icon_set::IconSet,
        menu_widget::WidgetCommand,
        search_menu::SearchMenuEvent,
        settings_window::{ApplyResult, SettingsEvent, SettingsSection},
        text_input::TextInputClipboard,
        toast::{ChoiceClick, PublishedNotice},
    },
    watch::{self, WatchConfig, WatchResult, Watcher, diagnostics_text},
};

use pumps::{CopyNoticeFiles, broken_copy_acts};
use startup::{SETTINGS_ERROR_KEY, enqueue_slots, old_pack_format_notice, restore_startup_session};
pub(crate) use startup::{startup_game, startup_settings, state_recovery_notice};

#[cfg(test)]
use {
    crate::slots::SlotBank,
    exile_core::{
        datapack::DATAPACK_FORMAT,
        state::{SlotState, load_or_default, slot_path},
    },
    startup::{load_settings, load_slots},
    std::{collections::BTreeMap, path::PathBuf},
};

enum SavedWindow {
    Guide,
    Notepad,
}

struct RuntimeAppState {
    game: Game,
    saved: Loaded<AppState>,
    guide_fade: GuideFadeWatch,
    debug_open: bool,
    tray_calibration: bool,
}

#[derive(Default)]
struct GuideFadeWatch {
    fade: GuideFade,
    page: Option<(u64, u8, DisplayedStep)>,
    cursor: Option<(Instant, bool)>,
}

impl GuideFadeWatch {
    fn update(
        &mut self,
        now: Instant,
        timeout: Option<Duration>,
        session: &Session,
        placement: Option<PhysicalRect>,
        hold: bool,
    ) -> (bool, Option<Instant>) {
        if session.guide_waits_for_area() {
            *self = Self::default();
            return (false, None);
        }
        if timeout.is_none() {
            self.cursor = None;
            self.page = None;
            return self.fade.update(now, timeout, false, false);
        }

        let (next_cursor_check, cursor_inside) = match self.cursor {
            Some((next, inside)) if now < next => (next, inside),
            _ => {
                let next = now + Duration::from_millis(100);
                let inside = cursor_physical()
                    .zip(placement)
                    .is_some_and(|(cursor, rect)| rect.contains(cursor));
                self.cursor = Some((next, inside));
                (next, inside)
            }
        };

        let previous = self.page.as_ref();
        let generation = session.guide_page_generation();
        let page_changed = if previous.is_some_and(|(old, _, _)| *old == generation) {
            false
        } else {
            let slot = session.active_slot();
            let page = session.displayed();
            let changed = previous
                .is_some_and(|(_, old_slot, old_page)| *old_slot != slot || *old_page != page);
            self.page = Some((generation, slot, page));
            changed
        };

        let hold = hold
            || cursor_inside
            || session.guide_in_town()
            || session
                .vendor_badge(exile_platform::hook::tick_ms())
                .is_some();
        let (visible, deadline) = self.fade.update(now, timeout, hold, page_changed);
        let next = deadline.map_or(next_cursor_check, |deadline| {
            deadline.min(next_cursor_check)
        });
        (visible, Some(next))
    }
}

fn accepts_action(
    action: Action,
    attached: Option<&Settings>,
    epoch: &omni::ForegroundEpoch,
    generation: u64,
    foreground: impl FnOnce() -> bool,
) -> bool {
    use ActionKey::*;
    let Some(settings) = attached else {
        return false;
    };
    // 누를 때 잡은 디버그 조합은 설정이 바뀌어도 Omni의 뗌까지 전달한다.
    (matches!(action.key, Omni | RuneNinjaDebug) || action.key.enabled(settings))
        && (action.phase == ActionPhase::Press
            || crate::ui::tree_view::TreeOverlay::handles(action.key)
            || matches!(
                action.key,
                GuidePrev
                    | GuideNext
                    | GuideHint
                    | ZoneLayout
                    | MapInfoRecall
                    | ChatMacro(_)
                    | Omni
                    | RuneNinjaDebug
            ))
        && epoch.accepts(generation)
        && foreground()
}

impl RuntimeAppState {
    fn guide_visible(&self, session: &Session) -> bool {
        !session.guide_waits_for_area()
            && !session.guide_paused()
            && !session.guide_hidden_by_area()
            && (self.saved.value.guide_open || session.guide_peeking())
    }

    fn notepad_visible(&self, settings: &QolSettings, held: bool) -> bool {
        settings.notepad_enabled && (self.saved.value.notepad_visible || held)
    }

    fn take_tray_calibration(
        &mut self,
        foreground: impl FnOnce() -> bool,
        generation: u64,
    ) -> Option<MenuInput> {
        if !self.tray_calibration || !foreground() {
            return None;
        }
        self.tray_calibration = false;
        Some(MenuInput::Ui {
            event: SearchMenuEvent::Calibrate { opening_id: None },
            generation,
        })
    }

    fn toggle_window(
        &mut self,
        window: SavedWindow,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        let visible = match window {
            SavedWindow::Guide => {
                self.guide_fade = GuideFadeWatch::default();
                &mut self.saved.value.guide_open
            }
            SavedWindow::Notepad => &mut self.saved.value.notepad_visible,
        };
        *visible = !*visible;
        self.save_placement(active_slot, file, queue)
    }

    fn toggle_debug(&mut self, hook: Option<&HookHandle>) -> bool {
        self.debug_open = !self.debug_open;
        if let Some(hook) = hook {
            hook.set_debug(self.debug_open);
        }
        self.debug_open
    }

    /// `rect`가 None이면 저장한 위치를 지워 기본 자리로 돌려보낸다.
    fn save_window_rect(
        &mut self,
        key: &str,
        rect: Option<PhysicalRect>,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        let rects = &mut self.saved.value.window_rects;
        let old = (key == windows::GUIDE_IN_CLIENT)
            .then(|| rects.remove(windows::GUIDE_ON_SCREEN))
            .flatten();
        match rect {
            Some(rect) => {
                rects.insert(key.into(), rect.into());
            }
            None => {
                rects.remove(key).or(old)?;
            }
        }
        self.save_placement(active_slot, file, queue)
    }

    /// 메모가 바뀐 때만 저장한다. `N#` 메모의 남은 판 수가 옛 값으로 돌아가지 않도록
    /// 판이 끝날 때마다 부른다.
    fn save_map_notes(
        &mut self,
        notes: &[MapNote],
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        if self.saved.value.map_notes == notes {
            return None;
        }
        self.saved.value.map_notes = notes.to_vec();
        self.save_placement(active_slot, file, queue)
    }

    fn notice_seen(&self, key: &str) -> bool {
        self.saved
            .value
            .dismissed_notices
            .iter()
            .any(|seen| seen == key)
    }

    /// 한 번만 띄우는 알림을 본 것으로 저장한다.
    fn save_notice_seen(
        &mut self,
        key: &str,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        if self.notice_seen(key) {
            return None;
        }
        self.saved.value.dismissed_notices.push(key.to_owned());
        self.save_placement(active_slot, file, queue)
    }

    fn sync_slot_order(&mut self, session: &Session) -> bool {
        if self.saved.value.slot_order == session.slot_order() {
            return false;
        }
        self.saved.value.slot_order = session.slot_order().to_vec();
        true
    }

    fn sync_slot_state(&mut self, session: &Session) -> bool {
        let order_changed = self.sync_slot_order(session);
        let active = session.active_slot();
        let paused = session.awaiting_slot_selection().then_some(active);
        let state = &mut self.saved.value;
        let changed =
            order_changed || state.active_slot != active || state.paused_guide_slot != paused;
        state.active_slot = active;
        state.paused_guide_slot = paused;
        changed
    }

    fn save_placement(
        &mut self,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        self.saved.value.active_slot = active_slot;
        queue.filter(|_| self.saved.writable).map(|queue| {
            queue.write(
                SaveTarget::AppState,
                file.to_owned(),
                to_json_bytes(&self.saved.value),
            )
        })
    }

    fn enqueue_shutdown(
        &mut self,
        session: &mut Session,
        notes: &[MapNote],
        home: &Path,
        app_file: &Path,
        queue: &SaveQueue,
        tracker: &mut SaveTracker,
    ) -> Option<u64> {
        enqueue_slots(session, home, queue, tracker, true);
        self.sync_slot_state(session);
        self.saved.value.map_notes = notes.to_vec();
        self.saved.writable.then(|| {
            queue.write(
                SaveTarget::AppState,
                app_file.to_owned(),
                to_json_bytes(&self.saved.value),
            )
        })
    }
}

fn omni_fallback(session: &Session) -> omni::Fallback {
    if session.guide_enabled()
        && session
            .last_area_for_omni()
            .is_some_and(|area| area.as_str() == "1_1_1")
    {
        omni::Fallback::GuideSelect
    } else {
        omni::Fallback::Search
    }
}

#[derive(Default)]
struct OmniTarget {
    mode_ticket: Option<u64>,
    area_generation: u64,
}

impl OmniTarget {
    fn capture(session: &Session, mode_ticket: Option<u64>) -> Self {
        Self {
            mode_ticket,
            area_generation: session.area_generation(),
        }
    }

    fn validate(
        &self,
        effect: omni::MenuEffect,
        session: &Session,
        mode_ticket: Option<u64>,
    ) -> omni::MenuEffect {
        use omni::MenuEffect;
        // 짧은 Esc로 게임 창을 닫아도 전경은 그대로다.
        if (self.mode_ticket != mode_ticket || self.area_generation != session.area_generation())
            && matches!(
                effect,
                MenuEffect::GemCut { .. } | MenuEffect::PasteNow { .. } | MenuEffect::Purchase
            )
        {
            return MenuEffect::None;
        }
        // 마을에서 보낸 Pending이 지역 로그보다 늦게 도착할 수도 있다.
        if matches!(effect, MenuEffect::Purchase)
            && omni::omni_profile(
                session.game(),
                session.last_area_for_omni(),
                &session.pack().names,
            ) != OmniProfile::ShortLong
        {
            return MenuEffect::None;
        }
        effect
    }
}

#[derive(Clone, Copy)]
struct OmniInput {
    pub(crate) debug_chord: bool,
    phase: ActionPhase,
    at: u32,
    alt: bool,
    generation: u64,
}

impl OmniInput {
    fn from_action(action: Action, at: u32, alt: bool, generation: u64) -> Self {
        Self {
            debug_chord: action.key == ActionKey::RuneNinjaDebug,
            phase: action.phase,
            at,
            alt,
            generation,
        }
    }

    fn rune_debug(self, game: Game, s: &exile_core::settings::RuneNinjaSettings) -> bool {
        game == Game::Poe2 && s.enabled && s.troubleshoot && self.debug_chord
    }

    fn press_profile(self, calibrating: bool, selector_open: bool) -> Option<OmniProfile> {
        if calibrating || selector_open {
            return None;
        }
        match self.phase {
            ActionPhase::Press => Some(OmniProfile::Immediate),
            ActionPhase::Pending => Some(OmniProfile::ShortLong),
            ActionPhase::Short | ActionPhase::Long | ActionPhase::Release => None,
        }
    }

    fn submit(
        self,
        menu: &mut MenuState,
        id: u64,
        (search, templates): (&SearchStrings, &TemplateCache),
        copy: Option<impl FnOnce(u64)>,
        context: impl FnOnce() -> Result<CaptureContext, String>,
        detect: impl FnOnce(u64, Vec<DetectTarget>, (u32, u32)),
    ) {
        let debug = copy.is_none();
        if let Some(copy) = copy {
            copy(id);
        }
        let context = context();
        let size = context.as_ref().ok().map(|c| c.client_size);
        if let Some(targets) = menu.prepare_detection(context, search, templates) {
            detect(id, targets, size.expect("감지 맥락"));
        }
        if debug {
            menu.omni_copy(id, self.generation, None);
        }
    }
}

fn hook_inbox_drained(hooks: Option<&async_channel::Receiver<HookEvent>>) -> bool {
    hooks.is_none_or(async_channel::Receiver::is_empty)
}

enum WorkerResult {
    Capture { id: u64, result: CaptureResult },
    Paste(PasteOutcome),
}

/// 이미 받은 입력은 송신 채널로 돌려보내지 않는다.
struct Inbox {
    commands: async_channel::Receiver<MenuInput>,
    ready: VecDeque<MenuInput>,
}

impl Inbox {
    fn new(commands: async_channel::Receiver<MenuInput>) -> Self {
        Self {
            commands,
            ready: VecDeque::new(),
        }
    }

    async fn wait(
        &mut self,
        captures: Option<&async_channel::Receiver<(u64, CaptureResult)>>,
        outcomes: &async_channel::Receiver<PasteOutcome>,
        timer: impl std::future::Future<Output = ()>,
    ) -> Option<WorkerResult> {
        use futures::FutureExt as _;

        async fn result<T>(source: Option<&async_channel::Receiver<T>>) -> T {
            if let Some(source) = source
                && let Ok(value) = source.recv().await
            {
                return value;
            }
            std::future::pending().await
        }

        if !self.ready.is_empty() {
            return None;
        }
        futures::select_biased! {
            command = self.commands.recv().fuse() => {
                self.ready.extend(command);
                None
            },
            (id, result) = result(captures).fuse() => Some(WorkerResult::Capture { id, result }),
            outcome = result(Some(outcomes)).fuse() => Some(WorkerResult::Paste(outcome)),
            () = timer.fuse() => None,
        }
    }

    fn next(
        &mut self,
        hooks: Option<&async_channel::Receiver<HookEvent>>,
        due: impl FnOnce() -> bool,
    ) -> Option<MenuInput> {
        self.ready
            .pop_front()
            .or_else(|| self.commands.try_recv().ok())
            .or_else(|| (hook_inbox_drained(hooks) && due()).then_some(MenuInput::OmniDeadline))
    }

    /// 먼저 받은 입력과 호출 시점에 대기 중인 입력만 확인한다.
    /// 처리 중 도착한 명령은 남겨 둔 명령 뒤에서 기다린다.
    fn retain_commands(&mut self, mut retain: impl FnMut(&MenuInput) -> bool) {
        let count = self.commands.len();
        self.ready.retain(&mut retain);
        self.ready.extend(
            std::iter::from_fn(|| self.commands.try_recv().ok())
                .take(count)
                .filter(retain),
        );
    }

    fn discard_log(&mut self) {
        self.retain_commands(|event| {
            !matches!(
                event,
                MenuInput::Tracking(
                    TrackingInput::Log { .. }
                        | TrackingInput::LogStatus { .. }
                        | TrackingInput::StartPatch(_)
                )
            )
        });
    }
}

fn saved_at(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = utc_civil(time);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

struct Startup {
    settings: Arc<Settings>,
    saved_settings: Arc<Settings>,
    app_state: RuntimeAppState,
    session: Session,
    files: StartupFiles,
    icons: IconSet,
    notepad: exile_core::state::store::Loaded<exile_core::notepad::NotepadStore>,
    safety: exile_core::state::Loaded<exile_core::state::safety::SafetyHistory>,
    stock: (Vec<u32>, exile_core::anoints::StockLoadStatus),
    check_for_update: bool,
}

struct StartupFiles {
    presets: crate::presets::PresetModel,
    search: SearchStrings,
    templates: TemplateCache,
    watch: Option<(Watcher, async_channel::Receiver<WatchResult>)>,
    copy_files: Option<CopyNoticeFiles>,
    notices: Vec<UiNotice>,
    /// 가이드를 켠 설정인데 파일 오류로 이번 실행만 끄고 시작했다.
    guide_off_by_error: bool,
}

/// 캠페인과 지도 기록은 로그, 전경 전환, 일시정지를 관측한 순서대로 적용한다.
enum TrackingInput {
    LogStatus {
        attachment_id: u64,
        status: LogStatus,
    },
    Log {
        event: LogEvent,
        attachment_id: u64,
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    },
    Foreground {
        attachment_id: u64,
        generation: u64,
        on: bool,
        observed_at: Instant,
        input_age: Option<Duration>,
    },
    TogglePause {
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    },
    StartPatch(Option<String>),
}

enum RuneInput {
    RetryCtrl,
    Scanned(Result<crate::rune_ninja::scan::RuneNinjaScanOutput, String>),
    DebugClose,
}

enum PriceInput {
    Disk(exile_core::stash_ninja::PriceCache),
    Fetched {
        /// 묶음과 그 요청. `results`와 순서가 같다.
        groups: Vec<(exile_core::stash_ninja::GroupId, Arc<str>)>,
        league: String,
        /// 활성 리그를 찾으려고 받은 목록. 받지 못했거나 찾을 필요가 없었으면 `None`이다.
        leagues: Option<(u64, crate::poe_ninja::LeagueList)>,
        results: Vec<crate::poe_ninja::GroupResult>,
    },
    /// 설정 창에서 부른 리그 목록. 받지 못했으면 `None`이다.
    Leagues(u64, Option<crate::poe_ninja::LeagueList>),
}

enum StashInput {
    Disk(
        u64,
        Box<Result<exile_core::stash_ninja::config::Config, String>>,
    ),
    RegexCopied(bool),
    Cursor {
        id: u64,
        point: Option<PhysicalPoint>,
        down: bool,
    },
}

enum OverlayInput {
    EssenceResized,
    NotesSize(Option<PhysicalSize>),
    DebugHeight(u32),
    NotepadHandle(HandleEvent),
    Alarm(WindowId, crate::ui::notepad::AlarmEvent),
    Lab(WindowId, crate::ui::lab::Action),
    Widget(WindowId, Option<WidgetCommand>),
    GemCut(WindowId, String),
    GemCutClose(WindowId),
    GemLinksClose(WindowId),
    Anoints(WindowId, u64, crate::ui::anoints::AnointsEvent),
    MapInfo(WindowId, u64, crate::ui::map_info::MapInfoEvent),
    CheatSheet(WindowId, u64, crate::ui::cheatsheets::CheatSheetEvent),
    MapTracker(WindowId, u64, crate::ui::map_tracker::MapTrackerEvent),
    ItemPicked(WindowId, u64, usize),
    Layout(u64, u64, u8),
    Acquire(u64, u64, AcquireInput),
    Calibration(u64, CalibrateEvent),
}

enum MenuInput {
    Hook {
        event: HookEvent,
        generation: u64,
    },
    Ui {
        event: SearchMenuEvent,
        generation: u64,
    },
    OmniDeadline,
    Guide(GuidePanelEvent),
    Settings(u64, SettingsEvent),
    Apply(ApplyResult),
    SearchSaved {
        strings: SearchStrings,
        saved_at: Instant,
    },
    Reload(WatchResult),
    Overlay(OverlayInput),
    Rune(u64, RuneInput),
    Prices(PriceInput),
    Stash(StashInput),
    PresetsChanged,
    UpdateReady(ReadyUpdate),
    CoastEntered,
    Tracking(TrackingInput),
    /// 맵 메모로 붙일 클립보드 글을 다 읽었다.
    ClipboardNote {
        request: u64,
        read: Result<Option<MapNote>, &'static str>,
    },
    /// 은신처 알림을 확인할 시각이 됐다. [`exile_core::map_events::MapEvents::hideout_due`]의 번호.
    MapEventDue(u64),
    GuideHintLoaded {
        layout: bool,
        request: u64,
        result: Option<crate::ui::guide_hint::LoadedHints>,
    },
    LabLoaded {
        token: u64,
        assets: lab_import::LabAssets,
    },
    LabImport {
        token: u64,
        update: lab_import::ImportUpdate,
    },
    TreeLoaded(TreeLoaded),
    CalibrationSaved {
        id: u64,
        name: String,
        result: Result<TemplateUpdate, String>,
    },
    SlotImport {
        token: ImportToken,
        result: Result<ImportedPob, SlotImportError>,
    },
    TemplatesReloaded(TemplateUpdate),
    NoticeChoice {
        click: ChoiceClick,
        generation: u64,
    },
    CopyNotices {
        outcome: Option<PublishedNotice>,
        notices: Vec<PublishedNotice>,
        completed: Option<CopyNoticeAction>,
    },
    /// 감지만 마쳤다. 앞서 받은 설정 입력을 처리하고 재시작 가능 여부를 확인한다.
    GameSwitch,
}

const WAKE_EVENT_NAME: &str = "Local\\Exile-GPUI-Wake";
const DPI_WARNING: &str = "DPI 설정에 실패했습니다";

const CRASH_NOTICE_KEY: &str = "crash";

fn crash_notice() -> UiNotice {
    UiNotice::new(
        CRASH_NOTICE_KEY,
        "지난번에 앱이 오류로 종료되었습니다. 트레이 메뉴 ‘설정 폴더 열기’의 logs 폴더에 기록이 있습니다",
        NoticeLevel::Error,
    )
}

pub fn run() -> Result<()> {
    let restart_request = restart::take_from_env();
    let wait = restart_request.as_ref().map(|request| {
        let timeout = Duration::from_secs(15);
        match request.created {
            Some(created) => wait_process_instance_exit(request.pid, created, timeout),
            None => exile_platform::process::wait_process_exit(request.pid, timeout),
        }
    });
    let instance = if restart::may_check_single_instance(wait.as_ref())? {
        single_instance("Local\\Exile-GPUI")
            .map_err(|_| PublicStartupError("단일 실행 잠금을 만들지 못했습니다".into()))?
    } else {
        None
    };
    let Some(instance) = instance else {
        if !exile_platform::instance::signal_wake(WAKE_EVENT_NAME) {
            message_box("이미 실행 중입니다");
        }
        return Ok(());
    };
    let dpi_failed = exile_platform::dpi::enable_per_monitor_v2().is_err();
    let home = AppDirs::resolve_home()
        .map_err(|_| PublicStartupError("EXILE_GPUI_HOME 또는 APPDATA가 필요합니다".into()))?;
    let mut settings_notices = Vec::new();
    let mut settings = startup_settings(&home, &mut settings_notices)?;
    let (game, game_source) = startup_game(&home, &settings.paths);
    settings.game = game;
    let dirs = AppDirs::new(home, game);
    dirs.ensure().context(PublicStartupError(
        "사용자 폴더를 준비하지 못했습니다".into(),
    ))?;
    logging::init(&dirs).context(PublicStartupError("로그를 초기화하지 못했습니다".into()))?;
    log::info!(
        "Exile-GPUI {} (빌드 {}) 시작",
        env!("CARGO_PKG_VERSION"),
        logging::BUILD_COMMIT
    );
    log::info!("게임 감지: {} ({game_source})", game.label());
    if dpi_failed {
        log::warn!("{DPI_WARNING}");
    }
    let previous_crash = logging::crash_marker_exists(&dirs.logs);
    if previous_crash {
        log::warn!("지난 실행이 오류로 종료되었습니다");
    }
    let folder = std::env::current_exe().ok().map(AppFolder::new);
    let restarted = restart_request.is_some();
    let restart_section = restart_request.and_then(|request| request.section);
    // 직접 빌드한 앱은 릴리스로 바꾸지 않는다.
    let folder = folder.filter(|_| logging::BUILD_COMMIT != "local");
    let folder = match folder {
        Some(folder) => match switch_to_staged(&folder, restart_section) {
            Ok(true) => return Ok(()),
            Ok(false) => Some(folder),
            // 이번 실행에서 다시 받으면 같은 실패로 재시작을 반복한다.
            Err(notice) => {
                settings_notices.push(notice);
                None
            }
        },
        None => None,
    };
    if restarted && folder.as_ref().is_some_and(AppFolder::was_updated) {
        settings_notices.push(UiNotice::new(
            APP_NOTICE,
            format!("앱을 버전 {}로 업데이트했습니다", env!("CARGO_PKG_VERSION")),
            NoticeLevel::Success,
        ));
    }
    let user_agent = http_identity::user_agent(env!("CARGO_PKG_VERSION"))?;
    let http_client = Arc::new(
        reqwest_client::ReqwestClient::proxy_and_user_agent(None, &user_agent).context(
            PublicStartupError("앱 HTTP 클라이언트를 초기화하지 못했습니다".into()),
        )?,
    );
    let source = datapack_update::PackSource {
        home: dirs.home.clone(),
        game,
        client: Arc::clone(&http_client),
        user_agent: user_agent.clone(),
        release_url: datapack_update::RELEASE_URL.to_owned(),
    };
    let app_source = folder.map(|folder| AppSource {
        folder,
        version: env!("CARGO_PKG_VERSION"),
        client: Arc::clone(&http_client),
        user_agent,
        releases_url: app_update::RELEASES_URL.to_owned(),
    });
    let startup_error = Rc::new(Cell::new(None));
    let game_exe_names = settings.paths.game_exe_names.clone();
    let callback_error = Rc::clone(&startup_error);
    hold_instance(instance, |worker_slot| {
        gpui_platform::application().run(move |cx| {
            cx.set_http_client(http_client);
            if let Err(error) = fonts::register_bundled(cx) {
                log::warn!("내장 글꼴을 등록하지 못했습니다. {error}");
            }
            fonts::install(&settings.ui, cx);
            cx.set_global(TextInputClipboard::platform());
            cx.spawn(async move |cx| {
                let mut initial = Some((settings, settings_notices));
                let ready = pack_startup::prepare(
                    cx,
                    &source,
                    async |cx, view, inputs| {
                        let game = find_game(&game_exe_names).map(|game| game.hwnd);
                        open_startup_window(cx, view, inputs, game).await
                    },
                    || {
                        let (worker, progress) = pack_startup::spawn_prepare(
                            source.clone(),
                            app_source.clone(),
                            initial.take(),
                            previous_crash,
                        );
                        worker_slot.replace(Some(worker));
                        progress
                    },
                    restart::spawn_without_settings,
                )
                .await;
                let launched = match ready {
                    Ok(Some(ready)) => {
                        let previous = app_source.as_ref().map(|app| app.folder.clone());
                        let pack = ready.startup.check_for_update.then_some(source);
                        let progress = (restart_section.is_none()
                            && (app_source.is_some() || pack.is_some()))
                        .then(|| {
                            let (worker, progress) = app_update::spawn_updates(app_source, pack);
                            worker_slot.replace(Some(worker));
                            progress
                        });
                        let wake = create_wake_receiver(WAKE_EVENT_NAME)
                            .inspect_err(|error| {
                                log::warn!("설정 창 호출 이벤트를 만들지 못했습니다. {error}")
                            })
                            .ok();
                        let result = coordinator::start(
                            cx,
                            dirs,
                            *ready.startup,
                            restart_section,
                            wake,
                            progress,
                        )
                        .await;
                        if result.is_ok()
                            && let Some(folder) = previous
                        {
                            cx.background_executor()
                                .spawn(async move {
                                    if let Err(error) = folder.discard_previous() {
                                        log::warn!(
                                            "이전 앱 파일을 지우지 못했습니다 ({:?})",
                                            error.kind()
                                        );
                                    }
                                })
                                .detach();
                        }
                        if let Some(window) = ready.window {
                            window.close(cx);
                        }
                        result
                    }
                    Ok(None) => return cx.update(|cx| cx.quit()),
                    Err(error) => Err(error),
                };
                if let Err(error) = launched {
                    callback_error.set(Some(error));
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    });
    startup_error.take().map_or(Ok(()), Err)
}

/// 받아 둔 새 버전이 있으면 exe를 바꾸고 새 앱을 띄운다. `true`면 지금 프로세스는 끝나야 한다.
fn switch_to_staged(
    folder: &AppFolder,
    section: Option<SettingsSection>,
) -> Result<bool, UiNotice> {
    let swap = match folder.apply_staged(env!("CARGO_PKG_VERSION")) {
        Ok(Some(swap)) => swap,
        Ok(None) => return Ok(false),
        Err(error) => {
            // 옛 exe를 되돌리지 못했으면 온전한 새 exe까지 지우지 않는다.
            if folder.exe().is_file()
                && let Err(error) = folder.discard_staged()
            {
                log::warn!("받아 둔 앱을 지우지 못했습니다 ({:?})", error.kind());
            }
            return Err(swap_failed(folder, &error));
        }
    };
    log::info!("앱 파일을 버전 {}로 바꿨습니다", swap.version);
    match restart::spawn_updated(swap.exe(), section) {
        Ok(()) => {
            if let Err(error) = swap.finish() {
                log::warn!(
                    "앱 업데이트 폴더를 정리하지 못했습니다 ({:?})",
                    error.kind()
                );
            }
            Ok(true)
        }
        Err(error) => {
            if let Err(error) = swap.roll_back() {
                log::error!("이전 앱으로 되돌리지 못했습니다 ({:?})", error.kind());
            }
            Err(swap_failed(folder, &error))
        }
    }
}

fn swap_failed(folder: &AppFolder, error: &io::Error) -> UiNotice {
    log::warn!("받아 둔 앱을 적용하지 못했습니다 ({:?})", error.kind());
    if folder.exe().is_file() {
        return UiNotice::new(
            APP_NOTICE,
            "받아 둔 앱 업데이트를 적용하지 못했습니다. 지금 버전을 계속 사용합니다",
            NoticeLevel::Error,
        );
    }
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    UiNotice::new(
        APP_NOTICE,
        "앱 업데이트에 실패해 실행 파일을 되돌리지 못했습니다",
        NoticeLevel::Error,
    )
    .with_detail(format!(
        "다음에 앱을 켜려면 앱 폴더에서 {} 파일의 이름을 {}로 바꾸세요",
        name(&folder.previous()),
        name(folder.exe())
    ))
}

type WorkerSlot = Rc<RefCell<Option<datapack_update::UpdateWorker>>>;

/// UI가 시작을 포기해도 사용자 파일을 다루는 작업이 끝나야 단일 실행 잠금을 놓는다.
fn hold_instance<G>(guard: G, run_ui: impl FnOnce(WorkerSlot)) {
    let slot = WorkerSlot::default();
    run_ui(Rc::clone(&slot));
    drop(slot.take());
    drop(guard);
}

fn load_startup(
    dirs: &AppDirs,
    saved_settings: Settings,
    mut notices: Vec<UiNotice>,
    prepared: pack_startup::PreparedPack,
) -> Result<Startup> {
    let pack_startup::PreparedPack {
        pack,
        pack_source,
        notices: pack_notices,
        check_for_update,
    } = prepared;
    let settings_failed = notices
        .iter()
        .any(|notice| notice.key == SETTINGS_ERROR_KEY);
    notices.extend(pack_notices);
    let pack = Arc::new(pack);
    if let Some(notice) = old_pack_format_notice(&pack) {
        log::warn!("{}", notice.text);
        notices.push(notice);
    }
    log::info!("{}", startup_pack_summary(&pack, pack_source));
    let guide_dir = (!saved_settings.paths.guide_dir.is_empty())
        .then(|| Path::new(&saved_settings.paths.guide_dir));
    let (mut files, guide) = load_startup_files(
        dirs,
        &pack,
        guide_dir,
        saved_settings.guide.enabled,
        notices,
    );
    // 가이드 파일 오류는 이번 실행에만 반영한다. 설정 창은 저장된 값을 그대로 보인다.
    let saved_settings = Arc::new(saved_settings);
    let mut settings = saved_settings.clone();
    if files.guide_off_by_error {
        Arc::make_mut(&mut settings).guide.enabled = false;
    }
    let icons = IconSet::load(&pack.dir);
    let (app_state, mut session) = restore_startup_session(
        &dirs.game_home,
        &dirs.state.join("app.json"),
        pack,
        guide,
        &settings,
    )?;
    if settings_failed {
        files.notices.extend(session.protect_relocated());
    }
    files.notices.extend(session.take_notices());
    for notice in &app_state.saved.notices {
        files
            .notices
            .push(state_recovery_notice("state-app", notice));
    }
    let stock = exile_core::anoints::load_stock(
        app_state.game,
        &dirs.state.join(exile_core::anoints::STOCK_FILE),
    );
    Ok(Startup {
        settings,
        saved_settings,
        app_state,
        session,
        files,
        icons,
        notepad: exile_core::notepad::NotepadStore::load(
            &dirs.home.join(exile_core::notepad::FILE),
        ),
        safety: exile_core::state::load_or_default(
            &dirs.state.join(exile_core::state::safety::FILE),
        ),
        stock,
        check_for_update,
    })
}

fn startup_pack_summary(pack: &DataPack, source: &str) -> String {
    let patch = pack
        .patch()
        .map_or_else(|_| "형식 오류".to_owned(), |patch| patch.to_string());
    let meta_hash = file_hash(&pack.dir.join("meta.json"));
    format!(
        "데이터 팩: {source} (패치 {patch}, 형식 {}, meta {})",
        pack.meta.format_version,
        meta_hash.as_deref().map_or("읽기 실패", |hash| &hash[..8])
    )
}

fn load_startup_files(
    dirs: &AppDirs,
    pack: &Arc<DataPack>,
    guide_dir: Option<&Path>,
    guide_enabled: bool,
    mut notices: Vec<UiNotice>,
) -> (StartupFiles, Guide) {
    let source_dirs = SourceDirs {
        guide_dir,
        user_dir: &dirs.user_guide,
        pack_dir: &pack.dir,
    };
    let watch = match watch::spawn(WatchConfig {
        guide_dir: guide_dir.map(Path::to_path_buf),
        user_guide: dirs.user_guide.clone(),
        pack_dir: pack.dir.clone(),
        home: dirs.game_home.clone(),
        search_strings_file: dirs.search_strings_file.clone(),
        pack: Arc::clone(pack),
    }) {
        Ok(watch) => Some(watch),
        Err(error) => {
            log::error!("파일 변경 감시 시작 실패: {error}");
            notices.push(UiNotice::new(
                "watch-start",
                "파일 변경 감시를 시작하지 못했습니다. 고친 뒤에는 재시작해야 합니다",
                NoticeLevel::Error,
            ));
            None
        }
    };
    let (search, search_notice) =
        omni::load_search_strings(&dirs.search_strings_file, pack.meta.game);
    notices.extend(search_notice);
    let (templates, template_notices) = crate::calibration_store::load_templates(&dirs.state);
    notices.extend(template_notices);
    let mut guide_off_by_error = false;
    let (guide, warnings) = match load_guide(&source_dirs, pack) {
        Ok(loaded) => loaded,
        Err(diagnostics) if guide_enabled => {
            let errors = || {
                diagnostics
                    .iter()
                    .filter(|d| d.severity == exile_core::Severity::Error)
            };
            let user_copy = errors().any(|d| d.file.starts_with(&dirs.user_guide));
            let source = GuideErrorSource {
                custom_dir: guide_dir.is_some(),
                user_copy: guide_dir.is_none()
                    && !broken_copy_acts(&diagnostics, &dirs.user_guide).is_empty(),
                pack: errors().any(|d| {
                    (!user_copy || d.file.starts_with(&pack.dir))
                        && d.kind != exile_core::DiagnosticKind::ReadBlocked
                }),
                blocked: errors().any(|d| d.kind == exile_core::DiagnosticKind::ReadBlocked),
            };
            log::warn!(
                "가이드 파일 오류로 가이드를 끄고 시작합니다 (진단 {}개)",
                diagnostics.len()
            );
            notices.push(guide_startup_notice(
                &diagnostics_text(&diagnostics),
                source,
            ));
            guide_off_by_error = true;
            (Guide::new(Vec::new()), Vec::new())
        }
        Err(diagnostics) => {
            log::warn!(
                "비활성 가이드를 읽지 못했습니다 (진단 {}개)",
                diagnostics.len()
            );
            (Guide::new(Vec::new()), Vec::new())
        }
    };
    for warning in warnings {
        log::warn!("{}", diagnostics_text(&[warning]));
    }
    let copy_files = guide_dir.is_none().then(|| CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        pack_dir: pack.dir.clone(),
        copies_file: dirs.guide_copies_file.clone(),
    });
    let (presets, preset_notices) = crate::presets::PresetModel::load(&dirs.state);
    notices.extend(preset_notices);
    (
        StartupFiles {
            presets,
            search,
            templates: TemplateCache(templates),
            watch,
            copy_files,
            notices,
            guide_off_by_error,
        },
        guide,
    )
}

#[cfg(test)]
mod instance_tests {
    use super::*;

    struct Lock(Rc<Cell<bool>>);

    impl Drop for Lock {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    fn source(home: &Path, release_url: String) -> datapack_update::PackSource {
        datapack_update::PackSource {
            home: home.to_owned(),
            game: Game::Poe1,
            client: Arc::new(
                reqwest_client::ReqwestClient::proxy_and_user_agent(None, "exile-gpui-test")
                    .unwrap(),
            ),
            user_agent: "exile-gpui-test".into(),
            release_url,
        }
    }

    #[cfg(windows)]
    #[test]
    fn single_instance_is_still_locked_when_the_cancelled_worker_exits() {
        let name = format!("Local\\Exile-GPUI-test-{}", std::process::id());
        let guard = single_instance(&name).unwrap().unwrap();
        let (send, observed) = std::sync::mpsc::channel();
        hold_instance(guard, |slot| {
            let probe = name.clone();
            let (worker, _) = datapack_update::UpdateWorker::spawn::<()>(
                "lock-test",
                move |_, cancelled, _| {
                    let wait = std::future::pending::<Result<()>>();
                    cancelled.wait_for(wait).unwrap_err();
                    send.send(single_instance(&probe).unwrap().is_none())
                        .unwrap();
                },
                |error, _| panic!("{error}"),
            );
            slot.replace(Some(worker));
        });
        assert!(
            observed.recv().unwrap(),
            "작업 종료 전에 두 번째 실행이 허용됐다"
        );
        assert!(single_instance(&name).unwrap().is_some());
    }

    #[test]
    fn instance_lock_outlives_a_ui_that_starts_no_update() {
        let released = Rc::new(Cell::new(false));
        hold_instance(Lock(Rc::clone(&released)), |_| {
            assert!(
                !released.get(),
                "앱이 도는 동안 두 번째 실행을 막지 못합니다"
            );
        });
        assert!(released.get());
    }

    #[test]
    fn instance_lock_outlives_the_update_worker() {
        let home = tempfile::tempdir().unwrap();
        let released = Rc::new(Cell::new(false));
        let mut states = None;
        hold_instance(Lock(Rc::clone(&released)), |slot| {
            let (worker, progress) = app_update::spawn_updates(
                None,
                Some(source(home.path(), "http://127.0.0.1:9/".into())),
            );
            *slot.borrow_mut() = Some(worker);
            states = Some(progress.states);
            assert!(!released.get());
        });
        assert!(released.get());
        // 작업 스레드가 끝나야 보내는 쪽이 닫힌다.
        assert!(
            states.unwrap().is_closed(),
            "업데이트 작업이 아직 돌고 있습니다"
        );
    }

    #[test]
    fn instance_lock_outlives_a_pack_attempt_the_ui_abandoned() {
        // 연결은 받지만 답하지 않아 준비 작업이 목록을 기다린다.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let home = tempfile::tempdir().unwrap();
        let released = Rc::new(Cell::new(false));
        let mut abandoned = None;
        hold_instance(Lock(Rc::clone(&released)), |slot| {
            let source = source(
                home.path(),
                format!("http://{}/", server.local_addr().unwrap()),
            );
            let (worker, progress) = pack_startup::spawn_prepare(
                source,
                None,
                Some((Settings::default(), Vec::new())),
                false,
            );
            *slot.borrow_mut() = Some(worker);
            assert!(matches!(
                progress.states.recv_blocking(),
                Ok(pack_startup::PackEvent::Progress(_))
            ));
            abandoned = Some(progress.states);
        });
        assert!(released.get());
        let events = abandoned.unwrap();
        assert!(events.is_closed(), "준비 작업이 아직 돌고 있습니다");
        assert!(matches!(
            events.try_recv(),
            Ok(pack_startup::PackEvent::Finished(Ok(None)))
        ));
    }
}

#[cfg(test)]
mod startup_privacy_tests {
    use super::*;

    #[test]
    fn pack_startup_log_omits_pack_path_and_invalid_patch_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut pack = DataPack::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini"),
            Game::Poe1,
        )
        .unwrap();
        pack.dir = dir.path().join("private-dir-xyz");
        std::fs::create_dir(&pack.dir).unwrap();
        std::fs::write(pack.dir.join("meta.json"), b"{}").unwrap();
        let log_text = startup_pack_summary(&pack, "번들");
        assert!(log_text.contains("번들"));
        assert!(log_text.contains(&format!("패치 {}", pack.meta.patch)));
        assert!(log_text.contains("meta 44136fa3"));
        assert!(!log_text.contains("private-dir-xyz"));

        pack.meta.patch = "secret-macro-val".into();
        let log_text = startup_pack_summary(&pack, "[paths] datapack_dir");
        assert!(log_text.contains("패치 형식 오류"));
        assert!(!log_text.contains("secret-macro-val"));
    }
}
