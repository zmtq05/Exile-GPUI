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
