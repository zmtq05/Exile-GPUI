//! 실제 앱의 시작, 게임 연결과 종료를 조정한다.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result};
use exile_core::{
    datapack::DataPack,
    detect::{CalibrationEntry, CaptureContext, CaptureMethod},
    geometry::{PhysicalPoint, PhysicalRect, clamp_into},
    guide::{
        Guide,
        sources::{SourceDirs, keep_copy, load_guide, reset_act, stale_copies},
    },
    guide_fade::GuideFade,
    http_identity,
    input::{Action, ActionKey, ActionPhase, Mode, OmniProfile, build_tables},
    item_menu::ItemMenu,
    item_text,
    log::LogEvent,
    paths,
    pob::PobError,
    search_strings::SearchStrings,
    settings::{DEFAULT_SETTINGS_TOML, Settings},
    state::store::utc_civil,
    state::{AppState, GuideCopies, Loaded, SlotState, load_or_default, slot_path, to_json_bytes},
};
use exile_platform::{
    Hwnd, clipboard, elevation,
    game::{self, Game},
    hook::{GameTarget, HookEvent, HookHandle, HookThread, MouseEvent, tick_ms},
    instance::{message_box, open_folder, open_url, single_instance},
    log_reader::{LogMessage, LogReader, LogReaderHandle},
    mouse_pos::cursor_physical,
    process::wait_process_exit,
    window::{self, WindowMode},
};
use gpui::{
    App, AppContext as _, AsyncApp, BackgroundExecutor, Context, Entity, Subscription, Task,
    WindowHandle, WindowId,
};

use crate::{
    capture_worker::{CaptureJob, CaptureResult, CaptureWorker, WgcSource, current_context},
    dirs::AppDirs,
    logging,
    omni::{
        self, CaptureKind, MenuEffect, MenuState, PasteState, TemplateCache, TemplateRevision,
        TemplateStore, TemplateUpdate,
    },
    overlay::{
        adopt_overlay, close_overlay, guide_rect, open_hidden_overlay, open_overlay,
        open_settings_window, request_place, settings_rect,
    },
    paste::{PasteOutcome, PasteRequest, PasteWorker, Win32Backend},
    pobbin, restart,
    save_queue::{SaveDone, SaveQueue, SaveTracker},
    session::{DisplayedStep, NoticeAction, NoticeLevel, Session, UiNotice},
    slots::{ImportTarget, ImportToken, ImportedPob, SlotBank},
    tray::{Tray, TrayCommand},
    tree_cache::TreeLoaded,
    ui::acquire_popup::{AcquireWindow, Input as AcquireInput, PopupPosition},
    ui::calibrate::{CalibrateEvent, CalibrateView, validate_context},
    ui::character_settings::{CharacterEvent, CharacterSettings},
    ui::gem_links::{GemLinksView, GemLinksWindow},
    ui::guide_select::{self, GuideSelect, GuideSelectEvent},
    ui::item_menu::{ItemMenuEvent, ItemMenuWindow},
    ui::search_menu::{MENU_WIDTH, SearchMenu, SearchMenuEvent, rows_for, window_height},
    ui::settings_window::{
        ApplyResult, SettingsEvent, SettingsSection, SettingsWindow, UiSettings,
    },
    ui::toast::{ChoiceClick, NoticeWindows, PublishedNotice},
    ui::tree_view::{TreeOverlay, TreeTarget},
    ui::{DebugPanel, DebugState, GuidePanel, SessionModel, theme},
    ui::{debug_panel::DebugPanelEvent, fonts, guide_panel::GuidePanelEvent, icon_set::IconSet},
    watch::{self, WatchConfig, WatchResult, Watcher, diagnostics_text},
};

/// Centered in the client area (builder decision): the top-right and top-center
/// default positions already belong to choice notices and the acquisition popup.
fn guide_select_rect(client: PhysicalRect, (width, height): (u32, u32)) -> PhysicalRect {
    let center = client.center();
    clamp_into(
        PhysicalRect {
            x: center.x.saturating_sub((width / 2) as i32),
            y: center.y.saturating_sub((height / 2) as i32),
            width,
            height,
        },
        client,
    )
}

fn panel_rect(
    state: &AppState,
    client: PhysicalRect,
    index: usize,
    guide_height: u32,
    debug_height: u32,
) -> PhysicalRect {
    let saved = |name| state.window_rects.get(name).cloned().map(Into::into);
    let w = i64::from(client.width);
    let (name, x, width, height) = match index {
        0 => return guide_rect(client, saved("guide"), guide_height),
        1 => ("debug", w - 664, 640, debug_height),
        4 => unreachable!("guide select size depends on its content"),
        _ => unreachable!("not a fixed panel"),
    };
    let rect = saved(name).unwrap_or(PhysicalRect {
        x: (i64::from(client.x) + x).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        y: client.y.saturating_add(24),
        width,
        height,
    });
    // 디버그 패널의 높이는 저장된 값이 아니라 내용이 정한다.
    clamp_into(PhysicalRect { height, ..rect }, client)
}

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

/// Startup restoration of the stored slot files. Each saved raw export is parsed
/// locally into its plan; restoration has no HTTP client and never fetches.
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
    // Remove first: an old in-flight write can finish, but never after deletion
    // or the latest recreated slot's snapshot.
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
            Settings::parse(path, &text)
                .map_err(|d| format!("{}:{}: {}", d.file.display(), d.line, d.message))
        });
    match parsed {
        Ok(settings) => settings,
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

pub(crate) fn startup_settings(dirs: &AppDirs, notices: &mut Vec<UiNotice>) -> Result<Settings> {
    if !dirs.settings_file.exists() {
        std::fs::write(&dirs.settings_file, DEFAULT_SETTINGS_TOML)?;
    }
    Ok(load_settings(&dirs.settings_file, notices))
}

pub(crate) fn pack_directory(dirs: &AppDirs, settings: &Settings) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(paths::datapack_dir(
        &settings.paths.datapack_dir,
        exe.parent().context("실행 파일 폴더가 없습니다")?,
        &dirs.home,
    ))
}

fn stale_notices(copies: &GuideCopies, user_dir: &Path, pack_dir: &Path) -> Vec<UiNotice> {
    stale_copies(copies, user_dir, pack_dir)
        .into_iter()
        .map(|copy| {
            let act = copy.act;
            UiNotice {
                key: format!("stale-copy-{act}"),
                text: format!("기본 가이드 {act}막이 바뀌었습니다. 사용자 사본은 이전 기준입니다"),
                level: NoticeLevel::Info,
                actions: vec![
                    NoticeAction::ResetCopy { act },
                    NoticeAction::KeepCopy { act },
                ],
            }
        })
        .collect()
}

struct CopyNoticeFiles {
    user_dir: PathBuf,
    pack_dir: PathBuf,
    copies_file: PathBuf,
}

impl CopyNoticeFiles {
    fn notices(&self) -> Vec<UiNotice> {
        let loaded = load_or_default::<GuideCopies>(&self.copies_file);
        let mut notices = loaded
            .notices
            .into_iter()
            .map(|notice| {
                UiNotice::new(
                    notice.file.to_string_lossy(),
                    notice.message,
                    NoticeLevel::Error,
                )
            })
            .collect::<Vec<_>>();
        notices.extend(stale_notices(&loaded.value, &self.user_dir, &self.pack_dir));
        notices
    }
}

fn apply_notice_action(
    action: NoticeAction,
    files: &CopyNoticeFiles,
    stamp: &str,
) -> Result<Option<UiNotice>, UiNotice> {
    let result = match action {
        NoticeAction::ResetCopy { act } => {
            reset_act(act, &files.user_dir, &files.copies_file, stamp).map(|_| {
                Some(UiNotice::new(
                    format!("copy-action-{act}"),
                    format!("{act}막을 기본 가이드로 되돌렸습니다"),
                    NoticeLevel::Info,
                ))
            })
        }
        NoticeAction::KeepCopy { act } => {
            keep_copy(act, &files.pack_dir, &files.copies_file).map(|()| None)
        }
    };
    result.map_err(|error| {
        UiNotice::new(
            format!("copy-action-{}", action.act()),
            error,
            NoticeLevel::Error,
        )
    })
}

enum CopyNoticeInput {
    Recheck,
    Action(NoticeAction),
}

fn copy_notice_pump(
    cx: &mut App,
    files: CopyNoticeFiles,
    rx: async_channel::Receiver<CopyNoticeInput>,
    tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    let files = Arc::new(files);
    cx.spawn(async move |cx| {
        // 재판정과 파일 수정을 직렬화하여 늦은 결과가 해결한 알림을 되살리지 않는다.
        while let Ok(input) = rx.recv().await {
            let files = Arc::clone(&files);
            let result = cx
                .background_spawn(async move {
                    let (completed, outcome) = match input {
                        CopyNoticeInput::Recheck => (None, None),
                        CopyNoticeInput::Action(action) => {
                            let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
                            let stamp = format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}");
                            let outcome = match apply_notice_action(action, &files, &stamp) {
                                Ok(notice) => notice,
                                Err(notice) => Some(notice),
                            };
                            (Some(action), outcome.map(PublishedNotice::capture))
                        }
                    };
                    MenuInput::CopyNotices {
                        notices: files
                            .notices()
                            .into_iter()
                            .map(PublishedNotice::capture)
                            .collect(),
                        outcome,
                        completed,
                    }
                })
                .await;
            if tx.try_send(result).is_err() {
                break;
            }
        }
    })
}
/// Only `saved` is restored and written to app.json. Visibility starts afresh.
struct RuntimeAppState {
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

        // 숨겨진 가이드도 그리기와 별개로 실제 페이지가 바뀌었는지 판정한다.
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
    /// Consume guide and debug toggles here; only current action events may reach other commands.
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

    /// Tray menu and the `toggle_debug` hotkey both land here: the panel and the hook's
    /// recording switch change together. Returns whether the panel is now open.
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

/// Visibility order: guide, debug, search, calibration, slots, acquisition.
#[allow(clippy::too_many_arguments)] // The inputs are the attachment and each panel's flags.
pub fn panel_visibility(
    attached: bool,
    foreground: bool,
    guide_open: bool,
    debug: bool,
    menu_open: bool,
    calibrating: bool,
    slots_open: bool,
    acquire_open: bool,
) -> [bool; 6] {
    let visible = attached && foreground;
    [
        visible && guide_open,
        visible && debug,
        visible && menu_open && !slots_open,
        visible && calibrating && !slots_open,
        visible && slots_open,
        visible && acquire_open,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportOrigin {
    Guide,
    Settings(u64),
}

struct ImportJob {
    token: ImportToken,
    origin: ImportOrigin,
    _task: Task<()>,
}

#[derive(Debug)]
pub enum SlotImportError {
    ClipboardUnavailable,
    Pob(PobError),
}

/// The platform read checks privacy markers before reading external text and
/// returns no raw data for inaccessible, privacy-marked, or empty clipboard input.
pub async fn read_slot_clipboard(
    executor: &BackgroundExecutor,
    read: impl FnOnce() -> Option<String> + Send + 'static,
) -> Result<String, SlotImportError> {
    executor
        .spawn(async move { read().filter(|text| !text.trim().is_empty()) })
        .await
        .ok_or(SlotImportError::ClipboardUnavailable)
}

/// The foreground coordinator and the slot event subscription share this owner.
/// Dropping a handle cancels its task; Session independently rejects late tokens.
#[derive(Default)]
pub struct SlotOverlay {
    open: bool,
    // Slot numbers are dense and bounded, so the job map needs no heap nodes.
    jobs: [Option<ImportJob>; 9],
}

impl SlotOverlay {
    pub fn open(&mut self, menu: &mut MenuState, paste: &mut PasteState) {
        self.open = true;
        menu.invalidate(paste);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn start_import(
        &mut self,
        session: &mut Session,
        origin: ImportOrigin,
        target: ImportTarget,
        spawn: impl FnOnce(ImportToken) -> Task<()>,
    ) -> Result<ImportToken, UiNotice> {
        let token = session.begin_import(target)?;
        let job = &mut self.jobs[usize::from(token.slot - 1)];
        if let Some(old) = job.take() {
            session.cancel_import(old.token);
        }
        *job = Some(ImportJob {
            token,
            origin,
            _task: spawn(token),
        });
        Ok(token)
    }

    pub fn finish_import(
        &mut self,
        session: &mut Session,
        token: ImportToken,
        result: Result<ImportedPob, SlotImportError>,
        stamp: &str,
    ) -> Result<bool, UiNotice> {
        let Some(job) = token
            .slot
            .checked_sub(1)
            .and_then(|index| self.jobs.get_mut(usize::from(index)))
        else {
            return Ok(false);
        };
        if job.as_ref().is_none_or(|job| job.token != token) {
            return Ok(false);
        }
        *job = None;
        if !session.import_is_current(token) {
            return Ok(false);
        }
        let import = match result {
            Err(SlotImportError::ClipboardUnavailable) => {
                session.cancel_import(token);
                return Err(UiNotice::new(
                    "pob-clipboard",
                    "클립보드가 비어 있거나 개인정보 보호 표시로 읽을 수 없습니다",
                    NoticeLevel::Error,
                ));
            }
            Err(SlotImportError::Pob(error)) => Err(error),
            Ok(imported) => Ok(imported),
        };
        session.try_finish_import(token, import, stamp)
    }

    fn cancel_stale_imports(&mut self, session: &Session) {
        for job in &mut self.jobs {
            if job
                .as_ref()
                .is_some_and(|job| !session.import_is_current(job.token))
            {
                *job = None;
            }
        }
    }

    pub fn close(&mut self, session: &mut Session) {
        self.open = false;
        self.cancel_origin(session, ImportOrigin::Guide);
    }

    fn cancel_origin(&mut self, session: &mut Session, origin: ImportOrigin) {
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| j.as_ref().is_some_and(|j| j.origin == origin))
            .filter_map(Option::take)
        {
            session.cancel_import(job.token);
        }
    }
}

/// Whether the coordinator may offer this input to the guide selector. Hook actions already
/// passed the attachment, foreground and epoch gate in `next_menu_input`; UI requests from the
/// search menu are checked here against the epoch they were raised in and the live foreground.
/// Calibration owns the screen, so it blocks the selector (builder decision).
fn guide_select_allowed(
    event: &MenuInput,
    attached: bool,
    calibrating: bool,
    game_foreground: bool,
    epoch: &omni::ForegroundEpoch,
) -> bool {
    attached
        && !calibrating
        && match event {
            MenuInput::Ui { generation, .. } => game_foreground && epoch.accepts(*generation),
            _ => true,
        }
}

/// Hook actions here already passed the foreground and epoch gate (see
/// [`guide_select_allowed`] for UI requests). Returns whether the input was the selector's.
fn guide_select_input(
    event: &MenuInput,
    slots: &mut SlotOverlay,
    session: &mut Session,
    menu: &mut MenuState,
    paste: &mut PasteState,
) -> bool {
    let toggle = match event {
        MenuInput::Hook {
            event:
                HookEvent::Action {
                    action:
                        Action {
                            key: ActionKey::ToggleGuideSelect,
                            phase: ActionPhase::Press,
                        },
                    ..
                },
            ..
        } => true,
        MenuInput::CoastEntered => false,
        MenuInput::Ui {
            event: SearchMenuEvent::GuideSelect,
            ..
        } if menu.open == Some(omni::MenuRequest::All) => false,
        _ => return false,
    };
    if toggle && slots.is_open() {
        slots.close(session);
    } else {
        slots.open(menu, paste);
    }
    true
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
    view_generation: u64,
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
        targets: Vec<crate::capture_worker::DetectTarget>,
        client_size: (u32, u32),
    },
}

/// 누름을 처리할 때만 참. 실제 복사·캡처 제출은 이 경로가 낸 명령으로만 한다.
fn route_omni_press(
    menu: &mut MenuState,
    input: OmniInput,
    barriers: OmniBarriers,
    search: &SearchStrings,
    templates: &TemplateCache,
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
    let id = menu.begin_omni(input.generation, profile, input.at, barriers.fallback);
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

fn take_menu_input(
    ready: &mut Option<MenuInput>,
    menu: &async_channel::Receiver<MenuInput>,
    hooks: Option<&async_channel::Receiver<HookEvent>>,
    due: impl FnOnce() -> bool,
) -> Option<MenuInput> {
    ready.take().or_else(|| menu.try_recv().ok()).or_else(|| {
        // 메뉴까지 릴레이되지 않은 물리 뗌도 타이머보다 먼저 처리한다.
        (hook_inbox_drained(hooks) && due()).then_some(MenuInput::OmniDeadline)
    })
}

fn resolve_omni(
    cx: &mut AsyncApp,
    model: &Entity<SessionModel>,
    menu: &mut MenuState,
    generation: u64,
    search: &SearchStrings,
    current: &Attached,
    templates: &TemplateCache,
) -> MenuEffect {
    model.read_with(cx, |model, _| {
        let pack = model.session.pack().as_ref();
        menu.omni_effect(
            generation,
            |clip| item_text::parse(clip, pack).map(|item| (item, pack)),
            search,
            || attached_context(current),
            templates,
        )
    })
}

/// Where a failed import is shown. A settings window shows it in its own error line; a
/// result for a settings window that has since been closed or replaced is dropped.
#[derive(Debug, PartialEq, Eq)]
enum ImportErrorRoute {
    Notice,
    SettingsLine,
    Discard,
}

fn import_error_route(origin: ImportOrigin, open_settings: Option<u64>) -> ImportErrorRoute {
    match origin {
        ImportOrigin::Guide => ImportErrorRoute::Notice,
        ImportOrigin::Settings(id) if open_settings == Some(id) => ImportErrorRoute::SettingsLine,
        ImportOrigin::Settings(_) => ImportErrorRoute::Discard,
    }
}

fn apply_slot_event(
    model: &mut SessionModel,
    cx: &mut Context<SessionModel>,
    slots: &mut SlotOverlay,
    event: &CharacterEvent,
    origin: ImportOrigin,
    tx: &async_channel::Sender<MenuInput>,
) -> Result<(), UiNotice> {
    let session = &mut model.session;
    match event {
        CharacterEvent::Select(slot) => session.select_slot(*slot)?,
        CharacterEvent::Delete(slot) => session.delete_slot(*slot)?,
        CharacterEvent::ConfirmConditions(conditions) => session.set_conditions(*conditions)?,
        CharacterEvent::SkillSet(index, selected) => {
            session.set_skill_selected(*index, *selected)?
        }
        CharacterEvent::Tree(index, selected) => session.set_tree_selected(*index, *selected)?,
        CharacterEvent::Choice(gem, choice) => session.set_gem_choice(gem, *choice)?,
        CharacterEvent::Acquired(gem, acquired) => session.set_acquired(gem, *acquired)?,
        CharacterEvent::Import(target) => {
            // This runs in the click subscription, before any clipboard or HTTP work.
            let pack = Arc::clone(session.pack());
            slots.start_import(session, origin, *target, |token| {
                let tx = tx.clone();
                let client = cx.http_client();
                let executor = cx.background_executor().clone();
                cx.spawn(async move |_, _| {
                    let result = match read_slot_clipboard(&executor, clipboard::read_text).await {
                        Ok(text) => pobbin::import_text(text, pack, client, executor)
                            .await
                            .map_err(SlotImportError::Pob),
                        Err(error) => Err(error),
                    };
                    let _ = tx.try_send(MenuInput::SlotImport {
                        token,
                        result,
                        origin,
                    });
                })
            })?;
        }
    }
    slots.cancel_stale_imports(session);
    cx.notify();
    Ok(())
}

/// 시작 오류는 진입점에서 메시지 상자로 표시한다.
pub fn run() -> Result<()> {
    let restart_request = restart::take_from_env();
    let wait = restart_request
        .as_ref()
        .map(|request| wait_process_exit(request.pid, Duration::from_secs(15)));
    if let Some(Err(error)) = &wait {
        // 기존 프로세스가 사용하는 로그 파일은 열지 않는다.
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
    let dirs = AppDirs::resolve()?;
    dirs.ensure()?;
    logging::init(&dirs)?;
    if let Some(error) = dpi_error {
        log::warn!("DPI 설정 실패: {error}");
    }
    let mut settings_notices = Vec::new();
    let settings = startup_settings(&dirs, &mut settings_notices)?;
    let mut startup_notices: Vec<_> = settings_notices
        .into_iter()
        .map(PublishedNotice::capture)
        .collect();
    let (search, search_notice) = omni::load_search_strings(&dirs.search_strings_file);
    startup_notices.extend(search_notice.map(PublishedNotice::capture));
    let pack_dir = pack_directory(&dirs, &settings)?;
    let pack = Arc::new(
        DataPack::load(&pack_dir).with_context(|| format!("데이터 팩: {}", pack_dir.display()))?,
    );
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
        &dirs.home,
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
        home: dirs.home.clone(),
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
        restart_section: restart_request.map(|request| request.section),
    };
    let user_agent = http_identity::user_agent(env!("CARGO_PKG_VERSION"))?;
    let http_client = Arc::new(
        reqwest_client::ReqwestClient::proxy_and_user_agent(None, &user_agent)
            .context("앱 HTTP 클라이언트를 초기화하지 못했습니다")?,
    );
    gpui_platform::application().run(move |cx| {
        cx.set_http_client(http_client);
        fonts::install(&settings.ui, &pack_dir, cx);
        cx.set_global(IconSet::load(&pack_dir));
        if let Err(error) = start(cx, dirs, settings, startup, app_state, session) {
            message_box(&format!("{error:#}"));
            cx.quit();
        }
    });
    Ok(())
}

struct Startup {
    search: SearchStrings,
    watch: Option<(Watcher, async_channel::Receiver<WatchResult>)>,
    copy_files: Option<CopyNoticeFiles>,
    notices: Vec<PublishedNotice>,
    restart_section: Option<SettingsSection>,
}
struct Windows {
    hwnds: [Hwnd; 5],
    notices: NoticeWindows,
    guide_height: u32,
    guide_placement: Option<PhysicalRect>,
    debug_height: u32,
    /// Physical size of the guide selector for its current rows and font size.
    select_size: (u32, u32),
    menu_rect: PhysicalRect,
}

impl Windows {
    fn rect(&self, state: &AppState, client: PhysicalRect, index: usize) -> PhysicalRect {
        match index {
            4 => guide_select_rect(client, self.select_size),
            _ => panel_rect(state, client, index, self.guide_height, self.debug_height),
        }
    }
    fn place(&mut self, cx: &mut App, state: &AppState, client: PhysicalRect, panels: &[usize]) {
        for &index in panels {
            let rect = self.rect(state, client, index);
            if index == 0 {
                self.guide_placement = Some(rect);
            }
            request_place(cx, self.hwnds[index], rect);
        }
    }
    // cx.spawn 전경 작업에서만 호출한다. hide가 줄인 크기를 표시 전에 복원한다.
    // 배치는 물리 픽셀이므로 DPI 배율을 다시 곱하지 않는다.
    fn show_panel(&mut self, index: usize, state: &AppState, client: PhysicalRect, _scale: f32) {
        let rect = match index {
            2 => self.menu_rect,
            3 => client,
            _ => self.rect(state, client, index),
        };
        window::place(self.hwnds[index], rect);
        window::flush_deferred();
        window::show(self.hwnds[index]);
        if index == 0 {
            self.guide_placement = Some(rect);
        }
    }

    // 호출자는 반드시 cx.spawn 전경 작업이며 App 대여 밖이어야 한다.
    fn hide(&self) {
        for hwnd in self.hwnds {
            window::hide(hwnd);
        }
    }
}

struct Attached {
    game: Game,
    rect: PhysicalRect,
    scale: f32,
    hook: Option<Rc<HookHandle>>,
    hook_rx: Option<async_channel::Receiver<HookEvent>>,
    log: Option<LogReaderHandle>,
    pumps: Vec<Task<()>>,
    capture: Option<CaptureWorker>,
}

impl Attached {
    fn in_foreground(&self) -> bool {
        game::foreground_pid() == Some(self.game.pid) && game::is_alive(&self.game)
    }

    fn tree_target(&self, state: &AppState, generation: u64) -> Option<TreeTarget<'_>> {
        let hook = self.hook.as_deref()?;
        self.in_foreground().then(|| TreeTarget {
            hook,
            pid: self.game.pid,
            client: self.rect,
            scale: self.scale,
            generation,
            saved: state.window_rects.get("tree").cloned().map(Into::into),
        })
    }

    fn request_stop(&self) {
        if let Some(hook) = &self.hook {
            hook.request_stop();
        }
        if let Some(log) = &self.log {
            log.request_stop();
        }
    }

    async fn stop(self, cx: &mut AsyncApp) {
        self.request_stop();
        // The log pump only holds a Weak and uses it synchronously in the foreground.
        let hook = self
            .hook
            .map(|hook| Rc::into_inner(hook).expect("게임 훅 단독 소유"));
        cx.background_executor()
            .spawn(async move {
                if let Some(capture) = self.capture {
                    capture.stop();
                }
                if let Some(hook) = hook
                    && hook.join().is_err()
                {
                    log::error!("훅 스레드 패닉");
                }
                if let Some(log) = self.log
                    && log.join().is_err()
                {
                    log::error!("로그 스레드 패닉");
                }
            })
            .await;
        // 닫힌 채널의 마지막 backlog까지 적용한 뒤에만 다시 연결/저장한다.
        for pump in self.pumps {
            pump.await;
        }
    }
}

enum MenuInput {
    CoastEntered,
    GuideHeight(u32),
    DebugHeight(u32),
    Capture {
        id: u64,
        result: CaptureResult,
    },
    TreeLoaded(TreeLoaded),
    Paste(PasteOutcome),
    Omni(OmniInput),
    OmniDeadline,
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
    /// 그 번호로 연 설정 창의 닫기(`✕`, 창의 자체 단축키, 창 닫기).
    SettingsClose(u64),
    RestartStarted,
}

/// 메뉴를 닫는 입력을 소비하지 않는다. 특히 같은 omni 누름이 복사와 감지를 새로 시작해야 한다.
fn take_dismissed_item_menu<W>(
    open: &mut Option<W>,
    event: &MenuInput,
    view_generation: u64,
    visible_id: impl FnOnce(&W) -> Option<u64>,
) -> Option<W> {
    match event {
        MenuInput::Omni(input)
            if input.view_generation == view_generation
                && matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) =>
        {
            open.take()
        }
        MenuInput::Hook {
            event: HookEvent::Foreground(false),
            ..
        } => open.take(),
        MenuInput::Hook {
            event: HookEvent::DismissItemMenu { id },
            ..
        } if open.as_ref().and_then(visible_id) == Some(*id) => open.take(),
        _ => None,
    }
}

struct ItemLinks {
    urls: Vec<String>,
    clipboard_after: Option<String>,
}

impl ItemLinks {
    fn open(
        self,
        mut open_url: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        // 하나가 실패해도 나머지 주소는 순서대로 시도하되 레벨은 남기지 않는다.
        let mut result = Ok(self.clipboard_after);
        for url in self.urls {
            if let Err(error) = open_url(&url) {
                result = Err(error);
            }
        }
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemMenuPlacement {
    Waiting,
    Shown,
    Unchanged,
    Close,
}

/// `place_hidden`은 숨긴 채 배치한 뒤 창의 실제 물리 사각형을 준다. 게임이 전경이 아니거나 읽지 못하면 `None`.
/// 실제 사각형이 요청과 같을 때만 훅에 게시하고 표시한다.
fn sync_item_menu_placement(
    placed: &mut Option<PhysicalRect>,
    rect: PhysicalRect,
    prepared: impl FnOnce() -> Option<bool>,
    place_hidden: impl FnOnce() -> Option<PhysicalRect>,
    arm: impl FnOnce(),
    show: impl FnOnce(),
) -> ItemMenuPlacement {
    if let Some(placed) = *placed {
        return if placed == rect {
            ItemMenuPlacement::Unchanged
        } else {
            ItemMenuPlacement::Close
        };
    }
    match prepared() {
        None => ItemMenuPlacement::Waiting,
        Some(true) if place_hidden() == Some(rect) => {
            arm();
            show();
            *placed = Some(rect);
            ItemMenuPlacement::Shown
        }
        Some(_) => ItemMenuPlacement::Close,
    }
}

struct OpenItemMenu {
    handle: WindowHandle<ItemMenuWindow>,
    hwnd: Hwnd,
    _subscription: Subscription,
    links: Vec<ItemLinks>,
    cursor: Option<PhysicalPoint>,
    placed: Option<PhysicalRect>,
    generation: u64,
}

impl OpenItemMenu {
    fn open(
        cx: &mut AsyncApp,
        menu: ItemMenu,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let hook = current
            .hook
            .as_deref()
            .context("아이템 메뉴용 훅이 없습니다")?;
        let cursor = cursor_physical();
        let (labels, links): (Vec<_>, Vec<_>) = menu
            .entries
            .into_iter()
            .map(|entry| {
                (
                    entry.label.into(),
                    ItemLinks {
                        urls: entry.urls,
                        clipboard_after: entry.clipboard_after,
                    },
                )
            })
            .unzip();
        let mut subscription = None;
        let (handle, hwnd) = cx.update(|cx| {
            let height =
                ItemMenuWindow::height(labels.len(), cx.global::<theme::Theme>().font_size);
            let rect = cursor_menu_rect(current.rect, cursor, height);
            open_hidden_overlay(cx, rect, current.scale, |window, cx| {
                let window = window.window_handle().window_id();
                subscription = Some(cx.subscribe(
                    &cx.entity(),
                    move |_, _, &ItemMenuEvent::Picked(index), _| {
                        let _ = tx.try_send(MenuInput::ItemPicked {
                            window,
                            index,
                            generation,
                        });
                    },
                ));
                ItemMenuWindow::new(labels)
            })
        })?;
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Interactive) {
            close_overlay(cx, &handle, Some(hwnd));
            return Err(error);
        }
        hook.prepare_item_menu(handle.window_id().as_u64());
        Ok(Self {
            handle,
            hwnd,
            _subscription: subscription.expect("메뉴 구독"),
            links,
            cursor,
            placed: None,
            generation,
        })
    }

    fn place(&mut self, cx: &mut AsyncApp, current: &Attached) -> ItemMenuPlacement {
        let Some(hook) = current.hook.as_deref() else {
            return ItemMenuPlacement::Close;
        };
        let rect = cx.update(|cx| {
            let height =
                ItemMenuWindow::height(self.links.len(), cx.global::<theme::Theme>().font_size);
            cursor_menu_rect(current.rect, self.cursor, height)
        });
        let id = self.handle.window_id().as_u64();
        sync_item_menu_placement(
            &mut self.placed,
            rect,
            || hook.item_menu_mouse_prepared(id),
            || {
                window::place(self.hwnd, rect);
                window::flush_deferred();
                // 배치 실패는 로그에만 남으므로 실제 사각형을 다시 읽는다.
                window::outer_rect(self.hwnd).filter(|_| current.in_foreground())
            },
            || hook.activate_item_menu(id, rect),
            || window::show(self.hwnd),
        )
    }

    fn visible_id(&self) -> Option<u64> {
        self.placed.map(|_| self.handle.window_id().as_u64())
    }

    fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if self.placed.is_some() {
            window::hide(self.hwnd);
        }
        if let Some(hook) = hook {
            hook.clear_item_menu();
        }
        close_overlay(cx, &self.handle, Some(self.hwnd));
    }
}

/// 설정 창을 실제로 열고 보이고 닫는 쪽. 앱에서는 GPUI 창과 `platform`의 설정 창 전용 함수다.
trait SettingsHost {
    type Window;
    /// 창을 숨긴 채 만들고 배치한다. `id`는 그 창의 닫기 입력에 붙는다.
    fn open(&mut self, id: u64, section: SettingsSection) -> Result<Self::Window>;
    fn alive(&mut self, window: &Self::Window) -> bool;
    /// The window vanished without a close input. Its imports end with it.
    fn gone(&mut self, id: u64);
    /// 보이고 활성화한다. 앱이 창을 활성화하는 곳은 이것 하나다.
    fn show(&mut self, window: &Self::Window) -> Result<()>;
    /// 창만 없앤다. 게임이나 다른 창의 활성화를 요청하지 않는다.
    fn close(&mut self, window: Self::Window);
}

/// 설정 창 하나의 수명. 트레이, `toggle_settings`, 재시작 모두 [`SettingsDoor::open`]으로 연다.
struct SettingsDoor<W> {
    open: Option<(u64, W)>,
    last_id: u64,
}

impl<W> Default for SettingsDoor<W> {
    fn default() -> Self {
        Self {
            open: None,
            last_id: 0,
        }
    }
}

impl<W> SettingsDoor<W> {
    fn is_open(&mut self, host: &mut impl SettingsHost<Window = W>) -> bool {
        if self
            .open
            .as_ref()
            .is_some_and(|(_, window)| !host.alive(window))
        {
            let (id, _) = self.open.take().expect("사라진 설정 창");
            host.gone(id);
        }
        self.open.is_some()
    }

