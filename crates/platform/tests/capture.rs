#![cfg(windows)]

use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use exile_core::detect::{CaptureMethod, Image};
use exile_platform::capture::{
    BitBltCapturer, CaptureError, DxgiDupCapturer, PrintWindowCapturer, WgcCapturer, hdr_active,
};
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
    TranslateMessage, WM_PAINT, WM_PRINTCLIENT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::w;

static VISIBLE_WINDOW: Mutex<()> = Mutex::new(());

/// 64x64 클라이언트를 (32, 32)에서 나눈 왼쪽 위, 오른쪽 위, 왼쪽 아래, 오른쪽 아래의 RGB.
/// 둘째 무늬는 네 칸을 모두 바꿔 갱신되지 않은 프레임을 구별한다.
const QUADRANTS: [[(u8, u8, u8); 4]; 2] = [
    [(10, 200, 30), (200, 30, 10), (30, 10, 200), (240, 220, 20)],
    [(240, 220, 20), (30, 10, 200), (200, 30, 10), (10, 200, 30)],
];
const SPLIT: i32 = 32;

/// 새 프레임이 없는 대기와 프레임 사이 쉬는 구간을 흉내 낸다. 캡처의 새 프레임 대기 100ms보다 길다.
const IDLE: Duration = Duration::from_millis(500);

unsafe fn paint(hwnd: HWND, dc: HDC) {
    let mut client = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut client).unwrap();
        let variant = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
        let quadrants = [
            (0, 0, SPLIT, SPLIT),
            (SPLIT, 0, client.right, SPLIT),
            (0, SPLIT, SPLIT, client.bottom),
            (SPLIT, SPLIT, client.right, client.bottom),
        ];
        for ((left, top, right, bottom), (r, g, b)) in quadrants.into_iter().zip(QUADRANTS[variant])
        {
            let rect = RECT {
                left,
                top,
                right,
                bottom,
            };
            let brush = CreateSolidBrush(COLORREF(
                u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
            ));
            FillRect(dc, &rect, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                paint(hwnd, dc);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_PRINTCLIENT => {
                paint(hwnd, HDC(wp.0 as *mut _));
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
        let instance = unsafe { GetModuleHandleW(None) }.unwrap();
        REGISTER.call_once(|| {
            exile_platform::dpi::enable_per_monitor_v2().unwrap();
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: w!("exile_capture_test"),
                ..Default::default()
            };
            assert_ne!(unsafe { RegisterClassW(&class) }, 0);
        });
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
        if visible {
            unsafe {
                SetWindowPos(hwnd, Some(HWND_TOPMOST), 100, 100, 64, 64, SWP_NOACTIVATE).unwrap();
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                assert!(UpdateWindow(hwnd).as_bool());
                windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
            }
        }
        Self(hwnd)
    }

    fn hwnd(&self) -> Hwnd {
        Hwnd(self.0.0 as isize)
    }

    /// 창 내용을 다른 무늬로 바꾸고 화면 합성까지 기다린다.
    fn show_variant(&self, variant: usize) {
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
        unsafe {
            DestroyWindow(self.0).unwrap();
        }
    }
}

/// 영역 (25, 27)에서 경계 32까지는 왼쪽 7열, 위쪽 5줄이다. 위치나 줄 순서가 틀리면 색이 어긋난다.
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

/// DXGI가 BGRA8을 주면 무늬를 검사하고 true. 고급 색 데스크톱의 미지원이면 알리고 false.
fn dxgi_quadrants_or_unsupported(result: Result<Image, CaptureError>, variant: usize) -> bool {
    match result {
        Ok(image) => {
            assert_quadrants(&image, variant);
            true
        }
        Err(CaptureError::Unsupported("hdr output format")) => {
            eprintln!("DXGI SDR 색상 경로 미검증: 데스크톱 FP16 출력은 지원하지 않는다");
            false
        }
        Err(error) => panic!("DXGI 캡처 실패: {error}"),
    }
}

