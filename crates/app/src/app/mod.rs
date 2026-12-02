mod coordinator;
mod item_menu;
mod lab_import;
mod menu_widget;
mod pumps;
mod settings_door;
mod slots;
mod windows;

#[cfg(test)]
mod tests;

pub use slots::{ImportOrigin, SlotImportError, SlotOverlay, read_slot_clipboard};
pub use windows::{PanelVisibility, PanelVisibilityInput, panel_visibility};

use std::{
    cell::Cell,
    collections::BTreeMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result};
use exile_core::{
    Diagnostic,
    datapack::{DATAPACK_FORMAT, DataPack, LoadError},
    detect::CaptureContext,
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect},
    guide::{
        Guide,
        sources::{SourceDirs, file_hash, load_guide},
    },
    guide_fade::GuideFade,
    http_identity,
    input::{ActionKey, ActionPhase, OmniProfile},
    log::LogEvent,
    paths,
    search_strings::SearchStrings,
    settings::{DEFAULT_SETTINGS_TOML, Paths, Settings},
    state::store::utc_civil,
    state::{AppState, Loaded, SlotState, load_or_default, slot_path, to_json_bytes},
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
    dirs::{AppDirs, migrate_legacy_poe1},
    logging,
    omni::{self, MenuState, TemplateCache, TemplateUpdate},
    paste::PasteOutcome,
    restart,
    save_queue::{SaveQueue, SaveTracker},
    session::{DisplayedStep, NoticeAction, NoticeLevel, Session, UiNotice},
    slots::{ImportToken, ImportedPob, SlotBank},
    tree_cache::TreeLoaded,
    ui::{
        acquire_popup::Input as AcquireInput,
        calibrate::CalibrateEvent,
        fonts,
        icon_set::IconSet,
        menu_widget::WidgetCommand,
        search_menu::SearchMenuEvent,
        settings_window::SettingsSection,
        toast::{ChoiceClick, PublishedNotice},
    },
    watch::{self, WatchConfig, WatchResult, Watcher, diagnostics_text},
};

use pumps::{CopyNoticeFiles, DebugRecording};

fn load_slots(home: &Path) -> Result<BTreeMap<u8, Loaded<SlotState>>> {
    let mut loaded = BTreeMap::new();
    for slot in 1..=9 {
        let path = slot_path(home, slot)?;
        if path.try_exists().unwrap_or(true) {
            loaded.insert(slot, load_or_default::<SlotState>(&path));
        }
    }
    Ok(loaded)
}

fn restore_slot_bank(
    home: &Path,
    active_slot: u8,
    pack: &DataPack,
    guide: &Guide,
) -> Result<SlotBank> {
    SlotBank::new(load_slots(home)?, active_slot, pack, guide).map_err(anyhow::Error::msg)
}

fn restore_startup_session(
    home: &Path,
    app_state_path: &Path,
    pack: Arc<DataPack>,
    guide: Guide,
    settings: &Settings,
) -> Result<(RuntimeAppState, Session)> {
    let mut app_state = load_or_default::<AppState>(app_state_path);
    let bank = restore_slot_bank(home, app_state.value.active_slot, &pack, &guide)?;
    let session =
        Session::new(pack, guide, bank, settings).map_err(|notice| anyhow::anyhow!(notice.text))?;
    app_state.value.active_slot = session.active_slot();
    Ok((
        RuntimeAppState {
            game: session.game(),
            saved: app_state,
            guide_open: true,
            guide_fade: GuideFadeWatch::default(),
            debug_open: settings.debug.panel,
            tray_calibration: false,
        },
        session,
    ))
}

fn enqueue_slots(
    session: &mut Session,
    home: &Path,
    queue: &SaveQueue,
    tracker: &mut SaveTracker,
    final_save: bool,
) {
    for removal in session.take_slot_removals() {
        let path = slot_path(home, removal.slot).expect("valid slot");
        let generation = queue.remove(path.clone());
        tracker.record(path, generation, removal.slot, removal.epoch);
    }
    let snapshots = if final_save {
        session.final_slot_saves()
    } else {
        session.take_slot_saves()
    };
    for snapshot in snapshots {
        let path = slot_path(home, snapshot.slot).expect("valid slot");
        let generation = queue.request(path.clone(), snapshot.bytes);
        tracker.record(path, generation, snapshot.slot, snapshot.epoch);
    }
}

