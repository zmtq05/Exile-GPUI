//! 설정 적용 뒤 같은 실행 파일로 다시 시작할 때 넘기는 정보.

use std::{env, io, process::Command};

use crate::ui::settings_window::SettingsSection;

pub const RESTART_ENV: &str = "EXILE_GPUI_RESTART";

pub struct RestartRequest {
    pub pid: u32,
    pub section: SettingsSection,
}

pub fn parse(value: &str) -> Option<RestartRequest> {
    let (pid, token) = value.split_once(':')?;
    Some(RestartRequest {
        pid: pid.parse().ok()?,
        section: SettingsSection::from_token(token)?,
    })
}

pub fn take_from_env() -> Option<RestartRequest> {
    let value = env::var_os(RESTART_ENV)?;
    // SAFETY: 앱은 Windows 전용이므로 환경 변수 변경이 스레드와 경쟁해도 안전하다.
    unsafe { env::remove_var(RESTART_ENV) };
    parse(value.to_str()?)
}

pub fn spawn(section: SettingsSection) -> io::Result<()> {
    // main은 인자가 있으면 CLI로 간다. 환경의 나머지 값은 그대로 물려준다.
    Command::new(env::current_exe()?)
        .env(
            RESTART_ENV,
            format!("{}:{}", std::process::id(), section.token()),
        )
        .spawn()?;
    Ok(())
}
