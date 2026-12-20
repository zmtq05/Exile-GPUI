use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use exile_core::datapack::install::InstallCancellation;
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{COLOR_BTNFACE, DEFAULT_GUI_FONT, GetStockObject, GetSysColorBrush},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::{EnableWindow, GetCapture, ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("ExileGpuiStartupProgress");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0);
/// The window never takes focus, so the taskbar button is the only way back once a game covers it.
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_NOACTIVATE.0 | WS_EX_APPWINDOW.0);
/// The icon resource that `crates/app/build.rs` embeds in the executable.
const ICON_ID: usize = 101;
const TIMER_ID: usize = 1;
const CANCEL_MESSAGE: u32 = WM_APP + 1;

/// Run on the main thread before GPUI starts. The owned class and HWND are gone on return.
/// `titles` contains the download and install titles, in that order.
pub fn run_progress(
    titles: [&str; 2],
    received: &AtomicU64,
    total: u64,
    installing: &AtomicBool,
    done: &AtomicBool,
    cancel: &InstallCancellation,
) -> Result<()> {
    if done.load(Ordering::Relaxed) {
        return Ok(());
    }
    // SAFETY: This thread owns the class, windows and message pump throughout the call.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(ICON_ID as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let result = CreateWindowExW(
            EX_STYLE,
            CLASS,
            w!(""),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .and_then(|window| {
            let phase = || {
                let installing = installing.load(Ordering::Relaxed);
                (titles[usize::from(installing)], installing)
            };
            let result = pump(window, instance, &phase, received, total, done, cancel);
            let destroyed = DestroyWindow(window);
            result.and(destroyed)
        });
        let unregistered = UnregisterClassW(CLASS, Some(instance));
        result.and(unregistered)
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => {
            // SAFETY: The message targets the live window on its own thread.
            let _ = unsafe { PostMessageW(Some(window), CANCEL_MESSAGE, WPARAM(0), LPARAM(0)) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn pump<'a>(
    window: HWND,
    instance: HINSTANCE,
    phase: &dyn Fn() -> (&'a str, bool),
    received: &AtomicU64,
    total: u64,
    done: &AtomicBool,
    cancel: &InstallCancellation,
) -> Result<()> {
    // SAFETY: The HWNDs belong to this thread and outlive every message handled below.
    unsafe {
        let dpi = GetDpiForWindow(window);
        let dpi = if dpi == 0 { 96 } else { dpi };
        let px = |dip| (dip * dpi as i32 + 48) / 96;
        let mut rect = RECT {
            right: px(328),
            bottom: px(100),
            ..Default::default()
        };
        AdjustWindowRectExForDpi(&mut rect, STYLE, false, EX_STYLE, dpi)?;
        SetWindowPos(
            window,
            None,
            0,
            0,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
        let label = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_VISIBLE,
            px(16),
            px(18),
            px(296),
            px(25),
            Some(window),
            None,
            Some(instance),
            None,
        )?;
        let button = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("취소"),
            WS_CHILD | WS_VISIBLE,
            px(224),
            px(53),
            px(88),
            px(30),
            Some(window),
            None,
            Some(instance),
            None,
        )?;
        let font = GetStockObject(DEFAULT_GUI_FONT);
        for control in [label, button] {
            SendMessageW(control, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
        }
        let (title, mut shown_installing) = phase();
        let mut shown_committing = cancel.is_committing();
        if shown_committing {
            let _ = EnableWindow(button, false);
        }
        set_text(window, title)?;
        set_progress_text(
            label,
            received.load(Ordering::Relaxed),
            total,
            shown_installing,
        )?;
        if SetTimer(Some(window), TIMER_ID, 200, None) == 0 {
            return Err(Error::from_thread());
        }
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let mut message = MSG::default();
        while !done.load(Ordering::Relaxed) {
            match GetMessageW(&mut message, Some(window), 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => {
                    cancel.request_cancel();
                    break;
                }
                _ => {}
            }
            match message.message {
                CANCEL_MESSAGE | WM_CLOSE if message.hwnd == window => {
                    if cancel.request_cancel() {
                        break;
                    }
                }
                WM_TIMER if message.hwnd == window && message.wParam.0 == TIMER_ID => {
                    if !shown_committing && cancel.is_committing() {
                        let _ = EnableWindow(button, false);
                        shown_committing = true;
                    }
                    let (title, installing) = phase();
                    if installing != shown_installing {
                        set_text(window, title)?;
                        shown_installing = installing;
                    }
                    set_progress_text(label, received.load(Ordering::Relaxed), total, installing)?;
                }
                // The stock button's mouse-down handler focuses the control.
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if message.hwnd == button => {
                    SetCapture(button);
                    SendMessageW(button, BM_SETSTATE, Some(WPARAM(1)), None);
                }
                WM_LBUTTONUP if message.hwnd == button && GetCapture() == button => {
                    ReleaseCapture()?;
                    SendMessageW(button, BM_SETSTATE, Some(WPARAM(0)), None);
                    let x = i32::from(message.lParam.0 as i16);
                    let y = i32::from((message.lParam.0 >> 16) as i16);
                    let mut bounds = RECT::default();
                    GetClientRect(button, &mut bounds)?;
                    if x >= 0
                        && x < bounds.right
                        && y >= 0
                        && y < bounds.bottom
                        && cancel.request_cancel()
                    {
                        break;
                    }
                }
                _ => {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        KillTimer(Some(window), TIMER_ID)
    }
}

fn set_progress_text(label: HWND, received: u64, total: u64, installing: bool) -> Result<()> {
    if installing {
        return set_text(label, "데이터 팩 확인 및 설치 중");
    }
    set_text(
        label,
        &format!(
            "데이터 팩 받는 중  {:.1} / {:.1} MB",
            received as f64 / 1e6,
            total as f64 / 1e6
        ),
    )
}

fn set_text(window: HWND, text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: The caller owns the live window and the text is NUL-terminated.
    unsafe { SetWindowTextW(window, PCWSTR(text.as_ptr())) }
}
