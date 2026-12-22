//! Per-Monitor V2 프로세스의 물리 픽셀 커서 좌표 조회.

use exile_core::geometry::PhysicalPoint;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

/// 좌표 조회 실패 시 None을 돌려준다. DPI 논리 좌표 변환은 하지 않는다.
pub fn cursor_physical() -> Option<PhysicalPoint> {
    let mut point = POINT::default();
    // SAFETY: 쓰기 가능한 POINT가 호출 동안 유효하다.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(PhysicalPoint {
        x: point.x,
        y: point.y,
    })
}

/// GetAsyncKeyState reports physical buttons, even when their roles are swapped.
pub fn primary_button_down() -> bool {
    use windows::Win32::UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON},
    };
    // SAFETY: 상수 번호를 값으로 넘겨 시스템 상태만 읽는다.
    unsafe {
        let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(i32::from(primary.0)) < 0
    }
}
