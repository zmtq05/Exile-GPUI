#![cfg(windows)]

use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use exile_core::detect::Image;
use exile_platform::capture::{Capturer, hdr_active};
use exile_platform::{Hwnd, PhysicalRect};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HDC, InvalidateRect,
    PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect,
    GetWindowLongPtrW, HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::w;

static VISIBLE_WINDOW: Mutex<()> = Mutex::new(());

const QUADRANTS: [[(u8, u8, u8); 4]; 2] = [
    [(10, 200, 30), (200, 30, 10), (30, 10, 200), (240, 220, 20)],
    [(240, 220, 20), (30, 10, 200), (200, 30, 10), (10, 200, 30)],
];
const SPLIT: i32 = 32;

const IDLE: Duration = Duration::from_millis(500);

unsafe fn paint(hwnd: HWND, dc: HDC) {
    let mut client = RECT::default();
    // SAFETY: 호출자가 살아 있는 창과 `BeginPaint`가 준 DC를 넘긴다. 붓은 여기서 만들고 지운다.
    unsafe {
        if dc.is_invalid() || GetClientRect(hwnd, &mut client).is_err() {
            return;
        }
        let variant = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
        let Some(&colors) = QUADRANTS.get(variant) else {
            return;
        };
        let quadrants = [
            (0, 0, SPLIT, SPLIT),
            (SPLIT, 0, client.right, SPLIT),
            (0, SPLIT, SPLIT, client.bottom),
            (SPLIT, SPLIT, client.right, client.bottom),
        ];
        for ((left, top, right, bottom), (r, g, b)) in quadrants.into_iter().zip(colors) {
            let rect = RECT {
                left,
                top,
                right,
                bottom,
            };
            let brush = CreateSolidBrush(COLORREF(
                u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
            ));
            if brush.is_invalid() {
                return;
            }
            FillRect(dc, &rect, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows가 창 스레드에서 부른 프로시저다. 받은 핸들만 쓰고 `BeginPaint`와 `EndPaint`를 짝지운다.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                paint(hwnd, dc);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct TestWindow(HWND);

impl TestWindow {
    fn new(visible: bool) -> Self {
        static REGISTER: Once = Once::new();
        // SAFETY: null은 현재 실행 파일의 모듈을 뜻한다.
        let instance = unsafe { GetModuleHandleW(None) }.unwrap();
        REGISTER.call_once(|| {
            exile_platform::dpi::enable_per_monitor_v2().unwrap();
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: w!("exile_capture_test"),
                ..Default::default()
            };
            // SAFETY: `class`의 프로시저와 문자열은 프로세스 수명 동안 유효하다.
            assert_ne!(unsafe { RegisterClassW(&class) }, 0);
        });
        // SAFETY: 위에서 등록한 클래스와 정적 문자열을 넘긴다.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("exile_capture_test"),
                w!("capture test"),
                WS_POPUP,
                100,
                100,
                64,
                64,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
        .unwrap();
        let window = Self(hwnd);
        if visible {
            // SAFETY: 이 스레드가 방금 만든 창이다.
            unsafe {
                SetWindowPos(hwnd, Some(HWND_TOPMOST), 100, 100, 64, 64, SWP_NOACTIVATE).unwrap();
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                assert!(UpdateWindow(hwnd).as_bool());
                windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
            }
        }
        window
    }

    fn hwnd(&self) -> Hwnd {
        Hwnd(self.0.0 as isize)
    }

    fn show_variant(&self, variant: usize) {
        // SAFETY: 이 스레드가 만든 창이며, 사용자 데이터에는 정수만 저장한다.
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, variant as isize);
            assert!(InvalidateRect(Some(self.0), None, false).as_bool());
            assert!(UpdateWindow(self.0).as_bool());
            windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: 이 값이 소유한 창이며 한 번만 없앤다.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn assert_quadrants(image: &Image, variant: usize) {
    assert_eq!((image.width, image.height), (17, 13));
    assert_eq!(image.bgra.len(), 17 * 13 * 4);
    let [top_left, top_right, bottom_left, bottom_right] =
        QUADRANTS[variant].map(|(r, g, b)| [b, g, r]);
    for (index, pixel) in image.bgra.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (index % 17, index / 17);
        let expected = match (x < 7, y < 5) {
            (true, true) => top_left,
            (false, true) => top_right,
            (true, false) => bottom_left,
            (false, false) => bottom_right,
        };
        assert_eq!(&pixel[..3], &expected, "x={x} y={y} variant={variant}");
    }
}

const REGION: PhysicalRect = PhysicalRect {
    x: 25,
    y: 27,
    width: 17,
    height: 13,
};

#[test]
fn invalid_pattern_cannot_unwind_through_paint() {
    let window = TestWindow::new(false);
    // SAFETY: 이 스레드의 창에 패턴 번호만 저장하고 동기식으로 WM_PAINT를 보낸다.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        for pattern in [-1, isize::MAX, 0] {
            SetWindowLongPtrW(window.0, GWLP_USERDATA, pattern);
            assert!(InvalidateRect(Some(window.0), None, false).as_bool());
            let _ = SendMessageW(window.0, WM_PAINT, None, None);
            assert_eq!(GetWindowLongPtrW(window.0, GWLP_USERDATA), pattern);
        }
    }
}

#[test]
fn hdr_active_returns_without_error() {
    let window = TestWindow::new(false);
    hdr_active(window.hwnd()).unwrap();
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn only_a_live_visible_test_window_can_become_the_capture_target() {
    use exile_platform::game::{client_rect, find_game, is_alive};

    let _guard = VISIBLE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let exe = std::env::current_exe().unwrap();
    let names = [exe.file_name().unwrap().to_str().unwrap().to_owned()];
    let hidden = TestWindow::new(false);
    let visible = TestWindow::new(true);
    let game = find_game(&names).unwrap();
    assert_eq!(game.pid, std::process::id());
    assert_eq!(game.hwnd, visible.hwnd());
    assert_ne!(game.hwnd, hidden.hwnd());
    assert!(is_alive(&game));
    let client = client_rect(game.hwnd).unwrap();
    assert_eq!((client.width, client.height), (64, 64));
    drop(visible);
    assert!(!is_alive(&game));
    assert!(client_rect(game.hwnd).is_err());
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_reads_cropped_quadrants() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = Capturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_second_capture_without_change_succeeds() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = Capturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
    let mut timing = exile_platform::WgcTiming::default();
    let frame = capturer
        .capture_with_timing(window.hwnd(), REGION, Some(&mut timing))
        .unwrap();
    assert_quadrants(&frame, 0);
    assert!(timing.frame_select.is_some() && timing.read_region.is_some());
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_capture_after_idle_sees_changed_content() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = Capturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
    for variant in [1, 0] {
        window.show_variant(variant);
        std::thread::sleep(Duration::from_millis(300));
        assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), variant);
    }
}

