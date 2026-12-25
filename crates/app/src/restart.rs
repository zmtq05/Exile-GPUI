use std::{env, io, path::Path, process::Command};

use crate::{startup_messages::PublicStartupError, ui::settings_window::SettingsSection};

pub const RESTART_ENV: &str = "EXILE_GPUI_RESTART";

pub struct RestartRequest {
    pub pid: u32,
    pub section: Option<SettingsSection>,
}

pub fn parse(value: &str) -> Option<RestartRequest> {
    let (pid, token) = value.split_once(':')?;
    Some(RestartRequest {
        pid: pid.parse().ok()?,
        section: if token.is_empty() {
            None
        } else {
            Some(SettingsSection::from_token(token)?)
        },
    })
}

pub fn take_from_env() -> Option<RestartRequest> {
    let value = env::var_os(RESTART_ENV)?;
    // SAFETY: 앱은 Windows 전용이므로 환경 변수 변경이 스레드와 경쟁해도 안전하다.
    unsafe { env::remove_var(RESTART_ENV) };
    parse(value.to_str()?)
}

/// A previous process that is still running after the wait counts as already running; a wait that
/// could not run is a startup failure rather than a duplicate launch.
pub fn may_check_single_instance<E>(
    wait: Option<&Result<bool, E>>,
) -> Result<bool, PublicStartupError> {
    match wait {
        None => Ok(true),
        Some(Ok(exited)) => Ok(*exited),
        Some(Err(_)) => Err(PublicStartupError(
            "이전 앱 종료를 확인하지 못했습니다".into(),
        )),
    }
}

pub fn spawn(section: SettingsSection) -> io::Result<()> {
    spawn_with_token(section.token())
}

pub fn spawn_without_settings() -> io::Result<()> {
    spawn_with_token("")
}

/// 방금 교체한 `exe`를 대신 띄운다. 지금 프로세스가 끝나야 새 앱이 시작한다.
pub fn spawn_updated(exe: &Path, section: Option<SettingsSection>) -> io::Result<()> {
    spawn_exe(exe, section.map_or("", SettingsSection::token))
}

fn spawn_with_token(token: &str) -> io::Result<()> {
    spawn_exe(&env::current_exe()?, token)
}

fn spawn_exe(exe: &Path, token: &str) -> io::Result<()> {
    Command::new(exe)
        .env(RESTART_ENV, format!("{}:{token}", std::process::id()))
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_pid_and_token() {
        for (encoded, section) in [
            ("12:general", SettingsSection::General),
            ("12:hotkeys", SettingsSection::Hotkeys),
            ("12:advanced", SettingsSection::Advanced),
            ("12:guide", SettingsSection::Guide),
            ("12:map-info", SettingsSection::MapInfo),
            ("12:map-tracker", SettingsSection::MapTracker),
            ("12:map-events", SettingsSection::MapEvents),
            ("12:cheatsheets", SettingsSection::CheatSheets),
            ("12:anoints", SettingsSection::Anoints),
            ("12:rune-ninja", SettingsSection::RuneNinja),
            ("12:stash-ninja", SettingsSection::StashNinja),
            ("12:memo", SettingsSection::Memo),
            ("12:alarm", SettingsSection::Alarm),
            ("12:chat-macros", SettingsSection::ChatMacros),
            ("12:search-strings", SettingsSection::SearchStrings),
        ] {
            let request = parse(encoded).unwrap();
            assert_eq!(request.pid, 12);
            assert_eq!(request.section, Some(section));
        }
    }

    #[test]
    fn widget_restart_waits_for_the_same_pid_without_reopening_settings() {
        let request = parse("12:").unwrap();
        assert_eq!((request.pid, request.section), (12, None));
    }

    #[test]
    fn parse_rejects_bad_values() {
        for value in [
            "",
            "12",
            "x:general",
            "12:unknown",
            "12:screen-checks",
            "12:general:guide",
        ] {
            assert!(parse(value).is_none(), "{value:?}");
        }
    }

    #[test]
    fn take_from_env_removes_variable() {
        for (value, expected) in [
            (
                "12:map-tracker",
                Some((12, Some(SettingsSection::MapTracker))),
            ),
            ("12:", Some((12, None))),
            ("invalid", None),
        ] {
            // SAFETY: Windows에서는 환경 변수 변경이 다른 스레드와 경쟁해도 안전하다.
            unsafe { std::env::set_var(RESTART_ENV, value) };
            assert_eq!(
                take_from_env().map(|request| (request.pid, request.section)),
                expected
            );
            assert!(std::env::var_os(RESTART_ENV).is_none());
        }
    }

    #[test]
    fn startup_checks_single_instance_only_after_exit_or_without_restart() {
        for (wait, checks) in [
            (None, Some(true)),
            (Some(Ok(true)), Some(true)),
            (Some(Ok(false)), Some(false)),
            (Some(Err("OpenProcess failed")), None),
        ] {
            let result = may_check_single_instance(wait.as_ref());
            assert_eq!(result.as_ref().ok().copied(), checks, "{wait:?}");
            if let Err(error) = result {
                assert_eq!(error.to_string(), "이전 앱 종료를 확인하지 못했습니다");
            }
        }
    }
}
