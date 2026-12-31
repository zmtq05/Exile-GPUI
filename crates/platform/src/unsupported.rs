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
    pub use crate::types::{
        ClipboardError, ClipboardImage, RECOVERY_DELAYS_MS, Restore, matches_sequence,
    };

    pub struct FineTimer {
        _private: (),
    }

    impl FineTimer {
        pub fn begin() -> Self {
            Self { _private: () }
        }
    }

    pub struct Saved {
        pub private: bool,
    }

    impl Saved {
        pub fn private() -> Self {
            Self { private: true }
        }

        pub fn capture() -> Result<Self, ClipboardError> {
            Err(ClipboardError::Open)
        }

        pub fn capture_with_sequence() -> Result<(Self, u32), ClipboardError> {
            Err(ClipboardError::Open)
        }

        pub fn capture_between() -> Result<(Self, [u32; 2]), ClipboardError> {
            Err(ClipboardError::Open)
        }
    }

    pub fn read_text() -> Option<String> {
        None
    }

    pub fn read_text_with_sequence(
        _expected_sequence: u32,
        _accept: impl FnOnce(Option<u32>) -> bool,
    ) -> Option<(u32, Option<String>)> {
        None
    }

    pub fn set_private_text_if_sequence(
        _saved: &Saved,
        _text: &str,
        _saved_seq: u32,
    ) -> Result<Option<u32>, ClipboardError> {
        Err(ClipboardError::Open)
    }

    pub fn restore_if_sequence(_saved: &Saved, _seq: u32) -> Result<Restore, ClipboardError> {
        Err(ClipboardError::Open)
    }

    pub fn restore_if_unchanged(
        _saved: &Saved,
        _ours: &str,
        _seq: u32,
    ) -> Result<Restore, ClipboardError> {
        Err(ClipboardError::Open)
    }

    pub fn sequence() -> u32 {
        0
    }

    pub fn try_read_text() -> Result<(u32, Option<String>), ClipboardError> {
        Err(ClipboardError::Open)
    }

    pub fn write_text(_text: &str) -> Result<u32, ClipboardError> {
        Err(ClipboardError::Open)
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ClipboardWriteOutcome {
        Skipped,
        Written(Option<u32>),
    }

    pub fn write_text_if_sequence(
        _text: &str,
        _expected_seq: u32,
    ) -> Result<ClipboardWriteOutcome, ClipboardError> {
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

    pub fn move_noreplace(_from: &Path, _to: &Path) -> io::Result<()> {
        Err(super::unsupported())
    }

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

    pub fn family_names(_name: &str) -> Vec<String> {
        Vec::new()
    }
}

pub mod game {
    use std::io;

    pub use crate::types::{Game, exe_name_matches};
    use crate::{Hwnd, PhysicalRect};

    pub fn is_process_running(_exe_names: &[String]) -> bool {
        false
    }

    pub fn is_alive(_game: &Game) -> bool {
        false
    }

    pub fn foreground_exclusive_fullscreen() -> bool {
        false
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

    pub use crate::types::StatsSnapshot;

    /// `GetTickCount`처럼 감싸 도는 밀리초. 시작 직후의 뺄셈이 감싸 돌지 않게 한 시간 앞에서 센다.
    pub fn tick_ms() -> u32 {
        static START: OnceLock<Instant> = OnceLock::new();
        let elapsed = START.get_or_init(Instant::now).elapsed().as_millis();
        (elapsed as u32).wrapping_add(3_600_000)
    }

    /// 저수준 입력 훅은 Windows에만 있다.
    pub struct HookHandle {
        never: Infallible,
    }

    impl HookHandle {
        pub fn shared_stats(&self) -> std::sync::Arc<crate::hook::HookStats> {
            match self.never {}
        }

        pub fn set_scene(&self, _scene: std::sync::Arc<exile_core::input::scene::Scene>) {
            match self.never {}
        }

        pub fn prepare_item_menu(&self, _id: u64) {
            match self.never {}
        }

        pub fn item_menu_mouse_prepared(&self, _id: u64) -> Option<bool> {
            match self.never {}
        }

        pub fn activate_item_menu(&self, _id: u64, _rect: impl Into<Option<PhysicalRect>>) {
            match self.never {}
        }

        pub fn update_item_menu_rect(&self, _id: u64, _rect: PhysicalRect) {
            match self.never {}
        }

        pub fn deactivate_item_menu(&self, _owner: u64) {
            match self.never {}
        }
        pub fn clear_escape_menu(&self, _owner: u64) {
            match self.never {}
        }

        pub fn clear_item_menu(&self, _owner: u64) {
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

        pub fn enter_wheel(&self, _ticket: u64) -> Option<u64> {
            match self.never {}
        }
    }
}

pub mod instance {
    use std::convert::Infallible;
    use std::io;
    use std::path::{Path, PathBuf};

    pub struct InstanceGuard(Infallible);
    pub struct WakeReceiver(Infallible);

    impl WakeReceiver {
        pub fn try_take(&self) -> bool {
            match self.0 {}
        }
    }

    pub fn single_instance(_name: &str) -> io::Result<Option<InstanceGuard>> {
        Err(super::unsupported())
    }

    pub fn create_wake_receiver(_name: &str) -> io::Result<WakeReceiver> {
        Err(super::unsupported())
    }

    pub fn signal_wake(_name: &str) -> bool {
        false
    }

    pub fn message_box(_text: &str) {}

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
    use std::convert::Infallible;
    use std::path::PathBuf;
    use std::time::SystemTime;

    use exile_core::log::{LogEvent, LogTime};

    pub use crate::types::LogStatus;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum LogMessage {
        Event(LogEvent),
        LastLine(LogTime),
        StartPatch(Option<String>),
        InitialArea(exile_core::ids::AreaId),
        Oversized(u32),
        Status(LogStatus),
    }

    pub struct LogReader;
    pub struct LogReaderHandle(Infallible);

    impl LogReader {
        pub fn spawn_for_game(
            _path: PathBuf,
            _game_started: Option<SystemTime>,
            _game_pid: u32,
            _tx: async_channel::Sender<LogMessage>,
        ) -> std::io::Result<LogReaderHandle> {
            Err(super::unsupported())
        }

        pub fn spawn(
            _path: PathBuf,
            _game_started: Option<SystemTime>,
            _tx: async_channel::Sender<LogMessage>,
        ) -> std::io::Result<LogReaderHandle> {
            Err(super::unsupported())
        }
    }

    impl LogReaderHandle {
        pub fn set_paused(&self, _on: bool) {
            match self.0 {}
        }

        pub fn request_stop(&self) {
            match self.0 {}
        }

        pub fn join(self) -> std::thread::Result<()> {
            match self.0 {}
        }
    }
}

pub mod mouse_pos {
    use exile_core::geometry::PhysicalPoint;

    pub fn cursor_physical() -> Option<PhysicalPoint> {
        None
    }

    pub fn message_time() -> u32 {
        0
    }

    pub fn primary_button_down() -> bool {
        false
    }
}

pub mod send {
    use std::sync::atomic::AtomicBool;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TapOutcome {
        NotSent { blocked: bool },
        Complete,
        ReleaseUnconfirmed { blocked: bool },
    }

    pub fn right_click_at(_pid: u32, _point: crate::PhysicalPoint) -> TapOutcome {
        TapOutcome::NotSent { blocked: false }
    }

    pub fn retry_right_release(_blocked: bool) -> bool {
        false
    }

    pub fn wait_modifiers_released(_timeout_ms: u32) -> bool {
        false
    }

    pub fn run(_steps: &[Step], _cancel: &AtomicBool, _still_ok: impl FnMut() -> bool) -> SendRun {
        SendRun::Stopped
    }

    pub fn run_paste(
        _steps: &[Step],
        _cancel: &AtomicBool,
        _still_ok: impl FnMut() -> bool,
    ) -> (bool, SendRun) {
        (false, SendRun::Stopped)
    }

    pub fn run_copy(
        _steps: &[Step],
        _cancel: &AtomicBool,
        _still_ok: impl FnMut() -> bool,
    ) -> bool {
        false
    }

    pub fn run_chat(
        _text: &str,
        _delay: u32,
        _cancel: &AtomicBool,
        _still_ok: impl FnMut() -> bool,
    ) -> (ChatRun, SendRun) {
        (ChatRun::Untouched, SendRun::Stopped)
    }

    pub fn hold_lcontrol(_pid: u32) -> bool {
        false
    }
    pub fn release_lcontrol() -> bool {
        false
    }

    pub use crate::types::{ChatRun, SendRun, Step};

    pub fn paste_steps(_paste_delay_ms: u32) -> [Step; 13] {
        [Step::Wait(0); 13]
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

    pub use crate::types::WindowMode;

    pub fn adopt(
        _hwnd: Hwnd,
        _mode: WindowMode,
        _kind: Option<exile_core::input::scene::SurfaceKind>,
    ) -> io::Result<()> {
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

    pub fn surface(_hwnd: Hwnd) -> Option<exile_core::input::scene::Surface> {
        None
    }

    pub fn try_show(_hwnd: Hwnd) -> io::Result<()> {
        Ok(())
    }

    pub fn try_show_at(_hwnd: Hwnd, _raised: Option<u64>) -> io::Result<()> {
        Ok(())
    }

    pub fn hide(_hwnd: Hwnd) {}
    pub fn count_open(_kind: exile_core::input::scene::SurfaceKind) {}
    pub fn take_counts() -> exile_core::state::safety::SafetyCounts {
        Default::default()
    }
    pub fn hide_settings_window(_hwnd: Hwnd) {}

    pub fn show_settings_window(_hwnd: Hwnd) -> io::Result<()> {
        Ok(())
    }

    pub fn show_settings_window_inactive(_hwnd: Hwnd) {}

    pub fn activate_game_after_settings(_hwnd: Hwnd, _expected_pid: u32) -> bool {
        false
    }

    pub fn flash_until_foreground(_hwnd: Hwnd) {}

    pub fn monitor_rect(_near: Hwnd) -> io::Result<PhysicalRect> {
        Err(super::unsupported())
    }

    pub fn monitor_layout(_near: Hwnd) -> io::Result<(usize, PhysicalRect)> {
        Err(super::unsupported())
    }

    pub fn exclude_from_capture(_hwnd: Hwnd, _on: bool) -> io::Result<()> {
        Ok(())
    }

    pub fn settings_work_area(_near: Option<Hwnd>) -> io::Result<(PhysicalRect, f32)> {
        Err(super::unsupported())
    }

    pub fn work_area_for_rect(_rect: PhysicalRect) -> io::Result<PhysicalRect> {
        Err(super::unsupported())
    }

    pub fn settings_frame(_hwnd: Hwnd, _outer: PhysicalRect) -> io::Result<(u32, u32)> {
        Err(super::unsupported())
    }
}
