#![cfg(windows)]

use std::sync::{Mutex, Once};

use exile_core::detect::{CaptureMethod, Image};
use exile_platform::capture::{
    BitBltCapturer, CaptureError, DxgiDupCapturer, PrintWindowCapturer, WgcCapturer, hdr_active,
};
use exile_platform::{Hwnd, PhysicalRect};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HDC, PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, HWND_TOPMOST, RegisterClassW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetWindowPos, ShowWindow, WM_PAINT, WM_PRINTCLIENT,
    WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::w;

static VISIBLE_WINDOW: Mutex<()> = Mutex::new(());

unsafe fn paint(hwnd: HWND, dc: HDC) {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect).unwrap();
        let brush = CreateSolidBrush(COLORREF(10 | (200 << 8) | (30 << 16)));
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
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
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0).unwrap();
        }
    }
}

fn assert_color(image: Image) {
    assert_eq!((image.width, image.height), (17, 13));
    assert_eq!(image.bgra.len(), 17 * 13 * 4);
    for pixel in image.bgra.as_chunks::<4>().0 {
        assert_eq!(&pixel[..3], &[30, 200, 10]);
    }
}

fn assert_dxgi_color_or_unsupported(result: Result<Image, CaptureError>) {
    match result {
        Ok(image) => assert_color(image),
        Err(CaptureError::Unsupported("hdr output format")) => {
            eprintln!("DXGI SDR 색상 경로 미검증: 데스크톱 FP16 출력은 지원하지 않는다");
        }
        Err(error) => panic!("DXGI 캡처 실패: {error}"),
    }
}

const REGION: PhysicalRect = PhysicalRect {
    x: 7,
    y: 11,
    width: 17,
    height: 13,
};

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn print_window_reads_known_color() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = PrintWindowCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::PrintWindow);
    assert_color(capturer.capture(window.hwnd(), REGION).unwrap());
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn bitblt_reads_known_color() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = BitBltCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::BitBlt);
    assert_color(capturer.capture(window.hwnd(), REGION).unwrap());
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
fn dxgi_dup_reads_known_color() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = DxgiDupCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::DxgiDuplication);
    assert_dxgi_color_or_unsupported(capturer.capture(window.hwnd(), REGION));
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn dxgi_dup_second_capture_without_change_succeeds() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = DxgiDupCapturer::new().unwrap();
    assert_dxgi_color_or_unsupported(capturer.capture(window.hwnd(), REGION));
    assert_dxgi_color_or_unsupported(capturer.capture(window.hwnd(), REGION));
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_reads_known_color() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = WgcCapturer::new().unwrap();
    assert_eq!(capturer.method(), CaptureMethod::GraphicsCapture);
    assert_color(capturer.capture(window.hwnd(), REGION).unwrap());
}

#[test]
#[ignore = "화면에 시험 창을 띄운다"]
fn wgc_second_capture_without_change_succeeds() {
    let _guard = VISIBLE_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = TestWindow::new(true);
    let mut capturer = WgcCapturer::new().unwrap();
    assert_color(capturer.capture(window.hwnd(), REGION).unwrap());
    assert_color(capturer.capture(window.hwnd(), REGION).unwrap());
}
