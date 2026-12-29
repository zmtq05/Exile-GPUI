use std::mem::size_of;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetSystemMetrics, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WindowFromPoint,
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
    crate::window::style(to_hwnd(hwnd), GWL_EXSTYLE).unwrap_or(0)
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
    click_on(p, (left, top, width, height), |inputs| {
        // SAFETY: 초기화한 INPUT 배열과 실제 구조체 크기를 넘긴다.
        unsafe { SendInput(inputs, size_of::<INPUT>() as i32) }
    });
}

fn click_on(
    p: PhysicalPoint,
    (left, top, width, height): (i32, i32, i32, i32),
    mut send: impl FnMut(&[INPUT]) -> u32,
) {
    let normalise = |value: i32, origin: i32, extent: i32| {
        let offset = i64::from(value) - i64::from(origin);
        let extent = i64::from(extent);
        (0..extent)
            .contains(&offset)
            .then(|| (offset * 65535 / (extent - 1).max(1)) as i32)
    };
    let (Some(dx), Some(dy)) = (normalise(p.x, left, width), normalise(p.y, top, height)) else {
        return;
    };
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
    let sent = send(&inputs);
    if sent == 2 {
        for _ in 0..=crate::send::RELEASE_RETRIES {
            if send(&inputs[2..]) == 1 {
                return;
            }
        }
    }
    if sent as usize != inputs.len() {
        log::warn!("SendInput sent {sent} of {} events", inputs.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_button_release_is_retried() {
        let point = PhysicalPoint { x: -1, y: 0 };
        for accepted in 0..=3 {
            let mut calls = Vec::new();
            click_on(point, (-10, 0, 10, 1), |inputs| {
                let last = inputs.last().unwrap();
                assert_eq!(last.r#type, INPUT_MOUSE);
                // SAFETY: click_on은 MOUSEINPUT으로 초기화한 INPUT만 전달한다.
                let mouse = unsafe { last.Anonymous.mi };
                assert_eq!((mouse.dx, mouse.dy), (65535, 0));
                assert!(mouse.dwFlags.contains(MOUSEEVENTF_LEFTUP));
                assert_eq!(mouse.dwExtraInfo, INPUT_MARK);
                calls.push(inputs.len());
                if calls.len() == 1 { accepted } else { 1 }
            });
            let expected: &[usize] = if accepted == 2 { &[3, 1] } else { &[3] };
            assert_eq!(calls, expected);
        }
    }

    #[test]
    fn button_release_retries_are_bounded() {
        let mut calls = Vec::new();
        click_on(PhysicalPoint { x: 1, y: 1 }, (0, 0, 2, 2), |inputs| {
            calls.push(inputs.len());
            if calls.len() == 1 { 2 } else { 0 }
        });
        assert_eq!(calls[0], 3);
        assert_eq!(&calls[1..], &[1; 1 + crate::send::RELEASE_RETRIES]);
    }

    #[test]
    fn invalid_or_offscreen_positions_send_nothing() {
        for (x, left, width) in [
            (i32::MAX, i32::MIN, i32::MAX),
            (0, 0, i32::MIN),
            (0, 0, 0),
            (0, 1, 100),
            (100, 0, 100),
        ] {
            click_on(PhysicalPoint { x, y: 5 }, (left, 0, width, 10), |_| {
                panic!("out of bounds")
            });
        }
    }

    #[test]
    fn missing_windows_have_no_root_or_style() {
        assert_eq!(from_hwnd(HWND::default()), None);
        assert_eq!(ex_style(Hwnd(0)), 0);
        assert_eq!(window_rect(Hwnd(0)).width, 0);
    }
}
