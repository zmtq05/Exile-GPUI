mod attachment;
mod calibration;
mod hold_view;
mod lab;
mod lifecycle;
mod map_events;
mod map_tracker;
mod menu;
mod overlays;
mod panels;
mod prices;
mod qol;
mod rune_ninja;
mod safety;
mod settings_apply;
mod stash_ninja;
mod tray;
#[cfg(all(test, windows))]
mod user_window_tests;

use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

use anyhow::Result;
use exile_core::{
    cheatsheets::{RewardRanks, SheetTab},
    geometry::PhysicalRect,
    map_info::MapReport,
    map_tracker::{MapHistoryStats, MapRunRecord, MapTracker, parse_map_history_csv},
    search_strings::SearchStrings,
    settings::{LiveGuideSettings, OverlayKind, Settings},
    state::store::recover_backup_if_missing,
};
use exile_platform::{
    Hwnd,
    instance::WakeReceiver,
    window::{self, WindowMode},
};
use gpui::{
    AnyWindowHandle, AppContext as _, AsyncApp, BackgroundExecutor, Entity, Subscription, Task,
};

use self::{
    calibration::Calibration, lab::LabState, lifecycle::enqueue_campaign_runs,
    overlays::TransientOverlays,
};
use super::{
    Inbox, MenuInput, OmniTarget, OverlayInput, RuntimeAppState, Startup, StartupFiles,
    enqueue_slots,
    pumps::{CopyNoticeInput, copy_notice_pump, sample_campaign_timer, update_pump, watch_pump},
    settings_door::{NativeSettings, OpenSettings, SettingsDoor},
    slots::{ImportOrigin, SlotOverlay},
    windows::{Attached, Panel, PanelMap, PanelVisibility, Windows},
};
use crate::{
    app_update::UpdateEvent,
    copy::feature,
    datapack_update::UpdateProgress,
    dirs::AppDirs,
    omni::{self, MenuState, PasteState, TemplateCache, TemplateRevision, TemplateStore},
    overlay::{WindowTheme, adopt_overlay, open_hidden_overlay, open_hidden_overlay_with},
    paste::{PasteOutcome, PasteWorker, Win32Backend},
    presets::{PresetChip, PresetModel},
    restart,
    save_queue::{SaveDone, SaveQueue, SaveTracker},
    tray::Tray,
    ui::{
        DebugPanel, DebugState, GuidePanel, SessionModel,
        acquire_popup::Input as AcquireInput,
        calibrate::{CalibrateEvent, CalibrateView},
        debug_panel::DebugPanelEvent,
        drag_handle::HandleEvent,
        guide_panel::GuidePanelEvent,
        guide_select::{GuideSelect, GuideSelectEvent},
        pob_notes::{PobNotesEvent, PobNotesView},
        search_menu::{SearchMenu, SearchMenuEvent},
        settings_window::{ApplyResult, SearchSaveResult, SettingsSection, SettingsStore},
        toast::{ChoiceClick, PublishedNotice},
        tree_view::TreeOverlay,
    },
    watch::Watcher,
    window_mover::WindowMover,
};

const LOG_TARGET: &str = module_path!();

struct WatchPump {
    _watcher: Watcher,
    _task: Task<()>,
}

struct CopyPump {
    tx: async_channel::Sender<CopyNoticeInput>,
    task: Task<()>,
}

type HistoryRead = io::Result<(Vec<MapRunRecord>, MapHistoryStats)>;

fn load_map_history(executor: &BackgroundExecutor, path: PathBuf) -> Task<HistoryRead> {
    executor.spawn(async move { read_map_runs_tail(&path, MAP_HISTORY_CAP) })
}

#[derive(Default)]
struct AttachmentHealth {
    game_elevated: bool,
    /// 게임이 전경일 때 마지막으로 읽은 독점 전체 화면 여부. 오버레이가 가려질 수 있다.
    game_exclusive_fullscreen: bool,
    game_restart_failed: bool,
    search_reload_failed: bool,
    last_search_save: Option<Instant>,
    hook_restarts: Vec<Instant>,
    hook_reconnect_blocked: bool,
    /// 첫 연결 알림을 게시했지만 아직 화면에 띄우지 못했다.
    first_connect_notice_pending: bool,
}

struct TickSchedule {
    next_fullscreen_check: Instant,
    next_search: Instant,
    next_check: Instant,
    next_stats: Instant,
    next_campaign_tick: Instant,
}

