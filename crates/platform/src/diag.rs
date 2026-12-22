use std::mem::size_of;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WindowFromPoint,
};

use crate::{Hwnd, INPUT_MARK, PhysicalPoint, PhysicalRect};

fn to_hwnd(hwnd: Hwnd) -> HWND {
    HWND(hwnd.0 as *mut _)
}

fn from_hwnd(hwnd: HWND) -> Option<Hwnd> {
    (!hwnd.0.is_null()).then_some(Hwnd(hwnd.0 as isize))
}

/// 창의 바깥 사각형(화면 물리 좌표). 실패하면 0 크기.
pub fn window_rect(hwnd: Hwnd) -> PhysicalRect {
    crate::window::outer_rect(hwnd).unwrap_or(PhysicalRect {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    })
}

/// 창의 확장 스타일(`GWL_EXSTYLE`).
pub fn ex_style(hwnd: Hwnd) -> u32 {
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
    unsafe { GetWindowLongPtrW(to_hwnd(hwnd), GWL_EXSTYLE) as u32 }
}

/// 화면 점 아래 최상위 창.
pub fn root_window_at(p: PhysicalPoint) -> Option<Hwnd> {
    // SAFETY: 좌표를 값으로 넘긴다.
    let hit = unsafe { WindowFromPoint(POINT { x: p.x, y: p.y }) };
    if hit.0.is_null() {
        return None;
    }
    // SAFETY: 창이 그새 사라졌으면 null을 돌려주고 `from_hwnd`가 거른다.
    from_hwnd(unsafe { GetAncestor(hit, GA_ROOT) })
}

/// 지금 전경 창.
pub fn foreground_window() -> Option<Hwnd> {
    // SAFETY: 인자가 없고, 전경 창이 없으면 null을 돌려주며 `from_hwnd`가 거른다.
    from_hwnd(unsafe { GetForegroundWindow() })
}

/// 화면 점에서 왼쪽 버튼 누름과 뗌을 `SendInput`으로 보낸다. `dwExtraInfo = INPUT_MARK`.
pub fn click_at(p: PhysicalPoint) {
    // SAFETY: 상수 번호로 시스템 값만 읽는다.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    let normalise = |value: i32, origin: i32, extent: i32| -> i32 {
        let span = i64::from((extent - 1).max(1));
        (i64::from(value - origin) * 65535 / span).clamp(0, 65535) as i32
    };
    let dx = normalise(p.x, left, width);
    let dy = normalise(p.y, top, height);
    let mouse = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                time: 0,
                dwExtraInfo: INPUT_MARK,
            },
        },
    };
    let inputs = [
        mouse(MOUSEEVENTF_MOVE),
        mouse(MOUSEEVENTF_LEFTDOWN),
        mouse(MOUSEEVENTF_LEFTUP),
    ];
    // SAFETY: 초기화한 `INPUT` 배열과 실제 구조체 크기를 넘긴다.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        log::warn!("SendInput sent {sent} of {} events", inputs.len());
    }
}