#[test]
#[ignore = "화면에 계속 그리는 시험 창을 띄운다"]
fn wgc_continuously_repainting_window_uses_current_pattern() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::thread::scope(|scope| {
        let (window_tx, window_rx) = std::sync::mpsc::channel();
        let (variant_tx, variant_rx) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let window = TestWindow::new(true);
            // SAFETY: 이 스레드가 만든 창이고 콜백을 넘기지 않는다.
            assert_ne!(unsafe { SetTimer(Some(window.0), 1, 5, None) }, 0);
            window_tx.send(window.hwnd()).unwrap();
            loop {
                match variant_rx.try_recv() {
                    Ok(variant) => window.show_variant(variant),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
                let mut message = MSG::default();
                // SAFETY: `message`는 이 스레드에서 호출 동안 쓸 수 있다.
                unsafe {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let hwnd = window_rx.recv().unwrap();
        let mut capturer = Capturer::new().unwrap();
        assert_quadrants(&capturer.capture(hwnd, REGION).unwrap(), 0);
        for variant in [1, 0, 1, 0, 1, 0] {
            std::thread::sleep(Duration::from_millis(300));
            variant_tx.send(variant).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_quadrants(&capturer.capture(hwnd, REGION).unwrap(), variant);
        }
    });
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_capture_thread_may_exit_before_process() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let capture = std::thread::spawn(|| {
        let window = TestWindow::new(true);
        let mut capturer = Capturer::new().unwrap();
        assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !capture.is_finished() {
        assert!(Instant::now() < deadline, "캡처 스레드 종료 대기 시간 초과");
        std::thread::sleep(Duration::from_millis(10));
    }
    capture.join().unwrap();
    std::thread::sleep(IDLE);
    let window = TestWindow::new(true);
    let mut capturer = Capturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}
