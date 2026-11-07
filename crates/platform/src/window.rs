// 원본: mttzzz/poe2-oracle 25b75b5 crates/poe2-oracle/src/platform/win32.rs, MIT OR Apache-2.0
//! 오버레이 창 처리: 스타일, 비활성화, 미룬 배치.
//!
//! GPUI의 창 프로시저가 호출 스택에 있는 동안 `SetWindowPos`를 부르면 GPUI가 다시 불린다
//! (`WM_SIZE`/`WM_WINDOWPOSCHANGED`가 동기로 간다). 그래서 [`place`]는 스레드 지역 대기열에
//! 넣기만 하고, [`flush_deferred`]가 GPUI 콜백 밖에서 적용한다. 이 모듈은 GPUI를 부르지 않는다.
//!
//! # Re-entrancy
//!
//! `adopt`, `set_mode`, `show`, `hide`, `flush_deferred`는 메시지를 창 프로시저로 동기로 보낸다.
//! GPUI가 `App` 대여를 쥐고 있는 동안(GPUI 콜백, `update`, `defer` 안)에는 부르지 않는다. 그러면 GPUI의
//! `on_resize`/`on_moved`가 `RefCell already borrowed`로 버려진다. `cx.spawn`한 전경 실행기 작업에서 부른다.
//! `place`, `forget`, `has_deferred`는 어디서든 안전하다. `flush_deferred` 뒤에도 새 항목이 대기열에
//! 남아 있을 수 있다(적용 중 `place`가 불린 경우).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use windows::Win32::Foundation::{
    GetLastError, HWND, LPARAM, LRESULT, SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWL_EXSTYLE, GWL_STYLE, GWLP_WNDPROC, GetWindowLongPtrW, HWND_TOPMOST,
    MA_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_MOUSEACTIVATE, WM_NCDESTROY, WNDPROC,
    WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_STATICEDGE, WS_EX_TRANSPARENT, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::{Hwnd, PhysicalRect};

/// 오버레이가 마우스를 받는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMode {
    /// 클릭이 창을 통과해 게임으로 간다(`WS_EX_LAYERED | WS_EX_TRANSPARENT`).
    Passive,
    /// 창이 마우스를 받는다. 그래도 활성화하지는 않는다.
    Interactive,
}

fn to_hwnd(hwnd: Hwnd) -> HWND {
    HWND(hwnd.0 as *mut _)
}

/// 감싼 창의 원래 프로시저. 창 핸들 값으로 찾는다. 항목은 창과 함께(`WM_NCDESTROY`) 사라진다.
/// Windows가 나중 창에 같은 핸들 값을 다시 주기 때문이다.
static WRAPPED: LazyLock<Mutex<HashMap<isize, isize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn wrapped() -> std::sync::MutexGuard<'static, HashMap<isize, isize>> {
    WRAPPED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

thread_local! {
    /// 미룬 배치. 창마다 가장 최근 요청 하나만 남는다.
    static DEFERRED: RefCell<Vec<(Hwnd, PhysicalRect)>> = const { RefCell::new(Vec::new()) };
}

/// `SetWindowLongPtrW`의 0 반환은 "이전 값이 0"과 실패 둘 다 될 수 있어서,
/// 마지막 오류를 먼저 지우고 반환이 0일 때만 오류를 본다.
fn set_long(
    hwnd: HWND,
    index: windows::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX,
    value: isize,
) -> windows::core::Result<()> {
    unsafe {
        SetLastError(WIN32_ERROR(0));
        if SetWindowLongPtrW(hwnd, index, value) == 0 && GetLastError().0 != 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    Ok(())
}

/// `WM_MOUSEACTIVATE`에 `MA_NOACTIVATE`로 답하고, 나머지는 원래 프로시저로 넘긴다.
unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = wrapped().get(&(hwnd.0 as isize)).copied().unwrap_or(0);
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if message == WM_NCDESTROY {
        wrapped().remove(&(hwnd.0 as isize));
    }
    // SAFETY: `previous`는 `GetWindowLongPtrW(GWLP_WNDPROC)`가 준 프로시저 주소이고, 0이면 `None`이다.
    let previous: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(previous) };
    unsafe { CallWindowProcW(previous, hwnd, message, wparam, lparam) }
}

/// 창 프로시저를 한 번만 감싼다.
fn wrap(hwnd: HWND) -> windows::core::Result<()> {
    let wrapper: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = overlay_proc;
    let wrapper = wrapper as usize as isize;
    let current = unsafe { GetWindowLongPtrW(hwnd, GWLP_WNDPROC) };
    if current == 0 {
        return Err(windows::core::Error::from_thread());
    }
    let mut map = wrapped();
    if current == wrapper || map.contains_key(&(hwnd.0 as isize)) {
        // 이미 감쌌다. 자기 자신에게 이어 붙이지 않는다.
        return Ok(());
    }
    // 바꾸기 전에 적어 둔다: 프로시저는 바로 다음 메시지에서 이 항목을 찾는다.
    map.insert(hwnd.0 as isize, current);
    drop(map);
    if let Err(error) = set_long(hwnd, GWLP_WNDPROC, wrapper) {
        wrapped().remove(&(hwnd.0 as isize));
        return Err(error);
    }
    Ok(())
}

