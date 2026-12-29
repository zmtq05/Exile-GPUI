use std::time::Instant;

use exile_core::settings::MapTrackerSettings;
use exile_platform::{
    instance::{message_box, open_folder, reveal_file_or_folder},
    keys::last_input_age,
};
use gpui::{AsyncApp, Task};

use super::{
    Coordinator, LOG_TARGET,
    map_tracker::tracker_status,
    overlays::{OverlaySlot, OverlayToggle},
};
use crate::{
    app::{
        MenuInput, SavedWindow, TrackingInput, settings_door::settings_open_failed,
        windows::calibration_notice,
    },
    copy::notice,
    session::NoticeLevel,
    tray::{Tray, TrayCommand, TrayFacts, TrayState},
    ui::settings_window::{SettingsEvent, SettingsSection},
};

pub(super) fn map_tracker_hidden_for_pause(settings: &MapTrackerSettings, paused: bool) -> bool {
    paused && settings.hide_when_paused
}

fn map_tracker_tray_enabled(settings: &MapTrackerSettings, paused: bool, attached: bool) -> bool {
    attached && settings.enabled && !map_tracker_hidden_for_pause(settings, paused)
}

fn cancel_map_tracker_open_for_pause<W>(
    settings: &MapTrackerSettings,
    paused: bool,
    slot: &mut OverlaySlot<W>,
) -> bool {
    let hidden = map_tracker_hidden_for_pause(settings, paused);
    if hidden {
        slot.cancel_queued();
    }
    hidden
}

fn open_tray_folder(
    cx: &AsyncApp,
    task: &mut Task<()>,
    open: impl FnOnce() -> Result<(), String> + Send + 'static,
    show_failure: impl Future<Output = ()> + Send + 'static,
) {
    if !task.is_ready() {
        return;
    }
    *task = cx.background_executor().spawn(async move {
        if open().is_err() {
            show_failure.await;
        }
    });
}

impl Coordinator {
    pub(super) fn log_paused(&self, cx: &AsyncApp) -> bool {
        self.model
            .read_with(cx, |model, _| model.session.log_paused())
    }

    pub(super) fn cancel_map_tracker_open_for_pause(&mut self, cx: &AsyncApp) -> bool {
        cancel_map_tracker_open_for_pause(
            &self.settings.map_tracker,
            self.log_paused(cx),
            &mut self.overlays.map_tracker,
        )
    }

    pub(super) async fn open_settings(
        &mut self,
        cx: &mut AsyncApp,
        section: SettingsSection,
        startup_game: Option<&exile_platform::game::Game>,
    ) {
        let (door, mut host) = self.settings_host(cx, startup_game);
        if let Err(error) = door.open(&mut host, section).await {
            self.windows.notices.push(settings_open_failed(error));
        }
        self.sync_opened_settings(cx);
    }

    pub(super) async fn poll_tray(&mut self, cx: &mut AsyncApp, tray: &Tray) -> bool {
        for command in tray.poll() {
            if self.handle_tray_command(cx, command).await {
                return true;
            }
        }
        false
    }

