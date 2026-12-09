use std::time::Instant;

use exile_core::settings::MapTrackerSettings;
use exile_platform::{
    Hwnd,
    instance::{open_folder, reveal_file_or_folder},
    keys::last_input_age,
};
use gpui::AsyncApp;

use super::{Coordinator, LOG_TARGET, map_tracker::tracker_status};
use crate::{
    app::{
        MenuInput,
        pumps::DebugRecording,
        request_cheatsheet_open,
        settings_door::{NativeSettings, settings_open_failed},
        windows::calibration_notice,
    },
    session::{NoticeLevel, UiNotice},
    tray::{OverlayMenuState, TrayCommand, tray_status},
    ui::settings_window::SettingsSection,
};

fn request_tray_overlay_open(
    pending: &mut bool,
    open: bool,
    foreground: impl FnOnce() -> Option<bool>,
) -> bool {
    if std::mem::take(pending) || open {
        return false;
    }
    request_cheatsheet_open(pending, false, foreground())
}

fn map_tracker_hidden_for_pause(settings: &MapTrackerSettings, paused: bool) -> bool {
    paused && settings.hide_when_paused
}

fn map_tracker_tray_enabled(settings: &MapTrackerSettings, paused: bool, attached: bool) -> bool {
    attached && settings.enabled && !map_tracker_hidden_for_pause(settings, paused)
}

fn cancel_map_tracker_open_for_pause(
    settings: &MapTrackerSettings,
    paused: bool,
    pending: &mut bool,
) -> bool {
    let hidden = map_tracker_hidden_for_pause(settings, paused);
    if hidden {
        *pending = false;
    }
    hidden
}

impl Coordinator {
    pub(super) fn cancel_map_tracker_open_for_pause(&mut self) -> bool {
        cancel_map_tracker_open_for_pause(
            &self.settings.map_tracker,
            self.paused,
            &mut self.pending_map_tracker_open,
        )
    }

    pub(super) fn open_settings(
        &mut self,
        cx: &mut AsyncApp,
        section: SettingsSection,
        game: Option<Hwnd>,
    ) {
        let mut host = NativeSettings {
            cx,
            wiring: &self.settings_wiring,
            game,
        };
        if let Err(error) = self.settings_door.open(&mut host, section) {
            self.windows.notices.push(settings_open_failed(error));
        }
    }