    /// 없으면 지정 항목으로 열고, 있으면 그 창을 다시 앞으로 올린다. 활성화 실패는 기록만 한다.
    fn open(
        &mut self,
        host: &mut impl SettingsHost<Window = W>,
        section: SettingsSection,
    ) -> Result<()> {
        if !self.is_open(host) {
            self.last_id += 1;
            let window = host.open(self.last_id, section)?;
            self.open = Some((self.last_id, window));
        }
        let (_, window) = self.open.as_ref().expect("방금 연 설정 창");
        if let Err(error) = host.show(window) {
            log::warn!("설정 창을 활성화하지 못했습니다: {error:#}");
        }
        Ok(())
    }

    /// `id`가 있으면 그 창일 때만 닫는다. 이미 닫고 다시 연 창을 옛 닫기 입력이 닫지 않게 한다.
    fn close(&mut self, host: &mut impl SettingsHost<Window = W>, id: Option<u64>) {
        if self
            .open
            .as_ref()
            .is_some_and(|(open, _)| id.is_none_or(|id| id == *open))
        {
            let (_, window) = self.open.take().expect("열린 설정 창");
            host.close(window);
        }
    }
}

/// 설정 창 여닫기 입력이면 처리하고 `Some`(여는 데 실패하면 그 오류)을 돌려준다. 훅 입력은
/// [`RuntimeAppState::next_menu_input`]이 게임 연결·전경·세대를 확인한 것만 온다.
fn settings_input<H: SettingsHost>(
    door: &mut SettingsDoor<H::Window>,
    host: &mut H,
    event: &MenuInput,
) -> Option<Result<()>> {
    match event {
        MenuInput::Hook {
            event:
                HookEvent::Action {
                    action:
                        Action {
                            key: ActionKey::ToggleSettings,
                            phase,
                        },
                    ..
                },
            ..
        } => Some(match phase {
            ActionPhase::Press if door.is_open(host) => {
                door.close(host, None);
                Ok(())
            }
            ActionPhase::Press => door.open(host, SettingsSection::Character),
            _ => Ok(()),
        }),
        MenuInput::SettingsClose(id) => {
            door.close(host, Some(*id));
            Some(Ok(()))
        }
        _ => None,
    }
}

/// 창의 값 변경은 실행 중 값과 저장으로, 닫기와 재시작은 조정 작업으로 보낸다.
fn settings_events(
    settings: Entity<UiSettings>,
    tx: async_channel::Sender<MenuInput>,
    id: u64,
) -> impl FnMut(Entity<SettingsWindow>, &SettingsEvent, &mut App) + 'static {
    move |_, event, cx| match event {
        SettingsEvent::Changed(ui) => {
            settings.update(cx, |settings, cx| settings.apply(ui.clone(), cx));
        }
        SettingsEvent::Close => {
            let _ = tx.try_send(MenuInput::SettingsClose(id));
        }
    }
}

fn settings_open_failed(error: anyhow::Error) -> UiNotice {
    log::error!("설정 창을 열지 못했습니다: {error:#}");
    UiNotice::new(
        "settings-window",
        format!("설정 창을 열지 못했습니다: {error:#}"),
        NoticeLevel::Error,
    )
}

struct OpenSettings {
    handle: WindowHandle<SettingsWindow>,
    id: u64,
    character: Entity<CharacterSettings>,
    hwnd: Hwnd,
    _events: [Subscription; 2],
}

/// 설정 창을 열 때 쓰는 앱 쪽 값. 실행 중 설정과 창의 입력을 받을 곳.
struct SettingsWiring {
    model: Entity<SessionModel>,
    slots: Rc<RefCell<SlotOverlay>>,
    settings: Entity<UiSettings>,
    tx: async_channel::Sender<MenuInput>,
}

/// 조정 작업(App 대여 밖 메인 스레드)에서만 만든다.
struct NativeSettings<'a> {
    cx: &'a mut AsyncApp,
    wiring: &'a SettingsWiring,
    game: Option<Hwnd>,
}

impl SettingsHost for NativeSettings<'_> {
    type Window = OpenSettings;

    fn open(&mut self, id: u64, section: SettingsSection) -> Result<OpenSettings> {
        let (work, scale) = window::settings_work_area(self.game)?;
        let client = self.game.and_then(|hwnd| game::client_rect(hwnd).ok());
        let rect = settings_rect(client, work);
        let wiring = self.wiring;
        let (handle, hwnd, character, events) = self.cx.update(|cx| -> Result<_> {
            let fonts = cx.text_system().all_font_names();
            let (handle, hwnd) = open_settings_window(cx, rect, scale, |window, cx| {
                SettingsWindow::new(
                    wiring.settings.clone(),
                    wiring.model.clone(),
                    fonts,
                    section,
                    window,
                    cx,
                )
            })?;
            let view = handle.update(cx, |_, _, cx| cx.entity())?;
            let events = cx.subscribe(
                &view,
                settings_events(wiring.settings.clone(), wiring.tx.clone(), id),
            );
            let character = view.read(cx).character.clone();
            let model = wiring.model.clone();
            let slots = wiring.slots.clone();
            let tx = wiring.tx.clone();
            let edits = cx.subscribe(&character, move |character, event: &CharacterEvent, cx| {
                let result = model.update(cx, |model, cx| {
                    apply_slot_event(
                        model,
                        cx,
                        &mut slots.borrow_mut(),
                        event,
                        ImportOrigin::Settings(id),
                        &tx,
                    )
                });
                character.update(cx, |view, cx| {
                    view.set_error(result.err().map(|n| n.text), cx)
                });
            });
            Ok((handle, hwnd, character, [events, edits]))
        })?;
        // 보이기 전에 물리 사각형을 맞춘다. 다른 DPI 모니터로 옮기면 GPUI가 `WM_DPICHANGED`의 제안
        // 사각형으로 크기를 바꾸므로(고정 `gpui_windows/src/events.rs` `handle_dpi_changed_msg`)
        // 옮긴 모니터에서 한 번 더 맞춘다.
        for _ in 0..2 {
            self.cx.update(|cx| request_place(cx, hwnd, rect));
            window::flush_deferred();
        }
        Ok(OpenSettings {
            id,
            character,
            handle,
            hwnd,
            _events: events,
        })
    }

    fn alive(&mut self, window: &OpenSettings) -> bool {
        window.handle.update(self.cx, |_, _, _| ()).is_ok()
    }

    fn show(&mut self, window: &OpenSettings) -> Result<()> {
        window::show_settings_window(window.hwnd)?;
        Ok(())
    }

    fn gone(&mut self, id: u64) {
        self.wiring.model.update(self.cx, |model, _| {
            self.wiring
                .slots
                .borrow_mut()
                .cancel_origin(&mut model.session, ImportOrigin::Settings(id))
        });
    }

    fn close(&mut self, window: OpenSettings) {
        self.gone(window.id);
        close_overlay(self.cx, &window.handle, Some(window.hwnd));
    }
}

fn reset_wheel(hook: Option<&HookHandle>) {
    if let Some(hook) = hook.filter(|hook| hook.mode() == Mode::Wheel) {
        hook.set_mode(Mode::Default);
    }
}

fn submit_search(
    request: Option<Result<PasteRequest, UiNotice>>,
    worker: &PasteWorker,
    notices: &mut NoticeWindows,
) {
    match request {
        Some(Ok(request)) => worker.submit(request),
        Some(Err(notice)) => notices.push(notice),
        None => {}
    }
}

struct CalibrationCapture {
    id: u64,
    context: Result<CaptureContext, String>,
    /// 캡처 전에 고른 대상. 이 요청의 늦은 결과가 새 대상의 화면을 열지 못하게 요청과 함께 묶는다.
    target: omni::CalibrationTarget,
}

/// Restore the input profile from the live area, or saved progress before the first log.
fn restore_omni_profile(session: &Session, set_profile: impl FnOnce(OmniProfile)) {
    set_profile(omni::omni_profile(
        session.last_area_for_omni(),
        &session.pack().names,
    ));
}

trait OmniProfileSink {
    fn set_omni_profile(&self, profile: OmniProfile);
}

impl OmniProfileSink for HookHandle {
    fn set_omni_profile(&self, profile: OmniProfile) {
        HookHandle::set_omni_profile(self, profile);
    }
}

/// The hook's switch for recording recent inputs; the debug panel shows them.
trait DebugRecording {
    fn set_debug(&self, on: bool);
}

impl DebugRecording for HookHandle {
    fn set_debug(&self, on: bool) {
        HookHandle::set_debug(self, on);
    }
}

fn restore_hook_profile(session: &Session, hook: &dyn OmniProfileSink) {
    restore_omni_profile(session, |profile| hook.set_omni_profile(profile));
}

fn connect_hook<H: OmniProfileSink>(
    created: std::io::Result<(H, async_channel::Receiver<HookEvent>)>,
    session: &Session,
    debug: &mut DebugState,
) -> std::io::Result<(H, async_channel::Receiver<HookEvent>)> {
    debug.key_start_error = created.as_ref().err().map(ToString::to_string);
    let (hook, rx) = created?;
    restore_hook_profile(session, &hook);
    Ok((hook, rx))
}

fn calibration_notice(text: impl Into<String>, level: NoticeLevel) -> UiNotice {
    UiNotice::new("calibrate", text, level)
}

fn attached_context(current: &Attached) -> Result<CaptureContext, String> {
    let rect = game::client_rect(current.game.hwnd).map_err(|error| error.to_string())?;
    current_context(
        CaptureMethod::GraphicsCapture,
        current.game.hwnd,
        (rect.width, rect.height),
        game::dpi_scale(current.game.hwnd),
    )
}

/// 대상을 고른 뒤에만 호출한다. 대상 없이 화면을 먼저 잡는 경로는 없다.
fn start_calibration(
    attached: Option<&Attached>,
    menu: &mut MenuState,
    generation: u64,
    target: omni::CalibrationTarget,
) -> Result<CalibrationCapture, UiNotice> {
    menu.capture.clear();
    menu.open = None;
    let current = attached.ok_or_else(|| {
        calibration_notice("게임에 연결된 뒤 보정할 수 있습니다", NoticeLevel::Error)
    })?;
    let context = attached_context(current);
    let id = menu.capture.begin(CaptureKind::FullClient, generation);
    current
        .capture
        .as_ref()
        .expect("연결된 캡처 작업자")
        .submit(id, CaptureJob::FullClient);
    Ok(CalibrationCapture {
        id,
        context,
        target,
    })
}

/// 다른 요청(다른 대상 포함)이 대기 자리를 차지했거나 전경 세대가 바뀌었으면 멈춘 화면을 열지 않는다.
fn finish_calibration_capture(
    menu: &mut MenuState,
    pending: &mut Option<CalibrationCapture>,
    id: u64,
    generation: u64,
) -> Option<(Result<CaptureContext, String>, omni::CalibrationTarget)> {
    if pending.as_ref()?.id != id {
        return None;
    }
    let request = menu.capture.finish(id, generation);
    let pending = pending.take()?;
    (request == Some(CaptureKind::FullClient)).then_some((pending.context, pending.target))
}

fn saved_at(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = utc_civil(time);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// 목록 창 위치. 높이는 내용에 맞추고 클라이언트 안으로 민다.
fn menu_rect_at(client: PhysicalRect, x: i32, y: i32, height: u32) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            x,
            y,
            width: MENU_WIDTH,
            height,
        },
        client,
    )
}

/// 처음 열 때는 커서 옆(오른쪽 아래 12px), 같은 목록 창 안에서 바뀔 때는 `anchor` 자리 그대로.
fn menu_rect(client: PhysicalRect, anchor: Option<PhysicalRect>, height: u32) -> PhysicalRect {
    if let Some(anchor) = anchor {
        return menu_rect_at(client, anchor.x, anchor.y, height);
    }
    cursor_menu_rect(client, cursor_physical(), height)
}

fn cursor_menu_rect(
    client: PhysicalRect,
    cursor: Option<PhysicalPoint>,
    height: u32,
) -> PhysicalRect {
    menu_rect_at(
        client,
        cursor.map_or(client.x, |p| p.x).saturating_add(12),
        cursor.map_or(client.y, |p| p.y).saturating_add(12),
        height,
    )
}

fn hook_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<HookEvent>,
    menu_tx: async_channel::Sender<MenuInput>,
    paste_worker: Rc<PasteWorker>,
    foreground_epoch: Rc<omni::ForegroundEpoch>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        HookEvent::Foreground(on) => {
                            foreground_epoch.foreground(on);
                            paste_worker.set_foreground(on);
                            let _ = menu_tx.try_send(MenuInput::Hook {
                                event: next,
                                generation: foreground_epoch.current(),
                            });
                        }
                        HookEvent::AcquireDigit {
                            row,
                            generation: id,
                        } => {
                            let _ = menu_tx.try_send(MenuInput::Acquire {
                                id,
                                event: AcquireInput::Toggle(usize::from(row - 1)),
                                generation: foreground_epoch.current(),
                            });
                        }
                        HookEvent::Action {
                            action:
                                Action {
                                    key: ActionKey::Omni,
                                    phase,
                                },
                            at,
                        } => {
                            let _ = menu_tx.try_send(MenuInput::Omni(OmniInput {
                                phase,
                                at,
                                generation: foreground_epoch.current(),
                                view_generation: model.session.view_generation(),
                            }));
                        }
                        HookEvent::Action { .. }
                        | HookEvent::DismissItemMenu { .. }
                        | HookEvent::Mouse(_)
                        | HookEvent::ModeEnded(_) => {
                            let _ = menu_tx.try_send(MenuInput::Hook {
                                event: next,
                                generation: foreground_epoch.current(),
                            });
                        }
                        HookEvent::Record(_) => {}
                    }
                    match next {
                        HookEvent::Action { action, .. } => {
                            model.session.apply_action(action, tick_ms());
                            let (max, display) = model.session.max_and_display();
                            log::info!(
                                "action {:?} {:?}: max={max} display={display}",
                                action.key,
                                action.phase
                            );
                        }
                        HookEvent::Foreground(on) => {
                            model.debug.game_foreground = on;
                            log::info!("game foreground={on}");
                        }
                        HookEvent::Record(record) => model.debug.push_record(record),
                        HookEvent::AcquireDigit { .. }
                        | HookEvent::DismissItemMenu { .. }
                        | HookEvent::Mouse(_)
                        | HookEvent::ModeEnded(_) => {}
                    }
                    if model.force_redraw {
                        break;
                    }
                    event = rx.try_recv().ok();
                }
                cx.notify();
                model.force_redraw
            });
            // 한 update 안의 notify는 합쳐진다. 강제 모드는 이벤트마다 update를 끝내고
            // 전경 실행기를 양보해 그 사이 렌더링이 실행될 기회를 준다.
            if force_redraw {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        }
    })
}

