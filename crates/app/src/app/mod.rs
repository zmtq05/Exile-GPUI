mod coordinator;
mod guide_mover;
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
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result};
use exile_core::{
    Diagnostic,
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
    input::{ActionKey, ActionPhase, OmniProfile},
    log::LogEvent,
    search_strings::SearchStrings,
    settings::Settings,
    state::store::utc_civil,
    state::{AppState, Loaded, to_json_bytes},
};
use exile_platform::{
    game::find_game,
    hook::HookEvent,
    instance::{message_box, single_instance},
    mouse_pos::cursor_physical,
    process::wait_process_exit,
};
use gpui::WindowId;

use crate::{
    capture_worker::{CaptureResult, DetectTarget},
    datapack_update,
    dirs::AppDirs,
    logging,
    omni::{self, MenuState, TemplateCache, TemplateUpdate},
    overlay::open_startup_window,
    paste::PasteOutcome,
    restart,
    save_queue::{SaveQueue, SaveTracker},
    session::{CopyNoticeAction, DisplayedStep, NoticeLevel, Session, UiNotice},
    slots::{ImportToken, ImportedPob},
    startup_messages::{GuideErrorSource, guide_startup_notice},
    tree_cache::TreeLoaded,
    ui::{
        acquire_popup::Input as AcquireInput,
        calibrate::CalibrateEvent,
        fonts,
        icon_set::IconSet,
        menu_widget::WidgetCommand,
        search_menu::SearchMenuEvent,
        text_input::TextInputClipboard,
        toast::{ChoiceClick, PublishedNotice},
    },
    watch::{self, WatchConfig, WatchResult, Watcher, diagnostics_text},
};

use pumps::{CopyNoticeFiles, DebugRecording, broken_copy_acts};
use startup::{enqueue_slots, old_pack_format_notice, restore_startup_session};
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

struct RuntimeAppState {
    game: Game,
    saved: Loaded<AppState>,
    guide_open: bool,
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
            || session.in_town()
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

impl RuntimeAppState {
    fn guide_visible(&self, session: &Session) -> bool {
        self.guide_open && !session.guide_paused()
    }

    fn next_menu_input(
        &mut self,
        mut next: impl FnMut() -> Option<MenuInput>,
        attached: Option<&Settings>,
        epoch: &omni::ForegroundEpoch,
        foreground: impl Fn() -> bool,
        hook: Option<&dyn DebugRecording>,
        guide_paused: bool,
    ) -> Option<MenuInput> {
        while let Some(event) = next() {
            if let MenuInput::Omni(OmniInput { generation, .. })
            | MenuInput::LayoutAction { generation, .. }
            | MenuInput::Acquire { generation, .. }
            | MenuInput::Hook {
                event: HookEvent::Digit { .. } | HookEvent::StashKey { .. },
                generation,
            } = &event
                && (attached.is_none() || !epoch.accepts(*generation) || !foreground())
            {
                continue;
            }
            if let MenuInput::Hook {
                event: HookEvent::Action { action, .. },
                generation,
            } = &event
            {
                if !attached.is_some_and(|settings| action.key.enabled(settings))
                    || !epoch.accepts(*generation)
                    || !foreground()
                {
                    continue;
                }
                use ActionKey::*;
                let pressed = action.phase == ActionPhase::Press;
                let input = match action.key {
                    ToggleGuide | ToggleDebug if !pressed => continue,
                    ToggleGuide if guide_paused => return Some(MenuInput::CoastEntered),
                    ToggleGuide => {
                        self.guide_open = !self.guide_open;
                        self.guide_fade = GuideFadeWatch::default();
                        continue;
                    }
                    ToggleDebug => {
                        self.toggle_debug(hook);
                        continue;
                    }
                    ToggleNotepad => MenuInput::ToggleNotepad,
                    ToggleAlarm => MenuInput::ToggleAlarm,
                    MenuWidget => MenuInput::ToggleMenuWidget {
                        generation: *generation,
                    },
                    ToggleAnoints => MenuInput::ToggleAnoints,
                    ToggleCheatSheet => MenuInput::ToggleCheatSheet,
                    ToggleMapTracker => MenuInput::ToggleMapTracker,
                    PortalReminder => MenuInput::PortalReminder,
                    GuidePrev | GuideNext | GuideHint | ZoneLayout | Omni | RuneNinjaDebug
                    | Universal | ToggleGuideSelect | ToggleSettings | MapInfoRecall
                    | FastTravel | CustomMacros | TreePrev | TreeNext | TreeAscendancy(_)
                    | TreeOverview | TreeHide | TreeClose | WheelExit => return Some(event),
                };
                if pressed {
                    return Some(input);
                }
                continue;
            }
            return Some(event);
        }
        if self.tray_calibration && attached.is_some() && foreground() {
            self.tray_calibration = false;
            return Some(MenuInput::Ui {
                event: SearchMenuEvent::Calibrate,
                generation: epoch.current(),
            });
        }
        None
    }