struct QolState {
    model: Entity<crate::ui::notepad::QolModel>,
    last_cheatsheet_tab: SheetTab,
    anoints_stock: Vec<u32>,
    anoints_stock_status: exile_core::anoints::StockLoadStatus,
    /// 조합 창을 닫았다 열어도 저장하지 못한 재고를 계속 알린다.
    anoints_stock_failed: bool,
    anoints_search: crate::ui::anoints::AnointsSearch,
    pending_alarm_notices: Vec<crate::session::UiNotice>,
}

struct TemplateState {
    store: Arc<TemplateStore>,
    cache: TemplateCache,
    revision: TemplateRevision,
}

impl TemplateState {
    fn apply(&mut self, update: omni::TemplateUpdate) -> Option<Vec<crate::session::UiNotice>> {
        self.revision.apply(update, &mut self.cache)
    }
}

struct NoticeChannel {
    tx: async_channel::Sender<PublishedNotice>,
    rx: async_channel::Receiver<PublishedNotice>,
    on_choice: Rc<dyn Fn(ChoiceClick)>,
}

struct PresetState {
    model: Entity<PresetModel>,
    changed: Rc<Cell<bool>>,
}

impl PresetState {
    fn betrayal(&self, cx: &AsyncApp) -> (Vec<PresetChip>, u64, Option<RewardRanks>) {
        self.model.read_with(cx, |model, _| {
            (
                model.betrayal_chips(),
                model.betrayal_revision(),
                model.active_betrayal_ranks().cloned(),
            )
        })
    }

    fn map_info(&self, cx: &AsyncApp, raw: &MapReport) -> (Vec<PresetChip>, u64, MapReport) {
        self.model.read_with(cx, |model, _| {
            (
                model.map_mod_chips(),
                model.map_mod_revision(),
                crate::ui::map_info::preset_report(raw, model.active_map_mod_overrides()),
            )
        })
    }
}

struct SavePipeline {
    queue: Rc<RefCell<Option<SaveQueue>>>,
    tracker: Rc<RefCell<SaveTracker>>,
    done_rx: async_channel::Receiver<SaveDone>,
    placement_save: Option<u64>,
}

pub(super) struct LogCutoff {
    pub(super) closed_at: Instant,
    pub(super) input_age: Option<std::time::Duration>,
}

struct MapTracking {
    notes_writable: bool,
    runs_file: PathBuf,
    tracker: MapTracker,
    history: Option<Task<HistoryRead>>,
    clipboard_note: map_tracker::ClipboardNote,
}

struct Coordinator {
    _subscriptions: Vec<Subscription>,
    dirs: AppDirs,
    app_file: PathBuf,
    safety: safety::Safety,
    campaign_runs_file: PathBuf,
    map: MapTracking,
    map_events: exile_core::map_events::MapEvents,
    settings: Arc<Settings>,
    settings_store: Entity<SettingsStore>,
    model: Entity<SessionModel>,
    presets: PresetState,
    pob_notes: Entity<PobNotesView>,
    menu: Entity<SearchMenu>,
    calibration: Calibration,
    menu_hwnd: Hwnd,
    menu_tx: async_channel::Sender<MenuInput>,
    inbox: Inbox,
    notices: NoticeChannel,
    saves: SavePipeline,
    outcomes: async_channel::Receiver<PasteOutcome>,
    acquire_input: Rc<dyn Fn(u64, AcquireInput)>,
    foreground_epoch: Rc<omni::ForegroundEpoch>,
    worker: Rc<PasteWorker>,
    slots: Rc<RefCell<SlotOverlay>>,
    app_state: RuntimeAppState,
    windows: Windows,
    search: SearchStrings,
    watch_pump: Option<WatchPump>,
    copy_pump: Option<CopyPump>,
    overlays: TransientOverlays,
    qol: QolState,
    lab: LabState,
    layout_zones: hold_view::LayoutZones,
    update_restart: lifecycle::UpdateRestart,
    omni_target: OmniTarget,
    guide_mover: WindowMover,
    guide_window: AnyWindowHandle,
    notepad_mover: WindowMover,
    notepad_window: AnyWindowHandle,
    rune_ninja: crate::rune_ninja::RuneNinjaController,
    prices: prices::PriceState,
    stash: stash_ninja::StashState,
    menu_state: MenuState,
    paste_state: PasteState,
    attached: Option<Attached>,
    next_attachment_id: u64,
    templates: TemplateState,
    shown: PanelVisibility,
    settings_door: SettingsDoor<OpenSettings>,
    health: AttachmentHealth,
    schedule: TickSchedule,
}