/// 창을 오버레이로 만든다: 테두리 없는 `WS_POPUP`, 비활성화, 그다음 모드, 마지막으로 DWM 테두리·모서리 없음.
///
/// DWM 테두리 색·모서리 속성은 Windows 11(빌드 22000 이상)에만 있고 이전 빌드는 거부한다.
/// 장식일 뿐이므로 실패해도 로그만 남기고 이어간다. 활성화 방지와 마우스 통과(`wrap`, `set_mode`)가
/// 건너뛰어지지 않도록 이 호출들은 그 뒤에 둔다.
pub fn adopt(hwnd: Hwnd, mode: WindowMode) -> windows::core::Result<()> {
    let h = to_hwnd(hwnd);
    let frame = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
    let edges = (WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME | WS_EX_STATICEDGE).0;
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        set_long(h, GWL_STYLE, ((style & !frame) | WS_POPUP.0) as isize)?;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        set_long(
            h,
            GWL_EXSTYLE,
            ((ex & !edges) | WS_EX_NOACTIVATE.0) as isize,
        )?;
        SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    wrap(h)?;
    set_mode(hwnd, mode)?;

    unsafe {
        let border = DWMWA_COLOR_NONE;
        if let Err(error) = DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR,
            (&raw const border).cast(),
            size_of_val(&border) as u32,
        ) {
            log::debug!("DWMWA_BORDER_COLOR 건너뜀(Windows 11 전용): {error}");
        }
        let corners: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND;
        if let Err(error) = DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            size_of_val(&corners) as u32,
        ) {
            log::debug!("DWMWA_WINDOW_CORNER_PREFERENCE 건너뜀(Windows 11 전용): {error}");
        }
    }
    Ok(())
}

/// 마우스 통과 여부를 바꾼다. `WS_EX_NOACTIVATE`는 그대로 둔다.
pub fn set_mode(hwnd: Hwnd, mode: WindowMode) -> windows::core::Result<()> {
    let h = to_hwnd(hwnd);
    let passive = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
    let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
    let ex = match mode {
        WindowMode::Passive => ex | passive,
        WindowMode::Interactive => ex & !passive,
    };
    set_long(h, GWL_EXSTYLE, ex as isize)
}

/// `rect`(물리 픽셀)로의 이동·크기 변경을 대기열에 넣기만 한다. 창마다 마지막 요청이 이긴다.
pub fn place(hwnd: Hwnd, rect: PhysicalRect) {
    DEFERRED.with_borrow_mut(
        |queue| match queue.iter_mut().find(|(queued, _)| *queued == hwnd) {
            Some(entry) => entry.1 = rect,
            None => queue.push((hwnd, rect)),
        },
    );
}

/// 미룬 배치가 남아 있는지.
pub fn has_deferred() -> bool {
    DEFERRED.with_borrow(|queue| !queue.is_empty())
}

/// 미룬 배치를 적용한다. GPUI 콜백 밖에서 부른다.
pub fn flush_deferred() {
    // 적용 중 `place`가 다시 불려도 대기열이 빌려진 채가 아니도록 먼저 꺼낸다.
    let queue = DEFERRED.with_borrow_mut(std::mem::take);
    for (hwnd, rect) in queue {
        let result = unsafe {
            SetWindowPos(
                to_hwnd(hwnd),
                None,
                rect.x,
                rect.y,
                rect.width as i32,
                rect.height as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        if let Err(error) = result {
            log::warn!("SetWindowPos({hwnd:?}) failed: {error}");
        }
    }
}

/// 닫힌 창의 미처리 배치 요청을 지운다.
pub fn forget(hwnd: Hwnd) {
    DEFERRED.with_borrow_mut(|queue| queue.retain(|(queued, _)| *queued != hwnd));
}

/// 창을 활성화하지 않고 보이고 최상위로 올린다.
pub fn show(hwnd: Hwnd) {
    let h = to_hwnd(hwnd);
    // 반환은 이전 가시성이지 오류가 아니다.
    let _ = unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
    let result = unsafe {
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    };
    if let Err(error) = result {
        log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
    }
}

/// 창을 1×1로 줄인 뒤 숨긴다. GPUI는 숨은 창에도 창 크기만큼 스왑체인과 텍스처를 쥐고 있다.
pub fn hide(hwnd: Hwnd) {
    let h = to_hwnd(hwnd);
    let result = unsafe {
        SetWindowPos(
            h,
            None,
            0,
            0,
            1,
            1,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    if let Err(error) = result {
        log::warn!("SetWindowPos(1x1, {hwnd:?}) failed: {error}");
    }
    let _ = unsafe { ShowWindow(h, SW_HIDE) };
}

/// 화면 캡처와 녹화에서 창을 뺀다(`on`) 또는 되돌린다.
pub fn exclude_from_capture(hwnd: Hwnd, on: bool) -> windows::core::Result<()> {
    let affinity = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    unsafe { SetWindowDisplayAffinity(to_hwnd(hwnd), affinity) }
}