    pub(super) fn sync_tray(&mut self, cx: &mut AsyncApp, tray: &mut Tray) {
        let (paused, tracker_status) = self.model.read_with(cx, |model, _| {
            let session = &model.session;
            (session.log_paused(), tracker_status(session))
        });
        let attached = self.attached.is_some();
        tray.sync(
            TrayState {
                cheatsheet: (
                    self.overlays.cheatsheet.menu_state(attached),
                    attached && self.settings.cheatsheets.enabled,
                ),
                tracker: (
                    self.overlays.map_tracker.menu_state(attached),
                    map_tracker_tray_enabled(&self.settings.map_tracker, paused, attached),
                ),
                anoints: (
                    self.overlays.anoints.menu_state(attached),
                    attached && self.settings.anoints.enabled,
                ),
                alarm: (
                    self.overlays.alarm.menu_state(attached),
                    attached && self.settings.qol.alarm_enabled,
                ),
                // 슬롯을 고르는 동안에는 눌러도 처리하지 않는다.
                calibrate: attached && !self.slots.borrow().is_open(),
                notepad: attached
                    && self.settings.qol.notepad_enabled
                    && self
                        .qol
                        .model
                        .read_with(cx, |m, _| m.notes.has_pinned_tab()),
            },
            self.app_state.debug_open,
            paused,
            self.app_state.saved.value.notepad_visible,
        );
        let facts = TrayFacts {
            attached,
            hook_dead: self.health.hook_reconnect_blocked,
            restart_failed: self.health.game_restart_failed,
            elevated: self.health.game_elevated,
            hook_ok: self
                .attached
                .as_ref()
                .is_some_and(|current| current.hook.is_some()),
            exclusive_fullscreen: self.health.game_exclusive_fullscreen,
            paused,
        };
        let status = self
            .model
            .read_with(cx, |model, _| facts.status(model.session.log_status()));
        tray.set_status(status, self.settings.game);
        if let Some(popup) = self.overlays.map_tracker.as_ref() {
            popup.sync_status(cx, tracker_status);
        }
    }