impl Coordinator {
    fn save_placement(&mut self, active_slot: u8) {
        self.saves.placement_save = self.app_state.save_placement(
            active_slot,
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        );
    }

    fn foreground_game(&self, cx: &AsyncApp) -> Option<&Attached> {
        self.attached.as_ref().filter(|current| {
            self.model
                .read_with(cx, |model, _| model.debug.game_foreground)
                && current.in_foreground()
        })
    }

    fn settings_host<'a>(
        &'a mut self,
        cx: &'a mut gpui::AsyncApp,
        startup_game: Option<&'a exile_platform::game::Game>,
    ) -> (&'a mut SettingsDoor<OpenSettings>, NativeSettings<'a>) {
        let host = NativeSettings {
            cx,
            game: self.attached.as_ref().map(|a| &a.game).or(startup_game),
            settings: &self.settings_store,
            model: &self.model,
            slots: &self.slots,
            presets: &self.presets.model,
            qol: &self.qol.model,
            tx: &self.menu_tx,
        };
        (&mut self.settings_door, host)
    }
}

pub(super) fn apply_guide_select(
    model: &mut SessionModel,
    cx: &mut gpui::Context<SessionModel>,
    slots: &mut SlotOverlay,
    event: &GuideSelectEvent,
    slot_tx: &async_channel::Sender<MenuInput>,
) -> Result<(), crate::session::UiNotice> {
    if !slots.is_open() || !model.debug.game_foreground {
        return Ok(());
    }
    match event {
        GuideSelectEvent::Import => {
            return super::slots::apply_slot_event(
                model,
                cx,
                slots,
                &crate::ui::character_settings::CharacterEvent::Import(
                    crate::slots::ImportTarget::New,
                ),
                ImportOrigin::Guide,
                slot_tx,
            );
        }
        GuideSelectEvent::Select(number) => {
            sample_campaign_timer(model, true);
            model.session.select_slot(*number)?;
        }
        GuideSelectEvent::Add => {
            sample_campaign_timer(model, true);
            model.session.add_slot()?;
        }
        GuideSelectEvent::Close => {}
    }
    slots.close(&mut model.session);
    cx.notify();
    Ok(())
}

/// 가이드가 켜져 있을 때만 캠페인 타이머와 경험치 경고를 설정대로 켠다. 바뀌었으면 `true`.
fn sync_guide_switches(model: &mut SessionModel, guide: &LiveGuideSettings) -> bool {
    let guide_enabled = model.session.guide_enabled();
    let enabled = guide_enabled && guide.campaign_timer;
    let timer_changed = model.session.campaign_timer_enabled() != enabled;
    if timer_changed {
        sample_campaign_timer(model, model.debug.game_foreground);
        model.session.set_campaign_timer_enabled(enabled);
    }
    let xp_changed = model
        .session
        .set_guide_xp_penalty_enabled(guide_enabled && guide.guide_xp_penalty);
    model.session.set_slot_switch(guide.slot_switch);
    timer_changed || xp_changed
}

fn subscribe_background_save_failures(
    cx: &mut gpui::App,
    store: &Entity<SettingsStore>,
    tx: async_channel::Sender<MenuInput>,
) -> Subscription {
    SettingsStore::subscribe_save_failures(store, cx, move |error| {
        let _ = tx.try_send(MenuInput::Apply(ApplyResult::SaveFailed(error)));
    })
}

fn subscribe_settings_saves(
    cx: &mut gpui::App,
    store: &Entity<SettingsStore>,
    tx: async_channel::Sender<MenuInput>,
) -> [Subscription; 3] {
    let apply_tx = tx.clone();
    let search_tx = tx.clone();
    [
        cx.subscribe(store, move |_, outcome: &ApplyResult, _| {
            let _ = apply_tx.try_send(MenuInput::Apply(outcome.clone()));
        }),
        cx.subscribe(store, move |_, result: &SearchSaveResult, _| {
            if let SearchSaveResult::Saved {
                strings, saved_at, ..
            } = result
            {
                let _ = search_tx.try_send(MenuInput::SearchSaved {
                    strings: (**strings).clone(),
                    saved_at: *saved_at,
                });
            }
        }),
        subscribe_background_save_failures(cx, store, tx),
    ]
}

