use std::io;
use std::path::{Path, PathBuf};

use exile_core::game::Game as GameKind;
use exile_core::ids::AreaId;
use exile_core::log::{LogEvent, LogTime};
use exile_core::paths::install_game;

use crate::Hwnd;

/// Extra attempts after the initial clipboard lock attempt fails.
pub const RECOVERY_DELAYS_MS: [u32; 3] = [50, 100, 150];

pub fn matches_sequence(current: u32, expected: u32) -> bool {
    expected != 0 && current == expected
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub enum ClipboardError {
    #[error("클립보드를 열 수 없습니다")]
    Open,
    /// 클립보드에 쓰지 못했다. 우리 텍스트 쓰기에서는 비우기 전에 실패했다는 뜻이며 클립보드는 그대로다.
    #[error("클립보드에 쓸 수 없습니다")]
    Write,
    /// 비운 뒤 게시에 실패해 같은 열기 구간에서 저장한 공개 형식을 다시 게시했다.
    #[error("클립보드에 쓰지 못해 원래 내용을 되돌렸습니다")]
    RolledBack,
    /// 비운 뒤 게시에 실패했고 개인정보 원문은 저장하지 않았으므로 클립보드를 비운 채로 두었다.
    #[error(
        "클립보드에 쓰지 못해 비웠습니다. 개인정보로 표시된 원래 내용은 보존하지 않아 되돌릴 수 없습니다"
    )]
    Cleared,
    /// 비운 뒤 게시와 되돌리기가 모두 실패했다. 원래 내용이 사라졌을 수 있다.
    #[error("클립보드에 쓰지 못했고 원래 내용도 되돌리지 못했습니다")]
    MutatedNotRestored,
    #[error("클립보드에 텍스트를 복사했지만 작업을 마치지 못했습니다")]
    PublishedWrite,
    #[error("클립보드를 읽을 수 없습니다")]
    Read,
    #[error("클립보드 내용이 너무 커서 보존할 수 없어 작업하지 않았습니다")]
    TooLarge,
}

impl ClipboardError {
    /// 게시 후 재확인에 실패했다. 게시 번호가 없으므로 송신과 복원을 건너뛴다.
    pub fn text_was_published(&self) -> bool {
        matches!(self, Self::PublishedWrite)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardWriteOutcome {
    Skipped,
    Written(Option<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restore {
    Restored(Option<u32>),
    Skipped,
}

impl Restore {
    pub fn is_restored(self) -> bool {
        matches!(self, Self::Restored(_))
    }

    pub fn sequence(self) -> Option<u32> {
        match self {
            Self::Restored(seq) => seq,
            Self::Skipped => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClipboardImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 찾은 게임: 프로세스, 그 프로세스의 주 창, 실행 파일 경로.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub pid: u32,
    pub hwnd: Hwnd,
    pub exe_path: PathBuf,
}

impl Game {
    /// 실행 파일의 부모 폴더 이름으로 판정한다. 실행 파일 이름은 두 게임이 같다.
    pub fn install_game_guess(&self) -> Option<GameKind> {
        self.exe_path.parent().and_then(install_game)
    }
}

/// `path`의 파일 이름이 `names` 중 하나와 ASCII 대소문자 무시로 같은지. 폴더 이름은 보지 않는다.
pub fn exe_name_matches(path: &Path, names: &[String]) -> bool {
    path.file_name().is_some_and(|file| {
        names
            .iter()
            .any(|name| file.eq_ignore_ascii_case(name.as_str()))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub last_event_ms: u32,
    pub overflow: u32,
    pub passthrough: u32,
    pub reinstalls: u32,
    /// 마지막 설치 실패의 `GetLastError`. 실패한 적이 없으면 `None`.
    pub last_install_error: Option<u32>,
    pub mouse_hook_installed: bool,
    pub wheel_active: bool,
}

/// `Event`에 캐릭터명이 들어갈 수 있으므로 Debug 출력을 로그에 남기지 않는다.
/// `LastLine`은 읽은 줄 가운데 마지막으로 유효한 게임 시각만 담고 줄 원문은 담지 않는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogMessage {
    Event(LogEvent),
    LastLine(LogTime),
    StartPatch(Option<String>),
    InitialArea(AreaId),
    Oversized(u32),
    Status(LogStatus),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStatus {
    Healthy,
    Unreadable {
        path: PathBuf,
        kind: io::ErrorKind,
        reason: String,
    },
    Stale {
        path: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down(u16),
    Up(u16),
    Wait(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapOutcome {
    NotSent { blocked: bool },
    Complete,
    ReleaseUnconfirmed { blocked: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendRun {
    Done,
    Stopped,
    Blocked,
}

/// 채팅 명령이 어디까지 송신됐는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRun {
    /// 첫 Enter를 보내지 않았다. 채팅 입력란은 그대로다.
    Untouched,
    /// 첫 Enter는 보냈지만 마지막 Enter는 보내지 못했다.
    Stranded,
    /// 마지막 Enter 누름까지 보냈다.
    Sent,
}

/// 오버레이가 마우스를 받는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMode {
    /// 클릭이 창을 통과해 게임으로 간다(`WS_EX_LAYERED | WS_EX_TRANSPARENT`).
    Passive,
    /// 창이 마우스를 받는다. 그래도 활성화하지는 않는다.
    Interactive,
}
