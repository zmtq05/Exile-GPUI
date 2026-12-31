use std::fmt;

use exile_core::{
    settings::SettingsSaveError,
    state::{Notice, StoreError},
};

use crate::{
    copy::notice,
    session::{NoticeAction, NoticeLevel, UiNotice},
};

/// A redacted startup message suitable for the fatal dialog and log.
#[derive(Debug)]
pub struct PublicStartupError(pub(crate) String);

impl fmt::Display for PublicStartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PublicStartupError {}

/// 로그에 남길 오류 설명. 파일 오류의 원문에는 사용자 폴더 경로가 들어갈 수 있어 종류와 번호만 남긴다.
pub(crate) trait LogDetail {
    fn log_detail(&self) -> String;
}

impl<T: LogDetail + ?Sized> LogDetail for &T {
    fn log_detail(&self) -> String {
        (**self).log_detail()
    }
}

impl LogDetail for std::io::Error {
    fn log_detail(&self) -> String {
        match self.raw_os_error() {
            Some(code) => format!("{:?}, OS {code}", self.kind()),
            None => format!("{:?}", self.kind()),
        }
    }
}

impl LogDetail for anyhow::Error {
    fn log_detail(&self) -> String {
        self.chain()
            .find_map(|cause| cause.downcast_ref::<std::io::Error>())
            .map_or_else(|| format!("{self:#}"), LogDetail::log_detail)
    }
}

impl LogDetail for image::ImageError {
    fn log_detail(&self) -> String {
        match self {
            Self::IoError(error) => error.log_detail(),
            Self::Decoding(_)
            | Self::Encoding(_)
            | Self::Parameter(_)
            | Self::Limits(_)
            | Self::Unsupported(_) => self.to_string(),
        }
    }
}

impl LogDetail for StoreError {
    fn log_detail(&self) -> String {
        match self {
            Self::Io(_) => "상태 파일 입출력 실패".into(),
            Self::NotWritable(_) => "읽기 전용 상태 파일".into(),
            Self::SlotOutOfRange(_) | Self::Json(_) => self.to_string(),
        }
    }
}

/// 이미 글로 바뀐 오류. 경로가 들어가지 않는 것을 확인한 글에만 쓴다.
pub(crate) struct NoPath(pub(crate) String);

impl LogDetail for NoPath {
    fn log_detail(&self) -> String {
        self.0.clone()
    }
}

/// 알림에 쓸 문구를 돌려주고 오류는 로그에만 남긴다.
pub(crate) fn report_error(message: &'static str, error: impl LogDetail) -> &'static str {
    log::warn!("{message} ({})", error.log_detail());
    message
}

pub(crate) fn search_read_error(error: std::io::Error) -> String {
    let message = report_error("정규식을 읽지 못했습니다", &error);
    let advice = if error.kind() == std::io::ErrorKind::InvalidData {
        "UTF-8로 저장하세요"
    } else {
        "파일과 접근 권한을 확인하세요"
    };
    format!("{message} ({}). {advice}", io_reason(error.kind()))
}

pub(crate) fn state_recovery_notice(key: impl Into<String>, notice: &Notice) -> UiNotice {
    UiNotice::new(key, notice.message.clone(), NoticeLevel::Error)
}

/// Names an I/O failure in words a player can act on, instead of the `ErrorKind` debug name.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "표준 라이브러리 enum이라 변형이 계속 늘어난다"
)]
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

pub(crate) fn backup_recovery_error(file: &str, kind: std::io::ErrorKind) -> String {
    let reason = if kind == std::io::ErrorKind::InvalidData {
        "일반 파일이 아님"
    } else {
        io_reason(kind)
    };
    format!("{file}.saving-backup에서 복원하지 못했습니다 ({reason})")
}

pub(crate) fn settings_read_error(kind: std::io::ErrorKind) -> String {
    format!("settings.toml을 읽지 못했습니다 ({})", io_reason(kind))
}

pub(crate) fn settings_save_error(error: SettingsSaveError) -> String {
    use SettingsSaveError::*;

    match error {
        Backup(error) => backup_recovery_error("settings.toml", error.kind()),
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
        ListChanged(conflict) => notice::list_changed(conflict.key.label(conflict.file.game)),
        Mismatch | ConcurrentEdit | NoGameExecutable | Binding(..) | ChatGroupTables | InvalidChatGroup(_) => {
            error.to_string()
        }
    }
}

/// Where the broken guide files came from, which decides how the player can fix them.
pub(crate) struct GuideErrorSource {
    /// `[paths] guide_dir` is set, so only that folder is read.
    pub custom_dir: bool,
    /// A broken file is the player's own copy in the user guide folder, so it can be reset.
    pub user_copy: bool,
    /// A broken file is the data pack's built-in guide.
    pub pack: bool,
    pub blocked: bool,
}