pub(super) async fn start(
    cx: &mut AsyncApp,
    dirs: AppDirs,
    startup: Startup,
    restart_section: Option<SettingsSection>,
    wake: Option<WakeReceiver>,
    updates: Option<UpdateProgress<UpdateEvent>>,
) -> Result<()> {
    let Startup {
        settings,
        saved_settings,
        app_state,
        session,
        files,
        icons,
        notepad,
        safety,
        stock,
        check_for_update: _,
    } = startup;
    let model = cx.update(|cx| {
        crate::ui::fonts::install(&settings.ui, cx);
        cx.set_global(icons);
        cx.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: settings.debug.force_redraw,
        })
    });
    let initial = PhysicalRect {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };
    let (menu_tx, menu_rx) = async_channel::unbounded();
    let guide_tx = menu_tx.clone();
    let guide_model = model.clone();
    let (guide, (guide_subscription, guide_areas)) = open_hidden_overlay_with(
        cx,
        WindowTheme::Overlay(OverlayKind::Guide),
        initial,
        1.0,
        move |_, cx| {
            let subscription =
                cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
                    let _ = guide_tx.try_send(MenuInput::Guide(*event));
                });
            let panel = GuidePanel::new(guide_model.clone(), cx)
                .with_game_in_front(move |cx| guide_model.read(cx).debug.game_foreground);
            let areas = panel.hit_areas();
            (panel, (subscription, areas))
        },
    )
    .await?;
    let guide_window = guide.handle().into();
    let guide_mover = WindowMover::new(guide_areas);
    let debug_tx = menu_tx.clone();
    let debug_model = model.clone();
    let (debug, debug_subscription) =
        open_hidden_overlay_with(cx, WindowTheme::Global, initial, 1.0, move |_, cx| {
            let subscription =
                cx.subscribe(&cx.entity(), move |_, _, event: &DebugPanelEvent, _| {
                    let DebugPanelEvent::ContentHeight(height) = *event;
                    let _ =
                        debug_tx.try_send(MenuInput::Overlay(OverlayInput::DebugHeight(height)));
                });
            (DebugPanel::new(debug_model, cx), subscription)
        })
        .await?;
    let ui_tx = menu_tx.clone();
    let foreground_epoch = Rc::new(omni::ForegroundEpoch::default());
    let ui_epoch = foreground_epoch.clone();
    let (menu_panel, menu) = open_hidden_overlay_with(
        cx,
        WindowTheme::Overlay(OverlayKind::Search),
        initial,
        1.0,
        |_, cx| (SearchMenu::default(), cx.entity()),
    )
    .await?;
    let menu_subscription = cx.subscribe(&menu, move |_, event: &SearchMenuEvent, _| {
        let _ = ui_tx.try_send(MenuInput::Ui {
            event: event.clone(),
            generation: ui_epoch.current(),
        });
    });
    let calibrate_tx = menu_tx.clone();
    let calibrate_epoch = foreground_epoch.clone();
    let (calibrate_panel, calibrate) =
        open_hidden_overlay_with(cx, WindowTheme::Global, initial, 1.0, |_, cx| {
            (CalibrateView::default(), cx.entity())
        })
        .await?;
    let calibrate_subscription = cx.subscribe(&calibrate, move |_, event: &CalibrateEvent, _| {
        let _ = calibrate_tx.try_send(MenuInput::Overlay(OverlayInput::Calibration(
            calibrate_epoch.current(),
            *event,
        )));
    });
    let slots = Rc::new(RefCell::new(SlotOverlay::default()));
    let picker_slots = Rc::clone(&slots);
    let picker_model = model.clone();
    let (slot_panel, slot_view) = open_hidden_overlay_with(
        cx,
        WindowTheme::Overlay(OverlayKind::Guide),
        initial,
        1.0,
        move |_, cx| {
            let view = GuideSelect::new(picker_model, cx).with_import_pending(move |session| {
                picker_slots
                    .borrow()
                    .pending_guide_import(session)
                    .is_some()
            });
            (view, cx.entity())
        },
    )
    .await?;
    let menu_hwnd = menu_panel.hwnd();
    let calibrate_hwnd = calibrate_panel.hwnd();
    let (done_tx, done_rx) = async_channel::unbounded();
    let queue = Rc::new(RefCell::new(Some(SaveQueue::start(done_tx))));
    let qol = cx.new(|_| {
        crate::ui::notepad::QolModel::from_loaded(
            dirs.home.join(exile_core::notepad::FILE),
            notepad,
            Rc::clone(&queue),
        )
    });
    let notepad_tx = menu_tx.clone();
    let notepad_model = qol.clone();
    let (notepad_panel, (notepad_subscription, notepad_areas)) = open_hidden_overlay_with(
        cx,
        WindowTheme::Overlay(OverlayKind::Notepad),
        initial,
        1.0,
        move |_, cx| {
            let subscription = cx.subscribe(&cx.entity(), move |_, _, event: &HandleEvent, _| {
                let _ =
                    notepad_tx.try_send(MenuInput::Overlay(OverlayInput::NotepadHandle(*event)));
            });
            let view = crate::ui::notepad::PinnedNotepadView::new(notepad_model, cx);
            let areas = view.hit_areas();
            (view, (subscription, areas))
        },
    )
    .await?;
    let notepad_window = notepad_panel.handle().into();
    let notepad_mover = WindowMover::new(notepad_areas);
    let quick_note_model = qol.clone();
    let quick_note_panel = open_hidden_overlay(
        cx,
        WindowTheme::Overlay(OverlayKind::Notepad),
        initial,
        1.0,
        move |_, cx| crate::ui::notepad::QuickNoteView::new(quick_note_model, cx),
    )
    .await?;
    let notes_tx = menu_tx.clone();
    let notes_model = model.clone();
    let (notes_panel, (pob_notes, notes_subscription)) = open_hidden_overlay_with(
        cx,
        WindowTheme::Overlay(OverlayKind::PobNotes),
        initial,
        1.0,
        move |_, cx| {
            let subscription =
                cx.subscribe(&cx.entity(), move |_, _, &PobNotesEvent::Size(size), _| {
                    let _ = notes_tx.try_send(MenuInput::Overlay(OverlayInput::NotesSize(size)));
                });
            (
                PobNotesView::new(notes_model, cx),
                (cx.entity(), subscription),
            )
        },
    )
    .await?;
    use exile_core::input::scene::SurfaceKind;
    let fixed_panels = PanelMap::new(|panel| match panel {
        Panel::Guide => (
            guide.hwnd(),
            WindowMode::Passive,
            Some(SurfaceKind::Guide),
            feature::ACT_GUIDE,
        ),
        Panel::Debug => (debug.hwnd(), WindowMode::Passive, None, feature::DEBUG),
        Panel::Search => (
            menu_hwnd,
            WindowMode::Interactive,
            Some(SurfaceKind::Search),
            "검색",
        ),
        Panel::Calibrate => (
            calibrate_hwnd,
            WindowMode::Interactive,
            Some(SurfaceKind::Calibration),
            "보정",
        ),
        Panel::GuideSelect => (
            slot_panel.hwnd(),
            WindowMode::Interactive,
            Some(SurfaceKind::GuideSelect),
            feature::SLOT_SELECT,
        ),
        Panel::Notepad => (
            notepad_panel.hwnd(),
            WindowMode::Passive,
            Some(SurfaceKind::StickyNote),
            feature::STICKY_NOTE,
        ),
        Panel::PobNotes => (
            notes_panel.hwnd(),
            WindowMode::Interactive,
            Some(SurfaceKind::PobNotes),
            feature::POB_NOTES,
        ),
        Panel::QuickNote => (
            quick_note_panel.hwnd(),
            WindowMode::Passive,
            Some(SurfaceKind::QuickNote),
            feature::QUICK_NOTE,
        ),
    });
    let acquire_tx = menu_tx.clone();
    let acquire_epoch = foreground_epoch.clone();
    let acquire_input: Rc<dyn Fn(u64, AcquireInput)> = Rc::new(move |id, event| {
        let _ = acquire_tx.try_send(MenuInput::Overlay(OverlayInput::Acquire(
            id,
            acquire_epoch.current(),
            event,
        )));
    });
    let (worker, outcomes) = PasteWorker::start(Win32Backend, settings.timing.paste_delay_ms);
    worker.set_foreground(false);
    let worker = Rc::new(worker);
    let (notice_tx, notice_rx) = async_channel::unbounded();
    let session_notices = notice_tx.clone();
    let observer_queue = queue.clone();
    let tracker = Rc::new(RefCell::new(SaveTracker::default()));
    let observer_tracker = tracker.clone();
    let observer_home = dirs.game_home.clone();
    let campaign_runs_file = dirs
        .game_home
        .join(exile_core::timer::runs_filename(app_state.game));
    let map_runs_file = dirs.game_home.join("map-runs.csv");
    let map_history = settings
        .map_tracker
        .enabled
        .then(|| load_map_history(cx.background_executor(), map_runs_file.clone()));
    let mut map = MapTracking {
        notes_writable: app_state.saved.writable,
        runs_file: map_runs_file,
        tracker: map_tracker::restored_tracker(&app_state),
        history: map_history,
        clipboard_note: Default::default(),
    };
    map.configure(&settings.map_tracker);
    let game = app_state.game;
    let hwnds = PanelMap::new(|panel| fixed_panels[panel].0);
    let (coordinator, startup_notices) = cx.update(|cx| {
        map.publish(cx, settings.map_tracker.enabled);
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
                        worker.cancel_view_requests();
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
        let ui_slots = Rc::clone(&slots);
        let slot_model = model.downgrade();
        let slot_tx = menu_tx.clone();
        let slot_notices = notice_tx.clone();
        let slot_subscription = cx.subscribe(&slot_view, move |_, event: &GuideSelectEvent, cx| {
            let result = slot_model.update(cx, |model, cx| {
                apply_guide_select(model, cx, &mut ui_slots.borrow_mut(), event, &slot_tx)
            });
            if let Ok(Err(notice)) = result {
                let _ = slot_notices.try_send(PublishedNotice::capture(notice));
            }
        });
        let StartupFiles {
            presets,
            search,
            templates,
            watch,
            copy_files,
            notices,
            guide_off_by_error: _,
        } = files;
        let startup_notices = notices.into_iter().map(PublishedNotice::capture).collect();
        let (copy_tx, copy_rx) = async_channel::unbounded();
        let copy_pump = copy_files.map(|files| CopyPump {
            tx: copy_tx,
            task: copy_notice_pump(cx, files, copy_rx, menu_tx.clone()),
        });
        if settings.guide.enabled
            && let Some(CopyPump { tx, .. }) = &copy_pump
        {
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
        let watch_pump = watch.map(|(watcher, rx)| WatchPump {
            _watcher: watcher,
            _task: watch_pump(cx, rx, menu_tx.clone(), Arc::clone(&template_store)),
        });
        let presets = cx.new(|_| presets);
        let presets_changed = Rc::new(Cell::new(false));
        let changed = presets_changed.clone();
        let preset_queue = queue.clone();
        let preset_tx = menu_tx.clone();
        let preset_observer = cx.observe(&presets, move |presets, cx| {
            if let Some(queue) = preset_queue.borrow().as_ref() {
                presets.update(cx, |model, _| model.enqueue_dirty(queue, Instant::now()));
            }
            if !changed.replace(true) {
                let _ = preset_tx.try_send(MenuInput::PresetsChanged);
            }
        });
        let settings_store = cx.new(|_| {
            SettingsStore::new(
                saved_settings,
                dirs.settings_file.clone(),
                dirs.search_strings_file.clone(),
                restart::spawn,
            )
        });
        if let Some(updates) = updates {
            update_pump(
                cx,
                updates,
                &settings_store,
                notice_tx.clone(),
                menu_tx.clone(),
            );
        }
        let campaign_model = model.clone();
        let campaign_settings = cx.observe(&settings_store, move |settings, cx| {
            let guide = settings.read(cx).live().guide.clone();
            campaign_model.update(cx, |model, cx| {
                if sync_guide_switches(model, &guide) {
                    cx.notify();
                }
            });
        });
        let mut subscriptions = vec![
            preset_observer,
            observer,
            campaign_settings,
            guide_subscription,
            debug_subscription,
            menu_subscription,
            calibrate_subscription,
            slot_subscription,
            notepad_subscription,
            notes_subscription,
        ];
        subscriptions.extend(subscribe_settings_saves(
            cx,
            &settings_store,
            menu_tx.clone(),
        ));
        let tree_tx = menu_tx.clone();
        let tree = TreeOverlay::new(move |data| {
            let _ = tree_tx.try_send(MenuInput::TreeLoaded(data));
        });
        let now = Instant::now();
        let app_file = dirs.state.join("app.json");
        let (anoints_stock, anoints_stock_status) = stock;
        let last_cheatsheet_tab = app_state.saved.value.restored_cheatsheet_tab(game);
        let lab = LabState::new(&dirs.game_home);
        let layouts_dir = model
            .read(cx)
            .session
            .pack()
            .dir
            .join(exile_core::layouts::DIR);
        let layout_zones = hold_view::LayoutZones::load(&cx.to_async(), layouts_dir);
        let coordinator = Coordinator {
            pob_notes,
            _subscriptions: subscriptions,
            safety: safety::Safety::new(dirs.state.join(exile_core::state::safety::FILE), safety),
            dirs,
            app_file,
            campaign_runs_file,
            map,
            map_events: Default::default(),
            settings,
            model,
            presets: PresetState {
                model: presets,
                changed: presets_changed,
            },
            menu,
            calibration: Calibration {
                view: calibrate,
                hwnd: calibrate_hwnd,
                settings_handoff: None,
                settings_context: None,
                phase: Default::default(),
                save: None,
            },
            menu_hwnd,
            menu_tx: menu_tx.clone(),
            inbox: Inbox::new(menu_rx),
            notices: NoticeChannel {
                tx: notice_tx,
                rx: notice_rx,
                on_choice,
            },
            saves: SavePipeline {
                queue,
                tracker,
                done_rx,
                placement_save: None,
            },
            outcomes,
            acquire_input,
            foreground_epoch,
            worker,
            slots,
            settings_store,
            app_state,
            windows: Windows::new(slot_view.downgrade(), hwnds, initial),
            search,
            watch_pump,
            copy_pump,
            overlays: TransientOverlays::new(tree),
            qol: QolState {
                model: qol,
                last_cheatsheet_tab,
                anoints_stock,
                anoints_stock_status,
                anoints_stock_failed: false,
                anoints_search: Default::default(),
                pending_alarm_notices: Vec::new(),
            },
            lab,
            layout_zones,
            omni_target: OmniTarget::default(),
            guide_mover,
            guide_window,
            notepad_mover,
            notepad_window,
            rune_ninja: crate::rune_ninja::RuneNinjaController::new(move |id| {
                let _ = menu_tx.try_send(MenuInput::Rune(id, crate::app::RuneInput::RetryCtrl));
            }),
            prices: prices::PriceState::default(),
            stash: stash_ninja::StashState::new(game),
            menu_state: MenuState::new(game),
            paste_state: PasteState::default(),
            attached: None,
            next_attachment_id: 0,
            templates: TemplateState {
                store: template_store,
                cache: templates,
                revision: TemplateRevision::default(),
            },
            shown: PanelVisibility::default(),
            settings_door: SettingsDoor::new(),
            update_restart: Default::default(),
            health: AttachmentHealth::default(),
            schedule: TickSchedule {
                next_fullscreen_check: now,
                next_search: now,
                next_check: now,
                next_stats: now,
                next_campaign_tick: now,
            },
        };
        (coordinator, startup_notices)
    });
    let tray = Tray::create()
        .and_then(|tray| {
            for &(hwnd, mode, kind, name) in fixed_panels.values() {
                adopt_overlay(hwnd, mode, kind).map_err(|error| {
                    error.context(format!("{name} 패널을 초기화하지 못했습니다"))
                })?;
            }
            Ok(tray)
        })
        .inspect_err(|_| {
            cx.update(|cx| {
                guide.close(cx);
                debug.close(cx);
                menu_panel.close(cx);
                calibrate_panel.close(cx);
                slot_panel.close(cx);
                notepad_panel.close(cx);
                notes_panel.close(cx);
                quick_note_panel.close(cx);
            });
        })?;
    for &(hwnd, ..) in fixed_panels.values() {
        window::place(hwnd, initial);
    }
    window::flush_deferred();
    cx.spawn(async move |cx| {
        coordinator
            .run(cx, tray, startup_notices, restart_section, wake)
            .await;
    })
    .detach();
    Ok(())
}

