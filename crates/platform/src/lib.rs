//! Win32 호출을 모은 계층. Windows 밖에서는 `unsupported`의 같은 이름 모듈이 대신 들어가
//! 앱 라이브러리가 빌드되게 한다(UI 스크린샷 같은 게임 없는 렌더링 전용).

#![cfg_attr(
    not(test),
    warn(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::exit,
    )
)]

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod console;
#[cfg(windows)]
pub mod diag;
#[cfg(windows)]
pub mod dpi;
#[cfg(windows)]
pub mod elevation;
#[cfg(windows)]
pub mod file_id;
#[cfg(windows)]
pub mod fonts;
#[cfg(windows)]
pub mod game;
pub mod hook;
pub mod ocr;
mod types;
#[cfg(windows)]
mod winrt;

#[cfg(windows)]
pub mod instance;
pub mod keys;
#[cfg(windows)]
pub mod log_reader;
#[cfg(windows)]
pub mod mouse_pos;
#[cfg(windows)]
pub mod process;
#[cfg(windows)]
pub mod send;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod window;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::{
    capture, clipboard, dpi, file_id, fonts, game, instance, log_reader, mouse_pos, send, window,
};

pub use exile_core::geometry::{PhysicalPoint, PhysicalRect};

#[derive(Default)]
pub struct WgcTiming {
    pub frame_select: Option<std::time::Duration>,
    pub read_region: Option<std::time::Duration>,
}

/// 최상위 창 핸들(`HWND`)의 값. 스레드 사이로 옮길 수 있게 정수로 둔다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hwnd(pub isize);

#[cfg(windows)]
fn to_hwnd(hwnd: Hwnd) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(hwnd.0 as *mut _)
}

#[cfg(windows)]
impl Hwnd {
    fn from_native(hwnd: windows::Win32::Foundation::HWND) -> Self {
        Self(hwnd.0 as isize)
    }
}

#[cfg(all(test, windows))]
#[test]
fn window_handles_keep_all_bits_in_both_directions() {
    for value in [0, 1, isize::MIN, isize::MAX, -1] {
        assert_eq!(Hwnd::from_native(to_hwnd(Hwnd(value))), Hwnd(value));
    }
}

/// 우리가 `SendInput`으로 보낸 입력의 `dwExtraInfo` 표시.
pub const INPUT_MARK: usize = 0x45475549;

#[cfg(windows)]
fn ffi_callback<T: Default>(callback: impl FnOnce() -> T) -> T {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    match catch_unwind(AssertUnwindSafe(callback)) {
        Ok(value) => value,
        Err(payload) => {
            // panic_any로 전달된 값의 소멸자도 패닉을 일으킬 수 있다.
            if let Err(nested) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(nested);
            }
            T::default()
        }
    }
}
