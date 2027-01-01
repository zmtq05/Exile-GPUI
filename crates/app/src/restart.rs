use std::{env, io, path::Path, process::Command};

use crate::{startup_messages::PublicStartupError, ui::settings_window::SettingsSection};

pub const RESTART_ENV: &str = "EXILE_GPUI_RESTART";

pub struct RestartRequest {
    pub pid: u32,
    pub created: Option<u64>,
    pub section: Option<SettingsSection>,
}

fn positive_decimal(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&n| n != 0)
}

pub fn parse(value: &str) -> Option<RestartRequest> {
    let (pid, rest) = value.split_once(':')?;
    let pid = u32::try_from(positive_decimal(pid)?).ok()?;
    let (created, token) = match rest.split_once(':') {
        Some((created, token)) => (Some(positive_decimal(created)?), token),
        None => (None, rest),
    };
    Some(RestartRequest {
        pid,
        created,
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

#[cfg(windows)]
fn restart_token(section: &str) -> io::Result<String> {
    let created = exile_platform::process::current_process_creation_time()?;
    Ok(format!("{}:{created}:{section}", std::process::id()))
}

#[cfg(windows)]
fn spawn_exe(exe: &Path, token: &str) -> io::Result<()> {
    Command::new(exe)
        .env(RESTART_ENV, restart_token(token)?)
        .spawn()?;
    Ok(())
}

#[cfg(not(windows))]
fn spawn_exe(_: &Path, _: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_accepts_legacy_and_current_tokens() {
        assert_eq!(
            parse("04294967295:18446744073709551615:").map(|r| (r.pid, r.created, r.section)),
            Some((u32::MAX, Some(u64::MAX), None))
        );
        assert_eq!(
            parse("12:134135612345678901:guide").map(|request| (request.pid, request.section)),
            Some((12, Some(SettingsSection::Guide))),
        );
        assert_eq!(
            parse("12:guide").map(|r| (r.pid, r.created, r.section)),
            Some((12, None, Some(SettingsSection::Guide)))
        );
        assert_eq!(parse("12:").map(|r| r.section), Some(None));
    }

    #[cfg(windows)]
    #[test]
    fn restart_token_identifies_the_running_parent() {
        use exile_platform::process::wait_process_instance_exit;

        let request = parse(&restart_token("guide").unwrap()).unwrap();
        assert_eq!(request.pid, std::process::id());
        assert_eq!(request.section, Some(SettingsSection::Guide));
        assert!(
            !wait_process_instance_exit(
                request.pid,
                request.created.unwrap(),
                std::time::Duration::ZERO
            )
            .unwrap()
        );
    }

    #[test]
    fn parse_accepts_pid_and_token() {
        for (token, section) in [
            ("general", SettingsSection::General),
            ("hotkeys", SettingsSection::Hotkeys),
            ("advanced", SettingsSection::Advanced),
            ("guide", SettingsSection::Guide),
            ("map-info", SettingsSection::MapInfo),
            ("map-tracker", SettingsSection::MapTracker),
            ("map-events", SettingsSection::MapEvents),
            ("cheatsheets", SettingsSection::CheatSheets),
            ("anoints", SettingsSection::Anoints),
            ("rune-ninja", SettingsSection::RuneNinja),
            ("stash-ninja", SettingsSection::StashNinja),
            ("memo", SettingsSection::Memo),
            ("alarm", SettingsSection::Alarm),
            ("chat-macros", SettingsSection::ChatMacros),
            ("search-strings", SettingsSection::SearchStrings),
        ] {
            let request = parse(&format!("12:134135612345678901:{token}")).unwrap();
            assert_eq!(request.pid, 12);
            assert_eq!(request.created, Some(134135612345678901));
            assert_eq!(request.section, Some(section));
        }
    }

    #[test]
    fn widget_restart_waits_for_the_same_pid_without_reopening_settings() {
        let request = parse("12:123:").unwrap();
        assert_eq!(
            (request.pid, request.created, request.section),
            (12, Some(123), None)
        );
    }

    #[test]
    fn parse_rejects_bad_values() {
        for value in [
            "",
            "12",
            "12:unknown",
            "12:123",
            "x:123:general",
            "0:123:general",
            "+12:123:general",
            "4294967296:123:general",
            "12::general",
            "12:0:general",
            "12:+123:general",
            "12:18446744073709551616:general",
            "12:abc:general",
            "12:123:unknown",
            "12:123:screen-checks",
            "12:123:general:guide",
        ] {
            assert!(parse(value).is_none(), "{value:?}");
        }
    }

    #[test]
    fn take_from_env_removes_variable() {
        for (value, expected) in [
            (
                "12:123:map-tracker",
                Some((12, Some(SettingsSection::MapTracker))),
            ),
            ("12:123:", Some((12, None))),
            (
                "12:map-tracker",
                Some((12, Some(SettingsSection::MapTracker))),
            ),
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