const MAP_HISTORY_CAP: usize = 32 * 1024 * 1024;

fn read_map_runs_tail(path: &Path, cap: usize) -> io::Result<(Vec<MapRunRecord>, MapHistoryStats)> {
    recover_backup_if_missing(path)?;
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => return Err(error),
    };
    let first_row_is_partial = if file.metadata()?.len() > cap as u64 {
        file.seek(SeekFrom::End(-(cap as i64) - 1))?;
        let mut byte_before_tail = [0];
        file.read_exact(&mut byte_before_tail)?;
        byte_before_tail[0] != b'\n'
    } else {
        false
    };

    let mut bytes = Vec::new();
    file.take(cap as u64).read_to_end(&mut bytes)?;
    let tail = if first_row_is_partial {
        let Some(first_newline) = bytes.iter().position(|&byte| byte == b'\n') else {
            return Ok(Default::default());
        };
        &bytes[first_newline + 1..]
    } else {
        &bytes
    };
    Ok(parse_map_history_csv(&String::from_utf8_lossy(tail)))
}

#[cfg(test)]
mod tests {
    use super::read_map_runs_tail;
    use std::fs;

    #[test]
    fn map_history_recovers_a_note_save_interrupted_before_publish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let backup = dir.path().join("map-runs.csv.saving-backup");
        let csv = "old,MapX,지도,80,10,0,1,,\n";
        fs::write(&backup, csv).unwrap();

