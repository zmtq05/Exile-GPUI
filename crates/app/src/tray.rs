//! 알림 영역 메뉴. 명령의 실행은 호출자가 맡는다.
//!
//! `OpenSettings`는 일반 설정 창을 연다. `OpenSettingsFolder`는 `AppDirs::home`을
//! `exile_platform::instance::open_folder`로 여는 명령이다. 나머지 명령도 앱의 상태 변경이나
//! 종료 요청으로 처리한다.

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
    ToggleDebug,
    ToggleLogPause,
    Quit,
}

struct MenuIds {
    settings: MenuId,
    open_settings: MenuId,
    toggle_debug: MenuId,
    calibrate: MenuId,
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

/// 아이콘과 메뉴를 소유한다. 이 값이 해제되면 알림 영역 아이콘도 제거된다.
pub struct Tray {
    icon: tray_icon::TrayIcon,
    ids: MenuIds,
    toggle_debug: CheckMenuItem,
    toggle_log_pause: CheckMenuItem,
}

impl Tray {
    /// Windows 메시지 루프를 실행하는 앱 메인 스레드에서 만들고 유지한다.
    pub fn create() -> anyhow::Result<Tray> {
        let (rgba, _, _) = tray_rgba();
        let icon = Icon::from_rgba(rgba, 32, 32).context("알림 영역 아이콘 변환 실패")?;
        let settings = MenuItem::new("설정", true, None);
        let open_settings = MenuItem::new("설정 폴더", true, None);
        let calibrate = MenuItem::new("화면 보정", true, None);
        let toggle_debug = CheckMenuItem::new("디버그", true, false, None);
        let toggle_log_pause = CheckMenuItem::new("로그 멈춤", true, false, None);
        let separator = PredefinedMenuItem::separator();
        let quit = MenuItem::new("종료", true, None);
        let ids = MenuIds {
            settings: settings.id().clone(),
            open_settings: open_settings.id().clone(),
            calibrate: calibrate.id().clone(),
            toggle_debug: toggle_debug.id().clone(),
            toggle_log_pause: toggle_log_pause.id().clone(),
            quit: quit.id().clone(),
        };
        let menu = Menu::with_items(&[
            &settings,
            &open_settings,
            &calibrate,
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
            toggle_debug,
            toggle_log_pause,
        })
    }

    /// 메뉴 클릭이 체크를 먼저 뒤집으므로 이전 앱 상태가 아닌 현재 체크와 비교한다.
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

    /// 대기 없이 쌓인 메뉴 명령을 받은 순서대로 반환한다.
    ///
    /// 앱에서 전역 `MenuEvent` 수신기를 소비하는 곳은 여기 하나로 둔다.
    /// `MenuEvent::set_event_handler`를 설정하면 이 수신기로 이벤트가 오지 않는다.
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
    fn check_sync_updates_only_mismatches_including_auto_toggled_clicks() {
        assert_eq!(changed_check(false, false), None);
        assert_eq!(changed_check(true, true), None);
        // A hotkey can change app state without touching the menu.
        assert_eq!(changed_check(false, true), Some(true));
        // An ignored click can change the menu without touching app state.
        assert_eq!(changed_check(true, false), Some(false));
    }

    #[test]
    fn menu_ids_map_to_commands_and_ignore_unrelated_items() {
        let ids = MenuIds {
            settings: MenuId::new("settings-window"),
            open_settings: MenuId::new("settings"),
            calibrate: MenuId::new("calibrate"),
            toggle_debug: MenuId::new("debug"),
            toggle_log_pause: MenuId::new("log-pause"),
            quit: MenuId::new("quit"),
        };
        for (id, expected) in [
            ("settings-window", Some(TrayCommand::OpenSettings)),
            ("settings", Some(TrayCommand::OpenSettingsFolder)),
            ("slots", None),
            ("calibrate", Some(TrayCommand::Calibrate)),
            ("debug", Some(TrayCommand::ToggleDebug)),
            ("log-pause", Some(TrayCommand::ToggleLogPause)),
            ("quit", Some(TrayCommand::Quit)),
            ("unrelated", None),
        ] {
            assert_eq!(ids.command(&MenuId::new(id)), expected, "{id}");
        }
    }
}