fn log_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<LogMessage>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    hook: Weak<dyn OmniProfileSink>,
    menu_tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut event = Some(first);
                let mut changed = false;
                while let Some(next) = event {
                    // 줄 시각만 바뀐 것은 다시 그릴 이유가 아니다. 디버그 패널은 통계 갱신 때 읽는다.
                    changed |= !matches!(next, LogMessage::LastLine(_));
                    match next {
                        LogMessage::Event(event) => {
                            let area_logged = matches!(&event, LogEvent::AreaGenerated { .. });
                            let was_coast = model.session.on_coast();
                            model.session.apply_log(&event, tick_ms());
                            if area_logged && !was_coast && model.session.on_coast() {
                                let _ = menu_tx.try_send(MenuInput::CoastEntered);
                            }
                            if area_logged && let Some(hook) = hook.upgrade() {
                                restore_hook_profile(&model.session, &*hook);
                            }
                            let (max, display) = model.session.max_and_display();
                            log::info!(
                                "log applied: max={max} display={display} area={}",
                                model.session.last_area().map_or("-", |a| a.0.as_str())
                            );
                        }
                        LogMessage::LastLine(time) => model.debug.last_log_line = Some(time),
                        LogMessage::StartPatch(patch) => {
                            model.session.apply_start_patch(patch.as_deref());
                            log::info!("start patch={}", patch.as_deref().unwrap_or("unknown"));
                        }
                        LogMessage::Oversized(_) => {
                            let _ = notice_tx.try_send(PublishedNotice::capture(UiNotice::new(
                                "oversized",
                                "로그 줄 크기 초과",
                                NoticeLevel::Error,
                            )));
                        }
                        LogMessage::Error(error) => log::error!("로그 읽기 실패: {error}"),
                    }
                    if model.force_redraw {
                        break;
                    }
                    event = rx.try_recv().ok();
                }
                if changed {
                    cx.notify();
                }
                model.force_redraw
            });
            if force_redraw {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        }
    })
}

async fn publish_search_reload(
    menu_tx: &async_channel::Sender<MenuInput>,
    search: SearchStrings,
    load_templates: impl Future<Output = TemplateUpdate>,
) -> bool {
    // The coordinator drains this queue before Done. Do not wait for disk I/O
    // to invalidate the old menu and paste selection.
    if menu_tx
        .try_send(MenuInput::SearchReloaded(Ok(search)))
        .is_err()
    {
        return false;
    }
    let update = load_templates.await;
    menu_tx
        .try_send(MenuInput::TemplatesReloaded(update))
        .is_ok()
}

fn apply_search_reload(
    menu: &mut MenuState,
    paste: &mut PasteState,
    search: &mut SearchStrings,
    result: Result<SearchStrings, UiNotice>,
) -> UiNotice {
    menu.invalidate(paste);
    match result {
        Ok(loaded) => {
            *search = loaded;
            UiNotice::new(
                "search-reload",
                "검색 문자열을 다시 읽었습니다",
                NoticeLevel::Info,
            )
        }
        Err(notice) => {
            log::warn!("{}", notice.text);
            notice
        }
    }
}

fn watch_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<WatchResult>,
    menu_tx: async_channel::Sender<MenuInput>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    templates: Arc<TemplateStore>,
    copy_tx: Option<async_channel::Sender<CopyNoticeInput>>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(result) = rx.recv().await {
            let notice = match result {
                WatchResult::Guide(result) => {
                    let (notice, applied) = model.update(cx, |model, cx| {
                        let generation = model.session.view_generation();
                        let notice = watch::apply_guide_reload(&mut model.session, result);
                        let applied = model.session.view_generation() != generation;
                        cx.notify();
                        (notice, applied)
                    });
                    if !applied && menu_tx.try_send(MenuInput::GuideReloadFailed).is_err() {
                        break;
                    }
                    if let Some(tx) = &copy_tx {
                        let _ = tx.try_send(CopyNoticeInput::Recheck);
                    }
                    notice
                }
                WatchResult::SearchStrings(Ok(search)) => {
                    let load_templates = async {
                        let templates = Arc::clone(&templates);
                        cx.background_executor()
                            .spawn(async move { templates.reload_templates() })
                            .await
                    };
                    if !publish_search_reload(&menu_tx, search, load_templates).await {
                        break;
                    }
                    continue;
                }
                WatchResult::SearchStrings(Err(notice)) => {
                    if menu_tx
                        .try_send(MenuInput::SearchReloaded(Err(notice)))
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            };
            if notice_tx
                .try_send(PublishedNotice::capture(notice))
                .is_err()
            {
                break;
            }
        }
    })
}

/// 조정 작업이 끝날 때만 넘기는 창·작업자·저장 작업의 소유권과 참조.
struct Shutdown<'a> {
    windows: Windows,
    acquire_window: Option<AcquireWindow>,
    gem_links_window: Option<GemLinksWindow>,
    tree: TreeOverlay,
    settings_door: SettingsDoor<OpenSettings>,
    settings_wiring: &'a SettingsWiring,
    watcher: Option<Watcher>,
    watch_task: Option<Task<()>>,
    copy_tx: Option<async_channel::Sender<CopyNoticeInput>>,
    worker: Rc<PasteWorker>,
    menu_state: MenuState,
    paste_state: PasteState,
    pending_calibration: Option<CalibrationCapture>,
    calibration_context: Option<Result<CaptureContext, String>>,
    calibrate: Entity<CalibrateView>,
    capture_rx: Option<async_channel::Receiver<(u64, CaptureResult)>>,
    attached: Option<Attached>,
    calibration_save: Option<Task<()>>,
    copy_task: Option<Task<()>>,
    queue: &'a RefCell<Option<SaveQueue>>,
    tracker: &'a RefCell<SaveTracker>,
    app_state: RuntimeAppState,
    home: &'a Path,
    app_file: &'a Path,
    done_rx: async_channel::Receiver<SaveDone>,
}

async fn graceful_quit(cx: &mut AsyncApp, shutdown: Shutdown<'_>) {
    let Shutdown {
        mut windows,
        acquire_window,
        gem_links_window,
        mut tree,
        mut settings_door,
        settings_wiring,
        watcher,
        watch_task,
        copy_tx,
        worker,
        mut menu_state,
        mut paste_state,
        mut pending_calibration,
        mut calibration_context,
        calibrate,
        capture_rx,
        attached,
        calibration_save,
        copy_task,
        queue,
        tracker,
        mut app_state,
        home,
        app_file,
        done_rx,
    } = shutdown;
    let model = &settings_wiring.model;
    let slots = &settings_wiring.slots;
    // 저장이 지연돼도 첫 await 전에 창과 입력·대기 요청부터 정리한다.
    windows.hide();
    if let Some(popup) = acquire_window {
        popup.close(cx);
    }
    if let Some(popup) = gem_links_window {
        popup.close(cx);
    }
    tree.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
    windows.notices.close(cx);
    let mut host = NativeSettings {
        cx,
        wiring: settings_wiring,
        game: None,
    };
    settings_door.close(&mut host, None);
    drop(watcher);
    drop(watch_task);
    if let Some(tx) = &copy_tx {
        tx.close();
    }
    model.update(cx, |model, _| slots.borrow_mut().close(&mut model.session));
    worker.set_foreground(false);
    menu_state.invalidate(&mut paste_state);
    reset_wheel(attached.as_ref().and_then(|a| a.hook.as_deref()));
    pending_calibration.take();
    calibration_context.take();
    calibrate.update(cx, |view, cx| view.clear(cx));
    drop(capture_rx);
    if let Some(current) = attached {
        current.stop(cx).await;
    }
    let worker = Rc::try_unwrap(worker)
        .ok()
        .expect("훅 펌프 종료 후 붙여넣기 작업자");
    cx.background_executor()
        .spawn(async move {
            worker.stop();
        })
        .await;
    if let Some(save) = calibration_save {
        save.await;
    }
    if let Some(task) = copy_task {
        task.await;
    }
    UiSettings::drain_saves(&settings_wiring.settings, cx).await;
    let queue = queue.borrow_mut().take();
    let app_generation = queue.as_ref().and_then(|queue| {
        model.update(cx, |model, _| {
            app_state.enqueue_shutdown(
                &mut model.session,
                home,
                app_file,
                queue,
                &mut tracker.borrow_mut(),
            )
        })
    });
    cx.background_executor()
        .spawn(async move {
            if let Some(queue) = queue {
                queue.shutdown();
            }
        })
        .await;
    while let Ok(done) = done_rx.try_recv() {
        let current = if done.path == app_file {
            app_generation == Some(done.generation)
        } else {
            model.read_with(cx, |model, _| {
                tracker
                    .borrow()
                    .accepts(&done, |slot| model.session.slot_epoch(slot))
            })
        };
        if current && let Err(error) = done.result {
            log::error!("최종 저장 실패: {error}");
        }
    }
    for hwnd in windows.hwnds {
        window::forget(hwnd);
    }
    log::info!("graceful quit complete");
    cx.update(|cx| cx.quit());
}

