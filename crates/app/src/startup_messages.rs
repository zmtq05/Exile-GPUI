//! 시작 실패와 상태·설정 파일 오류를 사용자에게 보일 문구로 바꾼다. 앱 실행과 설정 창이 함께 쓴다.

use std::{fmt, path::Path};

use exile_core::{settings::SettingsSaveError, state::Notice};

use crate::session::{NoticeLevel, UiNotice};

/// A redacted startup message suitable for the fatal dialog and log.
#[derive(Debug)]
pub struct PublicStartupError(pub(crate) String);

impl fmt::Display for PublicStartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PublicStartupError {}

pub(crate) fn state_recovery_notice(key: impl Into<String>, notice: &Notice) -> UiNotice {
    // The state store embeds the backup path in this recovery message.
    let prefix = "손상된 상태 파일을 ";
    let suffix = "에 보관하고 기본값으로 시작합니다.";
    let text = if let Some(backup) = notice
        .message
        .strip_prefix(prefix)
        .and_then(|message| message.strip_suffix(suffix))
    {
        let name = Path::new(backup).file_name().and_then(|name| name.to_str());
        match name {
            Some(name) => format!("{prefix}{name}{suffix}"),
            None => "손상된 상태 파일을 보관하고 기본값으로 시작합니다.".to_owned(),
        }
    } else {
        notice.message.clone()
    };
    UiNotice::new(key, text, NoticeLevel::Error)
}

pub(crate) fn settings_parse_error(line: u32, column: u32) -> String {
    format!("설정 파일을 해석하지 못했습니다 (settings.toml:{line}:{column})")
}

pub(crate) fn settings_save_error(error: SettingsSaveError) -> String {
    use SettingsSaveError::*;

    match error {
        Read(error) => format!(
            "settings.toml: 설정 파일을 읽지 못했습니다 ({:?})",
            error.kind()
        ),
        InvalidSettings(d) => settings_parse_error(d.line, d.column),
        Parse(_) | NotATable | MissingSpan => {
            "settings.toml: 설정 파일을 해석하지 못했습니다".into()
        }
        Save(_) => "settings.toml: 설정 파일을 저장하지 못했습니다".into(),
        InvalidMapInfoOverride(_) => {
            "settings.toml: 지도 모드 위험도 설정이 올바르지 않습니다".into()
        }
        InvalidFontSize(_) => "settings.toml: 글자 크기가 허용 범위를 벗어났습니다".into(),
        InvalidOverlayOpacity(_) | InvalidAutoCloseMinutes(_) => error.to_string(),
        InvalidGuideFadeSeconds(_) => {
            "settings.toml: 가이드 표시 시간이 허용 범위를 벗어났습니다".into()
        }
        Mismatch | ConcurrentEdit | NoGameExecutable | Binding(_) => error.to_string(),
    }
}