fn load_settings(path: &Path, notices: &mut Vec<UiNotice>) -> Settings {
    let parsed = std::fs::read_to_string(path)
        .map_err(|error| format!("{}: {error}", path.display()))
        .and_then(|text| {
            Settings::parse_with_warning(path, &text)
                .map_err(|d| format!("{}:{}: {}", d.file.display(), d.line, d.message))
        });
    match parsed {
        Ok((settings, warning)) => {
            if let Some(message) = warning {
                log::warn!("{message}");
            }
            settings
        }
        Err(error) => {
            notices.push(UiNotice::new(
                "settings",
                format!("설정을 읽지 못해 기본값을 사용합니다\n{error}"),
                NoticeLevel::Error,
            ));
            Settings::default()
        }
    }
}

pub(crate) fn startup_settings(home: &Path, notices: &mut Vec<UiNotice>) -> Result<Settings> {
    migrate_legacy_poe1(home).context("PoE1 사용자 파일을 이전하지 못했습니다")?;
    let file = AppDirs::settings_path(home);
    if !file.exists() {
        std::fs::create_dir_all(home)?;
        std::fs::write(&file, DEFAULT_SETTINGS_TOML)?;
    }
    Ok(load_settings(&file, notices))
}

pub(crate) fn startup_game(home: &Path, paths: &Paths) -> (Game, &'static str) {
    if let Some(game) = find_game(&paths.game_exe_names).and_then(|game| game.install_game_guess())
    {
        return (game, "실행 중인 게임 프로세스");
    }
    if let Some(game) = paths::install_game(Path::new(&paths.game_dir)) {
        return (game, "설정 [paths] game_dir");
    }
    if let Ok(token) = std::fs::read_to_string(AppDirs::last_game_path(home))
        && let Some(game) = Game::from_token(token.trim())
    {
        return (game, "지난 감지");
    }
    (Game::Poe1, "기본값")
}

fn executable_directory() -> Result<PathBuf> {
    let mut exe = std::env::current_exe()?;
    anyhow::ensure!(exe.pop(), "실행 파일 폴더가 없습니다");
    Ok(exe)
}

pub(crate) fn default_pack_directory(dirs: &AppDirs, game: Game) -> Result<PathBuf> {
    Ok(paths::datapack_dir(
        &executable_directory()?,
        &dirs.home,
        game,
    ))
}

pub(crate) fn load_startup_pack<'a>(
    default_dir: &'a Path,
    override_dir: Option<&'a Path>,
    game: Game,
) -> (&'a Path, Result<DataPack, LoadError>) {
    if let Some(dir) = override_dir.filter(|dir| *dir != default_dir) {
        match DataPack::load(dir, game) {
            Err(error @ LoadError::GameMismatch { .. }) => {
                log::warn!("[paths] datapack_dir를 무시합니다: {error}");
            }
            result => return (dir, result),
        }
    }
    (default_dir, DataPack::load(default_dir, game))
}