    fn toggle_debug(&mut self, hook: Option<&dyn DebugRecording>) -> bool {
        self.debug_open = !self.debug_open;
        if let Some(hook) = hook {
            hook.set_debug(self.debug_open);
        }
        self.debug_open
    }

    fn save_guide_rect(
        &mut self,
        rect: Option<PhysicalRect>,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        let rects = &mut self.saved.value.window_rects;
        match rect {
            Some(rect) => {
                rects.insert("guide".into(), rect.into());
            }
            None => {
                rects.remove("guide")?;
            }
        }
        self.save_placement(active_slot, file, queue)
    }

    fn save_placement(
        &mut self,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        self.saved.value.active_slot = active_slot;
        queue
            .filter(|_| self.saved.writable)
            .map(|queue| queue.request(file.to_owned(), to_json_bytes(&self.saved.value)))
    }

    fn enqueue_shutdown(
        &mut self,
        session: &mut Session,
        home: &Path,
        app_file: &Path,
        queue: &SaveQueue,
        tracker: &mut SaveTracker,
    ) -> Option<u64> {
        enqueue_slots(session, home, queue, tracker, true);
        self.saved.value.active_slot = session.active_slot();
        self.saved
            .writable
            .then(|| queue.request(app_file.to_owned(), to_json_bytes(&self.saved.value)))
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

#[derive(Clone, Copy)]
struct OmniInput {
    pub(crate) debug_chord: bool,
    phase: ActionPhase,
    at: u32,
    generation: u64,
}

impl OmniInput {
    fn rune_debug(self, game: Game, s: &exile_core::settings::RuneNinjaSettings) -> bool {
        game == Game::Poe2 && s.enabled && s.troubleshoot && self.debug_chord
    }
}
struct OmniBarriers {
    modifiers: omni::OmniModifiers,
    debug: bool,
    calibrating: bool,
    selector_open: bool,
    links_open: bool,
    fallback: omni::Fallback,
}

enum OmniCommand {
    CloseLinks,
    CloseSelector,
    ResetPaste,
    SkipCopy(u64),
    Copy(u64),
    Detect {
        id: u64,
        targets: Vec<DetectTarget>,
        client_size: (u32, u32),
    },
}

fn route_omni_press(
    menu: &mut MenuState,
    input: OmniInput,
    cursor: Option<PhysicalPoint>,
    barriers: OmniBarriers,
    (search, templates): (&SearchStrings, &TemplateCache),
    context: impl FnOnce() -> Result<CaptureContext, String>,
    mut submit: impl FnMut(OmniCommand),
) -> bool {
    let profile = match input.phase {
        ActionPhase::Press => OmniProfile::Immediate,
        ActionPhase::Pending => OmniProfile::ShortLong,
        _ => return false,
    };
    if barriers.calibrating {
        return true;
    }
    if barriers.selector_open {
        if barriers.fallback == omni::Fallback::GuideSelect {
            submit(OmniCommand::CloseSelector);
        }
        return true;
    }
    let close_menu = menu.close_menu_for_omni();
    if barriers.links_open {
        submit(OmniCommand::CloseLinks);
    }
    submit(OmniCommand::ResetPaste);
    if close_menu || barriers.links_open {
        return true;
    }
    let id = menu.begin_omni(
        input.generation,
        profile,
        input.at,
        barriers.fallback,
        cursor,
        barriers.modifiers,
    );
    submit(if barriers.debug {
        OmniCommand::SkipCopy(id)
    } else {
        OmniCommand::Copy(id)
    });
    let context = context();
    let client_size = context.as_ref().ok().map(|context| context.client_size);
    if let Some(targets) = menu.prepare_detection(context, search, templates) {
        submit(OmniCommand::Detect {
            id,
            targets,
            client_size: client_size.expect("감지 맥락"),
        });
    }
    true
}

fn hook_inbox_drained(hooks: Option<&async_channel::Receiver<HookEvent>>) -> bool {
    hooks.is_none_or(async_channel::Receiver::is_empty)
}

enum WorkerResult {
    Capture { id: u64, result: CaptureResult },
    Paste(PasteOutcome),
}

/// 이미 받은 입력은 송신 채널로 돌려보내지 않는다. 후속 동작만 맨 앞에 놓는다.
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

    /// 기존 명령을 다 비운 뒤 대기 중이던 결과 한 건을 다음 회차로 넘긴다.
    fn worker_after_commands(
        &self,
        captures: Option<&async_channel::Receiver<(u64, CaptureResult)>>,
        outcomes: &async_channel::Receiver<PasteOutcome>,
    ) -> Option<WorkerResult> {
        if !self.ready.is_empty() || !self.commands.is_empty() {
            return None;
        }
        if let Some((id, result)) = captures.and_then(|rx| rx.try_recv().ok()) {
            return Some(WorkerResult::Capture { id, result });
        }
        outcomes.try_recv().ok().map(WorkerResult::Paste)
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
    fn retain_tracking(&mut self, mut keep: impl FnMut(&TrackingInput) -> bool) {
        let count = self.commands.len();
        let mut retain = |event: &MenuInput| {
            let MenuInput::Tracking(input) = event else {
                return true;
            };
            keep(input)
        };
        self.ready.retain(&mut retain);
        self.ready.extend(
            std::iter::from_fn(|| self.commands.try_recv().ok())
                .take(count)
                .filter(retain),
        );
    }

    fn discard_log(&mut self) {
        self.retain_tracking(|input| match input {
            TrackingInput::Log { .. } | TrackingInput::StartPatch(_) => false,
            TrackingInput::Foreground { .. } | TrackingInput::TogglePause { .. } => true,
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
    qol: crate::ui::notepad::QolModel,
    stock: (Vec<u32>, exile_core::anoints::StockLoadStatus),
    check_for_update: bool,
}

struct StartupFiles {
    presets: crate::presets::PresetModel,
    search: SearchStrings,
    watch: Option<(Watcher, async_channel::Receiver<WatchResult>)>,
    copy_files: Option<CopyNoticeFiles>,
    notices: Vec<UiNotice>,
    /// 가이드를 켠 설정인데 파일 오류로 이번 실행만 끄고 시작했다.
    guide_off_by_error: bool,
}

/// 캠페인과 지도 기록은 로그, 전경 전환, 일시정지를 관측한 순서대로 적용한다.
enum TrackingInput {
    Log {
        event: LogEvent,
        attachment_id: u64,
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    },
    Foreground {
        attachment_id: u64,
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

enum MenuInput {
    RuneCtrlRetry(u64),
    RuneNinjaScanned(
        u64,
        Result<crate::rune_ninja::scan::RuneNinjaScanOutput, String>,
    ),
    RuneNinjaPricesLoaded(u64, Result<exile_core::rune_ninja::PriceSnapshot, String>),
    RuneNinjaLeaguesLoaded(u64, Vec<exile_core::rune_ninja::NinjaLeague>),
    RuneNinjaDisk(u64, crate::rune_ninja::economy::EconomyCache),
    RuneNinjaDebugClose(u64),
    StashNinjaDisk(
        u64,
        exile_core::stash_ninja::PriceCache,
        Result<exile_core::stash_ninja::config::Config, String>,
    ),
    /// 북마크 정규식을 클립보드에 넣은 결과.
    StashNinjaRegexCopied(bool),
    /// 설정 창에서 고친 창고 시세 탭 설정. 상류처럼 바로 반영하고 저장한다.
    StashNinjaEdit(exile_core::stash_ninja::config::Edit),
    StashNinjaPrices {
        group: String,
        request: Arc<str>,
        league: Arc<str>,
        /// 빈 설정으로 리그 목록에서 확인한 리그인지. 목록을 못 받아 Standard로 대신했으면 `false`.
        confirmed: bool,
        result: Result<std::collections::BTreeMap<String, exile_core::stash_ninja::Price>, String>,
    },
    /// 화면 물리 좌표와 왼쪽 버튼.
    StashNinjaCursor {
        id: u64,
        point: Option<PhysicalPoint>,
        down: bool,
    },
    PresetsChanged,
    DatapackReady {
        patch: String,
    },
    CoastEntered,
    Tracking(TrackingInput),
    /// 은신처 알림을 확인할 시각이 됐다. [`exile_core::map_events::MapEvents::hideout_due`]의 번호.
    MapEventDue(u64),
    GuideReload(Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>),
    GuideSize(PhysicalSize),
    GuideDragStart(PhysicalPoint),
    GuideResetPosition,
    GuideTimer {
        reset: bool,
    },
    NotesSize(Option<PhysicalSize>),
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
    LabAction {
        window: WindowId,
        action: crate::ui::lab::Action,
    },
    LayoutAction {
        window: u64,
        generation: u64,
        action: crate::ui::guide_hint::LayoutAction,
    },
    DebugHeight(u32),
    TreeLoaded(TreeLoaded),
    Omni(OmniInput),
    OmniDeadline,
    MapInfo {
        window_id: WindowId,
        generation: u64,
        event: crate::ui::map_info::MapInfoEvent,
    },
    ToggleAnoints,
    ToggleMenuWidget {
        generation: u64,
    },
    ToggleNotepad,
    ToggleAlarm,
    CloseAlarm(WindowId),
    CloseAnoints {
        window_id: gpui::WindowId,
        generation: u64,
    },
    ToggleCheatSheet,
    CheatSheet {
        window_id: WindowId,
        generation: u64,
        event: crate::ui::cheatsheets::CheatSheetEvent,
    },
    ToggleMapTracker,
    /// 게임 포털 키. 키는 게임에도 그대로 전달된다.
    PortalReminder,
    MapTracker {
        window_id: WindowId,
        generation: u64,
        event: crate::ui::map_tracker::MapTrackerEvent,
    },
    MapNote(crate::ui::map_tracker::MapNoteAction),
    Hook {
        event: HookEvent,
        generation: u64,
    },
    Ui {
        event: SearchMenuEvent,
        generation: u64,
    },
    ItemPicked {
        window: WindowId,
        index: usize,
        generation: u64,
    },
    MenuWidgetPicked {
        window: WindowId,
        command: Option<WidgetCommand>,
    },
    GemCutSearch {
        window: WindowId,
        pattern: String,
    },
    Acquire {
        id: u64,
        event: AcquireInput,
        generation: u64,
    },
    Calibration {
        event: CalibrateEvent,
        generation: u64,
    },
    CalibrationSaved {
        id: u64,
        name: String,
        result: Result<TemplateUpdate, String>,
    },
    SlotImport {
        origin: ImportOrigin,
        token: ImportToken,
        result: Result<ImportedPob, SlotImportError>,
    },
    SearchReloaded(Result<SearchStrings, UiNotice>),
    TemplatesReloaded(TemplateUpdate),
    GuideReloadFailed,
    NoticeChoice {
        click: ChoiceClick,
        generation: u64,
    },
    CopyNotices {
        outcome: Option<PublishedNotice>,
        notices: Vec<PublishedNotice>,
        completed: Option<CopyNoticeAction>,
    },
    SettingsClose(u64),
    SettingsCalibrate {
        id: u64,
        list_id: String,
        test: bool,
    },
    /// 감지만 마쳤다. 앞서 받은 설정 입력을 처리하고 재시작 가능 여부를 확인한다.
    GameSwitch,
    RestartStarted,
    /// 설정 창이 재시작 없이 반영할 설정을 저장했다.
    SettingsApplied,
    /// 설정 창이 게임 설정 파일에서 포털·패시브 트리 키를 다시 읽었다.
    GameKeysRead {
        game: Game,
        keys: exile_core::game_config::GameKeys,
    },
}

const DPI_WARNING: &str = "DPI 설정에 실패했습니다";

const CRASH_NOTICE_KEY: &str = "crash";

fn crash_notice() -> UiNotice {
    UiNotice::new(
        CRASH_NOTICE_KEY,
        "지난번에 앱이 오류로 종료되었습니다. 트레이 메뉴 '설정 폴더 열기'의 logs 폴더에 기록이 있습니다",
        NoticeLevel::Error,
    )
}

pub fn run() -> Result<()> {
    let restart_request = restart::take_from_env();
    let wait = restart_request
        .as_ref()
        .map(|request| wait_process_exit(request.pid, Duration::from_secs(15)));
    let instance = if restart::may_check_single_instance(wait.as_ref())? {
        single_instance("Local\\Exile-GPUI")
            .map_err(|_| PublicStartupError("단일 실행 잠금을 만들지 못했습니다".into()))?
    } else {
        None
    };
    let Some(instance) = instance else {
        message_box("이미 실행 중입니다");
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
        user_agent,
        release_url: datapack_update::RELEASE_URL.to_owned(),
    };
    let restart_section = restart_request.and_then(|request| request.section);
    let startup_error = Rc::new(Cell::new(None));
    let game_exe_names = settings.paths.game_exe_names.clone();
    let callback_error = Rc::clone(&startup_error);
    hold_instance(instance, |worker_slot| {
        gpui_platform::application().run(move |cx| {
            cx.set_http_client(http_client);
            fonts::install(&settings.ui, cx);
            cx.set_global(TextInputClipboard::platform());
            cx.spawn(async move |cx| {
                let mut initial = Some((settings, settings_notices));
                let ready = pack_startup::prepare(
                    cx,
                    &source,
                    |cx, view, inputs| {
                        let game = find_game(&game_exe_names).map(|game| game.hwnd);
                        open_startup_window(cx, view, inputs, game)
                    },
                    || {
                        let (worker, control, events) = pack_startup::spawn_prepare(
                            source.clone(),
                            initial.take(),
                            previous_crash,
                        );
                        worker_slot.replace(Some(worker));
                        (control, events)
                    },
                )
                .await;
                let launched = match ready {
                    Ok(Some(ready)) => {
                        let progress = (ready.startup.check_for_update
                            && restart_section.is_none())
                        .then(|| {
                            let (worker, progress) = source.spawn_update();
                            worker_slot.replace(Some(worker));
                            progress
                        });
                        let result = cx.update(|cx| {
                            coordinator::start(
                                cx,
                                dirs,
                                *ready.startup,
                                restart_section,
                                progress,
                                Rc::clone(&callback_error),
                            )
                        });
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
        qol: crate::ui::notepad::QolModel::load(dirs.home.join(exile_core::notepad::FILE)),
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
                "파일 변경 감시를 시작하지 못했습니다. 고친 뒤에는 다시 켜야 합니다",
                NoticeLevel::Error,
            ));
            None
        }
    };
    let (search, search_notice) =
        omni::load_search_strings(&dirs.search_strings_file, pack.meta.game);
    notices.extend(search_notice);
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
                pack: !user_copy || errors().any(|d| d.file.starts_with(&pack.dir)),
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
        use futures::{executor::block_on, future::Abortable};

        let name = format!("Local\\Exile-GPUI-test-{}", std::process::id());
        let guard = single_instance(&name).unwrap().unwrap();
        let (send, observed) = std::sync::mpsc::channel();
        hold_instance(guard, |slot| {
            let (control, registration) = datapack_update::UpdateControl::new();
            let probe = name.clone();
            let thread = std::thread::spawn(move || {
                let wait = Abortable::new(std::future::pending::<()>(), registration);
                block_on(wait).unwrap_err();
                send.send(single_instance(&probe).unwrap().is_none())
                    .unwrap();
            });
            slot.replace(Some(datapack_update::UpdateWorker::new(
                Arc::new(control),
                Some(thread),
            )));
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
            let (worker, progress) =
                source(home.path(), "http://127.0.0.1:9/".into()).spawn_update();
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
            let (worker, _, events) =
                pack_startup::spawn_prepare(source, Some((Settings::default(), Vec::new())), false);
            *slot.borrow_mut() = Some(worker);
            assert!(matches!(
                events.recv_blocking(),
                Ok(pack_startup::PackEvent::Progress(_))
            ));
            abandoned = Some(events);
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
