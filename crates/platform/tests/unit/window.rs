#![cfg(windows)]

use std::sync::Once;

use exile_platform::diag::{ex_style, window_rect};
use exile_platform::window::{
    WindowMode, adopt, flush_deferred, forget, has_deferred, outer_rect, place, set_mode,
};
use exile_platform::{Hwnd, PhysicalRect};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { DefWindowProcW(h, m, w, l) }
}

struct TestWindow(HWND);

impl TestWindow {
    fn hwnd(&self) -> Hwnd {
        Hwnd(self.0.0 as isize)
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: 이 스레드에서 만든 창을 이 객체만 소유한다.
        let result = unsafe { DestroyWindow(self.0) };
        if !std::thread::panicking() {
            result.unwrap();
        }
    }
}

fn test_window() -> TestWindow {
    static REGISTER: Once = Once::new();
    // SAFETY: null은 현재 실행 파일의 모듈을 뜻한다.
    let instance = unsafe { GetModuleHandleW(None) }.unwrap();
    REGISTER.call_once(|| {
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("exile_window_test"),
            ..Default::default()
        };
        // SAFETY: `class`의 프로시저와 문자열은 프로세스 수명 동안 유효하다.
        assert_ne!(unsafe { RegisterClassW(&class) }, 0);
    });
    // SAFETY: 위에서 등록한 클래스와 정적 문자열을 넘긴다.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("exile_window_test"),
            w!("test"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            50,
            50,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .unwrap();
    TestWindow(hwnd)
}

#[test]
fn attachment_requires_a_live_window_owned_by_the_recorded_pid() {
    use exile_platform::game::{Game, is_alive};

    let window = test_window();
    let hwnd = window.hwnd();
    let mut game = Game {
        hwnd,
        pid: std::process::id(),
        exe_path: std::env::current_exe().unwrap(),
    };
    let live_owner = is_alive(&game);
    game.pid = game.pid.wrapping_add(1);
    let wrong_owner = is_alive(&game);

    drop(window);
    game.pid = std::process::id();
    assert!(live_owner);
    assert!(!wrong_owner);
    assert!(!is_alive(&game), "닫은 창으로는 보정을 계속할 수 없다");
}

#[test]
fn adopt_passive_then_interactive() {
    let window = test_window();
    let h = window.hwnd();
    adopt(h, WindowMode::Passive, None).unwrap();
    let ex = ex_style(h);
    for f in [WS_EX_LAYERED.0, WS_EX_TRANSPARENT.0, WS_EX_NOACTIVATE.0] {
        assert_ne!(ex & f, 0);
    }
    set_mode(h, WindowMode::Interactive).unwrap();
    assert_eq!(ex_style(h) & WS_EX_TRANSPARENT.0, 0);
    assert_ne!(ex_style(h) & WS_EX_NOACTIVATE.0, 0);
}

#[test]
fn adopt_twice_is_safe() {
    let window = test_window();
    let h = window.hwnd();
    adopt(h, WindowMode::Passive, None).unwrap();
    adopt(h, WindowMode::Interactive, None).unwrap();
    place(
        h,
        PhysicalRect {
            x: 5,
            y: 6,
            width: 70,
            height: 80,
        },
    );
    flush_deferred();
    assert_eq!(window_rect(h).width, 70);
}

#[test]
fn place_is_deferred_until_flush() {
    let window = test_window();
    let h = window.hwnd();
    adopt(h, WindowMode::Passive, None).unwrap();
    let r = PhysicalRect {
        x: 100,
        y: 120,
        width: 640,
        height: 240,
    };
    place(h, r);
    assert!(has_deferred());
    assert_ne!(window_rect(h), r);
    flush_deferred();
    assert!(!has_deferred());
    assert_eq!(window_rect(h), r);
}

#[test]
fn outer_rect_reads_actual_placement() {
    let window = test_window();
    let h = window.hwnd();
    adopt(h, WindowMode::Interactive, None).unwrap();
    let r = PhysicalRect {
        x: 140,
        y: 160,
        width: 320,
        height: 200,
    };
    place(h, r);
    assert_ne!(outer_rect(h), Some(r));
    flush_deferred();
    assert_eq!(outer_rect(h), Some(r));
    drop(window);
    assert_eq!(outer_rect(h), None);
}

#[test]
fn latest_place_wins() {
    let window = test_window();
    let h = window.hwnd();
    adopt(h, WindowMode::Passive, None).unwrap();
    place(
        h,
        PhysicalRect {
            x: 1,
            y: 2,
            width: 30,
            height: 40,
        },
    );
    let last = PhysicalRect {
        x: 100,
        y: 120,
        width: 640,
        height: 240,
    };
    place(h, last);
    flush_deferred();
    assert_eq!(window_rect(h), last);
}

#[test]
fn forget_drops_pending() {
    let window = test_window();
    let h = window.hwnd();
    place(
        h,
        PhysicalRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        },
    );
    forget(h);
    assert!(!has_deferred());
}
