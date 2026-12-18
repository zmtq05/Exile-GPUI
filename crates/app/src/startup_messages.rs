use std::fmt;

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
    UiNotice::new(key, notice.message.clone(), NoticeLevel::Error)
}

/// Names an I/O failure in words a player can act on, instead of the `ErrorKind` debug name.
pub(crate) fn io_reason(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind::*;

    match kind {
        NotFound => "파일 없음",
        PermissionDenied => "접근 거부",
        InvalidData => "UTF-8 텍스트가 아님",
        InvalidFilename => "잘못된 경로",
        NotADirectory => "폴더가 아님",
        _ => "입출력 오류",
    }
}

pub(crate) fn settings_parse_error(line: u32, column: u32) -> String {
    format!("settings.toml {line}행 {column}열의 값이나 문법이 올바르지 않습니다")
}

pub(crate) fn settings_read_error(kind: std::io::ErrorKind) -> String {
    format!("settings.toml을 읽지 못했습니다 ({})", io_reason(kind))
}

pub(crate) fn settings_save_error(error: SettingsSaveError) -> String {
    use SettingsSaveError::*;

    match error {
        Read(error) => settings_read_error(error.kind()),
        InvalidSettings(d) => settings_parse_error(d.line, d.column),
        Parse(_) | NotATable | MissingSpan => {
            "settings.toml의 문법이 올바르지 않습니다. 파일을 고친 뒤 다시 저장하세요".into()
        }
        Save(_) => {
            "settings.toml을 저장하지 못했습니다. 파일이 읽기 전용이거나 다른 프로그램이 쓰는 중인지 확인하세요"
                .into()
        }
        InvalidFontSize(_) => "settings.toml: 글자 크기가 허용 범위를 벗어났습니다".into(),
        InvalidOverlayOpacity(_) | InvalidAutoCloseMinutes(_) => error.to_string(),
        InvalidGuideFadeSeconds(_) => {
            "settings.toml: 가이드 표시 시간이 허용 범위를 벗어났습니다".into()
        }
        Mismatch | ConcurrentEdit | NoGameExecutable | Binding(_) => error.to_string(),
    }
}

/// Where the broken guide files came from, which decides how the player can fix them.
pub(crate) struct GuideErrorSource {
    /// `[paths] guide_dir` is set, so only that folder is read.
    pub custom_dir: bool,
    /// A broken file is the player's own copy in the user guide folder.
    pub user_copy: bool,
    /// A broken file is the data pack's built-in guide.
    pub pack: bool,
}

/// The app cannot start with the guide turned on while its files have errors.
pub(crate) fn guide_startup_error(
    diagnostics: &str,
    source: GuideErrorSource,
) -> PublicStartupError {
    let mut advice = Vec::new();
    if source.custom_dir {
        advice.push("settings.toml의 [paths] guide_dir에 지정한 폴더에서 가이드 파일을 고치거나 이 설정을 비운 뒤 다시 실행하세요");
    } else {
        if source.user_copy {
            advice.push("가이드 사본을 고친 뒤 다시 실행하세요. 기본 가이드로 되돌리려면 exile-gpui.exe guide reset <막 번호>를 실행하세요");
        }
        if source.pack {
            advice.push(
                "데이터 팩에 든 기본 가이드에 오류가 있습니다. 데이터 팩을 정상 팩으로 교체하세요",
            );
        }
    }
    PublicStartupError(format!(
        "가이드 파일에 오류가 있어 시작하지 못했습니다\n{diagnostics}\n{}",
        advice.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn io_failures_are_named_in_korean() {
        assert_eq!(
            settings_read_error(ErrorKind::NotFound),
            "settings.toml을 읽지 못했습니다 (파일 없음)"
        );
        assert_eq!(io_reason(ErrorKind::PermissionDenied), "접근 거부");
        assert_eq!(io_reason(ErrorKind::InvalidData), "UTF-8 텍스트가 아님");
        assert_eq!(io_reason(ErrorKind::Other), "입출력 오류");
    }

    #[test]
    fn guide_startup_error_names_the_broken_line_and_the_fix_for_its_source() {
        let diagnostics = "act-2.toml:7: 가이드 TOML 문법이 올바르지 않습니다";
        let text = |custom_dir, user_copy, pack| {
            guide_startup_error(
                diagnostics,
                GuideErrorSource {
                    custom_dir,
                    user_copy,
                    pack,
                },
            )
            .to_string()
        };
        let copy = text(false, true, false);
        let pack = text(false, false, true);
        let custom = text(true, false, false);
        for text in [&copy, &pack, &custom] {
            assert!(text.starts_with("가이드 파일에 오류가 있어 시작하지 못했습니다\n"));
            assert!(text.contains(diagnostics));
        }
        assert!(copy.contains("guide reset"));
        assert!(!copy.contains("정상 팩으로 교체"));
        assert!(pack.contains("정상 팩으로 교체"));
        assert!(!pack.contains("guide reset"));
        assert!(custom.contains("[paths] guide_dir"));
        assert!(!custom.contains("guide reset"));
        let both = text(false, true, true);
        assert!(both.contains("guide reset") && both.contains("정상 팩으로 교체"));
    }
}
