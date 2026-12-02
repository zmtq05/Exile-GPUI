use anyhow::Context;
use tray_icon::{
    Icon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

use crate::ui::icons::tray_rgba;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    OpenSettingsFolder,
    Calibrate,
    ToggleCheatSheet,
    ToggleMapTracker,
    OpenMapRunsFolder,
    ToggleDebug,
    ToggleLogPause,
    Quit,
}

const CHEATSHEET_LABELS: [&str; 3] = ["치트시트", "치트시트 (열기 취소)", "치트시트 (닫기)"];
const MAP_TRACKER_LABELS: [&str; 3] = [
    "맵핑 트래커",
    "맵핑 트래커 (열기 취소)",
    "맵핑 트래커 (닫기)",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayMenuState {
    Idle,
    Queued,
    Open,
}

impl OverlayMenuState {
    pub(crate) fn from_overlay(open: bool, pending: bool, attached: bool) -> Self {
        if open {
            Self::Open
        } else if pending && attached {
            Self::Queued
        } else {
            Self::Idle
        }
    }

    fn label(self, [idle, queued, open]: [&'static str; 3]) -> &'static str {
        match self {
            Self::Idle => idle,
            Self::Queued => queued,
            Self::Open => open,
        }
    }
}

struct OverlayMenuItem {
    item: MenuItem,
    labels: [&'static str; 3],
    last_label: &'static str,
}

impl OverlayMenuItem {
    fn new(labels: [&'static str; 3]) -> Self {
        let last_label = OverlayMenuState::Idle.label(labels);
        Self {
            item: MenuItem::new(last_label, true, None),
            labels,
            last_label,
        }
    }

    fn sync(&mut self, state: OverlayMenuState) {
        let label = state.label(self.labels);
        if label != self.last_label {
            self.item.set_text(label);
            self.last_label = label;
        }
    }
}

struct MenuIds {
    settings: MenuId,
    open_settings: MenuId,
    toggle_debug: MenuId,
    calibrate: MenuId,
    toggle_cheatsheet: MenuId,
    toggle_map_tracker: MenuId,
    open_map_runs_folder: MenuId,
    toggle_log_pause: MenuId,
    quit: MenuId,
}

impl MenuIds {
    fn command(&self, id: &MenuId) -> Option<TrayCommand> {
        if id == &self.settings {
            Some(TrayCommand::OpenSettings)
        } else if id == &self.open_settings {
            Some(TrayCommand::OpenSettingsFolder)
        } else if id == &self.calibrate {
            Some(TrayCommand::Calibrate)
        } else if id == &self.toggle_cheatsheet {
            Some(TrayCommand::ToggleCheatSheet)
        } else if id == &self.toggle_map_tracker {
            Some(TrayCommand::ToggleMapTracker)
        } else if id == &self.open_map_runs_folder {
            Some(TrayCommand::OpenMapRunsFolder)
        } else if id == &self.toggle_debug {
            Some(TrayCommand::ToggleDebug)
        } else if id == &self.toggle_log_pause {
            Some(TrayCommand::ToggleLogPause)
        } else if id == &self.quit {
            Some(TrayCommand::Quit)
        } else {
            None
        }
    }
}

pub struct Tray {
    icon: tray_icon::TrayIcon,
    ids: MenuIds,
    toggle_cheatsheet: OverlayMenuItem,
    toggle_map_tracker: OverlayMenuItem,
    toggle_debug: CheckMenuItem,
    toggle_log_pause: CheckMenuItem,
}

impl Tray {
    pub fn create() -> anyhow::Result<Tray> {
        let (rgba, _, _) = tray_rgba();
        let icon = Icon::from_rgba(rgba, 32, 32).context("알림 영역 아이콘 변환 실패")?;
        let settings = MenuItem::new("설정", true, None);
        let open_settings = MenuItem::new("설정 폴더", true, None);
        let calibrate = MenuItem::new("화면 보정", true, None);
        let toggle_cheatsheet = OverlayMenuItem::new(CHEATSHEET_LABELS);
        let toggle_map_tracker = OverlayMenuItem::new(MAP_TRACKER_LABELS);
        let open_map_runs_folder = MenuItem::new("맵 기록 폴더 열기", true, None);
        let toggle_debug = CheckMenuItem::new("디버그", true, false, None);
        let toggle_log_pause = CheckMenuItem::new("로그 멈춤", true, false, None);
        let separator = PredefinedMenuItem::separator();
        let quit = MenuItem::new("종료", true, None);
        let ids = MenuIds {
            settings: settings.id().clone(),
            open_settings: open_settings.id().clone(),
            calibrate: calibrate.id().clone(),
            toggle_cheatsheet: toggle_cheatsheet.item.id().clone(),
            toggle_map_tracker: toggle_map_tracker.item.id().clone(),
            open_map_runs_folder: open_map_runs_folder.id().clone(),
            toggle_debug: toggle_debug.id().clone(),
            toggle_log_pause: toggle_log_pause.id().clone(),
            quit: quit.id().clone(),
        };
        let menu = Menu::with_items(&[
            &settings,
            &open_settings,
            &calibrate,
            &toggle_cheatsheet.item,
            &toggle_map_tracker.item,
            &open_map_runs_folder,
            &toggle_debug,
            &toggle_log_pause,
            &separator,
            &quit,
        ])
        .context("알림 영역 메뉴 생성 실패")?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Exile-GPUI (대기)")
            .with_menu(Box::new(menu))
            .build()
            .context("알림 영역 아이콘 생성 실패")?;
        Ok(Self {
            icon,
            ids,
            toggle_cheatsheet,
            toggle_map_tracker,
            toggle_debug,
            toggle_log_pause,
        })
    }

    pub fn sync(&self, debug_open: bool, paused: bool) {
        for (item, actual) in [
            (&self.toggle_debug, debug_open),
            (&self.toggle_log_pause, paused),
        ] {
            if let Some(checked) = changed_check(item.is_checked(), actual) {
                item.set_checked(checked);
            }
        }
    }

    pub(crate) fn sync_overlays(
        &mut self,
        cheatsheet: OverlayMenuState,
        tracker: OverlayMenuState,
    ) {
        self.toggle_cheatsheet.sync(cheatsheet);
        self.toggle_map_tracker.sync(tracker);
    }

    pub fn set_connected(&self, connected: bool) {
        let tooltip = if connected {
            "Exile-GPUI (연결됨)"
        } else {
            "Exile-GPUI (대기)"
        };
        self.set_tooltip(tooltip);
    }

    pub fn set_tooltip(&self, tooltip: &str) {
        if let Err(error) = self.icon.set_tooltip(Some(tooltip)) {
            log::warn!("알림 영역 툴팁 갱신 실패: {error}");
        }
    }

    pub fn poll(&self) -> Vec<TrayCommand> {
        // tray-icon 0.25.1 lib.rs:711,732-755: handler가 없으면 unbounded 채널에 쌓인다.
        while TrayIconEvent::receiver().try_recv().is_ok() {}
        let mut commands = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some(command) = self.ids.command(&event.id) {
                commands.push(command);
            }
        }
        commands
    }
}

fn changed_check(shown: bool, actual: bool) -> Option<bool> {
    (shown != actual).then_some(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_labels_preserve_base_names_and_show_the_next_action() {
        for (state, cheatsheet, tracker) in [
            (OverlayMenuState::Idle, "치트시트", "맵핑 트래커"),
            (
                OverlayMenuState::Queued,
                "치트시트 (열기 취소)",
                "맵핑 트래커 (열기 취소)",
            ),
            (
                OverlayMenuState::Open,
                "치트시트 (닫기)",
                "맵핑 트래커 (닫기)",
            ),
        ] {
            assert_eq!(state.label(CHEATSHEET_LABELS), cheatsheet);
            assert_eq!(state.label(MAP_TRACKER_LABELS), tracker);
        }
    }

    #[test]
    fn check_sync_updates_only_mismatches_including_auto_toggled_clicks() {
        assert_eq!(changed_check(false, false), None);
        assert_eq!(changed_check(true, true), None);
        assert_eq!(changed_check(false, true), Some(true));
        assert_eq!(changed_check(true, false), Some(false));
    }

    #[test]
    fn menu_ids_map_to_commands_and_ignore_unrelated_items() {
        let ids = MenuIds {
            settings: MenuId::new("settings-window"),
            open_settings: MenuId::new("settings"),
            calibrate: MenuId::new("calibrate"),
            toggle_cheatsheet: MenuId::new("cheatsheet"),
            toggle_map_tracker: MenuId::new("map-tracker"),
            open_map_runs_folder: MenuId::new("map-runs-folder"),
            toggle_debug: MenuId::new("debug"),
            toggle_log_pause: MenuId::new("log-pause"),
            quit: MenuId::new("quit"),
        };
        for (id, expected) in [
            ("settings-window", Some(TrayCommand::OpenSettings)),
            ("settings", Some(TrayCommand::OpenSettingsFolder)),
            ("slots", None),
            ("calibrate", Some(TrayCommand::Calibrate)),
            ("cheatsheet", Some(TrayCommand::ToggleCheatSheet)),
            ("map-tracker", Some(TrayCommand::ToggleMapTracker)),
            ("map-runs-folder", Some(TrayCommand::OpenMapRunsFolder)),
            ("debug", Some(TrayCommand::ToggleDebug)),
            ("log-pause", Some(TrayCommand::ToggleLogPause)),
            ("quit", Some(TrayCommand::Quit)),
            ("unrelated", None),
        ] {
            assert_eq!(ids.command(&MenuId::new(id)), expected, "{id}");
        }
    }
}
