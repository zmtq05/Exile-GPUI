//! 같은 실행 파일로 다시 시작할 때 넘기는 이전 프로세스와 선택 설정 항목.

use std::{env, io, process::Command};

use crate::ui::settings_window::SettingsSection;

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

/// 다시 시작이면 이전 프로세스가 끝났음을 확인해야 단일 실행을 검사한다.
pub fn may_check_single_instance<E>(wait: Option<&Result<bool, E>>) -> bool {
    matches!(wait, None | Some(Ok(true)))
}

pub fn spawn(section: SettingsSection) -> io::Result<()> {
    spawn_with_token(section.token())
}

pub fn spawn_without_settings() -> io::Result<()> {
    spawn_with_token("")
}

fn spawn_with_token(token: &str) -> io::Result<()> {
    // main은 인자가 있으면 CLI로 간다. 환경의 나머지 값은 그대로 물려준다.
    Command::new(env::current_exe()?)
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
            ("12:client", SettingsSection::Client),
            ("12:hotkeys", SettingsSection::Hotkeys),
            ("12:screen-checks", SettingsSection::ScreenChecks),
            ("12:guide", SettingsSection::Guide),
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
        for value in ["", "12", "x:general", "12:unknown", "12:general:guide"] {
            assert!(parse(value).is_none(), "{value:?}");
        }
    }

    #[test]
    fn take_from_env_removes_variable() {
        for (value, expected) in [
            ("12:hotkeys", Some((12, Some(SettingsSection::Hotkeys)))),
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
        for (wait, starts) in [
            (None, true),
            (Some(Ok(true)), true),
            (Some(Ok(false)), false),
            (Some(Err("OpenProcess failed")), false),
        ] {
            // 단일 실행 뮤텍스가 비어 있어도 실패한 대기 뒤에는 잡지 않는다.
            let available_singleton = || Some(());
            let instance = may_check_single_instance(wait.as_ref())
                .then(available_singleton)
                .flatten();
            assert_eq!(instance.is_some(), starts, "{wait:?}");
        }
    }
}
