use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

use anyhow::Context;
use exile_core::game::Game;
use exile_platform::log_reader::LogStatus;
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
    LogStale,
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
            Self::HookFailed => {
                "단축키 입력 감시를 시작하지 못했습니다. 설정 > 모든 단축키를 확인하세요"
            }
            Self::LogUnreadable => {
                "게임 로그를 읽지 못했습니다. 설정 > 고급 설정 > 로그 파일을 확인하세요"
            }
            Self::LogStale => crate::ui::map_tracker::LOG_STALE,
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
            Self::HookDead
            | Self::RestartFailed
            | Self::Elevated
            | Self::HookFailed
            | Self::LogUnreadable
            | Self::LogStale
            | Self::ExclusiveFullscreen
            | Self::LogPaused => self.text().into(),
        }
    }

    fn tooltip(self, game: Game) -> String {
        format!("Exile-GPUI | {}", self.label(game))
    }
}

/// 트레이 상태 한 줄을 고르는 데 쓰는 사실들.
#[derive(Clone, Copy, Default)]
pub(crate) struct TrayFacts {
    pub attached: bool,
    pub hook_dead: bool,
    pub restart_failed: bool,
    pub elevated: bool,
    pub hook_ok: bool,
    pub exclusive_fullscreen: bool,
    pub paused: bool,
}

impl TrayFacts {
    /// 함께 일어난 문제 가운데 가장 먼저 알릴 것을 고른다.
    pub(crate) fn status(self, log: &LogStatus) -> TrayStatus {
        if self.hook_dead {
            TrayStatus::HookDead
        } else if self.restart_failed {
            TrayStatus::RestartFailed
        } else if !self.attached {
            TrayStatus::Waiting
        } else if self.elevated {
            TrayStatus::Elevated
        } else if !self.hook_ok {
            TrayStatus::HookFailed
        } else if matches!(log, LogStatus::Unreadable { .. }) {
            TrayStatus::LogUnreadable
        } else if matches!(log, LogStatus::Stale { .. }) {
            TrayStatus::LogStale
        } else if self.exclusive_fullscreen {
            TrayStatus::ExclusiveFullscreen
        } else if self.paused {
            TrayStatus::LogPaused
        } else {
            TrayStatus::Connected
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OverlayMenuState {
    #[default]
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TrayState {
    pub cheatsheet: (OverlayMenuState, bool),
    pub tracker: (OverlayMenuState, bool),
    pub anoints: (OverlayMenuState, bool),
    pub alarm: (OverlayMenuState, bool),
    pub calibrate: bool,
    pub notepad: bool,
}

struct MenuIds([(MenuId, TrayCommand); 13]);

impl MenuIds {
    fn command(&self, id: &MenuId) -> Option<TrayCommand> {
        self.0
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, command)| *command)
    }
}

pub struct Tray {
    icon: tray_icon::TrayIcon,
    ids: MenuIds,
    status_item: MenuItem,
    status: Option<(TrayStatus, Game)>,
    tooltip: TooltipStatus,
    state: TrayState,
    calibrate: MenuItem,
    toggle_cheatsheet: MenuItem,
    toggle_anoints: MenuItem,
    anoints_name: &'static str,
    toggle_notepad: CheckMenuItem,
    toggle_alarm: MenuItem,
    toggle_map_tracker: MenuItem,
    toggle_debug: CheckMenuItem,
    toggle_log_pause: CheckMenuItem,
}

impl Tray {
    pub fn create(game: Game) -> anyhow::Result<Tray> {
        let (rgba, _, _) = tray_rgba();
        let icon = Icon::from_rgba(rgba, 32, 32).context("알림 영역 아이콘 변환 실패")?;
        let status_item = MenuItem::with_id(STATUS_ID, TrayStatus::Waiting.text(), false, None);
        let status_separator = PredefinedMenuItem::separator();
        let settings = MenuItem::new(feature::SETTINGS, true, None);
        let open_settings = MenuItem::new(action::OPEN_SETTINGS_FOLDER, true, None);
        let calibrate = MenuItem::new(feature::CALIBRATION, false, None);
        let toggle_cheatsheet = MenuItem::new(feature::CHEAT_SHEETS, false, None);
        let toggle_notepad = CheckMenuItem::new(feature::STICKY_NOTE, false, false, None);
        let toggle_alarm = MenuItem::new(feature::ALARM, false, None);
        let anoints_name = feature::anoints(game);
        let toggle_anoints = MenuItem::new(anoints_name, false, None);
        let toggle_map_tracker = MenuItem::new(feature::MAP_TRACKER, false, None);
        let open_map_runs_folder = MenuItem::new(action::OPEN_MAP_RUNS_FOLDER, true, None);
        let toggle_debug = CheckMenuItem::new(feature::DEBUG, true, false, None);
        let toggle_log_pause = CheckMenuItem::new("로그 멈춤", true, false, None);
        let folders_separator = PredefinedMenuItem::separator();
        let overlays_separator = PredefinedMenuItem::separator();
        let tools_separator = PredefinedMenuItem::separator();
        let separator = PredefinedMenuItem::separator();
        let restart = MenuItem::new(action::RESTART, true, None);
        let quit = MenuItem::new(action::QUIT, true, None);
        let ids = MenuIds([
            (settings.id().clone(), TrayCommand::OpenSettings),
            (open_settings.id().clone(), TrayCommand::OpenSettingsFolder),
            (calibrate.id().clone(), TrayCommand::Calibrate),
            (
                toggle_cheatsheet.id().clone(),
                TrayCommand::ToggleCheatSheet,
            ),
            (toggle_anoints.id().clone(), TrayCommand::ToggleAnoints),
            (toggle_notepad.id().clone(), TrayCommand::ToggleNotepad),
            (toggle_alarm.id().clone(), TrayCommand::ToggleAlarm),
            (
                toggle_map_tracker.id().clone(),
                TrayCommand::ToggleMapTracker,
            ),
            (
                open_map_runs_folder.id().clone(),
                TrayCommand::OpenMapRunsFolder,
            ),
            (toggle_debug.id().clone(), TrayCommand::ToggleDebug),
            (toggle_log_pause.id().clone(), TrayCommand::ToggleLogPause),
            (restart.id().clone(), TrayCommand::Restart),
            (quit.id().clone(), TrayCommand::Quit),
        ]);
        let menu = Menu::with_items(&[
            &status_item,
            &status_separator,
            &settings,
            &folders_separator,
            &open_settings,
            &open_map_runs_folder,
            &overlays_separator,
            &toggle_cheatsheet,
            &toggle_anoints,
            &toggle_notepad,
            &toggle_alarm,
            &toggle_map_tracker,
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
            state: TrayState::default(),
            calibrate,
            toggle_cheatsheet,
            anoints_name,
            toggle_anoints,
            toggle_notepad,
            toggle_alarm,
            toggle_map_tracker,
            toggle_debug,
            toggle_log_pause,
        })
    }

    pub(crate) fn sync(&mut self, state: TrayState, debug: bool, paused: bool, visible: bool) {
        let old = self.state;
        for (item, feature, previous, next) in [
            (
                &self.toggle_cheatsheet,
                feature::CHEAT_SHEETS,
                old.cheatsheet,
                state.cheatsheet,
            ),
            (
                &self.toggle_map_tracker,
                feature::MAP_TRACKER,
                old.tracker,
                state.tracker,
            ),
            (
                &self.toggle_anoints,
                self.anoints_name,
                old.anoints,
                state.anoints,
            ),
            (&self.toggle_alarm, feature::ALARM, old.alarm, state.alarm),
        ] {
            if previous.0 != next.0 {
                item.set_text(next.0.label(feature));
            }
            if previous.1 != next.1 {
                item.set_enabled(next.1);
            }
        }
        if old.calibrate != state.calibrate {
            self.calibrate.set_enabled(state.calibrate);
        }
        if old.notepad != state.notepad {
            self.toggle_notepad.set_enabled(state.notepad);
        }
        self.state = state;
        // 클릭으로 바뀐 네이티브 체크는 설정이 그대로여도 복구한다.
        for (item, actual) in [
            (&self.toggle_debug, debug),
            (&self.toggle_log_pause, paused),
            (&self.toggle_notepad, state.notepad && visible),
        ] {
            if let Some(checked) = changed_check(item.is_checked(), actual) {
                item.set_checked(checked);
            }
        }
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
                TrayFacts {
                    attached: !waiting,
                    hook_dead: dead,
                    restart_failed: restart,
                    elevated,
                    hook_ok: !hook_failed,
                    exclusive_fullscreen: exclusive,
                    paused,
                }
                .status(&if log_failed {
                    LogStatus::Unreadable {
                        path: Default::default(),
                        kind: std::io::ErrorKind::PermissionDenied,
                        reason: String::new(),
                    }
                } else {
                    LogStatus::Healthy
                }),
                expected,
                "{flags:08b}",
            );
        }
    }

