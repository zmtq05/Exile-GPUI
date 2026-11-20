//! 알림 영역 메뉴. 명령의 실행은 호출자가 맡는다.
//!
//! `OpenSettings`는 일반 설정 창을 연다. `OpenSettingsFolder`는 `AppDirs::home`을
//! `exile_platform::instance::open_folder`로 여는 명령이다. 나머지 명령도 앱의 상태 변경이나
//! 종료 요청으로 처리한다.

use anyhow::Context;
use tray_icon::{
    Icon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

use crate::ui::icons::tray_rgba;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    OpenSettingsFolder,
    OpenSlots,
    Calibrate,
    ToggleDebug,
    ToggleLogPause,
    Quit,
}

struct MenuIds {
    settings: MenuId,
    open_settings: MenuId,
    open_slots: MenuId,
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
        } else if id == &self.open_slots {
            Some(TrayCommand::OpenSlots)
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
    _icon: tray_icon::TrayIcon,
    ids: MenuIds,
}

impl Tray {
    /// Windows 메시지 루프를 실행하는 앱 메인 스레드에서 만들고 유지한다.
    pub fn create() -> anyhow::Result<Tray> {
        let (rgba, _, _) = tray_rgba();
        let icon = Icon::from_rgba(rgba, 32, 32).context("알림 영역 아이콘 변환 실패")?;
        let settings = MenuItem::new("설정", true, None);
        let open_settings = MenuItem::new("설정 폴더 열기", true, None);
        let open_slots = MenuItem::new("슬롯", true, None);
        let calibrate = MenuItem::new("화면 보정", true, None);
        let toggle_debug = MenuItem::new("디버그 패널 켜기/끄기", true, None);
        let toggle_log_pause = MenuItem::new("로그 읽기 멈춤/계속", true, None);
        let separator = PredefinedMenuItem::separator();
        let quit = MenuItem::new("종료", true, None);
        let ids = MenuIds {
            settings: settings.id().clone(),
            open_settings: open_settings.id().clone(),
            open_slots: open_slots.id().clone(),
            calibrate: calibrate.id().clone(),
            toggle_debug: toggle_debug.id().clone(),
            toggle_log_pause: toggle_log_pause.id().clone(),
            quit: quit.id().clone(),
        };
        let menu = Menu::with_items(&[
            &settings,
            &open_settings,
            &open_slots,
            &calibrate,
            &toggle_debug,
            &toggle_log_pause,
            &separator,
            &quit,
        ])
        .context("알림 영역 메뉴 생성 실패")?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Exile-GPUI")
            .with_menu(Box::new(menu))
            .build()
            .context("알림 영역 아이콘 생성 실패")?;
        Ok(Self { _icon: icon, ids })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_to_commands_and_ignore_unrelated_items() {
        let ids = MenuIds {
            settings: MenuId::new("settings-window"),
            open_settings: MenuId::new("settings"),
            open_slots: MenuId::new("slots"),
            calibrate: MenuId::new("calibrate"),
            toggle_debug: MenuId::new("debug"),
            toggle_log_pause: MenuId::new("log-pause"),
            quit: MenuId::new("quit"),
        };
        for (id, expected) in [
            ("settings-window", Some(TrayCommand::OpenSettings)),
            ("settings", Some(TrayCommand::OpenSettingsFolder)),
            ("slots", Some(TrayCommand::OpenSlots)),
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