fn startup_pack_error(
    error: LoadError,
    pack_dir: &Path,
    exe_dir: &Path,
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> anyhow::Error {
    match error {
        LoadError::Missing { .. } => {
            let folder = paths::datapack_dir_name(game);
            let bundled = exe_dir.join(folder);
            if pack_dir == bundled {
                let mut advice = format!(
                    "실행 파일 옆 {} 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요",
                    bundled.display(),
                );
                if override_dir == Some(bundled.as_path()) {
                    advice.push_str(". 이 폴더를 지울 때는 [paths] datapack_dir 설정도 비우세요");
                }
                return anyhow::Error::new(error).context(advice);
            }
            let mut advice = format!(
                "데이터 팩을 다음 위치 중 한 곳에 풀어 넣으세요: {} 또는 {}",
                bundled.display(),
                home.join(folder).display(),
            );
            if let Some(dir) = override_dir {
                let _ = write!(
                    advice,
                    ". [paths] datapack_dir가 지정되어 있으므로 {}에 풀어 넣거나 설정을 비우고 위 위치를 사용하세요",
                    dir.display(),
                );
            }
            anyhow::Error::new(error).context(advice)
        }
        LoadError::NewerFormat { .. } => anyhow::Error::new(error).context(
            "이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요",
        ),
        _ => error.into(),
    }
}

fn old_pack_format_notice(pack: &DataPack) -> Option<UiNotice> {
    let found = pack.meta.format_version;
    (found < DATAPACK_FORMAT).then(|| {
        UiNotice::new(
            "datapack-format",
            format!(
                "데이터 팩 형식 {found}은 이 프로그램의 형식 {DATAPACK_FORMAT}보다 오래되었습니다. 아이템 링크 메뉴가 비어 있을 수 있으니 새 데이터 팩으로 교체하세요"
            ),
            NoticeLevel::Info,
        )
    })
}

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

        let hold = hold || cursor_inside || session.in_town();
        let (visible, deadline) = self.fade.update(now, timeout, hold, page_changed);
        let next = deadline.map_or(next_cursor_check, |deadline| {
            deadline.min(next_cursor_check)
        });
        (visible, Some(next))
    }
}