    pub(super) async fn handle_tray_command(
        &mut self,
        cx: &mut AsyncApp,
        command: TrayCommand,
    ) -> bool {
        if matches!(command, TrayCommand::Quit | TrayCommand::Restart) {
            let mut edits = Vec::new();
            self.inbox.retain_commands(|event| {
                if let MenuInput::Settings(_, SettingsEvent::StashNinja(edit)) = event {
                    edits.push(edit.clone());
                    return false;
                }
                true
            });
            for edit in edits {
                self.handle_stash_edit(cx, &edit).await;
            }
        }
        let foreground = || {
            self.attached.as_ref().map(|current| {
                current.in_foreground()
                    && self
                        .model
                        .read_with(cx, |model, _| model.debug.game_foreground)
            })
        };
        match command {
            TrayCommand::OpenSettings => {
                self.open_settings(cx, self.settings_door.last_section(), None)
                    .await;
            }
            TrayCommand::OpenSettingsFolder => {
                let home = self.dirs.home.clone();
                open_tray_folder(
                    cx,
                    &mut self.settings_folder_task,
                    move || open_folder(&home),
                    async { message_box(notice::SETTINGS_FOLDER_OPEN_FAILED) },
                );
            }
            TrayCommand::OpenMapRunsFolder => {
                let file = self.map.runs_file.clone();
                let fallback = self.dirs.game_home.clone();
                open_tray_folder(
                    cx,
                    &mut self.map_runs_folder_task,
                    move || reveal_file_or_folder(&file, &fallback),
                    async { message_box(notice::MAP_FOLDER_OPEN_FAILED) },
                );
            }
            TrayCommand::Calibrate => {
                if self.attached.is_none() {
                    self.windows.notices.push(calibration_notice(
                        notice::CALIBRATION_NEEDS_GAME,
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
                let on = self.app_state.toggle_debug(hook);
                log::info!(target: LOG_TARGET, "debug visible={on}");
            }
            TrayCommand::ToggleNotepad => self.toggle_window(cx, SavedWindow::Notepad),
            TrayCommand::ToggleAlarm => self.toggle_alarm(cx).await,
            TrayCommand::ToggleAnoints => {
                if !self.settings.anoints.enabled {
                    return false;
                }
                match self.overlays.anoints.request_tray_toggle(foreground) {
                    OverlayToggle::Close => self.close_anoints(cx),
                    OverlayToggle::OpenNow => self.open_anoints(cx).await,
                    OverlayToggle::None => {}
                }
            }
            TrayCommand::ToggleCheatSheet => {
                if !self.settings.cheatsheets.enabled {
                    return false;
                }
                match self.overlays.cheatsheet.request_tray_toggle(foreground) {
                    OverlayToggle::Close => self.close_cheatsheet(cx),
                    OverlayToggle::OpenNow => self.open_cheatsheet(cx).await,
                    OverlayToggle::None => {}
                }
            }
            TrayCommand::ToggleMapTracker => {
                if cancel_map_tracker_open_for_pause(
                    &self.settings.map_tracker,
                    self.log_paused(cx),
                    &mut self.overlays.map_tracker,
                ) || !self.settings.map_tracker.enabled
                {
                    return false;
                }
                match self.overlays.map_tracker.request_tray_toggle(foreground) {
                    OverlayToggle::Close => self.close_map_tracker(cx),
                    OverlayToggle::OpenNow => self.open_map_tracker(cx).await,
                    OverlayToggle::None => {}
                }
            }
            TrayCommand::ToggleLogPause => {
                let _ = self
                    .menu_tx
                    .try_send(MenuInput::Tracking(TrackingInput::TogglePause {
                        observed_at: Instant::now(),
                        foreground: self
                            .attached
                            .as_ref()
                            .is_some_and(|game| game.in_foreground()),
                        input_age: last_input_age(),
                    }));
            }
            TrayCommand::Restart => return self.handle_manual_restart(cx).await,
            TrayCommand::Quit => {
                if let Some((_, open)) = &self.settings_door.open
                    && open
                        .handle()
                        .update(cx, |view, _, cx| view.warn_before_close(cx))
                        .unwrap_or(false)
                {
                    let _ = exile_platform::window::show_settings_window(open.hwnd());
                    return false;
                }
                return true;
            }
        }
        false
    }

    pub(super) async fn sync_log_pause(&mut self, cx: &mut AsyncApp) {
        let paused = self.log_paused(cx);
        if !paused {
            self.lab.reset_location();
        }
        if let Some(attached) = &mut self.attached
            && let Some(log) = attached.log.take()
        {
            attached.log = Some(if paused {
                log.set_paused(true);
                log
            } else {
                cx.background_executor()
                    .spawn(async move {
                        log.set_paused(false);
                        log
                    })
                    .await
            });
        }
        self.reset_map_events();
        if self.cancel_map_tracker_open_for_pause(cx) {
            self.close_map_tracker(cx);
        }
        log::info!(target: LOG_TARGET, "log paused={paused}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::OverlayMenuState;

    #[cfg(windows)]
    #[test]
    fn rc01_tray_quit_saves_received_and_queued_stash_edits() {
        use crate::{save_queue::SaveQueue, stash_ninja::load_config};
        use exile_core::stash_ninja::{Tab, config::Edit};

        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let dir = tempfile::tempdir().unwrap();
        c.dirs.state = dir.path().to_owned();
        let (tx, rx) = async_channel::unbounded();
        *c.saves.queue.borrow_mut() = Some(SaveQueue::start(tx));
        let mut cx = app.to_async();
        let executor = app.foreground_executor();
        c.load_stash(&cx);
        app.run_until_parked();
        executor.block_on(c.drain_inputs(&mut cx, None, &mut false, &mut false));
        let game = c.app_state.game;
        let original = load_config(dir.path(), game).unwrap();
        let edit = |edit| MenuInput::Settings(1, SettingsEvent::StashNinja(edit));
        c.inbox
            .ready
            .push_back(edit(Edit::Bookmarking(Tab::Currency1)));
        c.menu_tx
            .try_send(edit(Edit::UseGlobal(!original.use_global)))
            .unwrap();
        assert!(executor.block_on(c.handle_tray_command(&mut cx, TrayCommand::Quit)));
        c.saves.queue.borrow_mut().take().unwrap().shutdown();
        let stash = std::iter::from_fn(|| rx.try_recv().ok())
            .find(|done| done.target == crate::save_queue::SaveTarget::StashConfig)
            .expect("보관함 설정 저장 결과");
        assert_eq!(stash.path, crate::stash_ninja::config_path(dir.path()));
        stash.result.unwrap();
        let saved = load_config(dir.path(), game).unwrap();
        assert_ne!(saved.use_global, original.use_global);
        assert_ne!(
            saved.tab(Tab::Currency1).bookmarking,
            original.tab(Tab::Currency1).bookmarking
        );
    }

    #[gpui::test]
    fn tray_folder_ignores_repeats_until_dialog_closes(cx: &mut gpui::TestAppContext) {
        let mut settings = Task::ready(());
        let mut maps = Task::ready(());
        let (shown, dialogs) = async_channel::unbounded();
        let (close, closed) = async_channel::unbounded();
        let click = |task: &mut Task<()>| {
            let shown = shown.clone();
            let closed = closed.clone();
            open_tray_folder(&cx.to_async(), task, || Err(String::new()), async move {
                shown.try_send(()).unwrap();
                closed.recv().await.unwrap();
            });
        };

        click(&mut settings);
        cx.run_until_parked();
        assert_eq!(dialogs.len(), 1);
        click(&mut settings);
        click(&mut maps);
        cx.run_until_parked();
        assert_eq!(dialogs.len(), 2);

        close.try_send(()).unwrap();
        close.try_send(()).unwrap();
        cx.run_until_parked();
        click(&mut settings);
        cx.run_until_parked();
        assert_eq!(dialogs.len(), 3);
    }

    #[test]
    fn queued_tray_open_can_be_canceled_without_probing_foreground() {
        let mut slot = OverlaySlot::<()>::default();
        assert_eq!(
            slot.request_tray_toggle(|| Some(false)),
            OverlayToggle::None
        );
        assert_eq!(slot.menu_state(true), OverlayMenuState::Queued);
        assert_eq!(
            slot.request_tray_toggle(|| panic!("queued toggle must cancel immediately")),
            OverlayToggle::None
        );
        assert!(!slot.take_queued(|| panic!("request canceled")));
        assert_eq!(slot.menu_state(true), OverlayMenuState::Idle);
    }

    #[test]
    fn consumed_tray_open_shows_open_until_closed_and_idle_on_failure() {
        let mut slot = OverlaySlot::<()>::Queued;
        assert!(slot.take_queued(|| true));
        assert_eq!(slot.menu_state(true), OverlayMenuState::Idle);

        slot.set_open(());
        assert_eq!(slot.menu_state(true), OverlayMenuState::Open);
        assert_eq!(
            slot.request_tray_toggle(|| panic!("open window must close immediately")),
            OverlayToggle::Close
        );
        assert_eq!(slot.take_open(), Some(()));
        assert_eq!(slot.menu_state(true), OverlayMenuState::Idle);
    }

    #[test]
    fn tracker_pause_cancels_queued_open_and_disables_the_attached_tray_entry() {
        for paused in [false, true] {
            for hide_when_paused in [false, true] {
                let settings = MapTrackerSettings {
                    hide_when_paused,
                    ..Default::default()
                };
                let hidden = paused && hide_when_paused;
                let mut slot = OverlaySlot::<()>::Queued;
                assert_eq!(
                    cancel_map_tracker_open_for_pause(&settings, paused, &mut slot),
                    hidden
                );
                assert_eq!(slot.is_queued(), !hidden);
                assert_eq!(map_tracker_tray_enabled(&settings, paused, true), !hidden);
                assert!(!map_tracker_tray_enabled(&settings, paused, false));
            }
        }
        let disabled = MapTrackerSettings {
            enabled: false,
            ..Default::default()
        };
        assert!(!map_tracker_tray_enabled(&disabled, false, true));
    }

    #[test]
    fn detached_tray_overlay_shows_idle() {
        let mut slot = OverlaySlot::<()>::Queued;
        assert_eq!(slot.menu_state(true), OverlayMenuState::Queued);
        assert_eq!(slot.menu_state(false), OverlayMenuState::Idle);

        slot.set_open(());
        assert_eq!(slot.menu_state(false), OverlayMenuState::Idle);
    }
}