    #[test]
    fn stale_log_has_a_distinct_tray_message() {
        let facts = TrayFacts {
            attached: true,
            hook_ok: true,
            ..Default::default()
        };
        let status = facts.status(&LogStatus::Stale {
            path: Default::default(),
        });
        assert_eq!(status, TrayStatus::LogStale);
        assert!(status.text().contains("갱신"));
    }

    #[test]
    fn every_tooltip_fits_the_windows_utf16_limit() {
        for game in [Game::Poe1, Game::Poe2] {
            for status in STATUS_PRIORITY.into_iter().chain([TrayStatus::LogStale]) {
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
            (OverlayMenuState::Idle, "치트시트", "맵 기록", "알람"),
            (
                OverlayMenuState::Queued,
                "치트시트 (열기 취소)",
                "맵 기록 (열기 취소)",
                "알람 (열기 취소)",
            ),
            (
                OverlayMenuState::Open,
                "치트시트 (닫기)",
                "맵 기록 (닫기)",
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
        let ids = MenuIds([
            (MenuId::new("settings-window"), TrayCommand::OpenSettings),
            (MenuId::new("settings"), TrayCommand::OpenSettingsFolder),
            (MenuId::new("calibrate"), TrayCommand::Calibrate),
            (MenuId::new("cheatsheet"), TrayCommand::ToggleCheatSheet),
            (MenuId::new("anoints"), TrayCommand::ToggleAnoints),
            (MenuId::new("notepad"), TrayCommand::ToggleNotepad),
            (MenuId::new("alarm"), TrayCommand::ToggleAlarm),
            (MenuId::new("map-tracker"), TrayCommand::ToggleMapTracker),
            (
                MenuId::new("map-runs-folder"),
                TrayCommand::OpenMapRunsFolder,
            ),
            (MenuId::new("debug"), TrayCommand::ToggleDebug),
            (MenuId::new("log-pause"), TrayCommand::ToggleLogPause),
            (MenuId::new("restart"), TrayCommand::Restart),
            (MenuId::new("quit"), TrayCommand::Quit),
        ]);
        for (id, expected) in [
            ("settings-window", Some(TrayCommand::OpenSettings)),
            ("settings", Some(TrayCommand::OpenSettingsFolder)),
            ("slots", None),
            ("notepad", Some(TrayCommand::ToggleNotepad)),
            ("alarm", Some(TrayCommand::ToggleAlarm)),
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