        let (runs, stats) = read_map_runs_tail(&path, 1024).unwrap();
        assert_eq!(stats.total().runs, 1);
        assert_eq!(runs[0].area_id, "MapX");
        assert_eq!(fs::read_to_string(&path).unwrap(), csv);
        assert!(!backup.exists());
    }

    #[test]
    fn history_counts_all_valid_runs_but_only_allocates_the_recent_window() {
        use exile_core::map_tracker::MAX_RECENT_RUNS;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let mut csv = String::from("\u{feff}first,Old,처음,80,5,0,1,,\n");
        for i in 0..4096 {
            csv.push_str(&format!("{i},MapX,지도{i},80,10,1,2,,\r\n"));
        }
        csv.push_str("broken,MapX,손상,80,10");
        fs::write(&path, &csv).unwrap();

        let (runs, stats) = read_map_runs_tail(&path, csv.len()).unwrap();
        assert_eq!(stats.total().runs, 4097);
        assert_eq!(stats.total().total_secs, 40965);
        assert_eq!(stats.areas[0].area_id, "Old");
        assert_eq!(stats.areas[1].name, "지도4095");
        assert_eq!(runs.len(), MAX_RECENT_RUNS);
        for (i, run) in runs.iter().enumerate() {
            assert_eq!(run.started_at, (4095 - i).to_string());
        }
        assert!(
            runs.capacity() <= MAX_RECENT_RUNS * 2,
            "retained capacity: {}",
            runs.capacity()
        );
    }

    #[test]
    fn map_history_tail_keeps_a_row_starting_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let older = "old,MapSyntheticOld,MapSyntheticOld,80,10,0,1,,";
        let first = "first,MapSyntheticFirst,MapSyntheticFirst,81,20,1,2,,";
        let newest = "new,MapSyntheticNew,MapSyntheticNew,82,30,0,1,,";

        for (line_end, file_end) in [("\n", "\n"), ("\n", ""), ("\r\n", "\r\n"), ("\r\n", "")] {
            let tail = format!("{first}{line_end}{newest}{file_end}");
            fs::write(&path, format!("{older}{line_end}{tail}")).unwrap();

            let (runs, stats) = read_map_runs_tail(&path, tail.len()).unwrap();
            assert_eq!(
                stats.total().runs,
                2,
                "line_end={line_end:?}, file_end={file_end:?}"
            );
            assert_eq!(
                runs.iter()
                    .map(|run| run.area_id.as_str())
                    .collect::<Vec<_>>(),
                ["MapSyntheticNew", "MapSyntheticFirst"],
            );
        }
    }

    #[test]
    fn map_history_tail_skips_the_split_utf8_row() {
        const CAP: usize = 64 * 1024;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let (runs, stats) = read_map_runs_tail(&path, CAP).unwrap();
        assert!(runs.is_empty() && stats.is_empty());

        let newest = "new,MapSyntheticNew,MapSyntheticNew,81,20,1,2,,\n";
        let old_row_end = ",MapSyntheticOld,MapSyntheticOld,80,10,0,1,,\n";
        let padding = "x".repeat(CAP - 2 - old_row_end.len() - newest.len());
        fs::write(&path, format!("가{padding}{old_row_end}{newest}")).unwrap();

        let (runs, stats) = read_map_runs_tail(&path, CAP).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].area_id, "MapSyntheticNew");
        assert_eq!(stats.total().runs, 1);
    }
}
