mod calibration;
mod lab;
mod menu;
mod overlays;
mod panels;

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use exile_core::{
    geometry::PhysicalRect, input::build_tables, paths, search_strings::SearchStrings,
    settings::Settings, state::store::save_atomic_bytes,
};
use exile_platform::{
    Hwnd, elevation,
    game::{self, Game},
    hook::{GameTarget, HookEvent, HookHandle, HookThread, tick_ms},
    instance::open_folder,
    log_reader::{LogReader, LogStatus},
    process,
    window::{self, WindowMode},
};
use gpui::{App, AppContext as _, AsyncApp, Entity, Subscription, Task};

use self::{calibration::Calibration, lab::LabState, overlays::TransientOverlays};
use super::{
    MenuInput, RuntimeAppState, Startup, enqueue_slots,
    pumps::{
        CopyNoticeInput, DebugRecording, HookFeedback, apply_log_event, connect_hook,
        copy_notice_pump, hook_pump, hook_record_pump, log_pump, sample_campaign_timer, watch_pump,
    },
    settings_door::{
        NativeSettings, OpenSettings, SettingsDoor, SettingsWiring, settings_open_failed,
    },
    slots::{ImportOrigin, SlotOverlay},
    windows::{
        Attached, PANEL_DEBUG, PANEL_GUIDE_SELECT, PanelVisibility, Windows, calibration_notice,
        reset_wheel,
    },
};
use crate::{
    capture_worker::{CaptureResult, CaptureWorker, WgcSource},
    dirs::AppDirs,
    omni::{self, MenuState, PasteState, TemplateCache, TemplateRevision, TemplateStore},
    overlay::{adopt_overlay, open_hidden_overlay, request_place},
    paste::{PasteOutcome, PasteWorker, Win32Backend},
    restart,
    save_queue::{SaveDone, SaveQueue, SaveTracker},
    session::{NoticeLevel, Session, UiNotice},
    tray::{Tray, TrayCommand},
    ui::{
        DebugPanel, DebugState, GuidePanel, SessionModel,
        acquire_popup::Input as AcquireInput,
        calibrate::{CalibrateEvent, CalibrateView},
        debug_panel::DebugPanelEvent,
        guide_panel::GuidePanelEvent,
        guide_select::{self, GuideSelect, GuideSelectEvent},
        search_menu::{SearchMenu, SearchMenuEvent},
        settings_window::{ApplyResult, SettingsSection, UiSettings},
        theme,
        toast::{ChoiceClick, NoticeWindows, PublishedNotice},
        tree_view::TreeOverlay,
    },
    watch::Watcher,
};

struct Coordinator {
    _subscriptions: Vec<Subscription>,
    dirs: AppDirs,
    app_file: PathBuf,
    campaign_runs_file: PathBuf,
    settings: Settings,
    tray: Tray,
    model: Entity<SessionModel>,
    menu: Entity<SearchMenu>,
    calibration: Calibration,
    menu_hwnd: Hwnd,
    menu_tx: async_channel::Sender<MenuInput>,
    menu_rx: async_channel::Receiver<MenuInput>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    notice_rx: async_channel::Receiver<PublishedNotice>,
    done_rx: async_channel::Receiver<SaveDone>,
    outcomes: async_channel::Receiver<PasteOutcome>,
    acquire_input: Rc<dyn Fn(u64, AcquireInput)>,
    on_choice: Rc<dyn Fn(ChoiceClick)>,
    foreground_epoch: Rc<omni::ForegroundEpoch>,
    worker: Rc<PasteWorker>,
    queue: Rc<RefCell<Option<SaveQueue>>>,
    tracker: Rc<RefCell<SaveTracker>>,
    slots: Rc<RefCell<SlotOverlay>>,
    template_store: Arc<TemplateStore>,
    settings_wiring: SettingsWiring,
    app_state: RuntimeAppState,
    windows: Windows,
    search: SearchStrings,
    watcher: Option<Watcher>,
    watch_task: Option<Task<()>>,
    copy_tx: Option<async_channel::Sender<CopyNoticeInput>>,
    copy_task: Option<Task<()>>,
    overlays: TransientOverlays,
    lab: LabState,
    detection_ticket: Option<u64>,
    ready_menu: Option<MenuInput>,
    placement_save: Option<u64>,
    menu_state: MenuState,
    paste_state: PasteState,
    attached: Option<Attached>,
    capture_rx: Option<async_channel::Receiver<(u64, CaptureResult)>>,
    templates: TemplateCache,
    template_revision: TemplateRevision,
    shown: PanelVisibility,
    settings_door: SettingsDoor<OpenSettings>,
    paused: bool,
    game_restart_failed: bool,
    hook_restarts: Vec<Instant>,
    hook_reconnect_blocked: bool,
    next_search: Instant,
    next_check: Instant,
    next_stats: Instant,
    next_campaign_tick: Instant,
}

