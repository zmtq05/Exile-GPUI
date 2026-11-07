//! 점검 도구(`overlay_check`) 전용 도우미. 앱 본체는 쓰지 않는다.

use std::mem::size_of;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowRect, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    WindowFromPoint,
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
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(to_hwnd(hwnd), &mut rect) }.is_err() {
        return PhysicalRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }
    PhysicalRect {
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    }
}

/// 창의 확장 스타일(`GWL_EXSTYLE`).
pub fn ex_style(hwnd: Hwnd) -> u32 {
    unsafe { GetWindowLongPtrW(to_hwnd(hwnd), GWL_EXSTYLE) as u32 }
}

/// 화면 점 아래 최상위 창.
pub fn root_window_at(p: PhysicalPoint) -> Option<Hwnd> {
    let hit = unsafe { WindowFromPoint(POINT { x: p.x, y: p.y }) };
    if hit.0.is_null() {
        return None;
    }
    from_hwnd(unsafe { GetAncestor(hit, GA_ROOT) })
}

/// 지금 전경 창.
pub fn foreground_window() -> Option<Hwnd> {
    from_hwnd(unsafe { GetForegroundWindow() })
}

/// 화면 점에서 왼쪽 버튼 누름과 뗌을 `SendInput`으로 보낸다. `dwExtraInfo = INPUT_MARK`.
pub fn click_at(p: PhysicalPoint) {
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
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        log::warn!("SendInput sent {sent} of {} events", inputs.len());
    }
}