pub(crate) const GUIDE_STARTUP_NOTICE: &str = "guide-startup";

/// The guide is off for this run because its files have errors. Fixing the files turns it back on.
pub(crate) fn guide_startup_notice(diagnostics: &str, source: GuideErrorSource) -> UiNotice {
    let mut advice = Vec::new();
    let can_reset = !source.custom_dir && source.user_copy;
    if source.blocked {
        advice
            .push("가이드 파일의 읽기 권한과 다른 프로그램의 사용 여부를 확인하고 다시 실행하세요");
    }
    if source.custom_dir {
        advice.push(
            "지정한 폴더의 파일을 고쳐 저장하면 가이드가 다시 켜집니다. 폴더는 설정 > 고급 설정 > 사용자 가이드 폴더에서 확인하세요",
        );
    } else {
        if source.user_copy {
            advice.push("사본을 고쳐 저장하거나 기본 가이드로 되돌리면 다시 켜집니다. 되돌릴 때 지금 사본은 backup 폴더에 남깁니다");
        }
        if source.pack {
            advice.push(
                "데이터 팩의 기본 가이드에 오류가 있습니다. 데이터 팩을 정상 팩으로 교체하세요",
            );
        }
    }
    let mut notice = UiNotice::new(
        GUIDE_STARTUP_NOTICE,
        "가이드 파일 오류로 가이드를 끄고 시작했습니다",
        NoticeLevel::Error,
    )
    .with_detail(format!("{diagnostics}\n{}", advice.join("\n")));
    notice.actions = if can_reset {
        vec![
            NoticeAction::ResetBrokenGuide,
            NoticeAction::DismissGuideError,
        ]
    } else if source.custom_dir {
        vec![
            NoticeAction::OpenAdvancedSettings,
            NoticeAction::DismissGuideError,
        ]
    } else {
        vec![NoticeAction::DismissGuideError]
    };
    notice
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn log_details_of_file_errors_have_no_path() {
        let io = || std::io::Error::new(ErrorKind::PermissionDenied, r"C:\Users\private\a.png");
        let details = [
            io().log_detail(),
            anyhow::Error::from(io()).context("열기").log_detail(),
            image::ImageError::IoError(io()).log_detail(),
        ];
        assert_eq!(details, ["PermissionDenied"; 3]);
        assert_eq!(
            std::io::Error::from_raw_os_error(5).log_detail(),
            "PermissionDenied, OS 5"
        );
        for error in [
            StoreError::Io(io().to_string()),
            StoreError::NotWritable(r"C:\Users\private\app.json".into()),
        ] {
            assert!(!error.log_detail().contains("private"), "{error:?}");
        }
    }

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
    fn guide_startup_notice_keeps_the_app_running_and_offers_reset_only_for_copies() {
        let diagnostics = "act-2.toml:7: 가이드 TOML 문법이 올바르지 않습니다";
        let notice = |custom_dir, user_copy, pack| {
            guide_startup_notice(
                diagnostics,
                GuideErrorSource {
                    custom_dir,
                    user_copy,
                    pack,
                    blocked: false,
                },
            )
        };
        let copy = notice(false, true, false);
        let pack = notice(false, false, true);
        let custom = notice(true, true, false);
        for notice in [&copy, &pack, &custom] {
            assert_eq!(notice.key, GUIDE_STARTUP_NOTICE);
            assert_eq!(notice.text, "가이드 파일 오류로 가이드를 끄고 시작했습니다");
            assert!(notice.detail.as_deref().unwrap().starts_with(diagnostics));
            assert_eq!(
                notice.actions.last(),
                Some(&NoticeAction::DismissGuideError)
            );
        }
        assert_eq!(
            copy.actions,
            vec![
                NoticeAction::ResetBrokenGuide,
                NoticeAction::DismissGuideError
            ]
        );
        assert!(copy.detail.as_deref().unwrap().contains("backup"));
        assert!(!pack.actions.contains(&NoticeAction::ResetBrokenGuide));
        assert!(pack.detail.as_deref().unwrap().contains("정상 팩으로 교체"));
        assert_eq!(
            custom.actions,
            [
                NoticeAction::OpenAdvancedSettings,
                NoticeAction::DismissGuideError
            ]
        );
        assert!(
            custom
                .detail
                .as_deref()
                .unwrap()
                .contains("설정 > 고급 설정 > 사용자 가이드 폴더")
        );
        let both = notice(false, true, true);
        let detail = both.detail.as_deref().unwrap();
        assert!(detail.contains("backup") && detail.contains("정상 팩으로 교체"));
        assert!(both.actions.contains(&NoticeAction::ResetBrokenGuide));
    }
}
