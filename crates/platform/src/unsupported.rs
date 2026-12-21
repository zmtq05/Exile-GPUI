//! Windows 밖에서 쓰는 같은 이름의 모듈. 게임·입력·클립보드·창 관리는 하지 않으며
//! 앱 라이브러리가 빌드되어 게임 없이 UI를 렌더링할 수 있게만 한다(`tools/ui-shots.sh`).
//! 값을 돌려줘야 하는 조회는 "없음"을, 동작은 오류나 아무것도 하지 않음을 돌려준다.
//! 훅과 캡처 핸들은 만들 수 없는 타입이라 그 메서드는 호출될 수 없다.

use std::io;

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "Windows에서만 지원합니다")
}

pub mod capture {
    use std::convert::Infallible;

    use exile_core::detect::Image;

    use crate::{Hwnd, PhysicalRect};

    pub const SCREEN_LEVEL: bool = false;

    #[derive(Debug, thiserror::Error)]
    pub enum CaptureError {
        #[error("지원하지 않는 캡처 기능: {0}")]
        Unsupported(&'static str),
    }

    impl CaptureError {
        pub fn is_device_lost(&self) -> bool {
            false
        }
    }

    pub struct Capturer {
        never: Infallible,
    }

    impl Capturer {
        pub fn new() -> Result<Self, CaptureError> {
            Err(CaptureError::Unsupported("Windows 밖의 게임 창 캡처"))
        }

        pub fn capture(
            &mut self,
            _hwnd: Hwnd,
            _region: PhysicalRect,
        ) -> Result<Image, CaptureError> {
            match self.never {}
        }

        pub fn capture_with_timing(
            &mut self,
            _hwnd: Hwnd,
            _region: PhysicalRect,
            _timing: Option<&mut crate::WgcTiming>,
        ) -> Result<Image, CaptureError> {
            match self.never {}
        }
    }

    pub fn hdr_active(_hwnd: Hwnd) -> Result<bool, CaptureError> {
        Err(CaptureError::Unsupported("Windows 밖의 HDR 조회"))
    }
}

pub mod clipboard {
    pub const RECOVERY_DELAYS_MS: [u32; 3] = [50, 100, 150];

    #[derive(Clone, Copy, Debug, thiserror::Error)]
    pub enum ClipboardError {
        #[error("클립보드를 열 수 없습니다")]
        Open,
        #[error("클립보드에 쓸 수 없습니다")]
        Write,
        #[error("클립보드에 쓰지 못해 원래 내용을 되돌렸습니다")]
        RolledBack,
        #[error(
            "클립보드에 쓰지 못해 비웠습니다. 개인정보로 표시된 원래 내용은 보존하지 않아 되돌릴 수 없습니다"
        )]
        Cleared,
        #[error("클립보드에 쓰지 못했고 원래 내용도 되돌리지 못했습니다")]
        MutatedNotRestored,
        #[error("텍스트 게시 후 클립보드 쓰기를 마칠 수 없습니다")]
        PublishedWrite,
        #[error("클립보드를 읽을 수 없습니다")]
        Read,
        #[error("클립보드 내용이 너무 커서 보존할 수 없어 작업하지 않았습니다")]
        TooLarge,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Restore {
        Restored(Option<u32>),
        Skipped,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub struct ClipboardImage {
        pub width: u32,
        pub height: u32,
        pub rgba: Vec<u8>,
    }

    pub fn try_read_text() -> Result<(u32, Option<String>), ClipboardError> {
        Err(ClipboardError::Open)
    }

    pub fn write_text(_text: &str) -> Result<u32, ClipboardError> {
        Err(ClipboardError::Open)
    }

    pub fn try_read_image() -> Result<(u32, Option<ClipboardImage>), ClipboardError> {
        Err(ClipboardError::Open)
    }
}

pub mod dpi {
    use std::io;

    /// GPUI가 창마다 배율을 알려 주므로 할 일이 없다.
    pub fn enable_per_monitor_v2() -> io::Result<()> {
        Ok(())
    }

    pub fn is_per_monitor_v2() -> bool {
        true
    }
}

pub mod file_id {
    use std::fs::File;
    use std::io;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    use exile_core::log::tail::FileIdentity;

    /// Unix의 파일 열기는 다른 프로세스의 쓰기·삭제를 막지 않는다.
    pub fn open_shared(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn identity(file: &File) -> io::Result<FileIdentity> {
        let metadata = file.metadata()?;
        Ok(FileIdentity {
            volume: metadata.dev(),
            index: metadata.ino(),
        })
    }
}

pub mod fonts {
    pub fn family_installed(_name: &str) -> bool {
        false
    }
}

pub mod game {
    use std::io;
    use std::path::{Path, PathBuf};

    use exile_core::game::Game as GameKind;
    use exile_core::paths::install_game;

    use crate::{Hwnd, PhysicalRect};

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Game {
        pub pid: u32,
        pub hwnd: Hwnd,
        pub exe_path: PathBuf,
    }

    impl Game {
        pub fn install_game_guess(&self) -> Option<GameKind> {
            self.exe_path.parent().and_then(install_game)
        }
    }

    pub fn exe_name_matches(path: &Path, names: &[String]) -> bool {
        path.file_name().is_some_and(|file| {
            names
                .iter()
                .any(|name| file.eq_ignore_ascii_case(name.as_str()))
        })
    }

    pub fn find_game(_exe_names: &[String]) -> Option<Game> {
        None
    }

    pub fn client_rect(_hwnd: Hwnd) -> io::Result<PhysicalRect> {
        Err(super::unsupported())
    }

    pub fn dpi_scale(_hwnd: Hwnd) -> f32 {
        1.0
    }