fn start(
    cx: &mut App,
    dirs: AppDirs,
    settings: Settings,
    startup: Startup,
    mut app_state: RuntimeAppState,
    session: Session,
) -> Result<()> {
    let tray = Tray::create()?;
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: settings.debug.force_redraw,
    });
    let initial = PhysicalRect {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };
    let (menu_tx, menu_rx) = async_channel::unbounded();
    let guide_tx = menu_tx.clone();
    let mut guide_subscription = None;
    let (_, guide_hwnd) = open_overlay(cx, WindowMode::Passive, initial, 1.0, false, |_, cx| {
        // Subscribe before open_window's first layout.
        guide_subscription = Some(cx.subscribe(
            &cx.entity(),
            move |_, _, event: &GuidePanelEvent, _| {
                let GuidePanelEvent::ContentHeight(height) = *event;
                let _ = guide_tx.try_send(MenuInput::GuideHeight(height));
            },
        ));
        GuidePanel::new(model.clone(), cx)
    })?;
    let debug_tx = menu_tx.clone();
    let mut debug_subscription = None;
    let (_, debug_hwnd) = open_overlay(cx, WindowMode::Passive, initial, 1.0, false, |_, cx| {
        // Subscribe before open_window's first layout.
        debug_subscription = Some(cx.subscribe(
            &cx.entity(),
            move |_, _, event: &DebugPanelEvent, _| {
                let DebugPanelEvent::ContentHeight(height) = *event;
                let _ = debug_tx.try_send(MenuInput::DebugHeight(height));
            },
        ));
        DebugPanel::new(model.clone(), cx)
    })?;
    let ui_tx = menu_tx.clone();
    let foreground_epoch = Rc::new(omni::ForegroundEpoch::default());
    let ui_epoch = foreground_epoch.clone();
    let mut menu_entity = None;
    let (_, menu_hwnd) =
        open_overlay(cx, WindowMode::Interactive, initial, 1.0, false, |_, cx| {
            menu_entity = Some(cx.entity());
            SearchMenu::default()
        })?;
    let menu = menu_entity.expect("검색 메뉴 엔티티");
    let menu_subscription = cx.subscribe(&menu, move |_, event: &SearchMenuEvent, _| {
        let _ = ui_tx.try_send(MenuInput::Ui {
            event: event.clone(),
            generation: ui_epoch.current(),
        });
    });
    let calibrate_tx = menu_tx.clone();
    let calibrate_epoch = foreground_epoch.clone();
    let mut calibrate_entity = None;
    let (_, calibrate_hwnd) =
        open_overlay(cx, WindowMode::Interactive, initial, 1.0, false, |_, cx| {
            calibrate_entity = Some(cx.entity());
            CalibrateView::default()
        })?;
    let calibrate = calibrate_entity.expect("보정 화면 엔티티");
    let calibrate_subscription = cx.subscribe(&calibrate, move |_, event: &CalibrateEvent, _| {
        let _ = calibrate_tx.try_send(MenuInput::Calibration {
            event: *event,
            generation: calibrate_epoch.current(),
        });
    });
    let mut slot_entity = None;
    let (_, slot_hwnd) =
        open_overlay(cx, WindowMode::Interactive, initial, 1.0, false, |_, cx| {
            slot_entity = Some(cx.entity());
            GuideSelect::new(model.clone(), cx)
        })?;
    let slot_view = slot_entity.expect("가이드 선택 창 엔티티");
    let acquire_tx = menu_tx.clone();
    let acquire_epoch = foreground_epoch.clone();
    let acquire_input: Rc<dyn Fn(u64, AcquireInput)> = Rc::new(move |id, event| {
        let _ = acquire_tx.try_send(MenuInput::Acquire {
            id,
            event,
            generation: acquire_epoch.current(),
        });
    });
    let (worker, outcomes) = PasteWorker::start(Win32Backend, settings.timing.paste_delay_ms);
    worker.set_foreground(false);
    let worker = Rc::new(worker);
    let mut windows = Windows {
        hwnds: [guide_hwnd, debug_hwnd, menu_hwnd, calibrate_hwnd, slot_hwnd],
        notices: NoticeWindows::default(),
        select_size: guide_select::physical_size(14, 1),
        guide_height: initial.height,
        guide_placement: None,
        debug_height: initial.height,
        menu_rect: initial,
    };
    let (notice_tx, notice_rx) = async_channel::unbounded();
    let session_notices = notice_tx.clone();
    let (done_tx, done_rx) = async_channel::unbounded();
    let queue = Rc::new(RefCell::new(Some(SaveQueue::start(done_tx))));
    let observer_queue = queue.clone();
    let tracker = Rc::new(RefCell::new(SaveTracker::default()));
    let observer_tracker = tracker.clone();
    let observer_home = dirs.home.clone();
    let observer_worker = Rc::downgrade(&worker);
    let observer_epoch = foreground_epoch.clone();
    let mut observed_view = model.read(cx).session.view_generation();
    let observer = cx.observe(&model, move |model, cx| {
        model.update(cx, |model, _| {
            let generation = model.session.view_generation();
            if observed_view != generation {
                observed_view = generation;
                observer_epoch.foreground(false);
                if let Some(worker) = observer_worker.upgrade() {
                    worker.set_foreground(false);
                    worker.set_foreground(model.debug.game_foreground);
                }
            }
            if let Some(queue) = observer_queue.borrow().as_ref() {
                enqueue_slots(
                    &mut model.session,
                    &observer_home,
                    queue,
                    &mut observer_tracker.borrow_mut(),
                    false,
                );
            }
            for notice in model.session.take_notices() {
                let _ = session_notices.try_send(PublishedNotice::capture(notice));
            }
        });
    });
    let slots = Rc::new(RefCell::new(SlotOverlay::default()));
    let ui_slots = Rc::clone(&slots);
    let slot_model = model.clone();
    let slot_tx = menu_tx.clone();
    let slot_notices = notice_tx.clone();
    let slot_subscription = cx.subscribe(&slot_view, move |_, event: &GuideSelectEvent, cx| {
        let result = slot_model.update(cx, |model, cx| {
            let mut slots = ui_slots.borrow_mut();
            if !slots.is_open() || !model.debug.game_foreground {
                return Ok(());
            }
            match event {
                GuideSelectEvent::Import => apply_slot_event(
                    model,
                    cx,
                    &mut slots,
                    &CharacterEvent::Import(ImportTarget::New),
                    ImportOrigin::Guide,
                    &slot_tx,
                ),
                GuideSelectEvent::Select(_) | GuideSelectEvent::Close => {
                    if let GuideSelectEvent::Select(number) = event {
                        model.session.select_slot(*number)?;
                    }
                    slots.close(&mut model.session);
                    cx.notify();
                    Ok(())
                }
            }
        });
        if let Err(notice) = result {
            let _ = slot_notices.try_send(PublishedNotice::capture(notice));
        }
    });
    let Startup {
        mut search,
        watch,
        copy_files,
        notices: startup_notices,
        restart_section,
    } = startup;
    let (copy_tx, copy_rx) = async_channel::unbounded();
    let copy_task = copy_files.map(|files| copy_notice_pump(cx, files, copy_rx, menu_tx.clone()));
    let copy_tx = copy_task.as_ref().map(|_| copy_tx);
    if let Some(tx) = &copy_tx {
        // The first result populates the choices and remembers plain file diagnostics.
        let _ = tx.try_send(CopyNoticeInput::Recheck);
    }
    let choice_tx = menu_tx.clone();
    let choice_epoch = foreground_epoch.clone();
    let on_choice: Rc<dyn Fn(ChoiceClick)> = Rc::new(move |click| {
        let _ = choice_tx.try_send(MenuInput::NoticeChoice {
            click,
            generation: choice_epoch.current(),
        });
    });
    let template_store = Arc::new(TemplateStore::new(dirs.state.clone()));
    let (watcher, watch_task) = match watch {
        Some((watcher, rx)) => (
            Some(watcher),
            Some(watch_pump(
                cx,
                model.clone(),
                rx,
                menu_tx.clone(),
                notice_tx.clone(),
                Arc::clone(&template_store),
                copy_tx.clone(),
            )),
        ),
        None => (None, None),
    };
    // 실행 중 `[ui]` 값과 그 저장은 설정 창이 닫혀도 이어지도록 앱 조정 작업이 소유한다.
    let settings_wiring = SettingsWiring {
        model: model.clone(),
        slots: slots.clone(),
        settings: cx
            .new(|_| UiSettings::new(settings.clone(), dirs.settings_file.clone(), restart::spawn)),
        tx: menu_tx.clone(),
    };
    let restart_tx = menu_tx.clone();
    let restart_subscription = cx.subscribe(
        &settings_wiring.settings,
        move |_, outcome: &ApplyResult, _| {
            if matches!(outcome, ApplyResult::RestartStarted(_)) {
                let _ = restart_tx.try_send(MenuInput::RestartStarted);
            }
        },
    );
    cx.spawn(async move |cx| {
        // 구독과 저장 작업자의 수명은 앱 조정 작업에 묶는다.
        let _observer = observer;
        let _restart_subscription = restart_subscription;
        let _guide_subscription = guide_subscription;
        let _debug_subscription = debug_subscription;
        let _menu_subscription = menu_subscription;
        let _calibrate_subscription = calibrate_subscription;
        let _slot_subscription = slot_subscription;
        let mut acquire_window: Option<AcquireWindow> = None;
        let mut gem_links_window: Option<GemLinksWindow> = None;
        let mut item_menu_window: Option<OpenItemMenu> = None;
        let tree_tx = menu_tx.clone();
        let mut tree = TreeOverlay::new(move |data| {
            let _ = tree_tx.try_send(MenuInput::TreeLoaded(data));
        });
        let mut detection_ticket = None;
        let mut ready_menu = None;
        let omni_long_ms = settings.timing.omni_long_press_ms;
        let app_file = dirs.state.join("app.json");
        let mut placement_save = None;
        let mut menu_state = MenuState::default();
        let mut paste_state = PasteState::default();
        let mut attached: Option<Attached> = None;
        let mut capture_rx: Option<async_channel::Receiver<(u64, CaptureResult)>> = None;
        let mut templates = TemplateCache::default();
        let mut template_revision = TemplateRevision::default();
        let mut pending_calibration: Option<CalibrationCapture> = None;
        let mut calibration_context: Option<Result<CaptureContext, String>> = None;
        let mut calibration_id = 0;
        let mut calibration_save: Option<Task<()>> = None;
        let mut shown = [false; 6];
        let mut settings_door = SettingsDoor::default();
        let mut paused = false;
        let mut next_search = Instant::now();
        let mut next_check = Instant::now();
        let mut next_stats = Instant::now();
        for notice in startup_notices {
            windows.notices.publish(notice);
        }
        log::info!("startup ready; waiting for game");
        if let Some(section) = restart_section {
            let mut host = NativeSettings {
                cx,
                wiring: &settings_wiring,
                game: None,
            };
            if let Err(error) = settings_door.open(&mut host, section) {
                windows.notices.push(settings_open_failed(error));
            }
        }
        'running: loop {
            let previous_select_size = windows.select_size;
            windows.select_size = {
                let font_size = cx.update(|cx| cx.global::<theme::Theme>().font_size);
                let rows = model.read_with(cx, |m, _| m.session.occupied_slots());
                guide_select::physical_size(font_size, rows)
            };
            let previous_guide_height = windows.guide_height;
            let previous_debug_height = windows.debug_height;
            let mut guide_client_changed = false;
            if let Some(current) = attached.as_ref().filter(|current| current.hook.is_none()) {
                let foreground = game::foreground_pid() == Some(current.game.pid);
                let changed = model.update(cx, |model, cx| {
                    if model.debug.game_foreground == foreground {
                        return false;
                    }
                    model.debug.game_foreground = foreground;
                    cx.notify();
                    true
                });
                if changed {
                    foreground_epoch.foreground(foreground);
                    worker.set_foreground(foreground);
                    let _ = menu_tx.try_send(MenuInput::Hook {
                        event: HookEvent::Foreground(foreground),
                        generation: foreground_epoch.current(),
                    });
                }
            }
            for command in tray.poll() {
                match command {
                    TrayCommand::OpenSettings => {
                        let mut host = NativeSettings {
                            cx,
                            wiring: &settings_wiring,
                            game: attached.as_ref().map(|current| current.game.hwnd),
                        };
                        if let Err(error) =
                            settings_door.open(&mut host, SettingsSection::Character)
                        {
                            windows.notices.push(settings_open_failed(error));
                        }
                    }
                    TrayCommand::OpenSettingsFolder => {
                        if let Err(error) = open_folder(&dirs.home) {
                            windows.notices.push(UiNotice::new(
                                "open-folder",
                                error,
                                NoticeLevel::Error,
                            ));
                        }
                    }
                    TrayCommand::Calibrate => {
                        if attached.is_none() {
                            windows.notices.push(calibration_notice(
                                "게임에 연결된 뒤 보정할 수 있습니다",
                                NoticeLevel::Error,
                            ));
                        } else if !slots.borrow().is_open() {
                            app_state.tray_calibration = true;
                        }
                    }
                    TrayCommand::ToggleDebug => {
                        let hook = attached
                            .as_ref()
                            .and_then(|current| current.hook.as_deref());
                        let on =
                            app_state.toggle_debug(hook.map(|hook| hook as &dyn DebugRecording));
                        log::info!("debug visible={on}");
                    }
                    TrayCommand::ToggleLogPause => {
                        paused = !paused;
                        if let Some(current) = &attached
                            && let Some(log) = &current.log
                        {
                            log.set_paused(paused);
                        }
                        model.update(cx, |model, cx| {
                            model.debug.log_paused = paused;
                            cx.notify();
                        });
                        log::info!("log paused={paused}");
                    }
                    TrayCommand::Quit => break 'running,
                }
            }
            while let Ok(done) = done_rx.try_recv() {
                let current = if done.path == app_file {
                    placement_save == Some(done.generation)
                } else {
                    model.read_with(cx, |model, _| {
                        tracker
                            .borrow()
                            .accepts(&done, |slot| model.session.slot_epoch(slot))
                    })
                };
                if current && let Err(error) = done.result {
                    if done.path != app_file
                        && let Some((_, window)) = &settings_door.open
                    {
                        window.character.update(cx, |v, cx| {
                            v.set_error(Some(format!("저장 실패: {error}")), cx)
                        });
                        continue;
                    }
                    windows.notices.push(UiNotice::new(
                        "save-error",
                        format!("저장 실패: {error}"),
                        NoticeLevel::Error,
                    ));
                }
            }
            while let Ok(notice) = notice_rx.try_recv() {
                windows.notices.publish(notice);
            }
            let now = Instant::now();
            let mut refresh_targets = now >= next_check;
            if attached.is_some() && now >= next_check {
                next_check = now + Duration::from_millis(250);
                let current = attached.as_mut().expect("attached");
                if !game::is_alive(&current.game) {
                    windows.hide();
                    app_state.tray_calibration = false;
                    windows.notices.hide();
                    shown = [false; 6];
                    windows.guide_placement = None;
                    app_state.guide_fade = GuideFadeWatch::default();
                    worker.set_foreground(false);
                    worker.set_target(None);
                    if let Some(notice) = menu_state.disconnect(
                        &mut paste_state,
                        foreground_epoch.current(),
                        pending_calibration.is_some(),
                    ) {
                        windows.notices.push(notice);
                    }
                    capture_rx = None;
                    pending_calibration = None;
                    calibration_context = None;
                    calibrate.update(cx, |view, cx| view.clear(cx));
                    if let Some(popup) = acquire_window.take() {
                        popup.close(cx);
                    }
                    if let Some(popup) = gem_links_window.take() {
                        popup.close(cx);
                    }
                    if let Some(popup) = item_menu_window.take() {
                        popup.close(cx, current.hook.as_deref());
                    }
                    tree.close(cx, current.hook.as_deref());
                    reset_wheel(current.hook.as_deref());
                    model.update(cx, |model, cx| {
                        slots.borrow_mut().close(&mut model.session);
                        model.debug.game_foreground = false;
                        cx.notify();
                    });
                    attached.take().expect("attached").stop(cx).await;
                    // 종료 중 펌프가 비운 옛 연결의 입력도 모두 무효화한다.
                    foreground_epoch.foreground(false);
                    worker.set_foreground(false);
                    model.update(cx, |model, cx| {
                        model.debug.game_foreground = false;
                        model.debug.stats = None;
                        model.debug.key_start_error = None;
                        cx.notify();
                    });
                    log::info!("game detached; waiting");
                    next_search = Instant::now();
                } else if let Ok(rect) = game::client_rect(current.game.hwnd) {
                    let scale = game::dpi_scale(current.game.hwnd);
                    if rect != current.rect || scale != current.scale {
                        if calibration_context.is_some() {
                            let captured_size = calibrate.read_with(cx, |view, _| {
                                view.state
                                    .as_ref()
                                    .map(|state| (state.image.width, state.image.height))
                            });
                            if captured_size != Some((rect.width, rect.height)) {
                                calibration_context = None;
                                calibrate.update(cx, |view, cx| view.clear(cx));
                                windows.notices.push(calibration_notice(
                                    "클라이언트 크기가 바뀌어 보정을 취소했습니다",
                                    NoticeLevel::Error,
                                ));
                            } else {
                                cx.update(|cx| request_place(cx, calibrate_hwnd, rect));
                            }
                        }
                        cx.update(|cx| windows.place(cx, &app_state.saved.value, rect, &[1, 4]));
                        guide_client_changed = true;
                        current.rect = rect;
                        current.scale = scale;
                        log::info!("game placement rect={rect:?} scale={scale}");
                    }
                }
            }
            if attached.is_none() && now >= next_search {
                next_search = now + Duration::from_secs(3);
                if let Some(game) = game::find_game(&settings.paths.game_exe_names)
                    && let Ok(rect) = game::client_rect(game.hwnd)
                {
                    let scale = game::dpi_scale(game.hwnd);
                    if !elevation::self_elevated() {
                        match elevation::is_elevated(game.pid) {
                            Ok(true) => windows.notices.push(UiNotice::new(
                                "elevation",
                                "훅과 키 보내기가 막힙니다",
                                NoticeLevel::Error,
                            )),
                            Err(error) if error.code().0 as u32 == 0x80070005 => {
                                windows.notices.push(UiNotice::new(
                                    "elevation",
                                    "훅과 키 보내기가 막힙니다",
                                    NoticeLevel::Error,
                                ))
                            }
                            Err(error) => log::warn!("게임 권한 확인 실패: {error}"),
                            Ok(false) => {}
                        }
                    }
                    let mut current = Attached {
                        game,
                        rect,
                        scale,
                        hook: None,
                        hook_rx: None,
                        log: None,
                        pumps: Vec::new(),
                        capture: None,
                    };
                    match build_tables(&settings, exile_platform::keys::resolve) {
                        Ok(tables) => {
                            let created = HookThread::start(
                                GameTarget {
                                    pid: current.game.pid,
                                    hwnd: current.game.hwnd,
                                },
                                tables,
                                &settings.timing,
                            );
                            let connected = model.update(cx, |model, _| {
                                connect_hook(created, &model.session, &mut model.debug)
                            });
                            match connected {
                                Ok((hook, rx)) => {
                                    hook.set_debug(app_state.debug_open);
                                    current.hook = Some(Rc::new(hook));
                                    current.hook_rx = Some(rx.clone());
                                    current.pumps.push(cx.update(|cx| {
                                        hook_pump(
                                            cx,
                                            model.clone(),
                                            rx,
                                            menu_tx.clone(),
                                            worker.clone(),
                                            foreground_epoch.clone(),
                                        )
                                    }));
                                }
                                Err(error) => windows.notices.push(UiNotice::new(
                                    "hook",
                                    format!("훅 시작 실패: {error}"),
                                    NoticeLevel::Error,
                                )),
                            }
                        }
                        Err(error) => windows.notices.push(UiNotice::new(
                            "bindings",
                            format!("단축키 설정 오류: {error:?}"),
                            NoticeLevel::Error,
                        )),
                    }
                    let log_path = paths::log_file(&settings.paths, &current.game.exe_path);
                    let (tx, rx) = async_channel::bounded(1024);
                    match LogReader::spawn(log_path.clone(), tx) {
                        Ok(reader) => {
                            reader.set_paused(paused);
                            current.log = Some(reader);
                            let hook: Weak<dyn OmniProfileSink> = match current.hook.as_ref() {
                                Some(hook) => Rc::downgrade(hook) as Weak<dyn OmniProfileSink>,
                                None => Weak::<HookHandle>::new(),
                            };
                            current.pumps.push(cx.update(|cx| {
                                log_pump(
                                    cx,
                                    model.clone(),
                                    rx,
                                    notice_tx.clone(),
                                    hook,
                                    menu_tx.clone(),
                                )
                            }));
                        }
                        Err(error) => windows.notices.push(UiNotice::new(
                            "log-start",
                            format!("로그 시작 실패: {error}"),
                            NoticeLevel::Error,
                        )),
                    }
                    model.update(cx, |model, cx| {
                        model.debug.game_foreground =
                            game::foreground_pid() == Some(current.game.pid);
                        cx.notify();
                    });
                    let hwnd = current.game.hwnd;
                    let (capture, results) =
                        CaptureWorker::start_with(move || WgcSource::new(hwnd));
                    current.capture = Some(capture);
                    capture_rx = Some(results);
                    let store = Arc::clone(&template_store);
                    let update = cx
                        .background_executor()
                        .spawn(async move { store.reload_templates() })
                        .await;
                    for notice in template_revision.apply(update, &mut templates) {
                        windows.notices.push(notice);
                    }
                    worker.set_target(Some(current.game.pid));
                    worker.set_foreground(
                        model.read_with(cx, |model, _| model.debug.game_foreground),
                    );
                    log::info!(
                        "game attached pid={} rect={rect:?} scale={scale} log={}",
                        current.game.pid,
                        log_path.display()
                    );
                    attached = Some(current);
                    next_check = now + Duration::from_millis(250);
                }
            }
            // 커서 이탈은 보이는 목록 창의 물리 사각형으로 판정한다(요소 on_hover에 의존하지 않는다).
            if shown[2]
                && menu_state.open.is_some()
                && menu_state.exit.left(cursor_physical(), windows.menu_rect)
            {
                menu_state.open = None;
            }
            loop {
                let hook = attached.as_ref().and_then(|a| a.hook.as_deref());
                // A slot import can change the session while this queue is drained.
                // Observe the generation before each event and before reading Done.
                let generation = model.read_with(cx, |model, _| {
                    paste_state.sync_popup(&model.session);
                    model.session.view_generation()
                });
                if menu_state.sync_view_generation(&mut paste_state, generation) {
                    tree.close(cx, hook);
                    reset_wheel(hook);
                    if let Some(popup) = gem_links_window.take() {
                        popup.close(cx);
                    }
                    if let Some(popup) = item_menu_window.take() {
                        popup.close(cx, hook);
                    }
                    pending_calibration = None;
                    calibration_context = None;
                    calibrate.update(cx, |view, cx| view.clear(cx));
                }
                let Some(event) = app_state.next_menu_input(
                    || {
                        take_menu_input(
                            &mut ready_menu,
                            &menu_rx,
                            attached.as_ref().and_then(|a| a.hook_rx.as_ref()),
                            || {
                                menu_state.omni_delay(
                                    foreground_epoch.current(),
                                    tick_ms(),
                                    omni_long_ms,
                                ) == Some(0)
                            },
                        )
                    },
                    attached.is_some(),
                    &foreground_epoch,
                    || {
                        model.read_with(cx, |model, _| model.debug.game_foreground)
                            && attached
                                .as_ref()
                                .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
                    },
                    hook.map(|hook| hook as &dyn DebugRecording),
                ) else {
                    break;
                };
                if matches!(event, MenuInput::RestartStarted) {
                    break 'running;
                }
                if let Some(popup) = take_dismissed_item_menu(
                    &mut item_menu_window,
                    &event,
                    generation,
                    OpenItemMenu::visible_id,
                ) {
                    popup.close(cx, hook);
                }
                let mut host = NativeSettings {
                    cx,
                    wiring: &settings_wiring,
                    game: attached.as_ref().map(|current| current.game.hwnd),
                };
                if let Some(result) = settings_input(&mut settings_door, &mut host, &event) {
                    if let Err(error) = result {
                        windows.notices.push(settings_open_failed(error));
                    }
                    continue;
                }
                if guide_select_allowed(
                    &event,
                    attached.is_some(),
                    pending_calibration.is_some() || calibration_context.is_some(),
                    model.read_with(cx, |m, _| m.debug.game_foreground),
                    &foreground_epoch,
                ) && model.update(cx, |m, _| {
                    guide_select_input(
                        &event,
                        &mut slots.borrow_mut(),
                        &mut m.session,
                        &mut menu_state,
                        &mut paste_state,
                    )
                }) {
                    worker.set_foreground(false);
                    worker.set_foreground(model.read_with(cx, |m, _| m.debug.game_foreground));
                    tree.close(cx, hook);
                    reset_wheel(hook);
                    if let Some(popup) = gem_links_window.take() {
                        popup.close(cx);
                    }
                    if let Some(popup) = item_menu_window.take() {
                        popup.close(cx, hook);
                    }
                    pending_calibration = None;
                    calibration_context = None;
                    calibrate.update(cx, |view, cx| view.clear(cx));
                    continue;
                }
                let mut menu_anchor: Option<PhysicalRect> = None;
                let effect = match event {
                    MenuInput::GuideHeight(height) => {
                        windows.guide_height = height;
                        continue;
                    }
                    MenuInput::DebugHeight(height) => {
                        windows.debug_height = height;
                        continue;
                    }
                    MenuInput::SlotImport {
                        token,
                        result,
                        origin,
                    } => {
                        let stamp = saved_at(SystemTime::now());
                        let result = model.update(cx, |model, cx| {
                            let result = slots.borrow_mut().finish_import(
                                &mut model.session,
                                token,
                                result,
                                &stamp,
                            );
                            cx.notify();
                            result
                        });
                        if let Err(notice) = result {
                            let open = settings_door.open.as_ref();
                            match import_error_route(origin, open.map(|(id, _)| *id)) {
                                ImportErrorRoute::Notice => windows.notices.push(notice),
                                ImportErrorRoute::SettingsLine => {
                                    if let Some((_, w)) = open {
                                        w.character
                                            .update(cx, |v, cx| v.set_error(Some(notice.text), cx));
                                    }
                                }
                                ImportErrorRoute::Discard => {}
                            }
                        }
                        continue;
                    }
                    MenuInput::NoticeChoice { click, generation } => {
                        if let Some(tx) = &copy_tx
                            && foreground_epoch.accepts(generation)
                            && attached.as_ref().is_some_and(|current| {
                                game::foreground_pid() == Some(current.game.pid)
                            })
                            && let Some(action) = windows.notices.choose(click)
                        {
                            let _ = tx.try_send(CopyNoticeInput::Action(action));
                        }
                        continue;
                    }
                    MenuInput::CopyNotices {
                        notices,
                        outcome,
                        completed,
                    } => {
                        windows.notices.reconcile_copies(notices, completed);
                        if let Some(notice) = outcome {
                            windows.notices.publish(notice);
                        }
                        continue;
                    }
                    reload @ (MenuInput::SearchReloaded(_) | MenuInput::GuideReloadFailed) => {
                        if let MenuInput::SearchReloaded(result) = reload {
                            let notice = apply_search_reload(
                                &mut menu_state,
                                &mut paste_state,
                                &mut search,
                                result,
                            );
                            windows.notices.push(notice);
                        } else {
                            menu_state.invalidate(&mut paste_state);
                        }
                        pending_calibration = None;
                        foreground_epoch.foreground(false);
                        worker.set_foreground(false);
                        worker.set_foreground(
                            model.read_with(cx, |model, _| model.debug.game_foreground),
                        );
                        reset_wheel(hook);
                        continue;
                    }
                    MenuInput::TemplatesReloaded(update) => {
                        refresh_targets = true;
                        for notice in template_revision.apply(update, &mut templates) {
                            windows.notices.push(notice);
                        }
                        continue;
                    }
                    MenuInput::Hook {
                        event: HookEvent::Foreground(false),
                        ..
                    } => {
                        tree.close(cx, hook);
                        if let Some(popup) = gem_links_window.take() {
                            popup.close(cx);
                        }
                        omni::on_hook_event(
                            &mut menu_state,
                            &mut paste_state,
                            HookEvent::Foreground(false),
                            &search,
                            false,
                        );
                        pending_calibration = None;
                        calibrate.update(cx, |view, cx| view.end_drag(cx));
                        if let Some(popup) = &mut acquire_window {
                            if let Some(hook) = hook {
                                hook.set_acquire_rect(None);
                            }
                            popup.hide();
                        }
                        reset_wheel(hook);
                        continue;
                    }
                    MenuInput::Hook {
                        event: HookEvent::ModeEnded(Mode::Wheel),
                        ..
                    } => {
                        omni::on_hook_event(
                            &mut menu_state,
                            &mut paste_state,
                            HookEvent::ModeEnded(Mode::Wheel),
                            &search,
                            false,
                        );
                        continue;
                    }
                    MenuInput::Hook {
                        event: HookEvent::ModeEnded(Mode::Tree),
                        ..
                    } => {
                        if hook.is_none_or(|hook| hook.mode() != Mode::Tree) {
                            tree.close(cx, hook);
                        }
                        continue;
                    }
                    MenuInput::TreeLoaded(data) => {
                        if let Some(target) = attached.as_ref().and_then(|a| {
                            a.tree_target(&app_state.saved.value, foreground_epoch.current())
                        }) {
                            if let Err(notice) = tree.loaded(cx, &model, data, &target) {
                                windows.notices.push(notice);
                            }
                        } else {
                            tree.close(cx, hook);
                        }
                        continue;
                    }
                    MenuInput::Hook {
                        event: HookEvent::Action { action, .. },
                        generation,
                    } if TreeOverlay::handles(action.key) => {
                        if tree.active()
                            && let Some(target) = attached
                                .as_ref()
                                .and_then(|a| a.tree_target(&app_state.saved.value, generation))
                            && let Err(notice) = tree.action(cx, &model, action, &target)
                        {
                            windows.notices.push(notice);
                        }
                        continue;
                    }
                    MenuInput::Hook {
                        event:
                            HookEvent::Mouse(MouseEvent::Button {
                                button,
                                down,
                                point,
                            }),
                        generation,
                    } => {
                        if foreground_epoch.accepts(generation)
                            && let Some(current) = attached.as_ref().filter(|a| a.in_foreground())
                            && let Some(rect) = tree.button(button, down, point, current.rect)
                        {
                            let active_slot = model.read_with(cx, |m, _| m.session.active_slot());
                            placement_save = app_state.save_tree_rect(
                                rect,
                                active_slot,
                                &app_file,
                                queue.borrow().as_ref(),
                            );
                        }
                        continue;
                    }
                    MenuInput::Omni(input) if input.view_generation == generation => {
                        let current = attached.as_ref().expect("연결");
                        let calibrating =
                            pending_calibration.is_some() || calibration_context.is_some();
                        let selector_open = slots.borrow().is_open();
                        if matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) {
                            tree.close(cx, hook);
                            let fallback =
                                model.read_with(cx, |model, _| omni_fallback(&model.session));
                            route_omni_press(
                                &mut menu_state,
                                input,
                                OmniBarriers {
                                    calibrating,
                                    selector_open,
                                    links_open: gem_links_window.is_some(),
                                    fallback,
                                },
                                &search,
                                &templates,
                                || attached_context(current),
                                |command| match command {
                                    OmniCommand::CloseLinks => {
                                        if let Some(popup) = gem_links_window.take() {
                                            popup.close(cx);
                                        }
                                    }
                                    OmniCommand::CloseSelector => model.update(cx, |model, _| {
                                        slots.borrow_mut().close(&mut model.session)
                                    }),
                                    OmniCommand::ResetPaste => {
                                        paste_state.clear();
                                        reset_wheel(hook);
                                    }
                                    OmniCommand::Copy(id) => {
                                        worker.copy(id, settings.timing.copy_wait_ms)
                                    }
                                    OmniCommand::Detect {
                                        id,
                                        targets,
                                        client_size,
                                    } => {
                                        detection_ticket = hook.map(HookHandle::mode_ticket);
                                        current.capture.as_ref().expect("캡처 작업자").submit(
                                            id,
                                            CaptureJob::Detect {
                                                targets,
                                                client_size,
                                                tolerance: settings.capture.tolerance.min(255)
                                                    as u8,
                                                save_failed: settings
                                                    .debug
                                                    .save_failed_captures
                                                    .then(|| dirs.logs.join("failed-captures")),
                                            },
                                        );
                                    }
                                },
                            );
                            MenuEffect::None
                        } else if !calibrating
                            && !selector_open
                            && menu_state.omni_hold(
                                input.generation,
                                input.phase,
                                input.at,
                                omni_long_ms,
                            )
                        {
                            resolve_omni(
                                cx,
                                &model,
                                &mut menu_state,
                                input.generation,
                                &search,
                                current,
                                &templates,
                            )
                        } else {
                            continue;
                        }
                    }
                    MenuInput::OmniDeadline => {
                        let epoch = foreground_epoch.current();
                        let Some(current) = attached.as_ref().filter(|a| a.in_foreground()) else {
                            menu_state.clear_omni();
                            continue;
                        };
                        if !hook_inbox_drained(current.hook_rx.as_ref()) {
                            continue;
                        }
                        if !model.read_with(cx, |model, _| model.debug.game_foreground) {
                            menu_state.clear_omni();
                            continue;
                        }
                        if !menu_state.omni_timer(epoch, tick_ms(), omni_long_ms) {
                            continue;
                        }
                        resolve_omni(
                            cx,
                            &model,
                            &mut menu_state,
                            epoch,
                            &search,
                            current,
                            &templates,
                        )
                    }
                    MenuInput::Paste(PasteOutcome::Copied { id, text }) => {
                        let epoch = foreground_epoch.current();
                        let Some(current) = attached.as_ref().filter(|a| a.in_foreground()) else {
                            continue;
                        };
                        if !model.read_with(cx, |model, _| model.debug.game_foreground)
                            || !menu_state.omni_copy(id, epoch, text)
                        {
                            continue;
                        }
                        resolve_omni(
                            cx,
                            &model,
                            &mut menu_state,
                            epoch,
                            &search,
                            current,
                            &templates,
                        )
                    }
                    MenuInput::Paste(outcome) => {
                        let was_wheel = paste_state.wheel.is_some();
                        let foreground = attached
                            .as_ref()
                            .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
                            && model.read_with(cx, |model, _| model.debug.game_foreground);
                        let purchase = model.read_with(cx, |model, _| {
                            paste_state
                                .ready_purchase(&outcome, &model.session, foreground)
                                .cloned()
                        });
                        let mut can_open = true;
                        if let Some(purchase) = purchase {
                            if let Some(old) = acquire_window.take() {
                                old.close(cx);
                            }
                            let current = attached.as_ref().expect("foreground attachment");
                            match AcquireWindow::open(
                                cx,
                                &model,
                                purchase,
                                current.rect,
                                current.scale,
                                current.hook.as_ref(),
                                &acquire_input,
                            ) {
                                Ok(window) => acquire_window = Some(window),
                                Err(error) => {
                                    can_open = false;
                                    windows.notices.push(UiNotice::new(
                                        "purchase-popup",
                                        error.to_string(),
                                        NoticeLevel::Error,
                                    ));
                                }
                            }
                        }
                        let notice = if can_open {
                            model.read_with(cx, |model, _| {
                                paste_state.complete(outcome, &model.session, foreground)
                            })
                        } else {
                            paste_state.outcome(outcome)
                        };
                        if let Some(notice) = notice {
                            if !was_wheel && paste_state.wheel.is_some() {
                                if let Some(hook) =
                                    attached.as_ref().and_then(|a| a.hook.as_deref())
                                {
                                    tree.close(cx, Some(hook));
                                    hook.set_mode(Mode::Wheel);
                                } else {
                                    paste_state.clear();
                                    continue;
                                }
                            }
                            windows.notices.push(notice);
                        }
                        continue;
                    }
                    MenuInput::Hook {
                        event: event @ HookEvent::Action { .. },
                        ..
                    } => {
                        let effect = omni::on_hook_event(
                            &mut menu_state,
                            &mut paste_state,
                            event,
                            &search,
                            pending_calibration.is_some()
                                || calibration_context.is_some()
                                || slots.borrow().is_open(),
                        );
                        if !matches!(effect, MenuEffect::None) {
                            paste_state.clear();
                            reset_wheel(hook);
                        }
                        effect
                    }
                    MenuInput::ItemPicked {
                        window,
                        index,
                        generation,
                    } if foreground_epoch.accepts(generation)
                        && item_menu_window.as_ref().is_some_and(|popup| {
                            popup.handle.window_id() == window
                                && popup.placed.is_some()
                                && index < popup.links.len()
                        })
                        && model.read_with(cx, |m, _| m.debug.game_foreground)
                        && attached.as_ref().is_some_and(Attached::in_foreground) =>
                    {
                        let mut popup = item_menu_window.take().expect("열린 아이템 메뉴");
                        let link = popup.links.swap_remove(index);
                        popup.close(cx, hook);
                        match link.open(open_url) {
                            Ok(Some(level)) => {
                                // 저장 사본은 게시 중 오류 복구용이다. 성공한 쓰기는 복원하지 않는다.
                                let result = cx
                                    .background_executor()
                                    .spawn(async move {
                                        clipboard::set_private_text(
                                            &clipboard::Saved::capture()?,
                                            &level,
                                        )
                                    })
                                    .await;
                                if let Err(error) = result {
                                    windows.notices.push(UiNotice::new(
                                        "item-level",
                                        error.to_string(),
                                        NoticeLevel::Error,
                                    ));
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                log::warn!("아이템 링크 열기 실패: {error}");
                                windows.notices.push(UiNotice::new(
                                    "item-url",
                                    "주소를 열지 못했습니다",
                                    NoticeLevel::Error,
                                ));
                            }
                        }
                        continue;
                    }
                    MenuInput::Ui {
                        event:
                            SearchMenuEvent::Pick {
                                list_id,
                                entry_index,
                            },
                        generation,
                    } if foreground_epoch.accepts(generation) && !slots.borrow().is_open() => {
                        if menu_state.open.take().is_some()
                            && attached.is_some()
                            && model.read_with(cx, |model, _| model.debug.game_foreground)
                        {
                            submit_search(
                                paste_state.pick(&search, &list_id, entry_index),
                                &worker,
                                &mut windows.notices,
                            );
                        }
                        continue;
                    }
                    MenuInput::Acquire {
                        id,
                        event,
                        generation,
                    } if foreground_epoch.accepts(generation)
                        && attached
                            .as_ref()
                            .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
                        && paste_state
                            .popup
                            .as_ref()
                            .is_some_and(|p| p.generation == id)
                        && model.read_with(cx, |model, _| model.debug.game_foreground) =>
                    {
                        let Some(window) = acquire_window
                            .as_mut()
                            .filter(|window| window.generation == id && window.visible())
                        else {
                            continue;
                        };
                        match event {
                            AcquireInput::Close => paste_state.popup = None,
                            AcquireInput::Drag(point) => window.start_drag(point),
                            AcquireInput::Release(point) => window.release(point),
                            AcquireInput::Toggle(index) => {
                                let result = model.update(cx, |model, cx| {
                                    let result = paste_state.toggle(&mut model.session, id, index);
                                    if matches!(result, Ok(true)) {
                                        cx.notify();
                                    }
                                    result
                                });
                                match result {
                                    Ok(true) => window.toggle(index, cx),
                                    Err(error) => windows.notices.push(error),
                                    Ok(false) => {}
                                }
                            }
                        }
                        continue;
                    }
                    MenuInput::Hook {
                        event: HookEvent::Mouse(exile_platform::hook::MouseEvent::Wheel { up }),
                        generation,
                    } if foreground_epoch.accepts(generation) && !slots.borrow().is_open() => {
                        submit_search(paste_state.step(up), &worker, &mut windows.notices);
                        continue;
                    }
                    MenuInput::Ui {
                        event: SearchMenuEvent::Calibrate,
                        generation,
                    } if foreground_epoch.accepts(generation) && !slots.borrow().is_open() => {
                        // 전체 목록의 `화면 보정`과 트레이가 같은 경로다. 화면은 대상을 고른 뒤에만 잡는다.
                        if attached.is_none() {
                            menu_state.invalidate(&mut paste_state);
                            windows.notices.push(calibration_notice(
                                "게임에 연결된 뒤 보정할 수 있습니다",
                                NoticeLevel::Error,
                            ));
                            continue;
                        }
                        if calibration_context.is_some() {
                            continue;
                        }
                        // 메뉴에서 눌렀다면 같은 자리에, 트레이라면 기본 자리에 연다.
                        menu_anchor = (menu_state.open == Some(omni::MenuRequest::All))
                            .then_some(windows.menu_rect);
                        menu_state.invalidate(&mut paste_state);
                        reset_wheel(hook);
                        pending_calibration = None;
                        omni::open_calibration_targets(&mut menu_state)
                    }
                    MenuInput::Ui {
                        event: SearchMenuEvent::CalibrateTarget { id },
                        generation,
                    } if foreground_epoch.accepts(generation)
                        && !slots.borrow().is_open()
                        && menu_state.open == Some(omni::MenuRequest::CalibrationTargets)
                        && model.read_with(cx, |model, _| model.debug.game_foreground) =>
                    {
                        menu_state.invalidate(&mut paste_state);
                        reset_wheel(hook);
                        let target = omni::calibration_targets(&search)
                            .into_iter()
                            .find(|target| target.id == id);
                        if let Some(target) = target
                            && calibration_context.is_none()
                        {
                            match start_calibration(
                                attached.as_ref(),
                                &mut menu_state,
                                foreground_epoch.current(),
                                target,
                            ) {
                                Ok(request) => pending_calibration = Some(request),
                                Err(notice) => windows.notices.push(notice),
                            }
                        }
                        continue;
                    }
                    MenuInput::Calibration { event, generation }
                        if foreground_epoch.accepts(generation)
                            && calibration_context.is_some() =>
                    {
                        if matches!(event, CalibrateEvent::Cancel) {
                            calibration_context = None;
                            pending_calibration = None;
                            menu_state.capture.clear();
                            calibrate.update(cx, |view, cx| view.clear(cx));
                            continue;
                        }
                        if calibration_save.is_some() {
                            continue;
                        }
                        let Some(current) = attached.as_ref().filter(|current| {
                            game::is_alive(&current.game)
                                && game::foreground_pid() == Some(current.game.pid)
                        }) else {
                            continue;
                        };
                        let context = attached_context(current);
                        let captured = calibration_context.as_ref().expect("열린 보정 화면");
                        let prepared: Result<_, String> = calibrate.read_with(cx, |view, _| {
                            let state = view.state.as_ref().ok_or("보정 화면이 닫혔습니다")?;
                            validate_context(
                                captured,
                                &context,
                                (state.image.width, state.image.height),
                            )?;
                            if !state.can_save() {
                                return Err(
                                    "목록과 가로·세로 8픽셀 이상의 영역을 골라 주세요".into()
                                );
                            }
                            let target = state.target.as_ref().expect("저장 가능한 대상");
                            let name = view.target_name().to_owned();
                            Ok((
                                CalibrationEntry {
                                    id: target.clone(),
                                    rect: state.rect.expect("저장 가능한 영역").into(),
                                    context: captured.as_ref().expect("검사한 캡처 맥락").clone(),
                                    saved_at: saved_at(SystemTime::now()),
                                },
                                state.template().ok_or("영역을 자를 수 없습니다")?,
                                name,
                            ))
                        });
                        let (entry, image, name) = match prepared {
                            Ok(prepared) => prepared,
                            Err(error) => {
                                windows
                                    .notices
                                    .push(calibration_notice(error, NoticeLevel::Error));
                                continue;
                            }
                        };
                        let store = Arc::clone(&template_store);
                        let save_tx = menu_tx.clone();
                        let id = calibration_id;
                        calibration_save = Some(cx.background_executor().spawn(async move {
                            let result = store.save(entry, &image);
                            let _ =
                                save_tx.try_send(MenuInput::CalibrationSaved { id, name, result });
                        }));
                        continue;
                    }
                    MenuInput::CalibrationSaved { id, name, result } => {
                        calibration_save = None;
                        match result {
                            Ok(update) => {
                                if calibration_id == id {
                                    calibration_context = None;
                                    calibrate.update(cx, |view, cx| view.clear(cx));
                                }
                                windows.notices.push(calibration_notice(
                                    format!("{name} 보정을 저장했습니다"),
                                    NoticeLevel::Info,
                                ));
                                refresh_targets = true;
                                for notice in template_revision.apply(update, &mut templates) {
                                    windows.notices.push(notice);
                                }
                            }
                            Err(error) => windows.notices.push(calibration_notice(
                                format!("보정 저장 실패: {error}"),
                                NoticeLevel::Error,
                            )),
                        }
                        continue;
                    }
                    MenuInput::Capture { id, result } => {
                        if pending_calibration
                            .as_ref()
                            .is_some_and(|pending| pending.id == id)
                        {
                            let Some((captured, target)) = finish_calibration_capture(
                                &mut menu_state,
                                &mut pending_calibration,
                                id,
                                foreground_epoch.current(),
                            ) else {
                                continue;
                            };
                            let Some(current) = attached.as_mut() else {
                                continue;
                            };
                            // 연결·전경·대상 세대를 모두 확인한 결과만 고정 화면을 연다.
                            let foreground = game::foreground_pid() == Some(current.game.pid);
                            match result {
                                CaptureResult::FullClient(image)
                                    if foreground && game::is_alive(&current.game) =>
                                {
                                    let rect = game::client_rect(current.game.hwnd);
                                    let context = rect
                                        .as_ref()
                                        .map_err(|error| error.to_string())
                                        .and_then(|rect| {
                                            current_context(
                                                CaptureMethod::GraphicsCapture,
                                                current.game.hwnd,
                                                (rect.width, rect.height),
                                                game::dpi_scale(current.game.hwnd),
                                            )
                                        });
                                    match validate_context(
                                        &captured,
                                        &context,
                                        (image.width, image.height),
                                    ) {
                                        Ok(()) => {
                                            current.rect = rect.expect("검사한 클라이언트 사각형");
                                            current.scale =
                                                captured.as_ref().expect("검사한 캡처 맥락").scale;
                                            guide_client_changed = true;
                                            cx.update(|cx| {
                                                windows.place(
                                                    cx,
                                                    &app_state.saved.value,
                                                    current.rect,
                                                    &[1, 4],
                                                )
                                            });
                                            calibrate.update(cx, |view, cx| {
                                                view.set_image(image, &target, cx)
                                            });
                                            model.update(cx, |model, cx| {
                                                if model.debug.record_context(context.ok()) {
                                                    cx.notify();
                                                }
                                            });
                                            calibration_context = Some(captured);
                                            calibration_id = id;
                                            cx.update(|cx| {
                                                request_place(cx, calibrate_hwnd, current.rect)
                                            });
                                        }
                                        Err(error) => windows
                                            .notices
                                            .push(calibration_notice(error, NoticeLevel::Error)),
                                    }
                                }
                                CaptureResult::Error(error) => {
                                    windows.notices.push(calibration_notice(
                                        format!("화면 캡처 실패: {error}"),
                                        NoticeLevel::Error,
                                    ))
                                }
                                _ => {}
                            }
                            continue;
                        }
                        let Some(current) = attached.as_ref().filter(|a| a.in_foreground()) else {
                            continue;
                        };
                        let epoch = foreground_epoch.current();
                        if !model.read_with(cx, |model, _| model.debug.game_foreground)
                            || !menu_state.complete_capture(id, epoch, result)
                        {
                            continue;
                        }
                        resolve_omni(
                            cx,
                            &model,
                            &mut menu_state,
                            epoch,
                            &search,
                            current,
                            &templates,
                        )
                    }
                    _ => continue,
                };
                if matches!(effect, MenuEffect::Tree)
                    && detection_ticket != hook.map(HookHandle::mode_ticket)
                {
                    continue;
                }
                if effect.closes_tree() {
                    tree.close(cx, hook);
                }
                if matches!(
                    effect,
                    MenuEffect::Open(_)
                        | MenuEffect::Tree
                        | MenuEffect::GuideSelect
                        | MenuEffect::ItemMenu(_)
                ) && let Some(popup) = item_menu_window.take()
                {
                    popup.close(cx, hook);
                }
                match effect {
                    MenuEffect::Open(request) => {
                        let current = attached.as_ref().expect("연결");
                        let context = if request == omni::MenuRequest::CalibrationTargets {
                            refresh_targets = false;
                            attached_context(current).ok()
                        } else {
                            None
                        };
                        let rows = rows_for(&request, &search, &|id| {
                            templates.needs_calibration(id, context.as_ref())
                        });
                        if context.is_some() {
                            menu_state.last_context = context;
                        }
                        let height = window_height(
                            &rows,
                            cx.update(|cx| cx.global::<theme::Theme>().font_size),
                        );
                        windows.menu_rect = menu_rect(current.rect, menu_anchor.take(), height);
                        cx.update(|cx| request_place(cx, menu_hwnd, windows.menu_rect));
                        menu.update(cx, |view, cx| view.set_rows(rows, cx));
                    }
                    MenuEffect::Purchase => {
                        let request =
                            model.read_with(cx, |model, _| paste_state.purchase(&model.session));
                        submit_search(Some(request), &worker, &mut windows.notices);
                    }
                    MenuEffect::PasteNow {
                        list_id,
                        entry_index,
                    } => {
                        submit_search(
                            paste_state.pick(&search, &list_id, entry_index),
                            &worker,
                            &mut windows.notices,
                        );
                    }
                    MenuEffect::GemLinks(gem) => {
                        let view = model.read_with(cx, |model, _| {
                            let session = &model.session;
                            let pack = session.pack();
                            let groups = omni::gem_link_groups(
                                session.active_pob(),
                                &session.active_state().skill_set_selection,
                                &gem,
                                &pack.names.gems[&gem].ko,
                            )?;
                            Ok::<_, UiNotice>(GemLinksView::new(pack, &gem, groups))
                        });
                        match view {
                            Ok(view) => {
                                let current = attached.as_ref().expect("연결");
                                match GemLinksWindow::open(cx, view, current.rect, current.scale) {
                                    Ok(popup) => gem_links_window = Some(popup),
                                    Err(error) => log::warn!("젬 링크 창 열기 실패: {error}"),
                                }
                            }
                            Err(notice) => windows.notices.push(notice),
                        }
                    }
                    MenuEffect::ItemMenu(menu) => {
                        let current = attached.as_ref().expect("연결");
                        match OpenItemMenu::open(
                            cx,
                            menu,
                            current,
                            foreground_epoch.current(),
                            menu_tx.clone(),
                        ) {
                            Ok(popup) => item_menu_window = Some(popup),
                            Err(error) => log::warn!("아이템 링크 메뉴 열기 실패: {error}"),
                        }
                    }
                    MenuEffect::GuideSelect => {
                        slots.borrow_mut().open(&mut menu_state, &mut paste_state)
                    }
                    MenuEffect::Tree => {
                        menu_state.open = None;
                        paste_state.clear();
                        paste_state.popup = None;
                        reset_wheel(hook);
                        if std::mem::replace(&mut shown[2], false) {
                            window::hide(menu_hwnd);
                        }
                        if let Some(popup) = gem_links_window.take() {
                            popup.close(cx);
                        }
                        if let Some(hook) = hook {
                            hook.set_acquire_rect(None);
                        }
                        if let Some(popup) = acquire_window.take() {
                            popup.close(cx);
                        }
                        if let Some(target) = attached.as_ref().and_then(|a| {
                            a.tree_target(&app_state.saved.value, foreground_epoch.current())
                        }) && let Some(ticket) = detection_ticket.take()
                            && let Err(notice) = tree.open(cx, &model, &target, ticket)
                        {
                            windows.notices.push(notice);
                        }
                    }
                    MenuEffect::Notice(notice) => windows.notices.push(notice),
                    MenuEffect::Close | MenuEffect::None => {}
                }
                for notice in menu_state.take_notices() {
                    windows.notices.push(notice);
                }
                // 감지 결과가 반영된 이 순간의 시각을 붙여 디버그 패널의 값으로 옮긴다.
                let outcome = menu_state.take_detect_outcome();
                let context = menu_state.last_context.take();
                if context.is_some() || outcome.is_some() {
                    let at_ms_of_day = outcome
                        .as_ref()
                        .map_or(0, |_| exile_platform::keys::local_ms_of_day());
                    model.update(cx, |model, cx| {
                        if model.debug.record_detect(context, outcome, at_ms_of_day) {
                            cx.notify();
                        }
                    });
                }
            }
            if refresh_targets
                && menu_state.open == Some(omni::MenuRequest::CalibrationTargets)
                && let Some(current) = &attached
            {
                let context = attached_context(current).ok();
                menu.update(cx, |view, cx| {
                    if view.refresh_calibration(&templates, context.as_ref()) {
                        cx.notify();
                    }
                });
                model.update(cx, |model, cx| {
                    if model.debug.record_context(context) {
                        cx.notify();
                    }
                });
            }
            // 표시/숨김은 이 전경 작업 하나에서만, await 없이 순서대로 적용한다.
            // 이벤트별 작업을 만들지 않아 오래된 표시 요청이 최신 전경 상태를 덮지 않는다.
            let fade_timeout = if attached.is_some() && app_state.guide_open {
                settings_wiring.settings.read_with(cx, |settings, _| {
                    let ui = settings.ui();
                    ui.guide_fade
                        .then(|| Duration::from_secs(u64::from(ui.guide_fade_seconds)))
                })
            } else {
                None
            };
            let menu_open = menu_state.open.is_some();
            let slots_open = slots.borrow().is_open();
            let popup_open = paste_state.popup.is_some() && acquire_window.is_some();
            let gem_links_open = gem_links_window.is_some();
            let (foreground, active_slot, fade_visible, next_fade_check) =
                model.read_with(cx, |model, _| {
                    let foreground = model.debug.game_foreground;
                    let placement = windows.guide_placement;
                    let hold = menu_open || slots_open || popup_open || gem_links_open
                        || item_menu_window.is_some()
                        // 게임이 배경에서 연결되어 첫 배치도 못 한 가이드를 미리 숨기지 않는다.
                        || (placement.is_none() && !foreground);
                    let (visible, next) = app_state.guide_fade.update(
                        Instant::now(),
                        fade_timeout,
                        &model.session,
                        placement,
                        hold,
                    );
                    (foreground, model.session.active_slot(), visible, next)
                });
            let desired = panel_visibility(
                attached.is_some(),
                foreground,
                app_state.guide_open && fade_visible,
                app_state.debug_open,
                menu_open,
                calibration_context.is_some(),
                slots_open,
                paste_state.popup.is_some()
                    && attached
                        .as_ref()
                        .is_some_and(|a| game::foreground_pid() == Some(a.game.pid)),
            );
            if paste_state.popup.is_none()
                && let Some(old) = acquire_window.take()
            {
                old.close(cx);
            }
            let popup_input = if let Some(popup) = &mut acquire_window {
                if desired[5] {
                    let current = attached.as_ref().expect("visible purchase");
                    popup
                        .place(
                            cx,
                            current.rect,
                            PopupPosition {
                                saved: &mut app_state.saved,
                                file: &app_file,
                                queue: &queue,
                                active_slot,
                                latest: &mut placement_save,
                            },
                            || game::foreground_pid() == Some(current.game.pid),
                        )
                        .and_then(|(hit_box, shown)| {
                            if let Some(shown) = shown
                                && let Err(error) = model.update(cx, |model, cx| {
                                    if paste_state.popup_shown(&mut model.session, shown)? {
                                        cx.notify();
                                    }
                                    Ok::<(), UiNotice>(())
                                })
                            {
                                windows.notices.push(error);
                                paste_state.popup = None;
                                popup.hide();
                                None
                            } else {
                                Some(hit_box)
                            }
                        })
                } else {
                    popup.hide();
                    None
                }
            } else {
                None
            };
            if let Some(hook) = attached.as_ref().and_then(|a| a.hook.as_ref()) {
                hook.set_acquire_rect(popup_input);
            }
            if desired[4]
                && shown[4]
                && previous_select_size != windows.select_size
                && let Some(current) = &attached
            {
                cx.update(|cx| windows.place(cx, &app_state.saved.value, current.rect, &[4]));
            }
            if desired[0]
                && shown[0]
                && (guide_client_changed || previous_guide_height != windows.guide_height)
                && let Some(current) = &attached
            {
                cx.update(|cx| windows.place(cx, &app_state.saved.value, current.rect, &[0]));
            }
            if desired[1]
                && shown[1]
                && previous_debug_height != windows.debug_height
                && let Some(current) = &attached
            {
                cx.update(|cx| windows.place(cx, &app_state.saved.value, current.rect, &[1]));
            }
            // Raise notices last, so new panels do not cover the choices.
            let raise_notices = desired
                .iter()
                .zip(shown)
                .any(|(&visible, was)| visible && !was);
            shown[5] = desired[5];
            for (index, visible) in desired.into_iter().take(windows.hwnds.len()).enumerate() {
                if visible == shown[index] {
                    continue;
                }
                if visible {
                    let current = attached
                        .as_ref()
                        .expect("visible panels require attachment");
                    windows.show_panel(index, &app_state.saved.value, current.rect, current.scale);
                } else {
                    window::hide(windows.hwnds[index]);
                }
                shown[index] = visible;
            }
            let mut gem_links_shown = false;
            if let Some(popup) = &mut gem_links_window {
                if let Some(current) = attached
                    .as_ref()
                    .filter(|a| foreground && a.in_foreground())
                {
                    gem_links_shown = popup.place(cx, current.rect, || current.in_foreground());
                }
                if !attached
                    .as_ref()
                    .is_some_and(|a| foreground && a.in_foreground())
                {
                    gem_links_window.take().expect("열린 젬 링크 창").close(cx);
                }
            }
            let mut item_menu_shown = false;
            let mut item_menu_waiting = false;
            if let Some(popup) = &mut item_menu_window {
                let placement = attached
                    .as_ref()
                    .filter(|a| {
                        foreground
                            && foreground_epoch.accepts(popup.generation)
                            && a.in_foreground()
                    })
                    .map_or(ItemMenuPlacement::Close, |a| popup.place(cx, a));
                match placement {
                    ItemMenuPlacement::Shown => item_menu_shown = true,
                    ItemMenuPlacement::Waiting => item_menu_waiting = true,
                    ItemMenuPlacement::Unchanged => {}
                    ItemMenuPlacement::Close => item_menu_window
                        .take()
                        .expect("열린 아이템 메뉴")
                        .close(cx, attached.as_ref().and_then(|a| a.hook.as_deref())),
                }
            }
            let mut tree_shown = false;
            if tree.active() {
                if let Some(target) = attached
                    .as_ref()
                    .filter(|a| {
                        foreground
                            && (!tree.displayed()
                                || a.hook.as_ref().is_some_and(|h| h.mode() == Mode::Tree))
                    })
                    .and_then(|a| a.tree_target(&app_state.saved.value, foreground_epoch.current()))
                {
                    tree_shown = tree.sync(&target);
                } else {
                    tree.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
                }
            }
            let notice_target = attached
                .as_ref()
                .filter(|_| foreground)
                .map(|current| (current.rect, current.scale, current.game.pid));
            windows.notices.sync(
                cx,
                notice_target,
                raise_notices || gem_links_shown || item_menu_shown || tree_shown,
                &on_choice,
            );
            if app_state.debug_open && now >= next_stats {
                next_stats = now + Duration::from_millis(500);
                if let Some(current) = &attached
                    && let Some(hook) = &current.hook
                {
                    model.update(cx, |model, cx| {
                        model.debug.stats = Some(hook.stats());
                        cx.notify();
                    });
                }
            }
            let deadline = if attached.is_some() {
                next_check
            } else {
                next_search
            };
            let mut delay =
                Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now()));
            if item_menu_waiting || acquire_window.as_ref().is_some_and(AcquireWindow::dragging) {
                delay = delay.min(Duration::from_millis(12));
            }
            if let Some(drag_delay) = tree.drag_delay() {
                delay = delay.min(drag_delay);
            }
            if app_state.debug_open && attached.is_some() {
                delay = delay.min(next_stats.saturating_duration_since(Instant::now()));
            }
            if let Some(deadline) = windows.notices.deadline() {
                delay = delay.min(deadline.saturating_duration_since(Instant::now()));
            }
            if let Some(deadline) = next_fade_check {
                delay = delay.min(deadline.saturating_duration_since(Instant::now()));
            }
            if hook_inbox_drained(attached.as_ref().and_then(|a| a.hook_rx.as_ref()))
                && let Some(remaining) =
                    menu_state.omni_delay(foreground_epoch.current(), tick_ms(), omni_long_ms)
            {
                delay = delay.min(Duration::from_millis(u64::from(remaining)));
            }
            // 입력·작업자 결과·타이머를 함께 기다리되, 표시 구간은 await 없이 끝낸다.
            enum Wake {
                Menu(Option<MenuInput>),
                Capture(Option<(u64, CaptureResult)>),
                Paste(PasteOutcome),
                Timer,
            }
            let wake = {
                use futures::FutureExt as _;
                let input = menu_rx.recv().map(|result| Wake::Menu(result.ok())).fuse();
                let capture = async {
                    match capture_rx.as_ref() {
                        Some(rx) => Wake::Capture(rx.recv().await.ok()),
                        None => std::future::pending().await,
                    }
                }
                .fuse();
                let paste = async {
                    match outcomes.recv().await {
                        Ok(outcome) => Wake::Paste(outcome),
                        Err(_) => std::future::pending().await,
                    }
                }
                .fuse();
                let timer = cx
                    .background_executor()
                    .timer(delay)
                    .map(|()| Wake::Timer)
                    .fuse();
                futures::pin_mut!(input, capture, paste, timer);
                futures::select_biased! {
                    event = input => event,
                    event = capture => event,
                    event = paste => event,
                    event = timer => event,
                }
            };
            match wake {
                Wake::Menu(event) => ready_menu = event,
                Wake::Capture(Some((id, result))) => {
                    let _ = menu_tx.try_send(MenuInput::Capture { id, result });
                }
                Wake::Capture(None) => capture_rx = None,
                Wake::Paste(outcome) => {
                    let _ = menu_tx.try_send(MenuInput::Paste(outcome));
                }
                Wake::Timer => {}
            }
        }
        if let Some(popup) = item_menu_window {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        graceful_quit(
            cx,
            Shutdown {
                windows,
                acquire_window,
                gem_links_window,
                tree,
                settings_door,
                settings_wiring: &settings_wiring,
                watcher,
                watch_task,
                copy_tx,
                worker,
                menu_state,
                paste_state,
                pending_calibration,
                calibration_context,
                calibrate,
                capture_rx,
                attached,
                calibration_save,
                copy_task,
                queue: &queue,
                tracker: &tracker,
                app_state,
                home: &dirs.home,
                app_file: &app_file,
                done_rx,
            },
        )
        .await;
    })
    .detach();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::{
        geometry::PhysicalRect,
        guide::{guide_files_in, read_guide_files},
        ids::{AreaId, StepId},
        progress::StepPos,
        state::{AppState, RectJson, SlotProgress},
    };
    use std::pin::pin;

    #[derive(Default)]
    struct RecordingHook(RefCell<Vec<OmniProfile>>);

    impl OmniProfileSink for RecordingHook {
        fn set_omni_profile(&self, profile: OmniProfile) {
            self.0.borrow_mut().push(profile);
        }
    }

    fn app_fixtures() -> (Arc<DataPack>, Guide) {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini")).unwrap());
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        (pack, guide)
    }

    fn slot_with_saved_area(area: &str) -> SlotState {
        let start = StepPos {
            act: 1,
            step: StepId("a1-001".into()),
        };
        SlotState {
            progress: Some(SlotProgress {
                max: start.clone(),
                display: start,
                last_area: Some(AreaId(area.into())),
            }),
            ..SlotState::default()
        }
    }

    fn reconnect_session(first_slot: SlotState) -> Session {
        let (pack, guide) = app_fixtures();
        let other_slot = slot_with_saved_area("1_1_9a");
        let load = |value| Loaded {
            value,
            writable: true,
            notices: Vec::new(),
        };
        let bank = SlotBank::new(
            [(1, load(first_slot)), (2, load(other_slot))].into(),
            1,
            &pack,
            &guide,
        )
        .unwrap();
        Session::new(pack, guide, bank, &Settings::default()).unwrap()
    }

    fn connect_recording_hook(session: &Session) -> RecordingHook {
        let (_tx, rx) = async_channel::unbounded();
        let (hook, _) = connect_hook(
            Ok((RecordingHook::default(), rx)),
            session,
            &mut DebugState::default(),
        )
        .unwrap();
        hook
    }

    #[test]
    fn toggle_guide_select_uses_the_same_window_as_existing_entries() {
        let mut session = reconnect_session(slot_with_saved_area("1_1_9a"));
        let mut menu = MenuState::default();
        let mut paste = PasteState::default();
        let mut slots = SlotOverlay::default();
        let key = |key, phase| MenuInput::Hook {
            event: HookEvent::Action {
                action: Action { key, phase },
                at: 0,
            },
            generation: 1,
        };
        for entry in [
            key(ActionKey::ToggleGuideSelect, ActionPhase::Press),
            MenuInput::CoastEntered,
            MenuInput::Ui {
                event: SearchMenuEvent::GuideSelect,
                generation: 1,
            },
        ] {
            if matches!(&entry, MenuInput::Ui { .. }) {
                menu.open = Some(omni::MenuRequest::All);
            }
            assert!(guide_select_input(
                &entry,
                &mut slots,
                &mut session,
                &mut menu,
                &mut paste
            ));
            assert!(slots.is_open());
            guide_select_input(
                &key(ActionKey::ToggleGuideSelect, ActionPhase::Release),
                &mut slots,
                &mut session,
                &mut menu,
                &mut paste,
            );
            assert!(slots.is_open());
            assert!(guide_select_input(
                &key(ActionKey::ToggleGuideSelect, ActionPhase::Press),
                &mut slots,
                &mut session,
                &mut menu,
                &mut paste
            ));
            assert!(!slots.is_open());
        }
        session.apply_log(
            &LogEvent::AreaGenerated {
                area: "1_1_9a".into(),
                level: 3,
            },
            1,
        );
        assert_eq!(omni_fallback(&session), omni::Fallback::Search);
    }

    #[test]
    fn saved_coast_routes_omni_before_the_first_log() {
        let session = reconnect_session(slot_with_saved_area("1_1_1"));
        assert_eq!(omni_fallback(&session), omni::Fallback::GuideSelect);
    }

    #[test]
    fn coast_log_opens_once_per_entry_and_departing_keeps_the_selector_open() {
        let mut app = gpui::TestAppContext::single();
        let model = app.new(|_| SessionModel {
            session: reconnect_session(slot_with_saved_area("1_1_1")),
            debug: DebugState::default(),
            force_redraw: false,
        });
        let (logs, rx) = async_channel::unbounded();
        let (tx, events) = async_channel::unbounded();
        let (notices, _) = async_channel::unbounded();
        let _pump = app.update(|cx| {
            log_pump(
                cx,
                model.clone(),
                rx,
                notices,
                Weak::<HookHandle>::new(),
                tx,
            )
        });
        let mut slots = SlotOverlay::default();
        let mut menu = MenuState::default();
        let mut paste = PasteState::default();
        for (area, close_first, expected) in [
            ("1_1_1", false, true),
            ("1_1_1", true, false),
            ("1_1_town", false, false),
            ("1_1_1", false, true),
            ("1_1_town", false, true),
        ] {
            if close_first {
                model.update(&mut app, |m, _| slots.close(&mut m.session));
            }
            logs.try_send(LogMessage::Event(LogEvent::AreaGenerated {
                area: area.into(),
                level: 1,
            }))
            .unwrap();
            app.run_until_parked();
            while let Ok(event) = events.try_recv() {
                model.update(&mut app, |m, _| {
                    guide_select_input(&event, &mut slots, &mut m.session, &mut menu, &mut paste)
                });
            }
            assert_eq!(slots.is_open(), expected);
        }
        drop(_pump);
        drop(logs);
        app.run_until_parked();
        drop(model);
    }

    fn empty_session() -> Session {
        use exile_core::guide::{guide_files_in, read_guide_files};
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini")).unwrap());
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        Session::new(pack, guide, bank, &Settings::default()).unwrap()
    }

    /// Starts a parked import per origin; dropping a job's task drops its receiver, which
    /// shows up as `is_canceled` on the returned senders.
    fn start_origin_jobs(
        slots: &mut SlotOverlay,
        session: &mut Session,
        executor: &BackgroundExecutor,
    ) -> (
        futures::channel::oneshot::Sender<()>,
        futures::channel::oneshot::Sender<()>,
        ImportToken,
        ImportToken,
    ) {
        use futures::channel::oneshot;
        let (guide_tx, guide_rx) = oneshot::channel::<()>();
        let (settings_tx, settings_rx) = oneshot::channel::<()>();
        let guide = slots
            .start_import(session, ImportOrigin::Guide, ImportTarget::New, |_| {
                executor.spawn(async move {
                    let _ = guide_rx.await;
                })
            })
            .unwrap();
        let settings = slots
            .start_import(
                session,
                ImportOrigin::Settings(7),
                ImportTarget::Current,
                |_| {
                    executor.spawn(async move {
                        let _ = settings_rx.await;
                    })
                },
            )
            .unwrap();
        (guide_tx, settings_tx, guide, settings)
    }

    #[test]
    fn closing_the_selector_cancels_only_guide_imports_and_closing_settings_only_its_own() {
        use gpui::TestDispatcher;
        let dispatcher = Arc::new(TestDispatcher::new(21));
        let executor = BackgroundExecutor::new(dispatcher.clone());
        let mut session = empty_session();
        let mut slots = SlotOverlay::default();

        let (guide, settings, guide_token, settings_token) =
            start_origin_jobs(&mut slots, &mut session, &executor);
        dispatcher.run_until_parked();
        slots.close(&mut session);
        dispatcher.run_until_parked();
        assert!(guide.is_canceled(), "the selector's import ends with it");
        assert!(!settings.is_canceled(), "a settings import survives");
        assert!(!session.import_is_current(guide_token));
        assert!(session.import_is_current(settings_token));
        // Game detach only closes the selector; the settings import keeps running.
        slots.close(&mut session);
        dispatcher.run_until_parked();
        assert!(!settings.is_canceled());

        let mut session = empty_session();
        let mut slots = SlotOverlay::default();
        let (guide, settings, guide_token, settings_token) =
            start_origin_jobs(&mut slots, &mut session, &executor);
        dispatcher.run_until_parked();
        slots.cancel_origin(&mut session, ImportOrigin::Settings(8));
        dispatcher.run_until_parked();
        assert!(
            !guide.is_canceled() && !settings.is_canceled(),
            "another window's id"
        );
        slots.cancel_origin(&mut session, ImportOrigin::Settings(7));
        dispatcher.run_until_parked();
        assert!(settings.is_canceled());
        assert!(
            !guide.is_canceled(),
            "closing settings keeps the selector's import"
        );
        assert!(session.import_is_current(guide_token));
        assert!(!session.import_is_current(settings_token));
    }

    #[test]
    fn import_errors_go_to_their_own_window() {
        use ImportErrorRoute::*;
        for (origin, open, expected) in [
            (ImportOrigin::Guide, None, Notice),
            (ImportOrigin::Guide, Some(3), Notice),
            (ImportOrigin::Settings(3), Some(3), SettingsLine),
            (ImportOrigin::Settings(2), Some(3), Discard),
            (ImportOrigin::Settings(3), None, Discard),
        ] {
            assert_eq!(
                import_error_route(origin, open),
                expected,
                "{origin:?} {open:?}"
            );
        }
    }

    #[test]
    fn guide_select_inputs_need_attachment_current_epoch_foreground_and_no_calibration() {
        let epoch = omni::ForegroundEpoch::default();
        epoch.foreground(true);
        let ui = |generation| MenuInput::Ui {
            event: SearchMenuEvent::GuideSelect,
            generation,
        };
        let current = epoch.current();
        let stale = current.wrapping_sub(1);
        for (event, attached, calibrating, foreground, expected) in [
            (ui(current), true, false, true, true),
            (ui(stale), true, false, true, false),
            (ui(current), true, false, false, false),
            (ui(current), false, false, true, false),
            (ui(current), true, true, true, false),
            (MenuInput::CoastEntered, true, false, true, true),
            (MenuInput::CoastEntered, true, true, true, false),
            (MenuInput::CoastEntered, false, false, true, false),
        ] {
            assert_eq!(
                guide_select_allowed(&event, attached, calibrating, foreground, &epoch),
                expected
            );
        }
    }

    /// A settings window that vanished without a close input.
    #[derive(Default)]
    struct VanishedSettings(Vec<u64>);

    impl SettingsHost for VanishedSettings {
        type Window = u64;

        fn open(&mut self, id: u64, _: SettingsSection) -> Result<u64> {
            Ok(id)
        }

        fn alive(&mut self, _: &u64) -> bool {
            false
        }

        fn gone(&mut self, id: u64) {
            self.0.push(id);
        }

        fn show(&mut self, _: &u64) -> Result<()> {
            Ok(())
        }

        fn close(&mut self, _: u64) {
            panic!("a vanished window is not closed again");
        }
    }

    #[test]
    fn a_vanished_settings_window_reports_its_id_once() {
        let mut door = SettingsDoor::<u64>::default();
        let mut host = VanishedSettings::default();
        door.open = Some((4, 4));
        assert!(!door.is_open(&mut host));
        assert!(!door.is_open(&mut host));
        assert_eq!(host.0, [4]);
    }

    #[derive(Default)]
    struct RecordingDebug(RefCell<Vec<bool>>);

    impl DebugRecording for RecordingDebug {
        fn set_debug(&self, on: bool) {
            self.0.borrow_mut().push(on);
        }
    }

    #[test]
    fn tray_calibration_outlives_foreground_loss_in_either_order() {
        for request_first in [false, true] {
            let (tx, rx) = async_channel::unbounded();
            let epoch = omni::ForegroundEpoch::default();
            let mut state = RuntimeAppState {
                saved: Loaded {
                    value: AppState::default(),
                    writable: false,
                    notices: vec![],
                },
                guide_open: true,
                guide_fade: GuideFadeWatch::default(),
                debug_open: false,
                tray_calibration: false,
            };
            if request_first {
                state.tray_calibration = true;
            }
            epoch.foreground(false);
            tx.try_send(MenuInput::Hook {
                event: HookEvent::Foreground(false),
                generation: epoch.current(),
            })
            .unwrap();
            assert!(matches!(
                state.next_menu_input(|| rx.try_recv().ok(), true, &epoch, || false, None),
                Some(MenuInput::Hook { .. })
            ));
            if !request_first {
                state.tray_calibration = true;
            }
            assert!(
                state
                    .next_menu_input(|| rx.try_recv().ok(), true, &epoch, || false, None)
                    .is_none()
            );
            assert!(
                matches!(state.next_menu_input(|| rx.try_recv().ok(), true, &epoch, || true, None),
                Some(MenuInput::Ui { event: SearchMenuEvent::Calibrate, generation }) if generation == epoch.current())
            );
            assert!(
                state
                    .next_menu_input(|| rx.try_recv().ok(), true, &epoch, || true, None)
                    .is_none()
            );
        }
    }

    #[test]
    fn first_keyboard_install_failure_reaches_debug_state_without_a_handle() {
        let session = reconnect_session(slot_with_saved_area("1_1_1"));
        let mut debug = DebugState::default();
        let failure = std::io::Error::from_raw_os_error(1428);
        assert!(connect_hook::<RecordingHook>(Err(failure), &session, &mut debug).is_err());
        assert!(debug.key_start_error.as_deref().unwrap().contains("1428"));
        let (_, rx) = async_channel::unbounded();
        connect_hook(Ok((RecordingHook::default(), rx)), &session, &mut debug).unwrap();
        assert!(debug.key_start_error.is_none());
    }

    #[test]
    fn toggle_debug_shares_tray_state() {
        let (menus, menu_rx) = async_channel::unbounded();
        let epoch = omni::ForegroundEpoch::default();
        let mut state = RuntimeAppState {
            saved: Loaded {
                value: AppState::default(),
                writable: false,
                notices: Vec::new(),
            },
            guide_open: true,
            guide_fade: GuideFadeWatch::default(),
            debug_open: false,
            tray_calibration: false,
        };
        let hook = RecordingDebug::default();
        let hook_log = || hook.0.borrow().clone();
        // 훅이 전달한 단축키 입력. 연결·전경·세대 확인은 `next_menu_input`이 한다.
        let press = |state: &mut RuntimeAppState, phase, generation, foreground| {
            menus
                .try_send(MenuInput::Hook {
                    event: HookEvent::Action {
                        action: Action {
                            key: ActionKey::ToggleDebug,
                            phase,
                        },
                        at: 0,
                    },
                    generation,
                })
                .unwrap();
            let rest = state.next_menu_input(
                || menu_rx.try_recv().ok(),
                true,
                &epoch,
                || foreground,
                Some(&hook),
            );
            assert!(rest.is_none(), "토글 입력은 다른 명령으로 넘어가지 않는다");
        };
        let now = epoch.current();

        // 트레이로 켜면 단축키 누름이 끈다.
        assert!(state.toggle_debug(Some(&hook)));
        assert!(state.debug_open);
        assert_eq!(hook_log(), [true]);
        press(&mut state, ActionPhase::Release, now, true);
        assert!(state.debug_open, "뗌은 패널을 바꾸지 않는다");
        assert_eq!(hook_log(), [true], "뗌은 기록 설정도 바꾸지 않는다");
        press(&mut state, ActionPhase::Press, now, true);
        assert!(!state.debug_open);
        assert_eq!(hook_log(), [true, false]);

        // 단축키로 켜면 트레이가 끈다.
        press(&mut state, ActionPhase::Press, now, true);
        assert!(state.debug_open);
        assert!(!state.toggle_debug(Some(&hook)));
        assert!(!state.debug_open);
        assert_eq!(hook_log(), [true, false, true, false]);

        // 전경이 아니거나 지난 세대의 누름은 아무것도 바꾸지 않는다.
        press(&mut state, ActionPhase::Press, now, false);
        press(&mut state, ActionPhase::Press, now.wrapping_sub(1), true);
        assert!(!state.debug_open);
        assert_eq!(hook_log(), [true, false, true, false]);

        // 훅이 아직 없어도 패널 상태는 바뀐다(연결할 때 이 값을 훅에 준다).
        assert!(state.toggle_debug(None));
        assert!(state.debug_open);
        assert_eq!(hook_log(), [true, false, true, false]);
    }

    #[test]
    fn hidden_guide_keeps_log_progress() {
        use exile_core::input::Action;
        use gpui::TestAppContext;
        let key = |phase| HookEvent::Action {
            action: Action {
                key: ActionKey::ToggleGuide,
                phase,
            },
            at: 0,
        };
        let (pack, guide) = app_fixtures();
        let home = std::env::temp_dir().join(format!("guide-toggle-{}", std::process::id()));
        let path = home.join("state/app.json");
        let restore = || {
            restore_startup_session(
                &home,
                &path,
                pack.clone(),
                guide.clone(),
                &Settings::default(),
            )
            .unwrap()
        };
        let (mut state, session) = restore();
        let mut cx = TestAppContext::single();
        let model = cx.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let (hooks, hook_rx) = async_channel::unbounded();
        let (menus, menu_rx) = async_channel::unbounded();
        let (logs, log_rx) = async_channel::unbounded();
        let (notices, _notices_rx) = async_channel::unbounded();
        let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
        let epoch = Rc::new(omni::ForegroundEpoch::default());
        let _hook_task = cx.update(|cx| {
            hook_pump(
                cx,
                model.clone(),
                hook_rx,
                menus.clone(),
                Rc::new(worker),
                epoch.clone(),
            )
        });
        let _log_task = cx.update(|cx| {
            log_pump(
                cx,
                model.clone(),
                log_rx,
                notices,
                Weak::<HookHandle>::new(),
                menus.clone(),
            )
        });
        let observe = |state: &mut RuntimeAppState| {
            cx.run_until_parked();
            let foreground = model.read_with(&cx, |m, _| m.debug.game_foreground);
            while state
                .next_menu_input(
                    || menu_rx.try_recv().ok(),
                    true,
                    &epoch,
                    || foreground,
                    None,
                )
                .is_some()
            {}
            let visible = panel_visibility(
                true,
                foreground,
                state.guide_open,
                false,
                false,
                false,
                false,
                false,
            );
            visible[0].then(|| model.read_with(&cx, |m, _| m.session.displayed().step_id))
        };
        hooks.try_send(HookEvent::Foreground(true)).unwrap();
        assert_eq!(observe(&mut state).as_deref(), Some("a1-001"));
        menus
            .try_send(MenuInput::Hook {
                event: key(ActionPhase::Press),
                generation: epoch.current().wrapping_sub(1),
            })
            .unwrap();
        assert_eq!(
            observe(&mut state).as_deref(),
            Some("a1-001"),
            "stale press must not hide"
        );
        hooks.try_send(key(ActionPhase::Press)).unwrap();
        assert_eq!(observe(&mut state), None);
        hooks.try_send(key(ActionPhase::Release)).unwrap();
        assert_eq!(observe(&mut state), None);
        logs.try_send(LogMessage::Event(LogEvent::AreaGenerated {
            area: "1_1_town".into(),
            level: 1,
        }))
        .unwrap();
        assert_eq!(observe(&mut state), None);
        hooks.try_send(key(ActionPhase::Press)).unwrap();
        assert_eq!(observe(&mut state).as_deref(), Some("a1-003"));
        hooks.try_send(key(ActionPhase::Press)).unwrap();
        assert_eq!(observe(&mut state), None);
        drop((hooks, logs));
        cx.run_until_parked();

        let (done, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done);
        cx.update(|cx| {
            model.update(cx, |m, _| {
                state.enqueue_shutdown(
                    &mut m.session,
                    &home,
                    &path,
                    &queue,
                    &mut SaveTracker::default(),
                )
            })
        });
        queue.shutdown();
        while let Ok(done) = done_rx.try_recv() {
            done.result.unwrap();
        }
        assert_eq!(
            std::fs::read(&path).unwrap(),
            to_json_bytes(&AppState::default())
        );
        let (fresh, resumed) = restore();
        assert!(
            panel_visibility(
                true,
                true,
                fresh.guide_open,
                false,
                false,
                false,
                false,
                false
            )[0]
        );
        assert_eq!(resumed.displayed().step_id, "a1-003");
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Stands in for the GPUI window and `platform::window::show_settings_window`.
    #[derive(Default)]
    struct RecordingSettings(Vec<String>);

    impl SettingsHost for RecordingSettings {
        type Window = u64;

        fn open(&mut self, id: u64, section: SettingsSection) -> Result<u64> {
            self.0.push(format!("open {id} {}", section.token()));
            Ok(id)
        }

        fn alive(&mut self, _: &u64) -> bool {
            true
        }

        fn gone(&mut self, id: u64) {
            self.0.push(format!("gone {id}"));
        }

        fn show(&mut self, window: &u64) -> Result<()> {
            self.0.push(format!("show {window}"));
            Ok(())
        }

        fn close(&mut self, window: u64) {
            self.0.push(format!("close {window}"));
        }
    }

    #[test]
    fn settings_door_passes_section_to_the_new_window() {
        let mut door = SettingsDoor::default();
        let mut host = RecordingSettings::default();
        door.open(&mut host, SettingsSection::Advanced).unwrap();
        assert_eq!(host.0, ["open 1 advanced", "show 1"]);
    }

    #[test]
    fn active_settings_closes_on_its_own_hotkey() {
        use exile_core::input::Action;
        use gpui::{Modifiers, TestAppContext, VisualTestContext};

        use crate::ui::theme::Theme;

        let toggle = |phase| HookEvent::Action {
            action: Action {
                key: ActionKey::ToggleSettings,
                phase,
            },
            at: 0,
        };
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
            })
        });
        let model = app.new(|_| SessionModel {
            session: reconnect_session(slot_with_saved_area("1_1_town")),
            debug: DebugState::default(),
            force_redraw: false,
        });
        let (hooks, hook_rx) = async_channel::unbounded();
        let (menus, menu_rx) = async_channel::unbounded();
        let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
        let epoch = Rc::new(omni::ForegroundEpoch::default());
        let _hook_task = app.update(|cx| {
            hook_pump(
                cx,
                model.clone(),
                hook_rx,
                menus.clone(),
                Rc::new(worker),
                epoch.clone(),
            )
        });
        let mut state = RuntimeAppState {
            saved: Loaded {
                value: AppState::default(),
                writable: false,
                notices: Vec::new(),
            },
            guide_open: true,
            guide_fade: GuideFadeWatch::default(),
            debug_open: false,
            tray_calibration: false,
        };
        let mut door = SettingsDoor::default();
        let mut host = RecordingSettings::default();
        let mut drain = |app: &TestAppContext, host: &mut RecordingSettings| {
            app.run_until_parked();
            let foreground = model.read_with(app, |m, _| m.debug.game_foreground);
            while let Some(event) = state.next_menu_input(
                || menu_rx.try_recv().ok(),
                true,
                &epoch,
                || foreground,
                None,
            ) {
                if let Some(result) = settings_input(&mut door, host, &event) {
                    result.unwrap();
                }
            }
            std::mem::take(&mut host.0)
        };

        // The window the door opens first (id 1); its close box and changes use the app's wiring.
        let dir = std::env::temp_dir().join(format!("settings-toggle-{}", std::process::id()));
        let settings_file = dir.join("settings.toml");
        let mut base = Settings::default();
        base.hotkeys.toggle_settings = Some(exile_core::settings::Hotkey::parse("F2").unwrap());
        let ui_settings = app.new(|_| UiSettings::new(base, settings_file.clone(), restart::spawn));
        let model_for_window = ui_settings.clone();
        let session_for_window = model.clone();
        let handle = app.add_window(move |window, cx| {
            SettingsWindow::new(
                model_for_window,
                session_for_window,
                vec!["Gulim".into()],
                SettingsSection::Character,
                window,
                cx,
            )
        });
        let view = handle.root(&mut app).unwrap();
        let _events = app.update(|cx| {
            cx.subscribe(
                &view,
                settings_events(ui_settings.clone(), menus.clone(), 1),
            )
        });
        let window = VisualTestContext::from_window(*handle, &app).into_mut();
        window.run_until_parked();
        let mut click = |selector| {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), Modifiers::default());
        };

        // Opened by the hook while the game is in the foreground; the release does nothing.
        hooks.try_send(HookEvent::Foreground(true)).unwrap();
        assert!(drain(&app, &mut host).is_empty());
        hooks.try_send(toggle(ActionPhase::Press)).unwrap();
        assert_eq!(drain(&app, &mut host), ["open 1 character", "show 1"]);
        hooks.try_send(toggle(ActionPhase::Release)).unwrap();
        assert!(drain(&app, &mut host).is_empty());

        // The settings window took the foreground: hook presses no longer count. The
        // window closes itself (its hotkey and ✕ share one close event) and requests
        // no activation of the game or any other window.
        hooks.try_send(HookEvent::Foreground(false)).unwrap();
        hooks.try_send(toggle(ActionPhase::Press)).unwrap();
        assert!(drain(&app, &mut host).is_empty());
        click("settings-section-화면");
        click("settings-size-plus");
        assert_eq!(app.read(|cx| cx.global::<Theme>().font_size), 15);
        click("settings-close");
        assert_eq!(drain(&app, &mut host), ["close 1"]);

        // Reopened, then closed again by the hook after the user returns to the game.
        hooks.try_send(HookEvent::Foreground(true)).unwrap();
        hooks.try_send(toggle(ActionPhase::Press)).unwrap();
        assert_eq!(drain(&app, &mut host), ["open 2 character", "show 2"]);
        hooks.try_send(HookEvent::Foreground(false)).unwrap();
        hooks.try_send(HookEvent::Foreground(true)).unwrap();
        hooks.try_send(toggle(ActionPhase::Press)).unwrap();
        assert_eq!(drain(&app, &mut host), ["close 2"]);

        // A stale press and a late close from an earlier window leave the new window open.
        menus
            .try_send(MenuInput::Hook {
                event: toggle(ActionPhase::Press),
                generation: epoch.current().wrapping_sub(1),
            })
            .unwrap();
        assert!(drain(&app, &mut host).is_empty());
        hooks.try_send(toggle(ActionPhase::Press)).unwrap();
        assert_eq!(drain(&app, &mut host), ["open 3 character", "show 3"]);
        click("settings-close");
        assert!(drain(&app, &mut host).is_empty());
        // The tray entry uses the same open path and only raises the open window.
        door.open(&mut host, SettingsSection::Character).unwrap();
        assert_eq!(std::mem::take(&mut host.0), ["show 3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fresh_hook_uses_saved_area_before_first_log() {
        let mut session = reconnect_session(slot_with_saved_area("1_3_17_1"));
        let hook = connect_recording_hook(&session);
        assert_eq!(*hook.0.borrow(), [OmniProfile::ShortLong]);

        session.select_slot(2).unwrap();
        let hook = connect_recording_hook(&session);
        assert_eq!(*hook.0.borrow(), [OmniProfile::Immediate]);
    }

    #[test]
    fn last_logged_area_not_displayed_act_controls_profile() {
        let (pack, guide) = app_fixtures();
        let second_act_town = StepPos {
            step: StepId("a2-001".into()),
            act: 2,
        };
        let loaded = Loaded {
            value: SlotState {
                progress: Some(SlotProgress {
                    max: second_act_town.clone(),
                    display: second_act_town,
                    last_area: None,
                }),
                ..SlotState::default()
            },
            writable: true,
            notices: Vec::new(),
        };
        let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
        let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
        let shown = session.displayed();
        assert_eq!(shown.act, 2);
        assert_eq!(shown.step_id, "a2-001");
        assert!(shown.target_area.is_some());
        assert_eq!(
            omni::omni_profile(Some(&AreaId("1_2_town".into())), &session.pack().names),
            OmniProfile::ShortLong,
        );

        for (time, id, expected) in [
            (1000, "1_1_9a", OmniProfile::Immediate),
            (1001, "1_3_17_1", OmniProfile::ShortLong),
        ] {
            let area = AreaId(id.into());
            session.apply_log(
                &LogEvent::AreaGenerated {
                    level: 1,
                    area: area.clone(),
                },
                time,
            );
            assert_eq!(session.last_area(), Some(&area));
            assert_eq!(session.displayed().step_id, "a2-001");
            restore_omni_profile(&session, |profile| assert_eq!(profile, expected));
        }
    }

    fn check_reconnect_after_slot_edit(edit: impl FnOnce(&mut Session)) {
        use gpui::{AppContext as _, TestAppContext};

        let session = reconnect_session(SlotState::default());
        assert_eq!(session.active_slot(), 1);

        let mut cx = TestAppContext::single();
        let model = cx.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let area_event = |area: &str| {
            LogMessage::Event(LogEvent::AreaGenerated {
                area: AreaId(area.into()),
                level: 12,
            })
        };
        let first = Rc::new(RecordingHook::default());
        let (log_tx, log_rx) = async_channel::unbounded();
        let (notice_tx, _notices) = async_channel::unbounded();
        let first_hook = Rc::downgrade(&first) as Weak<dyn OmniProfileSink>;
        let (menus, _inputs) = async_channel::unbounded();
        let pump = cx.update(|app| {
            log_pump(
                app,
                model.clone(),
                log_rx,
                notice_tx,
                first_hook,
                menus.clone(),
            )
        });
        log_tx.try_send(area_event("1_3_17_1")).unwrap();
        cx.run_until_parked();
        assert_eq!(*first.0.borrow(), [OmniProfile::ShortLong]);

        model.update(&mut cx, |model, _| edit(&mut model.session));
        drop(pump);
        let second =
            Rc::new(model.read_with(&cx, |model, _| connect_recording_hook(&model.session)));
        assert_eq!(*second.0.borrow(), [OmniProfile::ShortLong]);

        let (log_tx, log_rx) = async_channel::unbounded();
        let (notice_tx, _notices) = async_channel::unbounded();
        let second_hook = Rc::downgrade(&second) as Weak<dyn OmniProfileSink>;
        let pump =
            cx.update(|app| log_pump(app, model.clone(), log_rx, notice_tx, second_hook, menus));
        log_tx.try_send(area_event("1_1_9a")).unwrap();
        cx.run_until_parked();
        assert_eq!(
            *second.0.borrow(),
            [OmniProfile::ShortLong, OmniProfile::Immediate]
        );

        drop(pump);
        cx.run_until_parked();
        drop(model);
        cx.run_until_parked();
    }

    #[test]
    fn reconnect_keeps_observed_town_after_slot_selection() {
        check_reconnect_after_slot_edit(|session| {
            session.select_slot(2).unwrap();
            assert_eq!(session.last_area().unwrap().as_str(), "1_1_9a");
        });
    }

    #[test]
    fn reconnect_keeps_observed_town_after_conditions_reset() {
        use exile_core::guide::Conditions;

        check_reconnect_after_slot_edit(|session| {
            session
                .set_conditions(Conditions {
                    library: true,
                    ..Conditions::default()
                })
                .unwrap();
            assert!(session.last_area().is_none());
        });
    }

    #[test]
    fn reconnect_keeps_observed_town_after_current_slot_import() {
        check_reconnect_after_slot_edit(|session| {
            let raw = include_str!("../../core/tests/fixtures/pob/fixed_build.xml");
            let imported = ImportedPob {
                raw: raw.into(),
                pob: exile_core::pob::parse(raw, session.pack()).unwrap(),
            };
            let token = session.begin_import(ImportTarget::Current).unwrap();
            assert!(session.finish_import(token, Ok(imported), "synthetic"));
            assert!(session.last_area().is_none());
        });
    }

    #[test]
    fn startup_reparses_stored_raw_without_rewriting_slots() {
        use exile_core::{
            pob,
            state::{PobRaw, initial_skill_selection, store::save_atomic},
        };

        const CODE: &str = include_str!("../../core/tests/fixtures/pob/urlsafe_unpadded.txt");
        const XML: &str = include_str!("../../core/tests/fixtures/pob/fixed_build.xml");

        let (pack, guide) = app_fixtures();
        let name = format!("exile-pobbin-startup-restore-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&home);
        let app_state_path = home.join("state/app.json");
        save_atomic(
            &app_state_path,
            &AppState {
                active_slot: 3,
                ..AppState::default()
            },
        )
        .unwrap();

        let parsed = pob::parse(CODE, &pack).unwrap();
        let stored = |raw: &str, imported_at: &str| SlotState {
            pob: Some(PobRaw {
                raw: raw.into(),
                imported_at: imported_at.into(),
            }),
            skill_set_selection: initial_skill_selection(&parsed),
            ..SlotState::default()
        };
        let slots = [
            (1, stored(CODE, "stored-one")),
            (3, stored(XML, "stored-three")),
        ];
        let files = slots.each_ref().map(|(number, state)| {
            let path = slot_path(&home, *number).unwrap();
            save_atomic(&path, state).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        });

        let (app_state, mut session) =
            restore_startup_session(&home, &app_state_path, pack, guide, &Settings::default())
                .unwrap();
        assert_eq!(app_state.saved.value.active_slot, 3);
        assert_eq!(session.active_slot(), 3);
        for (number, state) in &slots {
            assert_eq!(session.slot_state(*number).unwrap(), state);
        }
        assert_eq!(session.active_pob(), Some(&parsed));
        assert!(session.active_plan().is_some());
        assert!(session.take_slot_saves().is_empty());
        for (path, bytes) in files {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
        let slots_dir = home.join("state/slots");
        assert_eq!(std::fs::read_dir(slots_dir).unwrap().count(), 2);

        session.select_slot(1).unwrap();
        assert_eq!(session.active_pob(), Some(&parsed));
        assert!(session.active_plan().is_some());
        assert!(session.take_slot_saves().is_empty());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn search_reload_invalidates_pending_paste_before_templates_finish() {
        use futures::{FutureExt as _, channel::oneshot};

        let parse = |name| {
            SearchStrings::parse(
                Path::new("synthetic-search.toml"),
                &format!(
                    "[[list]]\nid = \"universal\"\nname = \"{name}\"\n\
                     [[list.entry]]\nname = \"검색\"\nstrings = [\"x\"]\n"
                ),
            )
            .unwrap()
        };
        let mut search = parse("이전");
        let mut paste = PasteState::default();
        let pending = paste
            .pick_generated("상인 정규식".into(), vec!["^x$".into(), "^y$".into()])
            .unwrap()
            .unwrap();
        let mut menu = MenuState::default();
        menu.open = Some(omni::MenuRequest::Universal);
        let (send, events) = async_channel::unbounded();
        let (release, held) = oneshot::channel();
        let mut publication = pin!(publish_search_reload(&send, parse("새 목록"), async {
            held.await.unwrap();
            TemplateStore::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests"))
                .reload_templates()
        }));

        assert!(publication.as_mut().now_or_never().is_none());
        let MenuInput::SearchReloaded(result) = events.try_recv().expect("list before templates")
        else {
            panic!("expected immediate search reload");
        };
        let notice = apply_search_reload(&mut menu, &mut paste, &mut search, result);
        assert_eq!(notice.key, "search-reload");
        assert_eq!(search.lists[0].name, "새 목록");
        assert!(menu.open.is_none());
        assert!(paste.pending_id().is_none());
        assert!(
            paste
                .outcome(crate::paste::PasteOutcome::Done {
                    id: pending.id,
                    restored: true,
                })
                .is_none()
        );
        assert!(paste.wheel.is_none());
        assert!(events.is_empty(), "template refresh is still pending");

        release.send(()).unwrap();
        assert_eq!(publication.as_mut().now_or_never(), Some(true));
        assert!(matches!(
            events.try_recv(),
            Ok(MenuInput::TemplatesReloaded(_))
        ));
    }

    #[test]
    fn confirmed_slot_edit_cancels_only_its_stale_import() {
        use exile_core::guide::{Conditions, guide_files_in, read_guide_files};
        use futures::channel::oneshot;
        use gpui::{AppContext as _, TestAppContext, TestDispatcher};

        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini")).unwrap());
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        let session = Session::new(pack.clone(), guide, bank, &Settings::default()).unwrap();
        let mut app = TestAppContext::single();
        let model = app.new(|_| SessionModel {
            session,
            debug: DebugState {
                game_foreground: true,
                ..DebugState::default()
            },
            force_redraw: false,
        });
        let dispatcher = Arc::new(TestDispatcher::new(15));
        let executor = BackgroundExecutor::new(dispatcher.clone());
        let (edited, pending_edit) = oneshot::channel::<()>();
        let (other, pending_other) = oneshot::channel::<()>();
        let (events, _) = async_channel::unbounded();
        let mut slots = SlotOverlay::default();
        model.update(&mut app, |model, _| {
            slots
                .start_import(
                    &mut model.session,
                    ImportOrigin::Settings(1),
                    ImportTarget::Current,
                    |_| {
                        executor.spawn(async move {
                            let _ = pending_edit.await;
                        })
                    },
                )
                .unwrap();
            slots
                .start_import(
                    &mut model.session,
                    ImportOrigin::Guide,
                    ImportTarget::New,
                    |_| {
                        executor.spawn(async move {
                            let _ = pending_other.await;
                        })
                    },
                )
                .unwrap();
        });
        dispatcher.run_until_parked();
        assert!(!edited.is_canceled());
        assert!(!other.is_canceled());

        let conditions = Conditions {
            library: true,
            ..Conditions::default()
        };
        model.update(&mut app, |model, cx| {
            apply_slot_event(
                model,
                cx,
                &mut slots,
                &CharacterEvent::ConfirmConditions(conditions),
                ImportOrigin::Settings(1),
                &events,
            )
            .unwrap();
            assert_eq!(model.session.active_state().conditions, conditions);
            assert_eq!(
                model.session.begin_import(ImportTarget::New).unwrap().slot,
                3
            );
        });
        dispatcher.run_until_parked();
        assert!(edited.is_canceled());
        assert!(!other.is_canceled());
    }

    fn stale_fixture(name: &str) -> (PathBuf, AppDirs, PathBuf) {
        let root = std::env::temp_dir().join(format!("exile-stale-{name}-{}", std::process::id()));
        let dirs = AppDirs {
            state: root.join("state"),
            slots: root.join("state/slots"),
            calibration_file: root.join("state/calibration.json"),
            calibration_dir: root.join("state/calibration"),
            logs: root.join("logs"),
            settings_file: root.join("settings.toml"),
            search_strings_file: root.join("search_strings.toml"),
            user_guide: root.join("guide"),
            guide_copies_file: root.join("state/guide_copies.json"),
            home: root.clone(),
        };
        dirs.ensure().unwrap();
        let pack = root.join("pack");
        std::fs::create_dir_all(pack.join("guide")).unwrap();
        for act in [1, 3] {
            let name = format!("act-{act}.toml");
            std::fs::write(pack.join("guide").join(&name), "이전 원본").unwrap();
            exile_core::guide::sources::copy_act(
                act,
                &dirs.user_guide,
                &pack,
                &dirs.guide_copies_file,
                "3.29",
            )
            .unwrap();
            std::fs::write(pack.join("guide").join(name), "새 원본").unwrap();
        }
        (root, dirs, pack)
    }

    #[test]
    fn stale_notice_per_act_with_two_actions() {
        let (root, dirs, pack) = stale_fixture("notices");
        let copies = load_or_default::<GuideCopies>(&dirs.guide_copies_file).value;
        let notices = stale_notices(&copies, &dirs.user_guide, &pack);
        assert_eq!(notices.len(), 2);
        for (notice, act) in notices.iter().zip([1, 3]) {
            assert_eq!(notice.key, format!("stale-copy-{act}"));
            assert_eq!(
                notice.actions,
                vec![
                    NoticeAction::ResetCopy { act },
                    NoticeAction::KeepCopy { act }
                ]
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_keep_then_no_notice() {
        let (root, dirs, pack_dir) = stale_fixture("keep");
        let files = CopyNoticeFiles {
            user_dir: dirs.user_guide.clone(),
            copies_file: dirs.guide_copies_file.clone(),
            pack_dir,
        };
        let action = select_copy_notice(&files, NoticeAction::KeepCopy { act: 1 });
        assert!(
            apply_notice_action(action, &files, "20261117010203")
                .unwrap()
                .is_none()
        );
        let notices = files.notices();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].key, "stale-copy-3");
        assert_eq!(
            std::fs::read_to_string(dirs.user_guide.join("act-1.toml")).unwrap(),
            "이전 원본"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_reset_then_no_notice_and_backup_exists() {
        let (root, dirs, pack_dir) = stale_fixture("reset");
        let files = CopyNoticeFiles {
            user_dir: dirs.user_guide.clone(),
            copies_file: dirs.guide_copies_file.clone(),
            pack_dir,
        };
        let action = select_copy_notice(&files, NoticeAction::ResetCopy { act: 1 });
        let notice = apply_notice_action(action, &files, "20261117010203")
            .unwrap()
            .unwrap();
        assert!(notice.actions.is_empty());
        assert_eq!(notice.level, NoticeLevel::Info);
        assert_eq!(files.notices()[0].key, "stale-copy-3");
        assert_eq!(files.notices().len(), 1);
        assert!(!dirs.user_guide.join("act-1.toml").exists());
        assert_eq!(
            std::fs::read_to_string(dirs.user_guide.join("backup/act-1.toml.20261117010203"))
                .unwrap(),
            "이전 원본"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    fn select_copy_notice(files: &CopyNoticeFiles, action: NoticeAction) -> NoticeAction {
        let mut queue = crate::ui::toast::NoticeQueue::default();
        let mut notices = files.notices().into_iter();
        let target = queue.push(notices.next().unwrap(), None);
        let other = queue.push(notices.next().unwrap(), None);
        let chosen = queue.choose(target, action).unwrap();
        assert!(queue.get(target).is_none());
        assert!(queue.get(other).is_some());
        chosen
    }

    #[test]
    fn copy_reset_collision_returns_error_without_removing_copy() {
        let (root, dirs, pack_dir) = stale_fixture("collision");
        let files = CopyNoticeFiles {
            user_dir: dirs.user_guide.clone(),
            copies_file: dirs.guide_copies_file.clone(),
            pack_dir,
        };
        std::fs::create_dir_all(dirs.user_guide.join("backup")).unwrap();
        std::fs::write(
            dirs.user_guide.join("backup/act-1.toml.20261117010203"),
            "기존 백업",
        )
        .unwrap();
        let error =
            apply_notice_action(NoticeAction::ResetCopy { act: 1 }, &files, "20261117010203")
                .unwrap_err();
        assert_eq!(error.level, NoticeLevel::Error);
        assert!(error.actions.is_empty());
        assert!(dirs.user_guide.join("act-1.toml").exists());
        assert_eq!(files.notices().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reload_diagnostics_use_file_names_lines_and_overflow_count() {
        let diagnostics = (1..=7)
            .map(|line| exile_core::Diagnostic {
                file: PathBuf::from("parent/act-3.toml"),
                line,
                column: 1,
                severity: exile_core::Severity::Error,
                kind: exile_core::DiagnosticKind::Parse,
                message: "검사 실패".into(),
                suggestions: Vec::new(),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            diagnostics_text(&diagnostics),
            "act-3.toml:1: 검사 실패\nact-3.toml:2: 검사 실패\nact-3.toml:3: 검사 실패\nact-3.toml:4: 검사 실패\nact-3.toml:5: 검사 실패\n외 2건"
        );
    }

    #[test]
    fn calibrate_requires_attachment_and_foreground() {
        assert_eq!(
            panel_visibility(false, true, true, false, false, true, false, false),
            [false; 6]
        );
        assert_eq!(
            panel_visibility(true, false, true, false, false, true, false, false),
            [false; 6]
        );
        assert_eq!(
            panel_visibility(true, true, true, false, false, true, false, false),
            [true, false, false, true, false, false]
        );
        assert!(!panel_visibility(true, true, true, false, false, false, false, false)[3]);
    }

    #[test]
    fn calibration_ignores_universal() {
        use exile_core::input::{Action, ActionKey, ActionPhase};

        let mut menu = MenuState::default();
        let mut paste = PasteState::default();
        let search = SearchStrings { lists: vec![] };
        for editor_open in [true, false] {
            let effect = omni::on_hook_event(
                &mut menu,
                &mut paste,
                HookEvent::Action {
                    action: Action {
                        key: ActionKey::Universal,
                        phase: ActionPhase::Press,
                    },
                    at: 0,
                },
                &search,
                editor_open,
            );
            assert_eq!(matches!(effect, MenuEffect::None), editor_open);
        }
    }

    #[test]
    fn next_omni_closes_menu_and_processes_press() {
        for phase in [ActionPhase::Press, ActionPhase::Pending] {
            let input = OmniInput {
                phase,
                at: 13,
                generation: 5,
                view_generation: 4,
            };
            let mut open = Some("old menu");
            assert_eq!(
                take_dismissed_item_menu(&mut open, &MenuInput::Omni(input), 4, |_| None),
                Some("old menu")
            );
            let mut commands = Vec::new();
            assert!(route_omni_press(
                &mut MenuState::default(),
                input,
                OmniBarriers {
                    calibrating: false,
                    selector_open: false,
                    links_open: false,
                    fallback: omni::Fallback::Search,
                },
                &SearchStrings { lists: vec![] },
                &TemplateCache::default(),
                || Err("no capture".into()),
                |cmd| commands.push(cmd)
            ));
            assert!(matches!(
                commands.as_slice(),
                [OmniCommand::ResetPaste, OmniCommand::Copy(_)]
            ));
            assert!(open.is_none());
        }
    }

    #[test]
    fn foreground_loss_closes_menu() {
        let mut open = Some(42);
        let event = |on| MenuInput::Hook {
            event: HookEvent::Foreground(on),
            generation: 1,
        };
        assert_eq!(
            take_dismissed_item_menu(&mut open, &event(true), 1, |_| None),
            None
        );
        assert_eq!(
            take_dismissed_item_menu(&mut open, &event(false), 1, |_| None),
            Some(42)
        );
        assert!(open.is_none());
    }

    #[test]
    fn outside_click_closes_menu() {
        let mut open = Some(41);
        let dismiss = MenuInput::Hook {
            event: HookEvent::DismissItemMenu { id: 41 },
            generation: 1,
        };
        assert_eq!(
            take_dismissed_item_menu(&mut open, &dismiss, 1, |id| Some(*id)),
            Some(41)
        );
        assert!(open.is_none());
    }

    #[test]
    fn delayed_dismissal_cannot_close_replacement_menu() {
        let mut open = Some(42);
        let stale = MenuInput::Hook {
            event: HookEvent::DismissItemMenu { id: 41 },
            generation: 1,
        };
        assert_eq!(
            take_dismissed_item_menu(&mut open, &stale, 1, |id| Some(*id)),
            None
        );
        assert_eq!(open, Some(42));
    }

    #[test]
    fn item_menu_stays_hidden_until_mouse_hook_prepares_then_arms_before_show() {
        let rect = PhysicalRect {
            x: -200,
            y: 50,
            width: 30,
            height: 20,
        };
        let mut placed = None;
        let prepared = std::cell::Cell::new(None);
        let calls = std::cell::RefCell::new(Vec::new());
        let mut sync = || {
            sync_item_menu_placement(
                &mut placed,
                rect,
                || prepared.get(),
                || {
                    calls.borrow_mut().push("place");
                    Some(rect)
                },
                || calls.borrow_mut().push("arm"),
                || calls.borrow_mut().push("show"),
            )
        };
        assert_eq!(sync(), ItemMenuPlacement::Waiting);
        assert!(calls.borrow().is_empty());
        prepared.set(Some(true));
        assert_eq!(sync(), ItemMenuPlacement::Shown);
        assert_eq!(*calls.borrow(), ["place", "arm", "show"]);
        assert_eq!(placed, Some(rect));
    }

    #[test]
    fn item_menu_not_armed_or_shown_unless_placed_at_requested_rect() {
        let rect = PhysicalRect {
            x: -200,
            y: 50,
            width: 30,
            height: 20,
        };
        // 배치 실패(실제 사각형을 못 읽음·게임이 전경이 아님)나 다른 자리에 놓인 창.
        for actual in [None, Some(PhysicalRect { x: 0, ..rect })] {
            let mut placed = None;
            assert_eq!(
                sync_item_menu_placement(
                    &mut placed,
                    rect,
                    || Some(true),
                    || actual,
                    || panic!("요청과 다른 사각형을 게시하지 않는다"),
                    || panic!("배치되지 않은 창을 표시하지 않는다"),
                ),
                ItemMenuPlacement::Close
            );
            assert_eq!(placed, None);
        }
    }

    #[test]
    fn changed_visible_item_menu_rect_requests_close_instead_of_moving() {
        let rect = PhysicalRect {
            x: -200,
            y: 50,
            width: 30,
            height: 20,
        };
        let mut placed = Some(rect);
        for changed in [
            PhysicalRect { x: -199, ..rect },
            PhysicalRect { height: 41, ..rect },
        ] {
            assert_eq!(
                sync_item_menu_placement(
                    &mut placed,
                    changed,
                    || panic!("보인 창을 다시 준비하지 않는다"),
                    || panic!("보인 창을 옮기지 않는다"),
                    || panic!("다른 사각형을 게시하지 않는다"),
                    || panic!("다른 사각형에 표시하지 않는다"),
                ),
                ItemMenuPlacement::Close
            );
        }
        assert_eq!(placed, Some(rect));
    }

    #[test]
    fn menu_placement_clamped_to_client() {
        use exile_core::geometry::PhysicalPoint;
        let client = PhysicalRect {
            x: -950,
            y: 40,
            width: 900,
            height: 600,
        };
        let place = |x, y| cursor_menu_rect(client, Some(PhysicalPoint { x, y }), 200);
        assert_eq!(
            place(-900, 100),
            PhysicalRect {
                x: -888,
                y: 112,
                width: 360,
                height: 200
            }
        );
        assert_eq!(
            place(-51, 639),
            PhysicalRect {
                x: -410,
                y: 440,
                width: 360,
                height: 200
            }
        );
    }

    #[test]
    fn opens_urls_in_order_and_releases_level_only_after_success() {
        for (failure, level) in [
            (None, Some("83")),
            (None, None),
            (Some("second"), Some("83")),
        ] {
            let links = ItemLinks {
                urls: ["first", "second", "third"].map(String::from).into(),
                clipboard_after: level.map(String::from),
            };
            let mut opened = Vec::new();
            let result = links.open(|url| {
                opened.push(url.to_owned());
                if Some(url) == failure {
                    Err("shell".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(opened, ["first", "second", "third"]);
            if failure.is_some() {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap().as_deref(), level);
            }
        }
    }

    #[test]
    fn omni_press_router_submits_only_when_no_overlay_blocks_it() {
        use crate::calibration_store::Template;
        use exile_core::{detect::Image, search_strings::List};
        let context = CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (1920, 1080),
            scale: 1.0,
        };
        let templates = omni::cache_templates(
            [(
                "vendor".into(),
                vec![Ok(Template {
                    entry: CalibrationEntry {
                        id: "vendor".into(),
                        rect: PhysicalRect {
                            x: 0,
                            y: 0,
                            width: 8,
                            height: 8,
                        }
                        .into(),
                        context: context.clone(),
                        saved_at: String::new(),
                    },
                    image: Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap(),
                })],
            )]
            .into(),
        );
        let search = SearchStrings {
            lists: vec![List {
                id: "vendor".into(),
                name: "상인".into(),
                entries: Vec::new(),
            }],
        };
        for phase in [ActionPhase::Press, ActionPhase::Pending] {
            for (request, links_open, calibrating, selector_open) in [
                (Some(omni::MenuRequest::All), false, false, false),
                (Some(omni::MenuRequest::Universal), false, false, false),
                (
                    Some(omni::MenuRequest::Detected("vendor".into())),
                    false,
                    false,
                    false,
                ),
                (None, true, false, false),
                (None, false, true, false),
                (None, false, false, true),
                (None, false, false, false),
            ] {
                let allowed = request.is_none() && !links_open && !calibrating && !selector_open;
                let mut menu = MenuState::default();
                menu.open = request;
                let calibration =
                    calibrating.then(|| menu.capture.begin(CaptureKind::FullClient, 0));
                let mut commands = Vec::new();
                assert!(route_omni_press(
                    &mut menu,
                    OmniInput {
                        phase,
                        at: 100,
                        generation: 0,
                        view_generation: 1
                    },
                    OmniBarriers {
                        calibrating,
                        selector_open,
                        links_open,
                        fallback: omni::Fallback::Search
                    },
                    &search,
                    &templates,
                    || {
                        assert!(allowed, "닫기나 편집 중에는 캡처 맥락을 조회하지 않는다");
                        Ok(context.clone())
                    },
                    |command| commands.push(command),
                ));
                assert!(menu.open.is_none());
                if allowed {
                    assert!(matches!(
                        commands.as_slice(),
                        [OmniCommand::ResetPaste, OmniCommand::Copy(copy), OmniCommand::Detect { id, targets, .. }]
                            if copy == id && targets.len() == 1 && targets[0].list_id == "vendor"
                    ));
                } else {
                    assert!(!commands.iter().any(|cmd| matches!(
                        cmd,
                        OmniCommand::Copy(_) | OmniCommand::Detect { .. }
                    )));
                    assert_eq!(
                        commands
                            .iter()
                            .any(|cmd| matches!(cmd, OmniCommand::CloseLinks)),
                        links_open
                    );
                    assert_eq!(menu.capture.pending_id(), calibration);
                    assert!(!menu.omni_hold(0, ActionPhase::Release, 300, 200));
                }
            }
        }
    }

    #[test]
    fn disconnect_reports_live_detection_once_but_not_after_foreground_loss() {
        let mut state = MenuState::default();
        let mut paste = PasteState::default();
        let ctx = exile_core::detect::CaptureContext {
            client_size: (800, 600),
            scale: 1.,
            hdr: false,
            method: CaptureMethod::GraphicsCapture,
        };
        state
            .capture
            .begin(omni::CaptureKind::Detect(ctx.clone()), 9);
        assert!(state.disconnect(&mut paste, 9, false).is_some());
        assert!(state.disconnect(&mut paste, 9, false).is_none());
        state.capture.begin(omni::CaptureKind::Detect(ctx), 9);
        assert!(state.disconnect(&mut paste, 10, false).is_none());
    }

    #[test]
    fn omni_hook_times_survive_batch_and_queued_release_precedes_deadline() {
        let mut cx = gpui::TestAppContext::single();
        let session = empty_session();
        let pack = Arc::clone(session.pack());
        let model = cx.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let (hooks, hook_rx) = async_channel::unbounded();
        let (menus, menu_rx) = async_channel::unbounded();
        let (worker, _) = PasteWorker::start(Win32Backend, 0);
        let epoch = Rc::new(omni::ForegroundEpoch::default());
        let _pump =
            cx.update(|cx| hook_pump(cx, model, hook_rx.clone(), menus, Rc::new(worker), epoch));
        let input = |phase, at| HookEvent::Action {
            action: Action {
                key: ActionKey::Omni,
                phase,
            },
            at,
        };
        let search = SearchStrings { lists: Vec::new() };
        let templates = TemplateCache::default();
        let gem = |clip: &str| item_text::parse(clip, &pack).map(|item| (item, pack.as_ref()));
        let effect = |state: &mut MenuState| {
            state.omni_effect(
                0,
                gem,
                &search,
                || panic!("감지 작업을 보내지 않은 누름"),
                &templates,
            )
        };
        let start = |state: &mut MenuState, press: OmniInput| {
            let mut copy = None;
            assert!(route_omni_press(
                state,
                press,
                OmniBarriers {
                    calibrating: false,
                    selector_open: false,
                    links_open: false,
                    fallback: omni::Fallback::GuideSelect
                },
                &search,
                &templates,
                || Err("HDR".into()),
                |command| if let OmniCommand::Copy(id) = command {
                    copy = Some(id)
                },
            ));
            let clip = include_str!("../../core/tests/fixtures/item_text/gem_active.txt");
            assert!(state.omni_copy(copy.unwrap(), 0, Some(clip.into())));
            assert!(matches!(effect(state), MenuEffect::None));
        };
        let take = |state: &MenuState, now| {
            take_menu_input(&mut None, &menu_rx, Some(&hook_rx), || {
                state.omni_delay(0, now, 200) == Some(0)
            })
        };
        let mut state = MenuState::default();
        hooks.try_send(input(ActionPhase::Press, 100)).unwrap();
        hooks.try_send(input(ActionPhase::Release, 350)).unwrap();
        cx.run_until_parked();
        let Some(MenuInput::Omni(press)) = take(&state, 400) else {
            panic!("누름이 전달되지 않았다")
        };
        start(&mut state, press);
        let Some(MenuInput::Omni(release)) = take(&state, 400) else {
            panic!("뗌이 기한보다 먼저여야 한다")
        };
        assert!(state.omni_hold(0, release.phase, release.at, 200));
        assert!(matches!(effect(&mut state), MenuEffect::GemLinks(_)));

        hooks.try_send(input(ActionPhase::Press, 1000)).unwrap();
        cx.run_until_parked();
        let Some(MenuInput::Omni(press)) = take(&state, 1000) else {
            panic!("다음 누름이 전달되지 않았다")
        };
        start(&mut state, press);
        hooks.try_send(input(ActionPhase::Release, 1150)).unwrap();
        assert_eq!(state.omni_delay(0, 1250, 200), Some(0));
        assert!(
            take(&state, 1250).is_none(),
            "훅 큐의 뗌을 타이머가 앞서지 않는다"
        );
        cx.run_until_parked();
        let Some(MenuInput::Omni(release)) = take(&state, 1250) else {
            panic!("이미 받은 뗌이 기한보다 먼저여야 한다")
        };
        assert!(state.omni_hold(0, release.phase, release.at, 200));
        assert!(matches!(effect(&mut state), MenuEffect::ItemMenu(_)));
        assert!(take(&state, 1250).is_none(), "뗌이 기한을 취소한다");
    }

    fn capture_request(id: u64, target: &str) -> CalibrationCapture {
        CalibrationCapture {
            id,
            context: Err("HDR".into()),
            target: omni::CalibrationTarget {
                id: target.into(),
                name: target.into(),
            },
        }
    }

    #[test]
    fn late_full_client_cannot_replace_newer_request() {
        let mut menu = MenuState::default();
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        let latest = menu.capture.begin(CaptureKind::FullClient, 0);
        let mut pending = Some(capture_request(latest, "vendor"));
        assert!(finish_calibration_capture(&mut menu, &mut pending, old, 0).is_none());
        assert_eq!(menu.capture.pending_id(), Some(latest));
        let (_, target) = finish_calibration_capture(&mut menu, &mut pending, latest, 0).unwrap();
        assert_eq!(target.id, "vendor");
        assert!(finish_calibration_capture(&mut menu, &mut pending, latest, 0).is_none());
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = Some(capture_request(old, "vendor"));
        menu.capture.clear();
        assert!(finish_calibration_capture(&mut menu, &mut pending, old, 0).is_none());
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = Some(capture_request(old, "vendor"));
        let context = CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (32, 24),
            scale: 1.0,
        };
        let detect = menu.capture.begin(CaptureKind::Detect(context), 0);
        assert!(finish_calibration_capture(&mut menu, &mut pending, old, 0).is_none());
        assert_eq!(menu.capture.pending_id(), Some(detect));
        assert!(pending.is_none());
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = Some(capture_request(old, "vendor"));
        assert!(finish_calibration_capture(&mut menu, &mut pending, old, 1).is_none());
    }

    #[test]
    fn late_capture_for_a_replaced_target_does_not_open_the_screen() {
        let mut menu = MenuState::default();
        let first = menu.capture.begin(CaptureKind::FullClient, 0);
        let mut pending = Some(capture_request(first, "vendor"));
        assert_eq!(pending.as_ref().unwrap().target.id, "vendor");
        // 사용자가 다시 대상을 골라 새 요청이 먼저 대기 자리를 차지한다.
        let second = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = Some(capture_request(second, "stash"));
        assert!(finish_calibration_capture(&mut menu, &mut pending, first, 0).is_none());
        let (_, target) = finish_calibration_capture(&mut menu, &mut pending, second, 0).unwrap();
        assert_eq!(target.id, "stash");
    }

    #[test]
    fn calibration_without_attachment_cancels_detection_and_notifies() {
        let mut menu = MenuState::default();
        menu.capture.begin(CaptureKind::FullClient, 0);
        let target = omni::CalibrationTarget {
            id: "vendor".into(),
            name: "상인".into(),
        };
        let notice = start_calibration(None, &mut menu, 0, target).err().unwrap();
        assert_eq!(notice.text, "게임에 연결된 뒤 보정할 수 있습니다");
        assert!(menu.capture.pending_id().is_none());
        assert!(menu.open.is_none());
    }

    #[test]
    fn list_window_changes_height_in_place_and_stays_inside_the_client() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1000,
            height: 600,
        };
        let anchor = menu_rect_at(client, 100, 150, 100);
        assert_eq!((anchor.x, anchor.y), (100, 150));
        // 높이가 480으로 자라면 왼쪽 위 x는 그대로이고 아래가 클라이언트를 넘지 않게 위로 민다.
        let taller = menu_rect(client, Some(anchor), 480);
        assert_eq!((taller.x, taller.y, taller.width), (100, 120, 360));
        assert_eq!(taller.y + taller.height as i32, 600);
        // 짧아지면 위 y는 앵커 그대로.
        let shorter = menu_rect(client, Some(anchor), 60);
        assert_eq!((shorter.x, shorter.y, shorter.height), (100, 150, 60));
    }

    #[test]
    fn calibration_timestamp_is_utc_rfc3339() {
        assert_eq!(saved_at(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            saved_at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_251_199)),
            "2024-02-29T23:59:59Z"
        );
    }

    #[test]
    fn menu_requires_attachment_and_foreground() {
        assert_eq!(
            panel_visibility(false, true, true, true, true, false, false, false),
            [false; 6]
        );
        assert_eq!(
            panel_visibility(true, false, true, true, true, false, false, false),
            [false; 6]
        );
        assert_eq!(
            panel_visibility(true, true, true, false, true, false, false, false),
            [true, false, true, false, false, false]
        );
        assert_eq!(
            panel_visibility(true, true, true, false, false, false, false, false),
            [true, false, false, false, false, false]
        );
    }

    #[test]
    fn unreadable_settings_use_defaults_without_overwriting() {
        let path = std::env::temp_dir().join(format!("exile-settings-{}.toml", std::process::id()));
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        let mut notices = Vec::new();
        let settings = load_settings(&path, &mut notices);
        assert_eq!(
            settings.progress.lookahead_steps,
            Settings::default().progress.lookahead_steps
        );
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].key, "settings");
        assert!(notices[0].text.contains(&path.display().to_string()));
        assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn panel_visibility_requires_attachment_and_game_foreground() {
        for (attached, foreground, debug, expected) in [
            (false, false, true, [false; 6]),
            (false, true, true, [false; 6]),
            (true, false, true, [false; 6]),
            (true, true, false, [true, false, false, false, false, false]),
            (true, true, true, [true, true, false, false, false, false]),
        ] {
            assert_eq!(
                panel_visibility(
                    attached, foreground, true, debug, false, false, false, false
                ),
                expected,
                "attached={attached} foreground={foreground} debug={debug}"
            );
        }
    }

    #[test]
    fn default_panels_are_client_relative_and_clamped() {
        let client = PhysicalRect {
            x: 100,
            y: 200,
            width: 1200,
            height: 800,
        };
        let rects = [0, 1].map(|i| panel_rect(&AppState::default(), client, i, 240, 360));
        assert_eq!(
            rects[0],
            PhysicalRect {
                x: 380,
                y: 744,
                width: 640,
                height: 240
            }
        );
        assert_eq!(
            rects[1],
            PhysicalRect {
                x: 636,
                y: 224,
                width: 640,
                height: 360
            }
        );
        let selector = guide_select_rect(client, (250, 120));
        assert_eq!(
            selector,
            PhysicalRect {
                x: 575,
                y: 540,
                width: 250,
                height: 120
            }
        );
        let narrow = guide_select_rect(
            PhysicalRect {
                x: 0,
                y: 0,
                width: 180,
                height: 90,
            },
            (250, 120),
        );
        assert_eq!((narrow.width, narrow.height), (180, 90));
        let tiny = PhysicalRect {
            x: -800,
            y: 0,
            width: 320,
            height: 200,
        };
        for rect in [0, 1].map(|i| panel_rect(&AppState::default(), tiny, i, 240, 360)) {
            assert!(rect.x >= tiny.x && rect.y >= tiny.y);
            assert!(rect.x + rect.width as i32 <= tiny.x + tiny.width as i32);
            assert!(rect.y + rect.height as i32 <= tiny.y + tiny.height as i32);
        }
    }

    #[test]
    fn saved_rectangles_are_clamped_without_mutating_state() {
        let mut state = AppState::default();
        state.window_rects.insert(
            "guide".into(),
            RectJson {
                x: 50,
                y: 60,
                width: 900,
                height: 700,
            },
        );
        let client = PhysicalRect {
            x: 100,
            y: 200,
            width: 500,
            height: 400,
        };
        assert_eq!(panel_rect(&state, client, 0, 1000, 360), client);
        assert_eq!(state.window_rects["guide"].x, 50);
    }

    #[test]
    fn debug_panel_height_follows_its_content_even_with_a_saved_rectangle() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1200,
            height: 800,
        };
        let default = panel_rect(&AppState::default(), client, 1, 240, 310);
        assert_eq!(
            (default.x, default.y, default.width, default.height),
            (536, 24, 640, 310)
        );
        let mut state = AppState::default();
        state.window_rects.insert(
            "debug".into(),
            RectJson {
                x: 100,
                y: 50,
                width: 500,
                height: 360,
            },
        );
        assert_eq!(
            panel_rect(&state, client, 1, 240, 520),
            PhysicalRect {
                x: 100,
                y: 50,
                width: 500,
                height: 520
            }
        );
        // 내용이 클라이언트보다 길면 클라이언트 안으로 줄이고 위로 민다.
        let tall = panel_rect(&state, client, 1, 240, 2000);
        assert_eq!((tall.y, tall.height), (0, 800));
    }

    #[test]
    fn newer_slot_is_not_treated_as_missing() {
        let home = std::env::temp_dir().join(format!(
            "exile-startup-{}-{}",
            std::process::id(),
            exile_platform::hook::tick_ms()
        ));
        std::fs::create_dir_all(home.join("state/slots")).unwrap();
        let path = home.join("state/slots/2.json");
        let bytes = b"{\"format_version\":999}";
        std::fs::write(&path, bytes).unwrap();
        let loaded = load_slots(&home).unwrap();
        assert_eq!(loaded.len(), 1);
        assert!(!loaded[&2].writable);
        assert!(!home.join("state/slots/1.json").exists());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        std::fs::remove_dir_all(home).unwrap();
    }
}
