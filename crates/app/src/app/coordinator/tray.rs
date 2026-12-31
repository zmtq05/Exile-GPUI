use std::time::Instant;

use exile_core::settings::MapTrackerSettings;
use exile_platform::keys::last_input_age;
use gpui::AsyncApp;

use super::{Coordinator, LOG_TARGET, map_tracker::tracker_status};
use crate::{
    app::{MenuInput, TrackingInput, settings_door::settings_open_failed},
    tray::{Tray, TrayCommand, TrayFacts},
    ui::settings_window::{SettingsEvent, SettingsSection},
};

pub(super) fn map_tracker_hidden_for_pause(settings: &MapTrackerSettings, paused: bool) -> bool {
    paused && settings.hide_when_paused
}

impl Coordinator {
    pub(super) fn log_paused(&self, cx: &AsyncApp) -> bool {
        self.model
            .read_with(cx, |model, _| model.session.log_paused())
    }

    pub(super) fn map_tracker_hidden_for_pause(&self, cx: &AsyncApp) -> bool {
        map_tracker_hidden_for_pause(&self.settings.map_tracker, self.log_paused(cx))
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
        tray.sync(paused);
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
        match command {
            TrayCommand::OpenSettings => {
                self.open_settings(cx, self.settings_door.last_section(), None)
                    .await;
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
        if self.map_tracker_hidden_for_pause(cx) {
            self.close_map_tracker(cx);
        }
        log::info!(target: LOG_TARGET, "log paused={paused}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn tracker_pause_hides_only_when_paused_and_configured() {
        for paused in [false, true] {
            for hide_when_paused in [false, true] {
                let settings = MapTrackerSettings {
                    hide_when_paused,
                    ..Default::default()
                };
                assert_eq!(
                    map_tracker_hidden_for_pause(&settings, paused),
                    paused && hide_when_paused
                );
            }
        }
    }
}