    pub fn foreground_pid() -> Option<u32> {
        None
    }
}

pub mod hook {
    use std::convert::Infallible;
    use std::sync::OnceLock;
    use std::time::Instant;

    use exile_core::input::Mode;

    use crate::PhysicalRect;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StatsSnapshot {
        pub last_event_ms: u32,
        pub overflow: u32,
        pub passthrough: u32,
        pub reinstalls: u32,
        pub last_install_error: Option<u32>,
        pub mouse_hook_installed: bool,
        pub wheel_active: bool,
    }

    /// `GetTickCount`처럼 감싸 도는 밀리초. 시작 직후의 뺄셈이 감싸 돌지 않게 한 시간 앞에서 센다.
    pub fn tick_ms() -> u32 {
        static START: OnceLock<Instant> = OnceLock::new();
        let elapsed = START.get_or_init(Instant::now).elapsed().as_millis();
        (elapsed as u32).wrapping_add(3_600_000)
    }

    pub fn right_button_held(_target_pid: u32) -> Option<bool> {
        None
    }

    /// 저수준 입력 훅은 Windows에만 있다.
    pub struct HookHandle {
        never: Infallible,
    }

    impl HookHandle {
        pub fn set_links_wheel(&self, _watch: Option<crate::ScrollRegion>) {
            match self.never {}
        }

        pub fn set_links_cover(&self, _rect: Option<PhysicalRect>) {
            match self.never {}
        }

        pub fn set_essence_cover(&self, _rect: Option<PhysicalRect>) {
            match self.never {}
        }

        pub fn prepare_item_menu(&self, _id: u64) {
            match self.never {}
        }

        pub fn item_menu_mouse_prepared(&self, _id: u64) -> Option<bool> {
            match self.never {}
        }

        pub fn activate_item_menu(&self, _id: u64, _rect: PhysicalRect) {
            match self.never {}
        }

        pub fn clear_item_menu(&self) {
            match self.never {}
        }

        pub fn watch_gem_cut(&self, _id: Option<u64>) {
            match self.never {}
        }

        pub fn set_mode(&self, _mode: Mode) -> u64 {
            match self.never {}
        }

        pub fn mode(&self) -> Mode {
            match self.never {}
        }

        pub fn mode_ticket(&self) -> u64 {
            match self.never {}
        }

        pub fn enter_tree(&self, _ticket: u64) -> bool {
            match self.never {}
        }
    }
}

pub mod instance {
    use std::path::{Path, PathBuf};

    const UNSUPPORTED: &str = "Windows에서만 열 수 있습니다";

    pub fn documents_dir() -> Option<PathBuf> {
        None
    }

    pub fn open_folder(_path: &Path) -> Result<(), String> {
        Err(UNSUPPORTED.to_owned())
    }

    pub fn reveal_file_or_folder(_file: &Path, _fallback_dir: &Path) -> Result<(), String> {
        Err(UNSUPPORTED.to_owned())
    }

    pub fn open_url(_url: &str) -> Result<(), String> {
        Err(UNSUPPORTED.to_owned())
    }
}

pub mod log_reader {
    use std::io;
    use std::path::PathBuf;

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
}

pub mod mouse_pos {
    use exile_core::geometry::PhysicalPoint;

    pub fn cursor_physical() -> Option<PhysicalPoint> {
        None
    }

    pub fn primary_button_down() -> bool {
        false
    }
}

pub mod send {
    pub fn hold_lcontrol(_pid: u32) -> bool {
        false
    }
    pub fn release_lcontrol() -> bool {
        false
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Step {
        Down(u16),
        Up(u16),
        Wait(u32),
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SendRun {
        Done,
        Stopped,
        Blocked,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ChatRun {
        Untouched,
        Stranded { v_down_sent: bool },
        Sent,
    }

    pub fn paste_steps(_paste_delay_ms: u32) -> [Step; 13] {
        [Step::Wait(0); 13]
    }

    pub fn chat_steps(_paste_delay_ms: u32) -> [Step; 11] {
        [Step::Wait(0); 11]
    }

    pub fn copy_steps() -> [Step; 5] {
        [Step::Wait(0); 5]
    }

    pub fn escape_held() -> bool {
        false
    }
    pub fn alt_held() -> bool {
        false
    }
}

/// GPUI 창을 그대로 두고 네이티브 창 조작은 하지 않는다.
pub mod window {
    use std::io;

    use crate::{Hwnd, PhysicalRect};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WindowMode {
        Passive,
        Interactive,
    }

    pub fn adopt(_hwnd: Hwnd, _mode: WindowMode) -> io::Result<()> {
        Ok(())
    }

    pub fn set_mode(_hwnd: Hwnd, _mode: WindowMode) -> io::Result<()> {
        Ok(())
    }

    pub fn place(_hwnd: Hwnd, _rect: PhysicalRect) {}

    pub fn has_deferred() -> bool {
        false
    }

    pub fn flush_deferred() {}

    pub fn place_now(_hwnd: Hwnd, _rect: PhysicalRect) -> io::Result<()> {
        Ok(())
    }

    pub fn forget(_hwnd: Hwnd) {}

    pub fn outer_rect(_hwnd: Hwnd) -> Option<PhysicalRect> {
        None
    }

    pub fn try_show(_hwnd: Hwnd) -> io::Result<()> {
        Ok(())
    }

    pub fn hide(_hwnd: Hwnd) {}

    pub fn exclude_from_capture(_hwnd: Hwnd, _on: bool) -> io::Result<()> {
        Ok(())
    }

    pub fn settings_work_area(_near: Option<Hwnd>) -> io::Result<(PhysicalRect, f32)> {
        Err(super::unsupported())
    }

    pub fn settings_frame(_hwnd: Hwnd, _outer: PhysicalRect) -> io::Result<(u32, u32)> {
        Err(super::unsupported())
    }
}