    pub(super) fn poll_tray(&mut self, cx: &mut AsyncApp) -> bool {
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

    pub(super) fn sync_tray_overlay_labels(&mut self) {
        let attached = self.attached.is_some();
        self.tray.sync_anoints(
            OverlayMenuState::from_overlay(
                self.overlays.anoints.is_some(),
                self.pending_anoints_open,
                attached,
            ),
            attached && self.settings.anoints.enabled,
        );
        self.tray.sync_overlays(
            OverlayMenuState::from_overlay(
                self.overlays.cheatsheet.is_some(),
                self.pending_cheatsheet_open,
                attached,
            ),
            OverlayMenuState::from_overlay(
                self.overlays.map_tracker.is_some(),
                self.pending_map_tracker_open,
                attached,
            ),
            attached && self.settings.cheatsheets.enabled,
            map_tracker_tray_enabled(&self.settings.map_tracker, self.paused, attached),
            attached,
        );
    }

    pub(super) fn sync_tray_status(&mut self, cx: &mut AsyncApp) {
        let log_ok = self
            .model
            .read_with(cx, |model, _| model.session.log_is_healthy());
        let status = tray_status(
            self.attached.is_some(),
            self.hook_reconnect_blocked,
            self.game_restart_failed,
            self.game_elevated,
            self.attached
                .as_ref()
                .is_some_and(|current| current.hook.is_some()),
            log_ok,
            self.paused,
        );
        self.tray.set_status(status);
        if let Some(popup) = &self.overlays.map_tracker {
            popup.sync_status(cx, tracker_status(self.paused, log_ok));
        }
    }

    pub(super) fn handle_tray_command(&mut self, cx: &mut AsyncApp, command: TrayCommand) -> bool {
        match command {
            TrayCommand::OpenSettings => {
                let game = self.attached.as_ref().map(|current| current.game.hwnd);
                self.open_settings(cx, self.settings_door.last_section(), game);
            }
            TrayCommand::OpenSettingsFolder => {
                if open_folder(&self.dirs.home).is_err() {
                    self.windows.notices.push(UiNotice::new(
                        "open-folder",
                        "설정 폴더를 열지 못했습니다",
                        NoticeLevel::Error,
                    ));
                }
            }
            TrayCommand::OpenMapRunsFolder => {
                if reveal_file_or_folder(&self.map_runs_file, &self.dirs.game_home).is_err() {
                    self.windows.notices.push(UiNotice::new(
                        "open-map-folder",
                        "맵 기록 폴더를 열지 못했습니다",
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
                log::info!(target: LOG_TARGET, "debug visible={on}");
            }
            TrayCommand::ToggleNotepad => self.toggle_notepad(cx),
            TrayCommand::ToggleAlarm => self.toggle_alarm(cx),
            TrayCommand::ToggleAnoints => {
                if !self.settings.anoints.enabled {
                    return false;
                }
                let open = self.overlays.anoints.is_some();
                let foreground = || {
                    self.attached.as_ref().map(|current| {
                        current.in_foreground()
                            && self
                                .model
                                .read_with(cx, |model, _| model.debug.game_foreground)
                    })
                };
                let open_now =
                    request_tray_overlay_open(&mut self.pending_anoints_open, open, foreground);
                if open {
                    self.close_anoints(cx);
                } else if open_now {
                    self.open_anoints(cx);
                }
            }
            TrayCommand::ToggleCheatSheet => {
                if !self.settings.cheatsheets.enabled {
                    return false;
                }
                let open = self.overlays.cheatsheet.is_some();
                let foreground = || {
                    self.attached.as_ref().map(|current| {
                        current.in_foreground()
                            && self
                                .model
                                .read_with(cx, |model, _| model.debug.game_foreground)
                    })
                };
                let open_now =
                    request_tray_overlay_open(&mut self.pending_cheatsheet_open, open, foreground);
                if open {
                    self.close_cheatsheet(cx);
                } else if open_now {
                    self.open_cheatsheet(cx);
                }
            }
            TrayCommand::ToggleMapTracker => {
                if self.cancel_map_tracker_open_for_pause() || !self.settings.map_tracker.enabled {
                    return false;
                }
                let open = self.overlays.map_tracker.is_some();
                let foreground = || {
                    self.attached.as_ref().map(|current| {
                        current.in_foreground()
                            && self
                                .model
                                .read_with(cx, |model, _| model.debug.game_foreground)
                    })
                };
                let open_now =
                    request_tray_overlay_open(&mut self.pending_map_tracker_open, open, foreground);
                if open {
                    self.close_map_tracker(cx);
                } else if open_now {
                    self.open_map_tracker(cx);
                }
            }
            TrayCommand::ToggleLogPause => {
                let _ = self.menu_tx.try_send(MenuInput::ToggleTrackerLogPause {
                    observed_at: Instant::now(),
                    foreground: self
                        .attached
                        .as_ref()
                        .is_some_and(|game| game.in_foreground()),
                    input_age: last_input_age(),
                });
            }
            TrayCommand::Quit => return true,
        }
        false
    }

    pub(super) fn sync_log_pause(&mut self, cx: &mut AsyncApp) {
        if let Some(current) = &self.attached
            && let Some(log) = &current.log
        {
            log.set_paused(self.paused);
        }
        self.model.update(cx, |model, cx| {
            model.debug.log_paused = self.paused;
            cx.notify();
        });
        self.tray.sync(self.app_state.debug_open, self.paused);
        if self.cancel_map_tracker_open_for_pause() {
            self.close_map_tracker(cx);
        }
        self.sync_tray_overlay_labels();
        log::info!(target: LOG_TARGET, "log paused={}", self.paused);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::take_pending_cheatsheet_open;

    #[test]
    fn queued_tray_open_can_be_canceled_even_after_foreground_returns() {
        for foreground in [false, true] {
            let mut pending = false;
            let open_now = request_tray_overlay_open(&mut pending, false, || Some(false));
            assert!(!open_now);
            assert_eq!(
                OverlayMenuState::from_overlay(false, pending, true),
                OverlayMenuState::Queued
            );
            let open_now = request_tray_overlay_open(&mut pending, false, || Some(foreground));
            assert!(!open_now);
            assert!(!pending);
            assert!(!take_pending_cheatsheet_open(&mut pending, true));
            assert_eq!(
                OverlayMenuState::from_overlay(false, pending, true),
                OverlayMenuState::Idle
            );
        }
    }

    #[test]
    fn consumed_tray_open_shows_open_until_closed_and_idle_on_failure() {
        let mut pending = false;
        let open_now = request_tray_overlay_open(&mut pending, false, || Some(false));
        assert!(!open_now);
        assert!(take_pending_cheatsheet_open(&mut pending, true));
        assert_eq!(
            OverlayMenuState::from_overlay(false, pending, true),
            OverlayMenuState::Idle
        );
        assert_eq!(
            OverlayMenuState::from_overlay(true, pending, true),
            OverlayMenuState::Open
        );
        let open_now = request_tray_overlay_open(&mut pending, true, || Some(true));
        assert!(!open_now);
        assert_eq!(
            OverlayMenuState::from_overlay(false, pending, true),
            OverlayMenuState::Idle
        );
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
                let mut pending = true;
                assert_eq!(
                    cancel_map_tracker_open_for_pause(&settings, paused, &mut pending),
                    hidden
                );
                assert_eq!(pending, !hidden);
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
        let mut pending = false;
        let open_now = request_tray_overlay_open(&mut pending, false, || Some(false));
        assert!(!open_now);
        assert_eq!(
            OverlayMenuState::from_overlay(false, pending, true),
            OverlayMenuState::Queued
        );
        assert_eq!(
            OverlayMenuState::from_overlay(false, pending, false),
            OverlayMenuState::Idle
        );
    }
}