const HOOK_RESTART_LIMIT: usize = 3;
const HOOK_RESTART_WINDOW: Duration = Duration::from_secs(5 * 60);
const HOOK_DEAD: &str = "단축키 입력이 멈췄습니다. 앱을 다시 시작하세요";

fn hook_restart_allowed(restarts: &[Instant], now: Instant) -> bool {
    restarts
        .iter()
        .filter(|&&at| now.duration_since(at) < HOOK_RESTART_WINDOW)
        .take(HOOK_RESTART_LIMIT)
        .count()
        < HOOK_RESTART_LIMIT
}

fn enqueue_campaign_runs(session: &mut Session, path: &Path, queue: &SaveQueue) {
    for csv in session.take_campaign_runs() {
        queue.append_csv(path.to_owned(), csv);
    }
}

pub(super) fn start(
    cx: &mut App,
    dirs: AppDirs,
    settings: Settings,
    startup: Startup,
    app_state: RuntimeAppState,
    session: Session,
    startup_error: Rc<Cell<Option<anyhow::Error>>>,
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
    let guide = open_hidden_overlay(cx, initial, 1.0, |_, cx| {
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
    let debug = open_hidden_overlay(cx, initial, 1.0, |_, cx| {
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
    let menu_panel = open_hidden_overlay(cx, initial, 1.0, |_, cx| {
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
    let calibrate_panel = open_hidden_overlay(cx, initial, 1.0, |_, cx| {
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
    let slot_panel = open_hidden_overlay(cx, initial, 1.0, |_, cx| {
        slot_entity = Some(cx.entity());
        GuideSelect::new(model.clone(), cx)
    })?;
    let menu_hwnd = menu_panel.hwnd();
    let calibrate_hwnd = calibrate_panel.hwnd();
    let fixed_panels = [
        (guide.hwnd(), WindowMode::Passive, "가이드"),
        (debug.hwnd(), WindowMode::Passive, "디버그"),
        (menu_hwnd, WindowMode::Interactive, "검색"),
        (calibrate_hwnd, WindowMode::Interactive, "보정"),
        (slot_panel.hwnd(), WindowMode::Interactive, "가이드 선택"),
    ];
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
    let (notice_tx, notice_rx) = async_channel::unbounded();
    let session_notices = notice_tx.clone();
    let (done_tx, done_rx) = async_channel::unbounded();
    let queue = Rc::new(RefCell::new(Some(SaveQueue::start(done_tx))));
    let observer_queue = queue.clone();
    let tracker = Rc::new(RefCell::new(SaveTracker::default()));
    let observer_tracker = tracker.clone();
    let observer_home = dirs.game_home.clone();
    let campaign_runs_file = dirs.game_home.join("campaign-runs.csv");
    let observer_campaign_file = campaign_runs_file.clone();
    let observer_worker = Rc::downgrade(&worker);
    let observer_epoch = foreground_epoch.clone();
    let session = &model.read(cx).session;
    let mut observed_view = session.view_generation();
    let mut observed_area = session.area_generation();
    worker.sync_purchase_area(session);
    let observer = cx.observe(&model, move |model, cx| {
        model.update(cx, |model, _| {
            let area = model.session.area_generation();
            if observed_area != area {
                observed_area = area;
                if let Some(worker) = observer_worker.upgrade() {
                    worker.sync_purchase_area(&model.session);
                }
            }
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
                enqueue_campaign_runs(&mut model.session, &observer_campaign_file, queue);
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
                GuideSelectEvent::Import => super::slots::apply_slot_event(
                    model,
                    cx,
                    &mut slots,
                    &crate::ui::character_settings::CharacterEvent::Import(
                        crate::slots::ImportTarget::New,
                    ),
                    ImportOrigin::Guide,
                    &slot_tx,
                ),
                GuideSelectEvent::Select(_) | GuideSelectEvent::Close => {
                    if let GuideSelectEvent::Select(number) = event {
                        sample_campaign_timer(model, true);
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
        search,
        watch,
        copy_files,
        notices: startup_notices,
        restart_section,
    } = startup;
    let (copy_tx, copy_rx) = async_channel::unbounded();
    let copy_task = copy_files.map(|files| copy_notice_pump(cx, files, copy_rx, menu_tx.clone()));
    let copy_tx = copy_task.as_ref().map(|_| copy_tx);
    if let Some(tx) = &copy_tx {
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
                rx,
                menu_tx.clone(),
                Arc::clone(&template_store),
            )),
        ),
        None => (None, None),
    };
    let settings_wiring = SettingsWiring {
        model: model.clone(),
        slots: slots.clone(),
        settings: cx
            .new(|_| UiSettings::new(settings.clone(), dirs.settings_file.clone(), restart::spawn)),
        tx: menu_tx.clone(),
    };
    let campaign_model = model.clone();
    let campaign_settings = cx.observe(&settings_wiring.settings, move |settings, cx| {
        let enabled = settings.read(cx).ui().campaign_timer;
        campaign_model.update(cx, |model, cx| {
            if model.session.campaign_timer_enabled() != enabled {
                sample_campaign_timer(model, model.debug.game_foreground);
                model.session.set_campaign_timer_enabled(enabled);
                cx.notify();
            }
        });
    });
    let restart_tx = menu_tx.clone();
    let restart_subscription = cx.subscribe(
        &settings_wiring.settings,
        move |_, outcome: &ApplyResult, _| {
            if matches!(outcome, ApplyResult::RestartStarted(_)) {
                let _ = restart_tx.try_send(MenuInput::RestartStarted);
            }
        },
    );
    let subscriptions = vec![
        observer,
        campaign_settings,
        restart_subscription,
        guide_subscription.expect("가이드 높이 구독"),
        debug_subscription.expect("디버그 높이 구독"),
        menu_subscription,
        calibrate_subscription,
        slot_subscription,
    ];
    let tree_tx = menu_tx.clone();
    let tree = TreeOverlay::new(move |data| {
        let _ = tree_tx.try_send(MenuInput::TreeLoaded(data));
    });
    let now = Instant::now();
    let app_file = dirs.state.join("app.json");
    let game = app_state.game;
    let lab = LabState::new(&dirs.game_home);
    let menu_state = MenuState::with_map_info_settings(game, settings.map_info.clone());
    let build_coordinator = move |hwnds: [Hwnd; 5]| Coordinator {
        _subscriptions: subscriptions,
        dirs,
        app_file,
        campaign_runs_file,
        settings,
        tray,
        model,
        menu,
        calibration: Calibration {
            view: calibrate,
            hwnd: calibrate_hwnd,
            pending: None,
            context: None,
            id: 0,
            save: None,
        },
        menu_hwnd,
        menu_tx,
        menu_rx,
        notice_tx,
        notice_rx,
        done_rx,
        outcomes,
        acquire_input,
        on_choice,
        foreground_epoch,
        worker,
        queue,
        tracker,
        slots,
        template_store,
        settings_wiring,
        app_state,
        windows: Windows {
            hwnds,
            notices: NoticeWindows::default(),
            select_size: guide_select::physical_size(14, 1),
            guide_height: initial.height,
            guide_placement: None,
            debug_height: initial.height,
            menu_rect: initial,
        },
        search,
        watcher,
        watch_task,
        copy_tx,
        copy_task,
        overlays: TransientOverlays {
            acquire: None,
            gem_links: None,
            gem_cut: None,
            item_menu: None,
            map_info: None,
            cheatsheet: None,
            menu_widget: None,
            guide_hint: Default::default(),
            tree,
        },
        lab,
        detection_ticket: None,
        ready_menu: None,
        placement_save: None,
        menu_state,
        paste_state: PasteState::default(),
        attached: None,
        capture_rx: None,
        templates: TemplateCache::default(),
        template_revision: TemplateRevision::default(),
        shown: PanelVisibility::default(),
        settings_door: SettingsDoor::default(),
        paused: false,
        game_restart_failed: false,
        hook_restarts: Vec::new(),
        hook_reconnect_blocked: false,
        next_search: now,
        next_check: now,
        next_stats: now,
        next_campaign_tick: now,
    };
    cx.spawn(async move |cx| {
        for &(hwnd, mode, name) in &fixed_panels {
            if let Err(error) = adopt_overlay(hwnd, mode) {
                startup_error.set(Some(
                    error.context(format!("{name} 패널을 초기화하지 못했습니다")),
                ));
                cx.update(|cx| {
                    guide.close(cx);
                    debug.close(cx);
                    menu_panel.close(cx);
                    calibrate_panel.close(cx);
                    slot_panel.close(cx);
                    cx.quit();
                });
                return;
            }
        }
        let hwnds = fixed_panels.map(|(hwnd, _, _)| hwnd);
        for hwnd in hwnds {
            window::place(hwnd, initial);
        }
        window::flush_deferred();
        build_coordinator(hwnds)
            .run(cx, startup_notices, restart_section)
            .await;
    })
    .detach();
    Ok(())
}

impl Coordinator {
    async fn run(
        mut self,
        cx: &mut AsyncApp,
        startup_notices: Vec<PublishedNotice>,
        restart_section: Option<SettingsSection>,
    ) {
        for notice in startup_notices {
            self.windows.notices.publish(notice);
        }
        log::info!("startup ready; waiting for game");
        if let Some(section) = restart_section {
            let game = game::find_game(&self.settings.paths.game_exe_names).map(|game| game.hwnd);
            self.open_settings(cx, section, game);
        }
        self.tray.sync(self.app_state.debug_open, self.paused);
        loop {
            let prev_select_size = self.windows.select_size;
            self.windows.select_size = {
                let font_size = cx.update(|cx| cx.global::<theme::Theme>().font_size);
                let rows = self.model.read_with(cx, |m, _| m.session.occupied_slots());
                guide_select::physical_size(font_size, rows)
            };
            let prev_guide_height = self.windows.guide_height;
            let prev_debug_height = self.windows.debug_height;
            self.poll_fallback_foreground(cx);
            if self.poll_tray(cx) {
                break;
            }
            self.drain_save_and_notices(cx);
            let now = Instant::now();
            let (mut refresh_targets, mut guide_client_changed) =
                self.poll_attachment(cx, now).await;
            let debug_open = self.app_state.debug_open;
            let restarting = self
                .drain_menu_inputs(cx, &mut refresh_targets, &mut guide_client_changed)
                .await;
            if debug_open != self.app_state.debug_open {
                self.tray.sync(self.app_state.debug_open, self.paused);
            }
            if restarting {
                break;
            }
            self.poll_campaign_timer(cx);
            if self.shown.search
                && self.menu_state.open.is_some()
                && self.menu_state.exit.left(
                    exile_platform::mouse_pos::cursor_physical(),
                    self.windows.menu_rect,
                )
            {
                self.menu_state.open = None;
            }
            if refresh_targets {
                self.refresh_calibration_targets(cx);
            }
            self.sync_lab(cx);
            let (next_fade_check, item_menu_waiting) = self.sync_panels(
                cx,
                prev_select_size,
                prev_guide_height,
                prev_debug_height,
                guide_client_changed,
            );
            self.poll_debug_stats(cx, now);
            let delay = self.next_wait_delay(next_fade_check, item_menu_waiting);
            self.wait_next(cx, delay).await;
        }
        self.graceful_quit(cx).await;
    }

    fn open_settings(&mut self, cx: &mut AsyncApp, section: SettingsSection, game: Option<Hwnd>) {
        let mut host = NativeSettings {
            cx,
            wiring: &self.settings_wiring,
            game,
        };
        if let Err(error) = self.settings_door.open(&mut host, section) {
            self.windows.notices.push(settings_open_failed(error));
        }
    }

    fn poll_campaign_timer(&mut self, cx: &mut AsyncApp) {
        let now = Instant::now();
        if now < self.next_campaign_tick {
            return;
        }
        self.next_campaign_tick = now + Duration::from_secs(1);
        self.model.update(cx, |model, cx| {
            if model.debug.game_foreground && sample_campaign_timer(model, true) {
                cx.notify();
            }
        });
    }

    fn close_transient_overlays(&mut self, cx: &mut AsyncApp) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays.close_transient(cx, hook);
        self.calibration.cancel(cx);
    }

    fn poll_fallback_foreground(&mut self, cx: &mut AsyncApp) {
        let Some(current) = self.attached.as_ref().filter(|c| c.hook.is_none()) else {
            return;
        };
        let foreground = game::foreground_pid() == Some(current.game.pid);
        let changed = self.model.update(cx, |model, cx| {
            if model.debug.game_foreground == foreground {
                return false;
            }
            sample_campaign_timer(model, foreground);
            model.debug.game_foreground = foreground;
            cx.notify();
            true
        });
        if changed {
            self.foreground_epoch.foreground(foreground);
            self.worker.set_foreground(foreground);
            let _ = self.menu_tx.try_send(MenuInput::Hook {
                event: HookEvent::Foreground(foreground),
                generation: self.foreground_epoch.current(),
            });
        }
    }

    fn poll_tray(&mut self, cx: &mut AsyncApp) -> bool {
        let commands = self.tray.poll();
        if commands.is_empty() {
            return false;
        }
        for command in commands {
            if self.handle_tray_command(cx, command) {
                return true;
            }
        }
        self.tray.sync(self.app_state.debug_open, self.paused);
        false
    }

    fn handle_tray_command(&mut self, cx: &mut AsyncApp, command: TrayCommand) -> bool {
        match command {
            TrayCommand::OpenSettings => {
                let game = self.attached.as_ref().map(|current| current.game.hwnd);
                self.open_settings(cx, self.settings_door.last_section(), game);
            }
            TrayCommand::OpenSettingsFolder => {
                if let Err(error) = open_folder(&self.dirs.home) {
                    self.windows.notices.push(UiNotice::new(
                        "open-folder",
                        error,
                        NoticeLevel::Error,
                    ));
                }
            }
            TrayCommand::Calibrate => {
                if self.attached.is_none() {
                    self.windows.notices.push(calibration_notice(
                        "게임에 연결된 뒤 보정할 수 있습니다",
                        NoticeLevel::Error,
                    ));
                } else if !self.slots.borrow().is_open() {
                    self.app_state.tray_calibration = true;
                }
            }
            TrayCommand::ToggleDebug => {
                let hook = self
                    .attached
                    .as_ref()
                    .and_then(|current| current.hook.as_deref());
                let on = self
                    .app_state
                    .toggle_debug(hook.map(|hook| hook as &dyn DebugRecording));
                log::info!("debug visible={on}");
            }
            TrayCommand::ToggleCheatSheet => self.toggle_cheatsheet(cx),
            TrayCommand::ToggleLogPause => {
                self.paused = !self.paused;
                if let Some(current) = &self.attached
                    && let Some(log) = &current.log
                {
                    log.set_paused(self.paused);
                }
                self.model.update(cx, |model, cx| {
                    model.debug.log_paused = self.paused;
                    cx.notify();
                });
                log::info!("log paused={}", self.paused);
            }
            TrayCommand::Quit => return true,
        }
        false
    }

    fn drain_save_and_notices(&mut self, cx: &mut AsyncApp) {
        while let Ok(done) = self.done_rx.try_recv() {
            if done.path == self.campaign_runs_file {
                if let Err(error) = done.result {
                    self.windows.notices.push(UiNotice::new(
                        "campaign-save",
                        format!("캠페인 기록을 저장하지 못했습니다: {error}"),
                        NoticeLevel::Error,
                    ));
                }
                continue;
            }
            let current = if done.path == self.app_file {
                self.placement_save == Some(done.generation)
            } else {
                self.model.read_with(cx, |model, _| {
                    self.tracker
                        .borrow()
                        .accepts(&done, |slot| model.session.slot_epoch(slot))
                })
            };
            if current && let Err(error) = done.result {
                if done.path != self.app_file
                    && let Some((_, window)) = &self.settings_door.open
                {
                    window.character.update(cx, |v, cx| {
                        v.set_error(Some(format!("저장 실패: {error}")), cx)
                    });
                    continue;
                }
                self.windows.notices.push(UiNotice::new(
                    "save-error",
                    format!("저장 실패: {error}"),
                    NoticeLevel::Error,
                ));
            }
        }
        while let Ok(notice) = self.notice_rx.try_recv() {
            self.windows.notices.publish(notice);
        }
    }

    async fn poll_attachment(&mut self, cx: &mut AsyncApp, now: Instant) -> (bool, bool) {
        let refresh_targets = now >= self.next_check;
        let mut guide_client_changed = false;
        if let Some(at) = self
            .attached
            .as_ref()
            .and_then(|a| a.hook_feedback.as_ref()?.exited_at.take())
        {
            log::error!("훅 스레드가 종료 요청 없이 끝났습니다");
            self.hook_reconnect_blocked = !hook_restart_allowed(&self.hook_restarts, at);
            if !self.hook_reconnect_blocked {
                if self.hook_restarts.len() == HOOK_RESTART_LIMIT {
                    self.hook_restarts.remove(0);
                }
                self.hook_restarts.push(at);
            }
            self.detach_game(cx).await;
            if self.hook_reconnect_blocked {
                self.windows.notices.push(UiNotice::new(
                    "hook-dead",
                    HOOK_DEAD,
                    NoticeLevel::Error,
                ));
                self.tray.set_tooltip(&format!("Exile-GPUI — {HOOK_DEAD}"));
            }
        }
        if self.attached.is_some() && now >= self.next_check {
            self.next_check = now + Duration::from_millis(250);
            let alive = game::is_alive(&self.attached.as_ref().expect("attached").game);
            if let Some(feedback) = self
                .attached
                .as_ref()
                .and_then(|a| a.hook_feedback.as_ref())
            {
                feedback.check_overflow();
            }
            if !alive {
                self.detach_game(cx).await;
            } else {
                let current = self.attached.as_mut().expect("attached");
                if let Ok(rect) = game::client_rect(current.game.hwnd) {
                    let scale = game::dpi_scale(current.game.hwnd);
                    if rect != current.rect || scale != current.scale {
                        if self.calibration.context.is_some() {
                            let captured_size = self.calibration.view.read_with(cx, |view, _| {
                                view.state
                                    .as_ref()
                                    .map(|state| (state.image.width, state.image.height))
                            });
                            if captured_size != Some((rect.width, rect.height)) {
                                self.calibration.context = None;
                                self.calibration.view.update(cx, |view, cx| view.clear(cx));
                                self.windows.notices.push(calibration_notice(
                                    "클라이언트 크기가 바뀌어 보정을 취소했습니다",
                                    NoticeLevel::Error,
                                ));
                            } else if self.shown.calibrate {
                                cx.update(|cx| request_place(cx, self.calibration.hwnd, rect));
                            }
                        }
                        cx.update(|cx| {
                            for (index, _) in [
                                (PANEL_DEBUG, self.shown.debug),
                                (PANEL_GUIDE_SELECT, self.shown.guide_select),
                            ]
                            .into_iter()
                            .filter(|&(_, shown)| shown)
                            {
                                self.windows
                                    .place(cx, &self.app_state.saved.value, rect, &[index]);
                            }
                        });
                        guide_client_changed = true;
                        current.rect = rect;
                        current.scale = scale;
                        log::info!("game placement rect={rect:?} scale={scale}");
                    }
                }
            }
        }
        if self.attached.is_none()
            && !self.hook_reconnect_blocked
            && now >= self.next_search
            && let Some(game) = {
                self.next_search = now + Duration::from_secs(3);
                game::find_game(&self.settings.paths.game_exe_names)
            }
            && let Ok(rect) = game::client_rect(game.hwnd)
        {
            self.attach_game(cx, now, game, rect).await;
        }
        (refresh_targets, guide_client_changed)
    }

    async fn detach_game(&mut self, cx: &mut AsyncApp) {
        let current = self.attached.take().expect("attached");
        self.tray.set_connected(false);
        self.windows.hide();
        self.app_state.tray_calibration = false;
        self.windows.notices.hide();
        self.shown = PanelVisibility::default();
        self.windows.guide_placement = None;
        self.app_state.guide_fade = Default::default();
        self.worker.set_foreground(false);
        self.worker.set_target(None);
        if let Some(notice) = self.menu_state.disconnect(
            &mut self.paste_state,
            self.foreground_epoch.current(),
            self.calibration.pending.is_some(),
        ) {
            self.windows.notices.push(notice);
        }
        self.capture_rx = None;
        self.calibration.cancel(cx);
        if let Some(popup) = self.overlays.acquire.take() {
            popup.close(cx);
        }
        self.overlays.close_transient(cx, current.hook.as_deref());
        self.lab.disconnect();
        self.model.update(cx, |model, cx| {
            sample_campaign_timer(model, false);
            self.slots.borrow_mut().close(&mut model.session);
            model.debug.game_foreground = false;
            cx.notify();
        });
        current.stop(cx).await;
        self.foreground_epoch.foreground(false);
        self.worker.set_foreground(false);
        self.model.update(cx, |model, cx| {
            sample_campaign_timer(model, false);
            model.debug.game_foreground = false;
            model.debug.stats = None;
            model.debug.key_start_error = None;
            model.session.reset_log_status();
            model.debug.last_log_line = None;
            cx.notify();
        });
        log::info!("game detached; waiting");
        self.next_search = Instant::now();
    }

    async fn attach_game(
        &mut self,
        cx: &mut AsyncApp,
        now: Instant,
        game: Game,
        rect: PhysicalRect,
    ) {
        if let Some(detected) = game.install_game_guess() {
            let switching = detected != self.app_state.game;
            if switching && self.game_restart_failed {
                return;
            }
            let path = AppDirs::last_game_path(&self.dirs.home);
            if let Err(error) = save_atomic_bytes(&path, detected.token().as_bytes()) {
                log::warn!("마지막으로 감지한 게임을 저장하지 못했습니다: {error}");
            }
            if switching {
                log::info!(
                    "연결한 게임이 {}에서 {}로 바뀌어 다시 시작합니다",
                    self.app_state.game.label(),
                    detected.label()
                );
                match restart::spawn_without_settings() {
                    Ok(()) => self.ready_menu = Some(MenuInput::RestartStarted),
                    Err(error) => {
                        self.game_restart_failed = true;
                        log::error!("게임 전환을 위해 다시 시작하지 못했습니다: {error}");
                        self.windows.notices.push(UiNotice::new(
                            "restart",
                            format!("다시 시작하지 못했습니다: {error}"),
                            NoticeLevel::Error,
                        ));
                    }
                }
                return;
            }
        }
        let scale = game::dpi_scale(game.hwnd);
        if !elevation::self_elevated() {
            match elevation::is_elevated(game.pid) {
                Ok(true) => self.windows.notices.push(UiNotice::new(
                    "elevation",
                    "훅과 키 보내기가 막힙니다",
                    NoticeLevel::Error,
                )),
                Err(error) if error.code().0 as u32 == 0x80070005 => self.windows.notices.push(
                    UiNotice::new("elevation", "훅과 키 보내기가 막힙니다", NoticeLevel::Error),
                ),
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
            hook_feedback: None,
            log: None,
            pumps: Vec::new(),
            capture: None,
        };
        match build_tables(&self.settings, exile_platform::keys::resolve) {
            Ok(tables) => {
                let created = HookThread::start(
                    GameTarget {
                        pid: current.game.pid,
                        hwnd: current.game.hwnd,
                    },
                    tables,
                    &self.settings.timing,
                );
                let connected = self.model.update(cx, |model, _| {
                    connect_hook(created, &model.session, &mut model.debug)
                });
                match connected {
                    Ok((hook, inbox)) => {
                        hook.set_debug(self.app_state.debug_open);
                        let hook = Rc::new(hook);
                        let feedback = Rc::new(HookFeedback::new(
                            Rc::downgrade(&hook),
                            self.notice_tx.clone(),
                        ));
                        current.hook = Some(hook);
                        current.hook_rx = Some(inbox.events.clone());
                        current.hook_feedback = Some(Rc::clone(&feedback));
                        current.pumps.push(cx.update(|cx| {
                            hook_pump(
                                cx,
                                self.model.clone(),
                                inbox.events,
                                self.menu_tx.clone(),
                                self.worker.clone(),
                                self.foreground_epoch.clone(),
                                feedback,
                            )
                        }));
                        current.pumps.push(
                            cx.update(|cx| hook_record_pump(cx, self.model.clone(), inbox.records)),
                        );
                    }
                    Err(error) => self.windows.notices.push(UiNotice::new(
                        "hook",
                        format!("훅 시작 실패: {error}"),
                        NoticeLevel::Error,
                    )),
                }
            }
            Err(error) => self.windows.notices.push(UiNotice::new(
                "bindings",
                format!("단축키 설정 오류: {error:?}"),
                NoticeLevel::Error,
            )),
        }
        let active_game = self.app_state.game;
        let log_path = paths::log_file(
            &self.settings.paths,
            &current.game.exe_path,
            active_game,
            |key, path, found| {
                log::warn!(
                    "[paths] {key}를 무시합니다: {} (현재: {}, 경로: {})",
                    path.display(),
                    active_game.label(),
                    found.label(),
                );
            },
        );
        let game_foreground = current.hook.as_deref().map_or_else(
            || game::foreground_pid() == Some(current.game.pid),
            HookHandle::initial_foreground,
        );
        self.model.update(cx, |model, cx| {
            sample_campaign_timer(model, game_foreground);
            model.debug.game_foreground = game_foreground;
            model.session.reset_log_status();
            model.debug.last_log_line = None;
            cx.notify();
        });
        let game_started = process::start_time(current.game.pid);
        let (tx, rx) = async_channel::bounded(1024);
        match LogReader::spawn(log_path.clone(), game_started, tx) {
            Ok(reader) => {
                reader.set_paused(self.paused);
                current.log = Some(reader);
                current.pumps.push(cx.update(|cx| {
                    log_pump(
                        cx,
                        self.model.clone(),
                        rx,
                        self.notice_tx.clone(),
                        self.menu_tx.clone(),
                    )
                }));
            }
            Err(error) => self.model.update(cx, |model, cx| {
                model.session.apply_log_status(LogStatus::Unreadable {
                    path: log_path.clone(),
                    kind: error.kind(),
                    reason: format!("로그 스레드 시작 실패: {error}"),
                });
                cx.notify();
            }),
        }
        let hwnd = current.game.hwnd;
        let (capture, results) = CaptureWorker::start_with(move || WgcSource::new(hwnd));
        current.capture = Some(capture);
        self.capture_rx = Some(results);
        let store = Arc::clone(&self.template_store);
        let update = cx
            .background_executor()
            .spawn(async move { store.reload_templates() })
            .await;
        for notice in self.template_revision.apply(update, &mut self.templates) {
            self.windows.notices.push(notice);
        }
        self.worker.set_target(Some(current.game.pid));
        self.worker.set_foreground(
            self.model
                .read_with(cx, |model, _| model.debug.game_foreground),
        );
        log::info!(
            "game attached pid={} rect={rect:?} scale={scale} log={}",
            current.game.pid,
            log_path.display()
        );
        self.attached = Some(current);
        self.tray.set_connected(true);
        self.next_check = now + Duration::from_millis(250);
    }

    async fn graceful_quit(self, cx: &mut AsyncApp) {
        let Self {
            _subscriptions,
            tray,
            mut windows,
            overlays:
                TransientOverlays {
                    acquire,
                    gem_links,
                    gem_cut,
                    item_menu,
                    map_info,
                    cheatsheet,
                    menu_widget,
                    mut guide_hint,
                    mut tree,
                },
            mut settings_door,
            settings_wiring,
            watcher,
            watch_task,
            copy_tx,
            worker,
            mut menu_state,
            mut paste_state,
            mut calibration,
            capture_rx,
            attached,
            copy_task,
            queue,
            tracker,
            mut app_state,
            dirs,
            app_file,
            campaign_runs_file,
            done_rx,
            ready_menu,
            menu_rx,
            ..
        } = self;
        settings_wiring
            .settings
            .read_with(cx, |s, _| s.begin_quit());
        let _keep = (_subscriptions, tray);
        let model = &settings_wiring.model;
        let slots = &settings_wiring.slots;
        let home = &dirs.game_home;
        model.update(cx, |model, _| {
            sample_campaign_timer(model, false);
        });
        if let Some(popup) = item_menu {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let Some(popup) = menu_widget {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let Some((popup, _)) = map_info {
            popup.close(cx);
        }
        if let Some(popup) = cheatsheet {
            popup.close(cx);
        }
        guide_hint.close(cx);
        windows.hide();
        if let Some(popup) = acquire {
            popup.close(cx);
        }
        if let Some(popup) = gem_links {
            popup.close(cx);
        }
        if let Some(popup) = gem_cut {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        tree.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        windows.notices.close(cx);
        let mut host = NativeSettings {
            cx,
            wiring: &settings_wiring,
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
        calibration.cancel(cx);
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
        if let Some(save) = calibration.save {
            save.await;
        }
        if let Some(task) = copy_task {
            task.await;
        }
        UiSettings::drain_saves(&settings_wiring.settings, cx).await;
        let queue = queue.borrow_mut().take();
        let app_generation = model.update(cx, |model, _| {
            let pending = ready_menu
                .into_iter()
                .chain(std::iter::from_fn(|| menu_rx.try_recv().ok()));
            for input in pending {
                match input {
                    MenuInput::Log(event) => {
                        apply_log_event(&mut model.session, &event, tick_ms(), None);
                    }
                    MenuInput::StartPatch(patch) => {
                        model.session.apply_start_patch(patch.as_deref());
                    }
                    _ => {}
                }
            }
            queue.as_ref().and_then(|queue| {
                let generation = app_state.enqueue_shutdown(
                    &mut model.session,
                    home,
                    &app_file,
                    queue,
                    &mut tracker.borrow_mut(),
                );
                enqueue_campaign_runs(&mut model.session, &campaign_runs_file, queue);
                generation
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
            } else if done.path == campaign_runs_file {
                true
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
}

#[cfg(test)]
mod hook_restart_tests {
    use super::*;

    #[test]
    fn hook_allows_three_restarts_in_a_rolling_five_minute_window() {
        let first = Instant::now();
        let recent = [
            first,
            first + Duration::from_secs(10),
            first + Duration::from_secs(20),
        ];
        let within = first + Duration::from_secs(299);
        for n in 0..3 {
            assert!(hook_restart_allowed(&recent[..n], within));
        }
        assert!(!hook_restart_allowed(&recent, within));
        assert!(hook_restart_allowed(
            &recent,
            first + Duration::from_secs(300)
        ));
    }
}