impl RuntimeAppState {
    fn next_menu_input(
        &mut self,
        mut next: impl FnMut() -> Option<MenuInput>,
        attached: bool,
        epoch: &omni::ForegroundEpoch,
        foreground: impl Fn() -> bool,
        hook: Option<&dyn DebugRecording>,
    ) -> Option<MenuInput> {
        while let Some(event) = next() {
            if let MenuInput::Omni(input) = &event
                && (!attached || !epoch.accepts(input.generation) || !foreground())
            {
                continue;
            }
            if let MenuInput::Hook {
                event: HookEvent::Action { action, .. },
                generation,
            } = &event
            {
                if !attached || !epoch.accepts(*generation) || !foreground() {
                    continue;
                }
                if action.key == ActionKey::ToggleCheatSheet {
                    if action.phase == ActionPhase::Press {
                        return Some(MenuInput::ToggleCheatSheet);
                    }
                    continue;
                }
                if action.key == ActionKey::ToggleMapTracker {
                    if action.phase == ActionPhase::Press {
                        return Some(MenuInput::ToggleMapTracker);
                    }
                    continue;
                }
                if action.key == ActionKey::ToggleGuide {
                    if action.phase == ActionPhase::Press {
                        self.guide_open = !self.guide_open;
                        self.guide_fade = GuideFadeWatch::default();
                    }
                    continue;
                }
                if action.key == ActionKey::ToggleDebug {
                    if action.phase == ActionPhase::Press {
                        self.toggle_debug(hook);
                    }
                    continue;
                }
            }
            return Some(event);
        }
        if self.tray_calibration && attached && foreground() {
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

    fn save_tree_rect(
        &mut self,
        rect: PhysicalRect,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        self.saved
            .value
            .window_rects
            .insert("tree".into(), rect.into());
        self.saved.value.active_slot = active_slot;
        queue
            .filter(|_| self.saved.writable)
            .map(|queue| queue.request(file.to_owned(), to_json_bytes(&self.saved.value)))
    }

    fn save_tree_rect_and_scale(
        &mut self,
        rect: PhysicalRect,
        scale: u8,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        self.saved
            .value
            .window_rects
            .insert("tree".into(), rect.into());
        self.saved.value.tree_scale = scale;
        self.saved.value.active_slot = active_slot;
        queue
            .filter(|_| self.saved.writable)
            .map(|queue| queue.request(file.to_owned(), to_json_bytes(&self.saved.value)))
    }

    fn save_tree_opacity(
        &mut self,
        opacity: u8,
        active_slot: u8,
        file: &Path,
        queue: Option<&SaveQueue>,
    ) -> Option<u64> {
        self.saved.value.tree_opacity = opacity;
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
    if session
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
    phase: ActionPhase,
    at: u32,
    generation: u64,
}

struct OmniBarriers {
    calibrating: bool,
    selector_open: bool,
    links_open: bool,
    fallback: omni::Fallback,
}

enum OmniCommand {
    CloseLinks,
    CloseSelector,
    ResetPaste,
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
    );
    submit(OmniCommand::Copy(id));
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

fn request_cheatsheet_open(pending: &mut bool, open: bool, foreground: Option<bool>) -> bool {
    *pending = !open && foreground == Some(false);
    !open && foreground == Some(true)
}

fn take_pending_cheatsheet_open(pending: &mut bool, foreground: bool) -> bool {
    foreground && std::mem::take(pending)
}

fn take_menu_input(
    ready: &mut Option<MenuInput>,
    menu: &async_channel::Receiver<MenuInput>,
    hooks: Option<&async_channel::Receiver<HookEvent>>,
    due: impl FnOnce() -> bool,
) -> Option<MenuInput> {
    ready
        .take()
        .or_else(|| menu.try_recv().ok())
        .or_else(|| (hook_inbox_drained(hooks) && due()).then_some(MenuInput::OmniDeadline))
}

fn saved_at(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = utc_civil(time);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

struct Startup {
    search: SearchStrings,
    watch: Option<(Watcher, async_channel::Receiver<WatchResult>)>,
    copy_files: Option<CopyNoticeFiles>,
    notices: Vec<PublishedNotice>,
    restart_section: Option<SettingsSection>,
}

enum MenuInput {
    CoastEntered,
    Log {
        event: LogEvent,
        attachment_id: u64,
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    },
    TrackerForeground {
        attachment_id: u64,
        on: bool,
        observed_at: Instant,
        input_age: Option<Duration>,
    },
    StartPatch(Option<String>),
    GuideReload(Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>),
    GuideHeight(u32),
    GuideHintLoaded {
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
    DebugHeight(u32),
    Capture {
        id: u64,
        result: CaptureResult,
    },
    TreeLoaded(TreeLoaded),
    Paste(PasteOutcome),
    Omni(OmniInput),
    OmniDeadline,
    MapInfo {
        window_id: WindowId,
        generation: u64,
        event: crate::ui::map_info::MapInfoEvent,
    },
    ToggleCheatSheet,
    CheatSheet {
        window_id: WindowId,
        generation: u64,
        event: crate::ui::cheatsheets::CheatSheetEvent,
    },
    ToggleMapTracker,
    MapTracker {
        window_id: WindowId,
        generation: u64,
        event: crate::ui::map_tracker::MapTrackerEvent,
    },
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
        completed: Option<NoticeAction>,
    },
    SettingsClose(u64),
    RestartStarted,
}

pub fn run() -> Result<()> {
    let restart_request = restart::take_from_env();
    let wait = restart_request
        .as_ref()
        .map(|request| wait_process_exit(request.pid, Duration::from_secs(15)));
    if let Some(Err(error)) = &wait {
        eprintln!("재시작 전 프로세스 대기 실패: {error}");
    }
    let Some(_instance) = restart::may_check_single_instance(wait.as_ref())
        .then(|| single_instance("Local\\Exile-GPUI"))
        .flatten()
    else {
        message_box("이미 실행 중입니다");
        return Ok(());
    };
    let dpi_error = exile_platform::dpi::enable_per_monitor_v2().err();
    let home = AppDirs::resolve_home()?;
    let mut settings_notices = Vec::new();
    let mut settings = startup_settings(&home, &mut settings_notices)?;
    let (game, game_source) = startup_game(&home, &settings.paths);
    settings.game = game;
    let dirs = AppDirs::new(home, game);
    dirs.ensure()?;
    logging::init(&dirs)?;
    log::info!(
        "Exile-GPUI {} (빌드 {}) 시작",
        env!("CARGO_PKG_VERSION"),
        logging::BUILD_COMMIT
    );
    log::info!("게임 감지: {} ({game_source})", game.label());
    if let Some(error) = dpi_error {
        log::warn!("DPI 설정 실패: {error}");
    }
    let mut startup_notices: Vec<_> = settings_notices
        .into_iter()
        .map(PublishedNotice::capture)
        .collect();
    let (search, search_notice) = omni::load_search_strings(&dirs.search_strings_file);
    startup_notices.extend(search_notice.map(PublishedNotice::capture));
    let exe_dir = executable_directory()?;
    let default_dir = paths::datapack_dir(&exe_dir, &dirs.home, game);
    let override_dir =
        (!settings.paths.datapack_dir.is_empty()).then(|| Path::new(&settings.paths.datapack_dir));
    let (pack_dir, pack) = load_startup_pack(&default_dir, override_dir, game);
    let pack = Arc::new(pack.map_err(|error| {
        startup_pack_error(
            error,
            pack_dir,
            &exe_dir,
            &dirs.home,
            game,
            override_dir.filter(|dir| *dir == pack_dir),
        )
    })?);
    if let Some(notice) = old_pack_format_notice(&pack) {
        log::warn!("{}", notice.text);
        startup_notices.push(PublishedNotice::capture(notice));
    }
    let meta_hash = file_hash(&pack.dir.join("meta.json"));
    log::info!(
        "데이터 팩: {} (패치 {}, 형식 {}, meta {})",
        pack.dir.display(),
        pack.meta.patch,
        pack.meta.format_version,
        meta_hash.as_deref().map_or("읽기 실패", |hash| &hash[..8])
    );
    let pack_dir = pack.dir.clone();
    let guide_dir =
        (!settings.paths.guide_dir.is_empty()).then(|| Path::new(&settings.paths.guide_dir));
    let source_dirs = SourceDirs {
        guide_dir,
        user_dir: &dirs.user_guide,
        pack_dir: &pack_dir,
    };
    let (guide, warnings) = load_guide(&source_dirs, &pack)
        .map_err(|diagnostics| anyhow::anyhow!(diagnostics_text(&diagnostics)))?;
    for warning in warnings {
        log::warn!("{}", diagnostics_text(&[warning]));
    }
    let copy_files = guide_dir.is_none().then(|| CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        pack_dir: pack_dir.clone(),
        copies_file: dirs.guide_copies_file.clone(),
    });
    let (app_state, mut session) = restore_startup_session(
        &dirs.game_home,
        &dirs.state.join("app.json"),
        pack,
        guide,
        &settings,
    )?;
    startup_notices.extend(
        session
            .take_notices()
            .into_iter()
            .map(PublishedNotice::capture),
    );
    for notice in &app_state.saved.notices {
        startup_notices.push(PublishedNotice::capture(UiNotice::new(
            notice.file.to_string_lossy(),
            notice.message.clone(),
            NoticeLevel::Error,
        )));
    }
    let watch = match watch::spawn(WatchConfig {
        guide_dir: guide_dir.map(Path::to_path_buf),
        user_guide: dirs.user_guide.clone(),
        pack_dir: pack_dir.clone(),
        home: dirs.game_home.clone(),
        search_strings_file: dirs.search_strings_file.clone(),
        pack: Arc::clone(session.pack()),
    }) {
        Ok(watch) => Some(watch),
        Err(error) => {
            log::error!("파일 변경 감시 시작 실패: {error}");
            startup_notices.push(PublishedNotice::capture(UiNotice::new(
                "watch-start",
                "파일 변경 감시를 시작하지 못했습니다. 고친 뒤에는 다시 켜야 합니다",
                NoticeLevel::Error,
            )));
            None
        }
    };
    let startup = Startup {
        search,
        watch,
        copy_files,
        notices: startup_notices,
        restart_section: restart_request.and_then(|request| request.section),
    };
    let user_agent = http_identity::user_agent(env!("CARGO_PKG_VERSION"))?;
    let http_client = Arc::new(
        reqwest_client::ReqwestClient::proxy_and_user_agent(None, &user_agent)
            .context("앱 HTTP 클라이언트를 초기화하지 못했습니다")?,
    );
    let startup_error = Rc::new(Cell::new(None));
    let callback_error = Rc::clone(&startup_error);
    gpui_platform::application().run(move |cx| {
        cx.set_http_client(http_client);
        fonts::install(&settings.ui, &pack_dir, cx);
        cx.set_global(IconSet::load(&pack_dir));
        if let Err(error) = coordinator::start(
            cx,
            dirs,
            settings,
            startup,
            app_state,
            session,
            Rc::clone(&callback_error),
        ) {
            callback_error.set(Some(error));
            cx.quit();
        }
    });
    startup_error.take().map_or(Ok(()), Err)
}