const REGION: PhysicalRect = PhysicalRect {
    x: 25,
    y: 27,
    width: 17,
    height: 13,
};

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn print_window_reads_cropped_quadrants() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = PrintWindowCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::PrintWindow);
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn bitblt_reads_cropped_quadrants() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = BitBltCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::BitBlt);
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn region_outside_client_rejected() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut print = PrintWindowCapturer::new().unwrap();
    let mut bitblt = BitBltCapturer::new().unwrap();
    for region in [
        PhysicalRect { x: -1, ..REGION },
        PhysicalRect { y: -1, ..REGION },
        PhysicalRect { x: 63, ..REGION },
        PhysicalRect { y: 63, ..REGION },
        PhysicalRect {
            width: u32::MAX,
            ..REGION
        },
    ] {
        assert!(matches!(
            print.capture(window.hwnd(), region),
            Err(CaptureError::OutOfClient)
        ));
        assert!(matches!(
            bitblt.capture(window.hwnd(), region),
            Err(CaptureError::OutOfClient)
        ));
    }
}

#[test]
fn hdr_active_returns_without_error() {
    let window = TestWindow::new(false);
    hdr_active(window.hwnd()).unwrap();
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn dxgi_dup_reads_cropped_quadrants() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = DxgiDupCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::DxgiDuplication);
    dxgi_quadrants_or_unsupported(capturer.capture(window.hwnd(), REGION), 0);
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn dxgi_dup_second_capture_without_change_succeeds() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = DxgiDupCapturer::new().unwrap();
    if dxgi_quadrants_or_unsupported(capturer.capture(window.hwnd(), REGION), 0) {
        dxgi_quadrants_or_unsupported(capturer.capture(window.hwnd(), REGION), 0);
    }
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn dxgi_dup_capture_after_idle_sees_changed_content() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = DxgiDupCapturer::new().unwrap();
    if !dxgi_quadrants_or_unsupported(capturer.capture(window.hwnd(), REGION), 0) {
        return;
    }
    std::thread::sleep(IDLE);
    window.show_variant(1);
    std::thread::sleep(IDLE);
    dxgi_quadrants_or_unsupported(capturer.capture(window.hwnd(), REGION), 1);
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_reads_cropped_quadrants() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = WgcCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::GraphicsCapture);
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_second_capture_without_change_succeeds() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = WgcCapturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}

// 쉬는 동안 쌓인 옛 프레임이 아니라 바뀐 내용을 돌려줘야 한다.
#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_capture_after_idle_sees_changed_content() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = WgcCapturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
    for variant in [1, 0] {
        window.show_variant(variant);
        std::thread::sleep(Duration::from_millis(300));
        assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), variant);
    }
}

// 계속 그리는 창은 캡처 사이에 풀이 옛 무늬로 가득 차도 다음 호출에서 현재 무늬를 읽어야 한다.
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
            assert_ne!(unsafe { SetTimer(Some(window.0), 1, 5, None) }, 0);
            window_tx.send(window.hwnd()).unwrap();
            loop {
                match variant_rx.try_recv() {
                    Ok(variant) => window.show_variant(variant),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
                let mut message = MSG::default();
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
        let mut capturer = WgcCapturer::new().unwrap();
        assert_quadrants(&capturer.capture(hwnd, REGION).unwrap(), 0);
        for variant in [1, 0, 1, 0, 1, 0] {
            // 현재 무늬로 버퍼가 먼저 차도록 기다린 뒤 바꾼다. 창 스레드는 계속 메시지를 처리한다.
            std::thread::sleep(Duration::from_millis(300));
            variant_tx.send(variant).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_quadrants(&capturer.capture(hwnd, REGION).unwrap(), variant);
        }
    });
}

// 캡처한 스레드가 먼저 끝나도 WinRT 런타임이 내려가 캡처 DLL의 남은 작업이 프로세스를 죽이면 안 된다.
#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_capture_thread_may_exit_before_process() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // 창 소유 스레드가 join으로 막힌 채 다른 스레드의 캡처를 기다리지 않도록 같은 스레드에서 만든다.
    let capture = std::thread::spawn(|| {
        let window = TestWindow::new(true);
        let mut capturer = WgcCapturer::new().unwrap();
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
    let mut capturer = WgcCapturer::new().unwrap();
    assert_quadrants(&capturer.capture(window.hwnd(), REGION).unwrap(), 0);
}
