use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

use anyhow::Context;
use exile_core::game::Game;
use tray_icon::{
    Icon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

use crate::copy::{action, feature, overlay_toggle, status};
use crate::ui::icons::tray_rgba;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    OpenSettingsFolder,
    Calibrate,
    ToggleCheatSheet,
    ToggleAnoints,
    ToggleNotepad,
    ToggleAlarm,
    ToggleMapTracker,
    OpenMapRunsFolder,
    ToggleDebug,
    ToggleLogPause,
    Restart,
    Quit,
}

const STATUS_ID: &str = "connection-status";
const TOOLTIP_RETRY_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayStatus {
    HookDead,
    RestartFailed,
    Waiting,
    Elevated,
    HookFailed,
    LogUnreadable,
    ExclusiveFullscreen,
    LogPaused,
    Connected,
}

impl TrayStatus {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::HookDead => "단축키 입력이 멈췄습니다. 앱을 재시작하세요",
            Self::RestartFailed => "게임 전환 재시작에 실패했습니다. 앱을 직접 재시작하세요",
            Self::Waiting => "대기 중: 게임 실행 시 자동 감지",
            Self::Elevated => "게임이 관리자 권한입니다. Exile-GPUI도 관리자 권한으로 실행하세요",
            Self::HookFailed => "단축키 입력 감시를 시작하지 못했습니다. 단축키 설정을 확인하세요",
            Self::LogUnreadable => {
                "게임 로그를 읽지 못했습니다. 설정의 로그 파일 경로를 확인하세요"
            }
            Self::ExclusiveFullscreen => {
                "게임이 독점 전체 화면이라 오버레이가 가려질 수 있습니다. 테두리 없는 전체 화면으로 바꾸세요"
            }
            Self::LogPaused => "로그 멈춤 중입니다. 가이드와 맵 기록이 진행되지 않습니다",
            Self::Connected => status::CONNECTED,
        }
    }

    fn label(self, game: Game) -> Cow<'static, str> {
        match self {
            Self::Waiting | Self::Connected => format!("{} {}", game.label(), self.text()).into(),
            _ => self.text().into(),
        }
    }

    fn tooltip(self, game: Game) -> String {
        format!("Exile-GPUI | {}", self.label(game))
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn tray_status(
    attached: bool,
    hook_dead: bool,
    restart_failed: bool,
    elevated: bool,
    hook_ok: bool,
    log_ok: bool,
    exclusive_fullscreen: bool,
    paused: bool,
) -> TrayStatus {
    if hook_dead {
        TrayStatus::HookDead
    } else if restart_failed {
        TrayStatus::RestartFailed
    } else if !attached {
        TrayStatus::Waiting
    } else if elevated {
        TrayStatus::Elevated
    } else if !hook_ok {
        TrayStatus::HookFailed
    } else if !log_ok {
        TrayStatus::LogUnreadable
    } else if exclusive_fullscreen {
        TrayStatus::ExclusiveFullscreen
    } else if paused {
        TrayStatus::LogPaused
    } else {
        TrayStatus::Connected
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayMenuState {
    Idle,
    Queued,
    Open,
}

impl OverlayMenuState {
    fn label(self, feature: &'static str) -> Cow<'static, str> {
        match self {
            Self::Idle => feature.into(),
            Self::Queued => overlay_toggle::cancel_open(feature).into(),
            Self::Open => overlay_toggle::close(feature).into(),
        }
    }
}

struct OverlayMenuItem {
    item: MenuItem,
    feature: &'static str,
    state: OverlayMenuState,
}

impl OverlayMenuItem {
    fn new(feature: &'static str) -> Self {
        let state = OverlayMenuState::Idle;
        Self {
            item: MenuItem::new(state.label(feature), false, None),
            feature,
            state,
        }
    }

    fn sync(&mut self, state: OverlayMenuState) {
        if state != self.state {
            self.item.set_text(state.label(self.feature));
            self.state = state;
        }
    }
}

struct MenuIds {
    settings: MenuId,
    open_settings: MenuId,
    toggle_debug: MenuId,
    calibrate: MenuId,
    toggle_cheatsheet: MenuId,
    toggle_anoints: MenuId,
    toggle_notepad: MenuId,
    toggle_alarm: MenuId,
    toggle_map_tracker: MenuId,
    open_map_runs_folder: MenuId,
    toggle_log_pause: MenuId,
    restart: MenuId,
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
        } else if id == &self.toggle_notepad {
            Some(TrayCommand::ToggleNotepad)
        } else if id == &self.toggle_alarm {
            Some(TrayCommand::ToggleAlarm)
        } else if id == &self.toggle_anoints {
            Some(TrayCommand::ToggleAnoints)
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
        } else if id == &self.restart {
            Some(TrayCommand::Restart)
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
    status_item: MenuItem,
    status: Option<(TrayStatus, Game)>,
    tooltip: TooltipStatus,
    overlays_enabled: [bool; 3],
    calibrate: MenuItem,
    toggle_cheatsheet: OverlayMenuItem,
    toggle_anoints: OverlayMenuItem,
    toggle_notepad: CheckMenuItem,
    toggle_alarm: OverlayMenuItem,
    toggle_map_tracker: OverlayMenuItem,
    toggle_debug: CheckMenuItem,
    toggle_log_pause: CheckMenuItem,
    restart: MenuItem,
}

impl Tray {
    pub fn create() -> anyhow::Result<Tray> {
        let (rgba, _, _) = tray_rgba();
        let icon = Icon::from_rgba(rgba, 32, 32).context("알림 영역 아이콘 변환 실패")?;
        let status_item = MenuItem::with_id(STATUS_ID, TrayStatus::Waiting.text(), false, None);
        let status_separator = PredefinedMenuItem::separator();
        let settings = MenuItem::new(feature::SETTINGS, true, None);
        let open_settings = MenuItem::new(action::OPEN_SETTINGS_FOLDER, true, None);
        let calibrate = MenuItem::new(feature::CALIBRATION, false, None);
        let toggle_cheatsheet = OverlayMenuItem::new(feature::CHEAT_SHEETS);
        let toggle_notepad = CheckMenuItem::new(feature::NOTEPAD, false, false, None);
        let toggle_alarm = OverlayMenuItem::new(feature::ALARM);
        let toggle_anoints = OverlayMenuItem::new(feature::ANOINTS);
        let toggle_map_tracker = OverlayMenuItem::new(feature::MAP_TRACKER);
        let open_map_runs_folder = MenuItem::new(action::OPEN_MAP_RUNS_FOLDER, true, None);
        let toggle_debug = CheckMenuItem::new(feature::DEBUG, true, false, None);
        let toggle_log_pause = CheckMenuItem::new("로그 멈춤", true, false, None);
        let folders_separator = PredefinedMenuItem::separator();
        let overlays_separator = PredefinedMenuItem::separator();
        let tools_separator = PredefinedMenuItem::separator();
        let separator = PredefinedMenuItem::separator();
        let restart = MenuItem::new(action::RESTART, true, None);
        let quit = MenuItem::new(action::QUIT, true, None);
        let ids = MenuIds {
            settings: settings.id().clone(),
            open_settings: open_settings.id().clone(),
            calibrate: calibrate.id().clone(),
            toggle_cheatsheet: toggle_cheatsheet.item.id().clone(),
            toggle_anoints: toggle_anoints.item.id().clone(),
            toggle_notepad: toggle_notepad.id().clone(),
            toggle_alarm: toggle_alarm.item.id().clone(),
            toggle_map_tracker: toggle_map_tracker.item.id().clone(),
            open_map_runs_folder: open_map_runs_folder.id().clone(),
            toggle_debug: toggle_debug.id().clone(),
            toggle_log_pause: toggle_log_pause.id().clone(),
            restart: restart.id().clone(),
            quit: quit.id().clone(),
        };
        let menu = Menu::with_items(&[
            &status_item,
            &status_separator,
            &settings,
            &folders_separator,
            &open_settings,
            &open_map_runs_folder,
            &overlays_separator,
            &toggle_cheatsheet.item,
            &toggle_anoints.item,
            &toggle_notepad,
            &toggle_alarm.item,
            &toggle_map_tracker.item,
            &tools_separator,
            &calibrate,
            &toggle_debug,
            &toggle_log_pause,
            &separator,
            &restart,
            &quit,
        ])
        .context("알림 영역 메뉴 생성 실패")?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(format!("Exile-GPUI | {}", TrayStatus::Waiting.text()))
            .with_menu(Box::new(menu))
            .build()
            .context("알림 영역 아이콘 생성 실패")?;
        Ok(Self {
            icon,
            ids,
            status_item,
            status: None,
            tooltip: TooltipStatus {
                shown: None,
                retry: None,
            },
            overlays_enabled: [false; 3],
            calibrate,
            toggle_cheatsheet,
            toggle_anoints,
            toggle_notepad,
            toggle_alarm,
            toggle_map_tracker,
            toggle_debug,
            toggle_log_pause,
            restart,
        })
    }

    pub(crate) fn set_dev_update_ready(&mut self, ready: bool) {
        self.restart.set_text(if ready {
            action::RESTART_NEW_BUILD
        } else {
            action::RESTART
        });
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

    pub(crate) fn sync_qol(
        &mut self,
        notepad_enabled: bool,
        notepad_visible: bool,
        alarm_enabled: bool,
        alarm: OverlayMenuState,
    ) {
        self.toggle_notepad.set_enabled(notepad_enabled);
        self.toggle_notepad.set_checked(notepad_visible);
        self.toggle_alarm.item.set_enabled(alarm_enabled);
        self.toggle_alarm.sync(alarm);
    }

    pub(crate) fn sync_anoints(&mut self, state: OverlayMenuState, enabled: bool) {
        self.toggle_anoints.sync(state);
        self.toggle_anoints.item.set_enabled(enabled);
    }

    pub(crate) fn sync_overlays(
        &mut self,
        cheatsheet: OverlayMenuState,
        tracker: OverlayMenuState,
        cheatsheet_enabled: bool,
        tracker_enabled: bool,
        calibrate_enabled: bool,
    ) {
        self.toggle_cheatsheet.sync(cheatsheet);
        self.toggle_map_tracker.sync(tracker);
        let enabled = [cheatsheet_enabled, tracker_enabled, calibrate_enabled];
        for (index, item) in [
            &self.toggle_cheatsheet.item,
            &self.toggle_map_tracker.item,
            &self.calibrate,
        ]
        .into_iter()
        .enumerate()
        {
            if self.overlays_enabled[index] != enabled[index] {
                item.set_enabled(enabled[index]);
            }
        }
        self.overlays_enabled = enabled;
    }

    pub(crate) fn set_status(&mut self, status: TrayStatus, game: Game) {
        if self.status != Some((status, game)) {
            self.status = Some((status, game));
            self.status_item.set_text(status.label(game));
        }
        self.tooltip.sync((status, game), Instant::now, |tooltip| {
            if self.icon.set_tooltip(Some(tooltip)).is_err() {
                log::warn!("알림 영역 툴팁 갱신 실패");
                false
            } else {
                true
            }
        });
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

struct TooltipStatus {
    shown: Option<(TrayStatus, Game)>,
    retry: Option<((TrayStatus, Game), Instant)>,
}

impl TooltipStatus {
    fn sync(
        &mut self,
        status: (TrayStatus, Game),
        now: impl Fn() -> Instant,
        set: impl FnOnce(String) -> bool,
    ) {
        if self.shown == Some(status) {
            self.retry = None;
            return;
        }
        if self
            .retry
            .is_some_and(|(failed, deadline)| status == failed && now() < deadline)
        {
            return;
        }
        if set(status.0.tooltip(status.1)) {
            self.shown = Some(status);
            self.retry = None;
        } else {
            self.retry = Some((status, now() + TOOLTIP_RETRY_INTERVAL));
        }
    }
}

fn changed_check(shown: bool, actual: bool) -> Option<bool> {
    (shown != actual).then_some(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS_PRIORITY: [TrayStatus; 9] = [
        TrayStatus::HookDead,
        TrayStatus::RestartFailed,
        TrayStatus::Waiting,
        TrayStatus::Elevated,
        TrayStatus::HookFailed,
        TrayStatus::LogUnreadable,
        TrayStatus::ExclusiveFullscreen,
        TrayStatus::LogPaused,
        TrayStatus::Connected,
    ];

    #[test]
    fn status_uses_the_highest_priority_condition_for_every_combination() {
        for flags in 0_u16..256 {
            let [
                dead,
                restart,
                waiting,
                elevated,
                hook_failed,
                log_failed,
                exclusive,
                paused,
            ] = std::array::from_fn(|index| flags & (1 << index) != 0);
            let expected = STATUS_PRIORITY[(flags | 0b1_0000_0000).trailing_zeros() as usize];
            assert_eq!(
                tray_status(
                    !waiting,
                    dead,
                    restart,
                    elevated,
                    !hook_failed,
                    !log_failed,
                    exclusive,
                    paused
                ),
                expected,
                "{flags:08b}",
            );
        }
    }

    #[test]
    fn every_tooltip_fits_the_windows_utf16_limit() {
        for game in [Game::Poe1, Game::Poe2] {
            for status in STATUS_PRIORITY {
                let tooltip = status.tooltip(game);
                assert!(tooltip.starts_with("Exile-GPUI | "));
                assert!(tooltip.encode_utf16().count() < 128, "{status:?}");
            }
        }
    }

    #[test]
    fn waiting_and_connected_lines_name_the_selected_game() {
        for (status, game, label) in [
            (
                TrayStatus::Waiting,
                Game::Poe1,
                "PoE1 대기 중: 게임 실행 시 자동 감지",
            ),
            (
                TrayStatus::Waiting,
                Game::Poe2,
                "PoE2 대기 중: 게임 실행 시 자동 감지",
            ),
            (TrayStatus::Connected, Game::Poe1, "PoE1 연결됨"),
            (TrayStatus::Connected, Game::Poe2, "PoE2 연결됨"),
        ] {
            assert_eq!(status.label(game), label);
            assert_eq!(status.tooltip(game), format!("Exile-GPUI | {label}"));
        }
        assert_eq!(
            TrayStatus::LogPaused.label(Game::Poe2),
            TrayStatus::LogPaused.text()
        );
    }

    #[test]
    fn first_status_sync_replaces_the_placeholder_tooltip() {
        let mut tooltip = TooltipStatus {
            shown: None,
            retry: None,
        };
        let waiting = (TrayStatus::Waiting, Game::Poe2);
        let mut shown = Vec::new();
        for _ in 0..2 {
            tooltip.sync(waiting, Instant::now, |text| {
                shown.push(text);
                true
            });
        }
        assert_eq!(shown, ["Exile-GPUI | PoE2 대기 중: 게임 실행 시 자동 감지"]);
    }

    #[test]
    fn a_failed_tooltip_update_is_retried_until_it_succeeds() {
        let start = Instant::now();
        let now = std::cell::Cell::new(start);
        let waiting = (TrayStatus::Waiting, Game::Poe1);
        let mut tooltip_status = TooltipStatus {
            shown: Some(waiting),
            retry: None,
        };
        let status = (TrayStatus::Connected, Game::Poe1);
        let expected = TrayStatus::Connected.tooltip(Game::Poe1);
        tooltip_status.sync(
            status,
            || now.get(),
            |tooltip| {
                assert_eq!(tooltip, expected);
                now.set(start + Duration::from_secs(1));
                false
            },
        );
        assert_eq!(tooltip_status.shown, Some(waiting));
        tooltip_status.sync(
            status,
            || start + Duration::from_secs(5),
            |_| panic!("five seconds have not elapsed since the call failed"),
        );
        tooltip_status.sync(
            status,
            || start + Duration::from_secs(6),
            |tooltip| {
                assert_eq!(tooltip, expected);
                true
            },
        );
        assert_eq!(tooltip_status.shown, Some(status));
        tooltip_status.sync(
            status,
            || start + Duration::from_secs(10),
            |_| panic!("tooltip is already current"),
        );
    }

    #[test]
    fn persistent_tooltip_failure_retries_only_after_the_interval_or_a_status_change() {
        let now = Instant::now();
        let mut tooltip = TooltipStatus {
            shown: Some((TrayStatus::Waiting, Game::Poe1)),
            retry: None,
        };
        let mut attempts = Vec::new();
        for (ms, status, succeeds) in [
            (0, TrayStatus::Connected, false),
            (12, TrayStatus::Connected, false),
            (100, TrayStatus::Connected, false),
            (4999, TrayStatus::Connected, false),
            (5000, TrayStatus::Connected, false),
            (5001, TrayStatus::LogPaused, true),
            (5100, TrayStatus::LogPaused, true),
        ] {
            tooltip.sync(
                (status, Game::Poe1),
                || now + Duration::from_millis(ms),
                |text| {
                    assert_eq!(text, status.tooltip(Game::Poe1));
                    attempts.push((ms, status));
                    succeeds
                },
            );
        }
        assert_eq!(
            attempts,
            [
                (0, TrayStatus::Connected),
                (5000, TrayStatus::Connected),
                (5001, TrayStatus::LogPaused),
            ]
        );
        assert_eq!(tooltip.shown, Some((TrayStatus::LogPaused, Game::Poe1)));
    }

    #[test]
    fn overlay_labels_preserve_base_names_and_show_the_next_action() {
        for (state, cheatsheet, tracker, alarm) in [
            (OverlayMenuState::Idle, "치트시트", "맵핑 트래커", "알람"),
            (
                OverlayMenuState::Queued,
                "치트시트 (열기 취소)",
                "맵핑 트래커 (열기 취소)",
                "알람 (열기 취소)",
            ),
            (
                OverlayMenuState::Open,
                "치트시트 (닫기)",
                "맵핑 트래커 (닫기)",
                "알람 (닫기)",
            ),
        ] {
            assert_eq!(state.label(feature::CHEAT_SHEETS), cheatsheet);
            assert_eq!(state.label(feature::MAP_TRACKER), tracker);
            assert_eq!(state.label(feature::ALARM), alarm);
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
            toggle_anoints: MenuId::new("anoints"),
            toggle_notepad: MenuId::new("notepad"),
            toggle_alarm: MenuId::new("alarm"),
            toggle_map_tracker: MenuId::new("map-tracker"),
            open_map_runs_folder: MenuId::new("map-runs-folder"),
            toggle_debug: MenuId::new("debug"),
            toggle_log_pause: MenuId::new("log-pause"),
            restart: MenuId::new("restart"),
            quit: MenuId::new("quit"),
        };
        for (id, expected) in [
            ("settings-window", Some(TrayCommand::OpenSettings)),
            ("settings", Some(TrayCommand::OpenSettingsFolder)),
            ("slots", None),
            ("calibrate", Some(TrayCommand::Calibrate)),
            ("cheatsheet", Some(TrayCommand::ToggleCheatSheet)),
            ("anoints", Some(TrayCommand::ToggleAnoints)),
            ("map-tracker", Some(TrayCommand::ToggleMapTracker)),
            ("map-runs-folder", Some(TrayCommand::OpenMapRunsFolder)),
            ("debug", Some(TrayCommand::ToggleDebug)),
            ("log-pause", Some(TrayCommand::ToggleLogPause)),
            ("restart", Some(TrayCommand::Restart)),
            ("quit", Some(TrayCommand::Quit)),
            (STATUS_ID, None),
            ("unrelated", None),
        ] {
            assert_eq!(ids.command(&MenuId::new(id)), expected, "{id}");
        }
    }
}
