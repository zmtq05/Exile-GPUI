#![cfg(windows)]

pub mod capture;
pub mod clipboard;
pub mod console;
pub mod diag;
pub mod dpi;
pub mod elevation;
pub mod file_id;
pub mod fonts;
pub mod game;
pub mod hook;
pub mod instance;
pub mod keys;
pub mod log_reader;
pub mod mouse_pos;
pub mod process;
pub mod progress;
pub mod send;
pub mod window;

pub use exile_core::geometry::{PhysicalPoint, PhysicalRect};

/// 최상위 창 핸들(`HWND`)의 값. 스레드 사이로 옮길 수 있게 정수로 둔다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hwnd(pub isize);

/// 우리가 `SendInput`으로 보낸 입력의 `dwExtraInfo` 표시.
pub const INPUT_MARK: usize = 0x45475549;
