// 원본: mttzzz/poe2-oracle 25b75b5 crates/poe2-oracle/src/platform/win32.rs, MIT OR Apache-2.0
//! GPUI의 창 프로시저가 호출 스택에 있는 동안 `SetWindowPos`를 부르면 GPUI가 다시 불린다
//! (`WM_SIZE`/`WM_WINDOWPOSCHANGED`가 동기로 간다). 그래서 [`place`]는 스레드 지역 대기열에
//! 넣기만 하고, [`flush_deferred`]가 GPUI 콜백 밖에서 적용한다. 이 모듈은 GPUI를 부르지 않는다.
//!
//! # Re-entrancy
//!
//! `adopt`, `set_mode`, `try_show`/`try_show_at`, `hide`, `place_now`, `flush_deferred`, `show_settings_window`,
//! `activate_game_after_settings`는 메시지를 창 프로시저로 동기로 보낸다. GPUI가 `App` 대여를
//! 쥐고 있는 동안(GPUI 콜백, `update`,
//! `defer` 안)에는 부르지 않는다. 그러면 GPUI의 `on_resize`/`on_moved`가 `RefCell already borrowed`로
//! 버려진다. `cx.spawn`한 전경 실행기 작업에서 부른다. `place`, `forget`, `has_deferred`, `outer_rect`,
//! `settings_work_area`는 어디서든 안전하다. `flush_deferred` 뒤에도 새 항목이 대기열에 남아 있을 수
//! 있다(적용 중 `place`가 불린 경우).

use exile_core::input::scene::{Surface, SurfaceId, SurfaceKind};
use exile_core::state::safety::SafetyCounts;
use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{
    E_ACCESSDENIED, E_FAIL, E_INVALIDARG, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT,
    SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::Ime::{
    CPS_COMPLETE, ImmGetContext, ImmNotifyIME, ImmReleaseContext, NI_COMPOSITIONSTR,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GWL_EXSTYLE, GWL_STYLE,
    GetClientRect, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST,
    IsIconic, IsWindow, MA_NOACTIVATE, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WA_INACTIVE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOW_LONG_PTR_INDEX, WM_ACTIVATE,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_NCLBUTTONDOWN,
    WM_NCMBUTTONDOWN, WM_NCRBUTTONDOWN, WM_NCXBUTTONDOWN, WM_RBUTTONDOWN, WM_XBUTTONDOWN,
    WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_STATICEDGE, WS_EX_TRANSPARENT, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::{Hwnd, PhysicalRect, to_hwnd};

pub use crate::types::WindowMode;

struct Overlay {
    hwnd: Hwnd,
    kind: SurfaceKind,
    mode: WindowMode,
    shown: Option<(SurfaceId, u64)>,
    was_shown: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PendingMove {
    subclass: usize,
    rect: PhysicalRect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visibility {
    Showing,
    Hiding,
    HideAgain,
    Cancelled,
}

thread_local! {
    static OVERLAYS: RefCell<Vec<Overlay>> = const { RefCell::new(Vec::new()) };
    static COUNTS: RefCell<SafetyCounts> = RefCell::default();
    static LAST_RAISE: Cell<u64> = const { Cell::new(0) };
    static LAST_SUBCLASS: Cell<usize> = const { Cell::new(VISIBILITY_SUBCLASS_ID) };
    static CHANGING: RefCell<Vec<(Hwnd, Visibility)>> = const { RefCell::new(Vec::new()) };
    static DEFERRED: RefCell<Vec<(Hwnd, PendingMove)>> = const { RefCell::new(Vec::new()) };
}

fn require_window_thread(hwnd: HWND) -> windows::core::Result<()> {
    // SAFETY: 프로세스 ID 출력은 생략한다. 닫힌 창이면 스레드 ID가 0이다.
    let owner = unsafe { GetWindowThreadProcessId(hwnd, None) };
    if owner == 0 {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: 현재 스레드의 ID만 읽는다.
    if owner != unsafe { GetCurrentThreadId() } {
        return Err(E_ACCESSDENIED.into());
    }
    Ok(())
}

pub(super) fn style(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX) -> windows::core::Result<u32> {
    // SAFETY: 0은 유효한 스타일일 수 있어 호출 직전과 직후에 같은 스레드의 오류를 확인한다.
    unsafe {
        SetLastError(WIN32_ERROR(0));
        let value = GetWindowLongPtrW(hwnd, index);
        if value == 0 && GetLastError().0 != 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(value as u32)
    }
}

fn set_long(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX, value: isize) -> windows::core::Result<()> {
    // SAFETY: 스타일 값만 바꾸며 잘못된 창이면 0과 오류 코드를 돌려준다.
    unsafe {
        SetLastError(WIN32_ERROR(0));
        if SetWindowLongPtrW(hwnd, index, value) == 0 && GetLastError().0 != 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    Ok(())
}

/// 같은 프로시저와 식별자로 다시 설치하면 기존 서브클래스가 갱신된다.
const OVERLAY_SUBCLASS_ID: usize = 1;
const SETTINGS_SUBCLASS_ID: usize = 2;
const VISIBILITY_SUBCLASS_ID: usize = 3;

unsafe extern "system" fn overlay_subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    crate::ffi_callback(|| {
        if message == WM_MOUSEACTIVATE && id == OVERLAY_SUBCLASS_ID {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        if message == WM_NCDESTROY {
            forget(Hwnd::from_native(hwnd));
        }
        // SAFETY: 서브클래스 프로시저 안에서 받은 인자를 그대로 넘긴다.
        let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
        if message == WM_NCDESTROY {
            // 아래 프로시저가 파괴 메시지를 처리하면서 다시 예약한 배치도 지운다.
            forget(Hwnd::from_native(hwnd));
            let _ =
                // SAFETY: Windows가 이 창의 스레드에서 부른 프로시저이고, 설치할 때와 같은 프로시저와 식별자를 넘긴다.
                unsafe { RemoveWindowSubclass(hwnd, Some(overlay_subclass_proc), id) };
        }
        result
    })
}

fn wrap(hwnd: HWND, id: usize) -> windows::core::Result<()> {
    // SAFETY: 호출자가 창의 스레드를 확인했다. 포인터를 보관하지 않는다.
    if unsafe { SetWindowSubclass(hwnd, Some(overlay_subclass_proc), id, 0) }.as_bool() {
        Ok(())
    } else {
        Err(windows::core::Error::new(E_FAIL, "SetWindowSubclass 실패"))
    }
}

fn detach(hwnd: Hwnd, id: usize) -> bool {
    let h = to_hwnd(hwnd);
    require_window_thread(h).is_ok()
        // SAFETY: 이 스레드의 창에서 설치할 때 쓴 프로시저와 ID만 제거한다.
        && unsafe { RemoveWindowSubclass(h, Some(overlay_subclass_proc), id) }.as_bool()
}

fn hiding(hwnd: Hwnd) -> bool {
    CHANGING.with_borrow(|changes| changes.contains(&(hwnd, Visibility::Hiding)))
}

// Win32가 동기로 재진입하므로 호출마다 한 칸을 쌓고 반환할 때 뺀다.
struct VisibilityChange {
    hwnd: Hwnd,
    depth: usize,
}

impl VisibilityChange {
    fn begin(hwnd: Hwnd, action: Visibility) -> windows::core::Result<Self> {
        require_window_thread(to_hwnd(hwnd))?;
        if hiding(hwnd) {
            return Err(E_FAIL.into());
        }
        let installed = wrap(to_hwnd(hwnd), VISIBILITY_SUBCLASS_ID);
        if action == Visibility::Showing {
            installed?;
        }
        let depth = CHANGING.with_borrow_mut(|changes| {
            for (h, previous) in changes.iter_mut() {
                if *h == hwnd && *previous != Visibility::Cancelled {
                    *previous = if action == Visibility::Hiding {
                        Visibility::HideAgain
                    } else {
                        Visibility::Cancelled
                    };
                }
            }
            changes.push((hwnd, action));
            changes.len() - 1
        });
        Ok(Self { hwnd, depth })
    }

    fn check(&self) -> windows::core::Result<()> {
        let state = CHANGING.with_borrow(|changes| {
            changes
                .get(self.depth)
                .map_or(Visibility::Cancelled, |&(_, state)| state)
        });
        match state {
            Visibility::Showing | Visibility::Hiding => Ok(()),
            Visibility::Cancelled => Err(E_FAIL.into()),
            Visibility::HideAgain => {
                // WM_WINDOWPOSCHANGING에서 숨겨도 바깥 ShowWindow가 창을 다시 보일 수 있다.
                CHANGING.with_borrow_mut(|changes| {
                    if let Some((_, state)) = changes.get_mut(self.depth) {
                        *state = Visibility::Hiding;
                    }
                });
                // SAFETY: 같은 스레드의 창이다. 파괴되거나 새로 표시한 경우에는 Cancelled로 바뀐다.
                let _ = unsafe { ShowWindow(to_hwnd(self.hwnd), SW_HIDE) };
                Err(E_FAIL.into())
            }
        }
    }
}

impl Drop for VisibilityChange {
    fn drop(&mut self) {
        let last = CHANGING.with_borrow_mut(|changes| {
            changes.pop();
            !changes.iter().any(|&(h, _)| h == self.hwnd)
        });
        if last {
            detach(self.hwnd, VISIBILITY_SUBCLASS_ID);
        }
    }
}

/// 누름과 비활성화를 GPUI가 처리하기 전에 조합 중인 글자를 확정한다.
///
/// 확정한 글자는 이 호출 안에서 `WM_IME_COMPOSITION`으로 와서 아직 포커스를 가진 입력칸에 들어간다.
/// 누름이 먼저 처리되면 포커스가 옮겨 가 글자가 사라지거나 다음 입력칸에 들어간다. Windows 11의
/// Microsoft 한글 입력기는 스스로 먼저 확정하지만, 그러지 않는 입력기에서도 순서를 지킨다.
unsafe extern "system" fn settings_subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    crate::ffi_callback(|| {
        match message {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
            | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN | WM_NCXBUTTONDOWN => {
                finish_composition(hwnd)
            }
            WM_ACTIVATE if wparam.0 as u32 & 0xffff == WA_INACTIVE => finish_composition(hwnd),
            WM_NCDESTROY => {
                let _ =
                    // SAFETY: Windows가 이 창의 스레드에서 부른 프로시저이고, 설치할 때와 같은 프로시저와 식별자를 넘긴다.
                    unsafe {
                        RemoveWindowSubclass(
                            hwnd,
                            Some(settings_subclass_proc),
                            SETTINGS_SUBCLASS_ID,
                        )
                    };
            }
            _ => {}
        }
        // SAFETY: 서브클래스 프로시저 안에서 받은 인자를 그대로 넘긴다.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    })
}

fn finish_composition(hwnd: HWND) {
    // SAFETY: 이 스레드의 창이다. 입력기 문맥이 없으면 무효 값을 돌려주고, 얻은 문맥은 바로 돌려준다.
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_invalid() {
            return;
        }
        let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
        let _ = ImmReleaseContext(hwnd, context);
    }
}

/// 설정 창의 누름이 조합 중인 글자를 지우지 않게 한다. 다시 불러도 한 번만 설치된다.
fn commit_composition_on_press(h: HWND) {
    // SAFETY: 이 스레드가 만든 창이다(설정 창은 만든 스레드에서만 보인다).
    let installed =
        unsafe { SetWindowSubclass(h, Some(settings_subclass_proc), SETTINGS_SUBCLASS_ID, 0) };
    if !installed.as_bool() {
        log::warn!("설정 창에 입력기 처리를 달지 못했습니다");
    }
}

/// 창을 오버레이로 만든다: 테두리 없는 `WS_POPUP`, 비활성화, 그다음 모드, 마지막으로 DWM 테두리·모서리 없음.
///
/// DWM 테두리 색·모서리 속성은 Windows 11(빌드 22000 이상)에만 있고 이전 빌드는 거부한다.
/// 장식일 뿐이므로 실패해도 로그만 남기고 이어간다. 활성화 방지와 마우스 통과(`wrap`, `set_mode`)가
/// 건너뛰어지지 않도록 이 호출들은 그 뒤에 둔다.
pub fn adopt(hwnd: Hwnd, mode: WindowMode, kind: Option<SurfaceKind>) -> windows::core::Result<()> {
    let h = to_hwnd(hwnd);
    require_window_thread(h)?;
    let frame = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
    let edges = (WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME | WS_EX_STATICEDGE).0;
    let base = style(h, GWL_STYLE)?;
    set_long(h, GWL_STYLE, ((base & !frame) | WS_POPUP.0) as isize)?;
    let ex = style(h, GWL_EXSTYLE)?;
    set_long(
        h,
        GWL_EXSTYLE,
        ((ex & !edges) | WS_EX_NOACTIVATE.0) as isize,
    )?;
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
    unsafe {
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
    wrap(h, OVERLAY_SUBCLASS_ID)?;
    set_mode(hwnd, mode)?;
    square_frame(h);
    OVERLAYS.with_borrow_mut(|windows| {
        windows.retain(|w| w.hwnd != hwnd);
        if let Some(kind) = kind {
            windows.push(Overlay {
                hwnd,
                kind,
                mode,
                shown: None,
                was_shown: false,
            });
        }
    });
    Ok(())
}

fn square_frame(h: HWND) {
    // SAFETY: 속성 포인터는 호출 동안 살아 있는 지역 변수이고, 넘긴 크기가 그 크기와 같다.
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
}

/// 마우스 통과 여부를 바꾼다. `WS_EX_NOACTIVATE`는 그대로 둔다.
pub fn set_mode(hwnd: Hwnd, mode: WindowMode) -> windows::core::Result<()> {
    let h = to_hwnd(hwnd);
    require_window_thread(h)?;
    let passive = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
    let ex = style(h, GWL_EXSTYLE)?;
    let ex = match mode {
        WindowMode::Passive => ex | passive,
        WindowMode::Interactive => ex & !passive,
    };
    set_long(h, GWL_EXSTYLE, ex as isize)?;
    OVERLAYS.with_borrow_mut(|windows| {
        if let Some(w) = windows.iter_mut().find(|w| w.hwnd == hwnd) {
            w.mode = mode;
        }
    });
    Ok(())
}

/// 창을 만든 스레드에서만 `rect`(물리 픽셀)로의 이동·크기 변경을 예약한다. 마지막 요청을 쓴다.
pub fn place(hwnd: Hwnd, rect: PhysicalRect) {
    let h = to_hwnd(hwnd);
    if require_window_thread(h).is_err() || hiding(hwnd) {
        return;
    }
    // adopt 이전의 예약도 창 파괴 시 취소하되 일반 창의 활성화는 바꾸지 않는다.
    let subclass = LAST_SUBCLASS
        .get()
        .wrapping_add(1)
        .max(VISIBILITY_SUBCLASS_ID + 1);
    LAST_SUBCLASS.set(subclass);
    if wrap(h, subclass).is_err() {
        return;
    }
    let pending = PendingMove { subclass, rect };
    let previous = DEFERRED.with_borrow_mut(|queue| {
        match queue.iter_mut().find(|(queued, _)| *queued == hwnd) {
            Some(entry) => Some(std::mem::replace(&mut entry.1, pending)),
            None => {
                queue.push((hwnd, pending));
                None
            }
        }
    });
    if let Some(previous) = previous {
        detach(hwnd, previous.subclass);
    }
}

/// 미룬 배치가 남아 있는지.
pub fn has_deferred() -> bool {
    // 바깥 서브클래스가 WM_NCDESTROY를 전달하고 돌아와서 새로 예약했을 수 있다.
    while let Some((hwnd, pending)) = DEFERRED.with_borrow(|queue| queue.last().copied()) {
        if require_window_thread(to_hwnd(hwnd)).is_ok() {
            return true;
        }
        take_move(hwnd, pending);
    }
    false
}

fn take_move(hwnd: Hwnd, pending: PendingMove) -> bool {
    DEFERRED.with_borrow_mut(|queue| {
        let Some(index) = queue.iter().position(|entry| *entry == (hwnd, pending)) else {
            return false;
        };
        queue.remove(index);
        true
    })
}

/// 미룬 배치를 적용한다. GPUI 콜백 밖에서 부른다.
pub fn flush_deferred() {
    let batch = DEFERRED.with_borrow(Clone::clone);
    for (hwnd, pending) in batch {
        // 같은 번호를 새 창이 받아도 이 예약의 서브클래스까지 이어받지는 않는다.
        if !take_move(hwnd, pending) || !detach(hwnd, pending.subclass) {
            continue;
        }
        if let Err(error) = place_now(hwnd, pending.rect) {
            log::warn!("SetWindowPos({hwnd:?}) failed: {error}");
        }
    }
}

/// App 대여 밖에서 사각형을 한 번 적용하고 Win32 호출 결과를 돌려준다.
pub fn place_now(hwnd: Hwnd, rect: PhysicalRect) -> windows::core::Result<()> {
    require_window_thread(to_hwnd(hwnd))?;
    let width = i32::try_from(rect.width).map_err(|_| E_INVALIDARG)?;
    let height = i32::try_from(rect.height).map_err(|_| E_INVALIDARG)?;
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
    unsafe {
        SetWindowPos(
            to_hwnd(hwnd),
            None,
            rect.x,
            rect.y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
}

/// 닫힌 창의 표시 기록과 미처리 배치 요청을 지운다. 뒤이어 온 휠은 이 창에 닿지 않는다.
pub fn forget(hwnd: Hwnd) {
    // WM_NCDESTROY는 스레드 로컬 저장소를 해제하는 도중에도 올 수 있다.
    let _ = OVERLAYS.try_with(|windows| {
        if let Ok(mut windows) = windows.try_borrow_mut() {
            windows.retain(|w| w.hwnd != hwnd);
        }
    });
    cancel_move(hwnd);
    let _ = CHANGING.try_with(|changes| {
        if let Ok(mut changes) = changes.try_borrow_mut() {
            for (h, state) in changes.iter_mut() {
                if *h == hwnd {
                    *state = Visibility::Cancelled;
                }
            }
        }
    });
}

fn cancel_move(hwnd: Hwnd) {
    let pending = DEFERRED.try_with(|queue| {
        let mut queue = queue.try_borrow_mut().ok()?;
        let index = queue.iter().position(|&(queued, _)| queued == hwnd)?;
        Some(queue.remove(index).1)
    });
    if let Ok(Some(pending)) = pending {
        detach(hwnd, pending.subclass);
    }
}

/// 창의 실제 바깥 사각형(화면 물리 좌표). 창이 없거나 읽지 못하면 `None`.
/// `flush_deferred`는 배치 실패를 로그에만 남기므로, 배치가 맞았는지는 이것으로 확인한다.
pub fn outer_rect(hwnd: Hwnd) -> Option<PhysicalRect> {
    let mut rect = RECT::default();
    // SAFETY: `rect`는 호출 동안 쓸 수 있고, 잘못된 창이면 오류를 돌려준다.
    unsafe { GetWindowRect(to_hwnd(hwnd), &mut rect) }.ok()?;
    Some(from_rect(rect))
}

/// 숨긴 창과 닫은 창은 늦게 온 휠도 받지 않는다.
pub fn surface(hwnd: Hwnd) -> Option<Surface> {
    let ((id, raised), mode) = OVERLAYS.with_borrow(|windows| {
        let w = windows.iter().find(|w| w.hwnd == hwnd)?;
        Some((w.shown?, w.mode))
    })?;
    Some(Surface::new(
        id,
        outer_rect(hwnd)?,
        raised,
        mode == WindowMode::Interactive,
    ))
}

/// App 대여 밖에서 비활성 표시를 적용하고 최상위 배치의 Win32 호출 결과를 돌려준다.
/// 최상위 배치에 실패하면 열린 창을 다시 숨겨 반쯤 보이는 상태를 남기지 않는다.
pub fn try_show(hwnd: Hwnd) -> windows::core::Result<()> {
    try_show_at(hwnd, None)
}

/// `raised`가 있으면 그 순서로 떠 있던 창의 자리를 잇는다. 그보다 나중에 올린 창 바로 뒤에 놓아,
/// [`surface`]가 말하는 순서와 화면에서 보이는 순서가 같다.
pub fn try_show_at(hwnd: Hwnd, raised: Option<u64>) -> windows::core::Result<()> {
    let h = to_hwnd(hwnd);
    let change = VisibilityChange::begin(hwnd, Visibility::Showing)?;
    // 반환은 이전 가시성이지 오류가 아니다. 프로세스의 첫 호출은 실행기가 STARTUPINFO로 준 값을
    // 따를 수 있으므로, 아래 SWP_SHOWWINDOW가 표시를 보장하고 실패를 알린다.
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다.
    let was_visible = unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) }.as_bool();
    change.check()?;
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
    let result = unsafe {
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        )
    };
    change.check()?;
    if let Err(error) = result {
        hide(hwnd);
        return Err(error);
    }
    let opening = LAST_RAISE.with(|last| {
        last.set(last.get() + 1);
        last.get()
    });
    // 자리를 잇지 못하면 맨 앞에 남으므로 순서도 새로 올린 창으로 적는다.
    let raised = raised
        .filter(|&raised| {
            move_behind_later(hwnd, raised)
                .inspect_err(|error| log::warn!("SetWindowPos(behind, {hwnd:?}) failed: {error}"))
                .is_ok()
        })
        .unwrap_or(opening);
    change.check()?;
    if !was_visible {
        COUNTS.with_borrow_mut(|counts| counts.overlay_shows += 1);
    }
    OVERLAYS.with_borrow_mut(|windows| {
        let visible = windows.iter().filter(|w| w.shown.is_some());
        let visible: Vec<_> = visible.map(|w| w.kind).collect();
        if let Some(w) = windows.iter_mut().find(|w| w.hwnd == hwnd) {
            // 성유 조합처럼 창 두 개로 된 화면은 한 번 연 것이다.
            if !visible.contains(&w.kind) && opened_by_user(w.kind, w.was_shown) {
                count_open(w.kind);
            }
            w.was_shown = true;
            let id = w.shown.map_or(
                SurfaceId {
                    kind: w.kind,
                    opening,
                },
                |(id, _)| id,
            );
            w.shown = Some((id, raised));
        }
    });
    Ok(())
}

/// `raised`보다 나중에 올린 창이 있으면 그 가운데 맨 뒤 창 바로 뒤로 옮긴다.
fn move_behind_later(hwnd: Hwnd, raised: u64) -> windows::core::Result<()> {
    let front = OVERLAYS.with_borrow(|windows| {
        windows
            .iter()
            .filter(|w| w.hwnd != hwnd)
            .filter_map(|w| Some((w.shown?.1, w.hwnd)))
            .filter(|&(later, _)| later > raised)
            .min_by_key(|&(later, _)| later)
    });
    let Some((_, front)) = front else {
        return Ok(());
    };
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
    unsafe {
        SetWindowPos(
            to_hwnd(hwnd),
            Some(to_hwnd(front)),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    }
}

/// 이 표시를 사람이 창을 연 것으로 셀지. 표시만 보고 알 수 없는 종류는 세지 않는다.
fn opened_by_user(kind: SurfaceKind, was_shown: bool) -> bool {
    use SurfaceKind::*;
    match kind {
        // 앱이 스스로 띄우거나, 게임으로 돌아올 때 되살린다. `Stash`는 여는 쪽이 `count_open`을 부른다.
        Guide | Notice | StickyNote | PobNotes | QuickNote | Alarm | Acquire | Layout
        | GuideSelect | Calibration | Stash => false,
        // 창 하나를 되쓰며 전경을 잃으면 닫힌다.
        Search => true,
        // 열 때마다 새 창을 만든다. 같은 창이 다시 보이면 잠깐 숨겼던 것이다.
        MapTracker | GemLinks | Essence | MenuWidget | ItemMenu | GemCut | MapInfo | CheatSheet
        | Anoints => !was_shown,
    }
}

pub fn count_open(kind: SurfaceKind) {
    COUNTS.with_borrow_mut(|counts| *counts.opened.entry(format!("{kind:?}")).or_default() += 1);
}

/// 이 스레드가 지난번 이후 센 창 표시와 열기.
pub fn take_counts() -> SafetyCounts {
    COUNTS.take()
}

/// 전경 창이 오버레이인지. 포커스를 받는 설정 창과 트레이 메뉴에는 `WS_EX_NOACTIVATE`가 없다.
pub(crate) fn overlay_in_front() -> bool {
    // SAFETY: 인자가 없다.
    refuses_focus(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() })
}

fn refuses_focus(h: HWND) -> bool {
    !h.is_invalid() && style(h, GWL_EXSTYLE).is_ok_and(|ex| ex & WS_EX_NOACTIVATE.0 != 0)
}

/// 창을 1×1로 줄인 뒤 숨긴다. GPUI는 숨은 창에도 창 크기만큼 스왑체인과 텍스처를 쥐고 있다.
pub fn hide(hwnd: Hwnd) {
    cancel_move(hwnd);
    let h = to_hwnd(hwnd);
    let Ok(change) = VisibilityChange::begin(hwnd, Visibility::Hiding) else {
        return;
    };
    OVERLAYS.with_borrow_mut(|windows| {
        if let Some(w) = windows.iter_mut().find(|w| w.hwnd == hwnd) {
            w.shown = None;
        }
    });
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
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
    if change.check().is_err() {
        return;
    }
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다. 반환은 이전 가시성이지 오류가 아니다.
    let _ = unsafe { ShowWindow(h, SW_HIDE) };
}

/// 설정 창을 크기는 그대로 두고 숨긴다. 다시 보일 때 크기를 정하는 곳이 없어 [`hide`]처럼 줄이면 안 된다.
pub fn hide_settings_window(hwnd: Hwnd) {
    if require_window_thread(to_hwnd(hwnd)).is_err() {
        return;
    }
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다. 반환은 이전 가시성이지 오류가 아니다.
    let _ = unsafe { ShowWindow(to_hwnd(hwnd), SW_HIDE) };
}

/// 화면 캡처와 녹화에서 창을 뺀다(`on`) 또는 되돌린다.
pub fn exclude_from_capture(hwnd: Hwnd, on: bool) -> windows::core::Result<()> {
    require_window_thread(to_hwnd(hwnd))?;
    let affinity = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    // SAFETY: 창 핸들은 값으로만 넘기며 잘못된 창이면 실패를 돌려준다.
    unsafe { SetWindowDisplayAffinity(to_hwnd(hwnd), affinity) }
}

/// 설정 창을 둘 모니터의 작업 영역(작업 표시줄을 뺀 물리 픽셀)과 그 모니터의 DPI 배율.
/// `near`(게임 창)가 있으면 그 창이 있는 모니터, 없으면 주 모니터다. 화면 좌표 (0, 0)은 언제나
/// 주 모니터에 있다.
pub fn settings_work_area(near: Option<Hwnd>) -> windows::core::Result<(PhysicalRect, f32)> {
    // SAFETY: 잘못된 창이어도 가장 가까운(또는 주) 모니터를 돌려줄 뿐이다.
    let monitor = unsafe {
        match near {
            Some(hwnd) => MonitorFromWindow(to_hwnd(hwnd), MONITOR_DEFAULTTONEAREST),
            None => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        }
    };
    let info = monitor_info(monitor)?;
    let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
    // SAFETY: 두 출력 자리는 쓸 수 있다.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)? };
    Ok((
        from_rect(info.rcWork),
        if dpi_x == 0 { 1.0 } else { dpi_x as f32 / 96.0 },
    ))
}

/// 창과 가장 많이 겹치거나 가장 가까운 모니터의 물리 작업 영역.
pub fn work_area_for_rect(rect: PhysicalRect) -> windows::core::Result<PhysicalRect> {
    let bounds = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x.saturating_add_unsigned(rect.width),
        bottom: rect.y.saturating_add_unsigned(rect.height),
    };
    // SAFETY: 호출 동안 bounds는 유효한 화면 좌표 사각형이다.
    let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) };
    Ok(from_rect(monitor_info(monitor)?.rcWork))
}

/// 게임 창이 있는 모니터의 전체 물리 사각형(작업 표시줄 영역 포함).
pub fn monitor_rect(near: Hwnd) -> windows::core::Result<PhysicalRect> {
    monitor_layout(near).map(|(_, rect)| rect)
}

pub fn monitor_layout(near: Hwnd) -> windows::core::Result<(usize, PhysicalRect)> {
    // SAFETY: 잘못된 창 핸들도 허용되며 가장 가까운 모니터를 돌려준다.
    let monitor = unsafe { MonitorFromWindow(to_hwnd(near), MONITOR_DEFAULTTONEAREST) };
    Ok((
        monitor.0 as usize,
        from_rect(monitor_info(monitor)?.rcMonitor),
    ))
}

fn monitor_info(monitor: HMONITOR) -> windows::core::Result<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info`는 호출 동안 쓸 수 있고 `cbSize`가 초기화되어 있다.
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        Ok(info)
    } else {
        Err(windows::core::Error::from_thread())
    }
}

pub(super) fn from_rect(rect: RECT) -> PhysicalRect {
    PhysicalRect {
        x: rect.left,
        y: rect.top,
        width: (i64::from(rect.right) - i64::from(rect.left)).max(0) as u32,
        height: (i64::from(rect.bottom) - i64::from(rect.top)).max(0) as u32,
    }
}

pub(super) fn native_client_rect(hwnd: HWND) -> windows::core::Result<RECT> {
    let mut client = RECT::default();
    // SAFETY: `client`는 호출 동안 쓸 수 있고, 잘못된 창이면 오류를 돌려준다.
    unsafe { GetClientRect(hwnd, &mut client)? };
    Ok(client)
}

/// 차지하는 물리 크기에서 GPUI가 그릴 수 있는 영역을 뺀 네이티브 테두리 크기.
pub fn settings_frame(hwnd: Hwnd, outer: PhysicalRect) -> windows::core::Result<(u32, u32)> {
    let client = from_rect(native_client_rect(to_hwnd(hwnd))?);
    Ok((
        outer.width.saturating_sub(client.width),
        outer.height.saturating_sub(client.height),
    ))
}

/// 설정 창을 보이고 전경으로 올린다(§5.7의 활성 설정 창 정책).
///
/// 설정 창은 작업 표시줄 단추가 없는 맨 위 고정 툴 창(`WS_EX_TOOLWINDOW | WS_EX_TOPMOST`)이지만 비활성 스타일
/// 없이 만들어 [`adopt`]하지 않는다. DWM 테두리·둥근 모서리만 끄고, 최소화되어 있으면 되돌려 보인다.
///
/// Windows는 전경 잠금 때문에 `SetForegroundWindow`를 거부할 수 있다. 호출 프로세스가 전경 프로세스이거나
/// 마지막 입력을 받았을 때 등만 허용한다(Microsoft `SetForegroundWindow` 문서). 거부되면 창은 보이지만
/// 활성화되지 않고 `E_ACCESSDENIED`를 돌려준다. 맨 위 고정이라 맨 위 고정이 아닌 게임 창보다는 위에 놓인다.
/// 합성 입력(`Alt`)이나 다른 스레드에 입력을 붙이는 방법(`AttachThreadInput`)으로 잠금을 우회하지 않는다.
/// 게임 키 입력과 섞이거나 게임 스레드와 입력 상태를 나누게 되기 때문이다.
#[expect(clippy::disallowed_methods, reason = "유일한 설정 창 전경 전환 예외")]
pub fn show_settings_window(hwnd: Hwnd) -> windows::core::Result<()> {
    let h = to_hwnd(hwnd);
    require_window_thread(h)?;
    square_frame(h);
    commit_composition_on_press(h);
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다.
    let command = if unsafe { IsIconic(h) }.as_bool() {
        SW_RESTORE
    } else {
        SW_SHOW
    };
    // 반환은 이전 가시성이지 오류가 아니다.
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다.
    let _ = unsafe { ShowWindow(h, command) };
    // SAFETY: 위와 같다.
    if unsafe { SetForegroundWindow(h) }.as_bool() {
        Ok(())
    } else {
        Err(windows::core::Error::new(
            E_ACCESSDENIED,
            "Windows가 설정 창의 전경 전환을 거부했습니다",
        ))
    }
}

/// 숨긴 설정 창을 활성화하지 않고 다시 보인다. 사용자가 다른 창으로 옮긴 뒤에는 전경을 빼앗지 않는다.
pub fn show_settings_window_inactive(hwnd: Hwnd) {
    let h = to_hwnd(hwnd);
    if require_window_thread(h).is_err() {
        return;
    }
    square_frame(h);
    commit_composition_on_press(h);
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다. 반환은 이전 가시성이지 오류가 아니다.
    let _ = unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
}

/// 설정을 닫거나 설정에서 보정을 시작할 때 연결된 게임으로 전경을 돌려준다.
/// 앱 대여 밖에서 호출한다. 전경 잠금을 우회하거나 다른 창을 대신 활성화하지 않는다.
#[expect(
    clippy::disallowed_methods,
    reason = "설정 창에서 연결된 게임으로 전경을 넘기는 경로"
)]
pub fn activate_game_after_settings(hwnd: Hwnd, expected_pid: u32) -> bool {
    let h = to_hwnd(hwnd);
    // SAFETY: 어떤 핸들 값이든 창인지 여부만 돌려준다.
    let owner = if unsafe { IsWindow(Some(h)) }.as_bool() {
        crate::game::window_pid(h)
    } else {
        None
    };
    if owner != Some(expected_pid) {
        let owner_pid = owner.unwrap_or(0);
        log::warn!(
            "게임 창의 소유 PID를 확인하지 못해 전경 전환을 건너뜁니다 (기대 PID {expected_pid}, 확인 PID {owner_pid})"
        );
        return false;
    }
    // SAFETY: 잘못된 창이면 거짓을 돌려줄 뿐이다.
    let activated = unsafe { SetForegroundWindow(h) }.as_bool();
    if !activated {
        log::warn!("Windows가 게임 창의 전경 전환을 거부했습니다");
    }
    activated
}

/// 게임 창의 작업 표시줄 단추만 게임이 전경이 될 때까지 깜빡인다(제목 표시줄은 그대로). 게임 밖에 있는 사람에게 알람이
/// 끝났다고 알린다. 다른 프로세스의 창이라 GPUI 창 프로시저가 다시 불리지 않으므로 어디서든 부를 수 있다.
pub fn flash_until_foreground(hwnd: Hwnd) {
    let h = to_hwnd(hwnd);
    // SAFETY: `IsWindow`는 닫힌 창의 핸들도 받아 거짓을 돌려준다.
    if h.is_invalid() || !unsafe { IsWindow(Some(h)) }.as_bool() {
        return;
    }
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd: h,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: `info`는 호출 동안 살아 있는 지역 값이고 `cbSize`가 구조체 크기와 같다. 반환값은 이전
    // 깜빡임 상태일 뿐 실패를 뜻하지 않는다.
    let _ = unsafe { FlashWindowEx(&info) };
}

#[cfg(test)]
pub(crate) use tests::hidden_test_window;

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE,
    };
    use windows::core::w;

    use super::*;

    pub(crate) struct TestWindow(HWND);

    impl TestWindow {
        pub(crate) fn hwnd(&self) -> Hwnd {
            Hwnd::from_native(self.0)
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

    pub(crate) fn hidden_test_window() -> TestWindow {
        // SAFETY: 시스템 클래스와 정적 문자열만 넘긴다.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .expect("숨은 테스트 창을 만들 수 있어야 한다");
        TestWindow(hwnd)
    }

    #[test]
    fn null_and_closed_handles_cannot_be_adopted_or_shown() {
        let window = hidden_test_window();
        let closed = window.hwnd();
        drop(window);
        for hwnd in [Hwnd(0), closed] {
            assert!(adopt(hwnd, WindowMode::Passive, Some(SurfaceKind::Guide)).is_err());
            assert!(set_mode(hwnd, WindowMode::Interactive).is_err());
            assert!(try_show(hwnd).is_err());
            assert!(surface(hwnd).is_none());
            assert!(!refuses_focus(to_hwnd(hwnd)));
            place(
                hwnd,
                PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
            );
            assert!(!has_deferred());
            forget(hwnd);
            forget(hwnd);
        }
    }

    #[test]
    fn another_thread_cannot_change_the_style_before_subclassing_fails() {
        use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};

        let h = hidden_test_window();
        let hwnd = h.hwnd();
        let worker = std::thread::spawn(move || adopt(hwnd, WindowMode::Passive, None).is_err());
        while !worker.is_finished() {
            // SAFETY: 이 스레드로 동기 전송된 메시지를 처리한다. 출력 버퍼는 호출 동안 유효하다.
            let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
            std::thread::yield_now();
        }
        let failed = worker.join().unwrap();
        let changed = refuses_focus(h.0);
        assert!(failed);
        assert!(!changed, "다른 스레드가 WS_EX_NOACTIVATE를 설정했다");
    }

    #[test]
    fn worker_cannot_keep_a_deferred_move_after_the_owner_destroys_the_window() {
        let h = hidden_test_window();
        let hwnd = h.hwnd();
        adopt(hwnd, WindowMode::Passive, Some(SurfaceKind::Guide)).unwrap();
        let rect = outer_rect(hwnd).unwrap();
        let (placed, registered) = std::sync::mpsc::channel();
        let (destroyed, closed) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            place(hwnd, rect);
            placed.send(()).unwrap();
            closed.recv().unwrap();
            has_deferred()
        });
        registered.recv().unwrap();
        drop(h);
        destroyed.send(()).unwrap();
        assert!(!worker.join().unwrap());
    }

    #[test]
    fn worker_cannot_move_or_shrink_a_ui_window() {
        use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};

        let h = hidden_test_window();
        let hwnd = h.hwnd();
        let original = outer_rect(hwnd).unwrap();
        let worker = std::thread::spawn(move || {
            let placed = place_now(
                hwnd,
                PhysicalRect {
                    width: 123,
                    ..original
                },
            );
            hide(hwnd);
            assert_eq!(try_show(hwnd).unwrap_err().code(), E_ACCESSDENIED);
            assert_eq!(
                exclude_from_capture(hwnd, false).unwrap_err().code(),
                E_ACCESSDENIED
            );
            placed
        });
        while !worker.is_finished() {
            // SAFETY: 동기식 창 메시지에 응답한다. 출력 버퍼는 이 호출 중 유효하다.
            let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
            std::thread::yield_now();
        }
        let placed = worker.join().unwrap();
        assert_eq!(outer_rect(hwnd), Some(original));
        assert_eq!(placed.unwrap_err().code(), E_ACCESSDENIED);
    }

    #[test]
    fn full_coordinate_range_does_not_wrap() {
        let rect = from_rect(RECT {
            left: i32::MIN,
            top: i32::MAX,
            right: i32::MAX,
            bottom: i32::MIN,
        });
        assert_eq!((rect.width, rect.height), (u32::MAX, 0));
    }

    #[test]
    fn oversized_placement_leaves_the_window_untouched() {
        let h = hidden_test_window();
        let hwnd = h.hwnd();
        let before = outer_rect(hwnd).unwrap();
        let result = place_now(
            hwnd,
            PhysicalRect {
                width: u32::MAX,
                ..before
            },
        );
        let after = outer_rect(hwnd);
        assert!(result.is_err(), "{result:?}");
        assert_eq!(after, Some(before));
    }

    #[test]
    fn closing_during_a_move_cancels_the_rest_of_its_batch() {
        unsafe extern "system" fn on_move(
            h: HWND,
            message: u32,
            w: WPARAM,
            l: LPARAM,
            _: usize,
            next: usize,
        ) -> LRESULT {
            if message == windows::Win32::UI::WindowsAndMessaging::WM_WINDOWPOSCHANGED {
                forget(Hwnd(next as isize));
            }
            // SAFETY: 호출받은 인자를 그대로 전달한다.
            unsafe { DefSubclassProc(h, message, w, l) }
        }
        let first = hidden_test_window();
        let next = hidden_test_window();
        let a = first.hwnd();
        let b = next.hwnd();
        let before = outer_rect(b).unwrap();
        let target = PhysicalRect {
            width: 123,
            ..before
        };
        // SAFETY: 콜백에는 같은 스레드에서 만든 두 번째 창의 값만 넘긴다.
        assert!(unsafe { SetWindowSubclass(first.0, Some(on_move), 3, b.0 as usize) }.as_bool());
        place(a, target);
        place(b, target);
        flush_deferred();
        let after = (outer_rect(a), outer_rect(b));
        assert_eq!(after, (Some(target), Some(before)));
        assert!(!has_deferred());
    }

    #[test]
    fn only_the_front_interactive_acquire_keeps_paste_on_click() {
        use exile_core::input::scene::Scene;
        let windows = [hidden_test_window(), hidden_test_window()];
        let [acquire, alarm] = windows.each_ref().map(TestWindow::hwnd);
        for (hwnd, kind) in [(acquire, SurfaceKind::Acquire), (alarm, SurfaceKind::Alarm)] {
            adopt(hwnd, WindowMode::Interactive, Some(kind)).unwrap();
            try_show(hwnd).unwrap();
        }
        let click = || {
            let a = surface(acquire).unwrap();
            let b = surface(alarm).unwrap();
            let at = a.rect.center();
            assert!(b.rect.contains(at));
            Scene::new(vec![a, b]).acquire_passes(at, true)
        };
        let covered = click();
        set_mode(alarm, WindowMode::Passive).unwrap();
        let through = click();
        set_mode(alarm, WindowMode::Interactive).unwrap();
        try_show(acquire).unwrap();
        let front = click();
        assert!(!covered);
        assert!(through && front);
    }

    #[test]
    fn shown_surfaces_follow_raises_moves_and_hiding() {
        let game = hidden_test_window();
        let note = hidden_test_window();
        let sheet = hidden_test_window();
        let a = note.hwnd();
        let b = sheet.hwnd();
        adopt(a, WindowMode::Passive, Some(SurfaceKind::StickyNote)).unwrap();
        adopt(b, WindowMode::Interactive, Some(SurfaceKind::CheatSheet)).unwrap();
        assert!(surface(a).is_none());
        try_show(game.hwnd()).unwrap();
        try_show(a).unwrap();
        try_show(b).unwrap();
        let behind = surface(a);
        let front = surface(b);
        assert!(!behind.unwrap().interactive);
        assert!(front.unwrap().interactive);
        set_mode(a, WindowMode::Interactive).unwrap();
        assert!(surface(a).unwrap().interactive);
        hide(b);
        let hidden = surface(b);
        try_show(a).unwrap();
        let raised = surface(a);
        let rect = PhysicalRect {
            x: 100,
            y: 80,
            width: 15,
            height: 22,
        };
        place_now(b, rect).unwrap();
        try_show(b).unwrap();
        let shown = surface(b);
        forget(b);
        let closed = surface(b);
        forget(a);
        forget(game.hwnd());
        assert!(front.is_some(), "shown cheat sheet missing");
        let (behind, front, raised, shown) = (
            behind.unwrap(),
            front.unwrap(),
            raised.unwrap(),
            shown.unwrap(),
        );
        assert!(
            behind.raised < front.raised
                && front.raised < raised.raised
                && raised.raised < shown.raised
        );
        use exile_core::input::scene::{Scene, Wheel, WheelTo};
        let at = behind.rect.center();
        let page = Surface {
            wheel: Wheel::Note { index: 0 },
            ..behind
        };
        assert!(front.rect.contains(at));
        assert_eq!(Scene::new(vec![front, page]).wheel(at), WheelTo::Pass);
        assert_eq!(
            Scene::new(vec![
                Surface {
                    raised: raised.raised,
                    ..page
                },
                front
            ])
            .wheel(at),
            WheelTo::Note {
                id: page.id,
                index: 0
            }
        );
        assert_eq!(raised.id, behind.id);
        assert_ne!(shown.id, front.id);
        assert_eq!(shown.rect, rect);
        assert_eq!(shown.id.kind, SurfaceKind::CheatSheet);
        assert!(hidden.is_none() && closed.is_none());
    }

    #[test]
    fn a_window_that_takes_over_a_place_is_really_there() {
        use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDNEXT, GetWindow};
        let native: [TestWindow; 5] = std::array::from_fn(|_| hidden_test_window());
        let [back, old, front, top, new] = native.each_ref().map(TestWindow::hwnd);
        for hwnd in [back, old, front, top, new] {
            adopt(hwnd, WindowMode::Passive, Some(SurfaceKind::Stash)).unwrap();
        }
        for hwnd in [back, old, front, top] {
            try_show(hwnd).unwrap();
        }
        let before = surface(old).unwrap();
        hide(old);
        try_show_at(new, Some(before.raised)).unwrap();
        let after = surface(new).unwrap();
        let recorded = {
            let mut shown = [back, front, top, new].map(|h| (surface(h).unwrap().raised, h.0));
            shown.sort_unstable();
            shown.map(|(_, h)| h)
        };
        // 다른 프로그램의 창이 사이에 있어도 이 시험의 창끼리 순서만 본다.
        let mut seen: Vec<_> = std::iter::successors(Some(native[3].0), |&h| {
            // SAFETY: 핸들은 값으로만 넘기며, 그사이 닫힌 창이면 오류를 돌려준다.
            unsafe { GetWindow(h, GW_HWNDNEXT) }.ok()
        })
        .take(10_000)
        .map(|h| h.0 as isize)
        .filter(|h| recorded.contains(h))
        .collect();
        seen.reverse();
        assert_eq!(recorded, [back, new, front, top].map(|h| h.0));
        assert_eq!(seen, recorded, "실제 창 순서");
        assert_eq!(after.raised, before.raised);
        assert_ne!(after.id, before.id);
    }

    #[test]
    fn opens_count_what_the_user_opened_and_not_what_comes_back() {
        std::thread::spawn(|| {
            let native = [(); 6].map(|()| hidden_test_window());
            let [guide, search, sheet, cut, oils, strip] = native.each_ref().map(TestWindow::hwnd);
            for (hwnd, kind) in [
                (guide, SurfaceKind::Guide),
                (search, SurfaceKind::Search),
                (sheet, SurfaceKind::CheatSheet),
                (cut, SurfaceKind::GemCut),
                (oils, SurfaceKind::Anoints),
                (strip, SurfaceKind::Anoints),
            ] {
                adopt(hwnd, WindowMode::Interactive, Some(kind)).unwrap();
            }
            take_counts();
            for hwnd in [guide, search, sheet, cut, oils, strip, sheet] {
                try_show(hwnd).unwrap();
            }
            // Alt로 잠깐 숨긴 창과 게임으로 돌아온 가이드는 다시 보일 뿐이고, 검색 메뉴는 새로 연 것이다.
            for hwnd in [guide, cut, search] {
                hide(hwnd);
                try_show(hwnd).unwrap();
            }
            let counts = take_counts();
            let opened = [
                ("Anoints", 1),
                ("CheatSheet", 1),
                ("GemCut", 1),
                ("Search", 2),
            ];
            assert_eq!(
                counts,
                SafetyCounts {
                    overlay_shows: 9,
                    opened: opened.map(|(kind, n)| (kind.to_owned(), n)).into(),
                    ..Default::default()
                }
            );
            assert_eq!(take_counts(), SafetyCounts::default());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn only_overlays_refuse_focus() {
        let h = hidden_test_window();
        let settings = refuses_focus(h.0);
        adopt(h.hwnd(), WindowMode::Interactive, None).unwrap();
        let overlay = refuses_focus(h.0);
        assert!(!settings && overlay);
    }

    #[test]
    fn settings_close_refuses_to_activate_window_owned_by_another_pid() {
        let h = hidden_test_window();
        let activated = activate_game_after_settings(h.hwnd(), std::process::id().wrapping_add(1));
        assert!(!activated);
    }

    #[test]
    fn a_hidden_settings_window_keeps_its_size() {
        let h = hidden_test_window();
        let hwnd = h.hwnd();
        let rect = PhysicalRect {
            x: 40,
            y: 50,
            width: 900,
            height: 700,
        };
        place_now(hwnd, rect).unwrap();
        hide_settings_window(hwnd);
        let hidden = outer_rect(hwnd);
        assert_eq!(hidden, Some(rect));
    }

    #[test]
    fn hide_discards_deferred_placement() {
        std::thread::spawn(|| {
            let window = hidden_test_window();
            let hwnd = window.hwnd();
            place(
                hwnd,
                PhysicalRect {
                    x: 10,
                    y: 20,
                    width: 300,
                    height: 200,
                },
            );
            assert!(has_deferred());
            hide(hwnd);
            assert!(!has_deferred());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_queued_move_cannot_outlive_a_window_without_overlay_styles() {
        let window = hidden_test_window();
        let hwnd = window.hwnd();
        let rect = outer_rect(hwnd).unwrap();
        // SAFETY: 이 스레드가 만든 창에서 포인터가 없는 메시지의 결과만 비교한다.
        let activation = || unsafe { SendMessageW(window.0, WM_MOUSEACTIVATE, None, None) };
        let before = activation();
        place(hwnd, rect);
        place(hwnd, rect);
        assert!(has_deferred());
        assert_eq!(activation(), before);
        drop(window);
        assert!(!has_deferred());
    }

    thread_local! {
        static ON_MESSAGE: Cell<Option<fn(Hwnd)>> = const { Cell::new(None) };
        static ACTION_RAN: Cell<bool> = const { Cell::new(false) };
    }

    fn after_message(window: &TestWindow, message: u32, action: fn(Hwnd)) {
        unsafe extern "system" fn once(
            hwnd: HWND,
            message: u32,
            wp: WPARAM,
            lp: LPARAM,
            id: usize,
            expected: usize,
        ) -> LRESULT {
            // SAFETY: 같은 서브클래스 체인에 받은 인자를 전달한다.
            let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
            if message as usize == expected {
                crate::ffi_callback(|| {
                    if let Some(action) = ON_MESSAGE.take() {
                        // SAFETY: 설치할 때 사용한 콜백과 ID로 현재 창에서만 제거한다.
                        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(once), id) };
                        action(Hwnd::from_native(hwnd));
                        ACTION_RAN.set(true);
                    }
                });
            }
            result
        }
        ON_MESSAGE.set(Some(action));
        ACTION_RAN.set(false);
        // SAFETY: 현재 스레드의 창에 메시지 번호만 저장한다.
        assert!(unsafe { SetWindowSubclass(window.0, Some(once), 7, message as usize) }.as_bool());
    }

    fn reschedule(hwnd: Hwnd) {
        place(
            hwnd,
            PhysicalRect {
                x: 0,
                y: 0,
                width: 123,
                height: 100,
            },
        );
    }

    #[test]
    fn a_reentrant_move_during_final_destruction_is_discarded() {
        for installed_last in [false, true] {
            let window = hidden_test_window();
            if !installed_last {
                after_message(&window, WM_NCDESTROY, reschedule);
            }
            adopt(window.hwnd(), WindowMode::Passive, None).unwrap();
            place(window.hwnd(), outer_rect(window.hwnd()).unwrap());
            if installed_last {
                after_message(&window, WM_NCDESTROY, reschedule);
            }
            drop(window);
            assert!(ACTION_RAN.get());
            assert!(!has_deferred(), "installed_last={installed_last}");
        }
    }

    #[test]
    fn a_stale_queue_entry_cannot_move_a_different_window_with_the_same_numeric_handle() {
        let old = hidden_test_window();
        let replacement = hidden_test_window();
        let new = replacement.hwnd();
        let before = outer_rect(new).unwrap();
        reschedule(old.hwnd());
        // 숫자 핸들만 재사용된 상황을 만든다. 새 창에는 옛 예약의 서브클래스가 없다.
        let (_, pending) = DEFERRED.with_borrow(|queue| queue[0]);
        drop(old);
        DEFERRED.with_borrow_mut(|queue| queue.push((new, pending)));
        flush_deferred();
        assert_eq!(outer_rect(new), Some(before));
        assert!(!has_deferred());
        reschedule(new);
        flush_deferred();
        assert_eq!(outer_rect(new).unwrap().width, 123);
    }

    #[test]
    fn a_reentrant_move_during_hide_cannot_resize_the_hidden_window() {
        use windows::Win32::UI::WindowsAndMessaging::WM_WINDOWPOSCHANGED;
        let window = hidden_test_window();
        let hwnd = window.hwnd();
        after_message(&window, WM_WINDOWPOSCHANGED, reschedule);
        hide(hwnd);
        assert!(ACTION_RAN.get());
        assert!(!has_deferred());
        flush_deferred();
        assert_eq!(outer_rect(hwnd).unwrap().width, 1);
        reschedule(hwnd);
        flush_deferred();
        assert_eq!(outer_rect(hwnd).unwrap().width, 123);
    }

    #[test]
    fn hiding_one_window_cannot_cancel_a_different_windows_pending_move() {
        use windows::Win32::UI::WindowsAndMessaging::WM_WINDOWPOSCHANGED;
        let other = hidden_test_window();
        let window = hidden_test_window();
        reschedule(other.hwnd());
        after_message(&window, WM_WINDOWPOSCHANGED, reschedule);
        hide(window.hwnd());
        assert!(ACTION_RAN.get());
        assert!(has_deferred());
        flush_deferred();
        assert_eq!(outer_rect(window.hwnd()).unwrap().width, 1);
        assert_eq!(outer_rect(other.hwnd()).unwrap().width, 123);
        assert!(!has_deferred());
    }

    #[test]
    fn a_reentrant_hide_during_show_cannot_publish_a_hook_surface() {
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindowVisible, WM_SHOWWINDOW, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING,
        };
        for message in [WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING, WM_SHOWWINDOW] {
            let window = hidden_test_window();
            let hwnd = window.hwnd();
            adopt(hwnd, WindowMode::Interactive, Some(SurfaceKind::Search)).unwrap();
            after_message(&window, message, hide);
            let result = try_show(hwnd);
            assert!(ACTION_RAN.get(), "message={message:#x}");
            assert!(result.is_err(), "{result:?}, surface={:?}", surface(hwnd));
            assert!(surface(hwnd).is_none());
            // SAFETY: 이 스레드가 소유한 시험 창의 표시 여부만 확인한다.
            let visible = unsafe { IsWindowVisible(window.0) }.as_bool();
            assert!(!visible, "message={message:#x}");
            try_show(hwnd).unwrap();
            assert!(surface(hwnd).is_some());
        }
    }

    #[test]
    fn a_new_show_after_a_nested_hide_keeps_its_own_surface() {
        use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, WM_WINDOWPOSCHANGED};
        let window = hidden_test_window();
        let hwnd = window.hwnd();
        adopt(hwnd, WindowMode::Interactive, Some(SurfaceKind::Search)).unwrap();
        after_message(&window, WM_WINDOWPOSCHANGED, |hwnd| {
            hide(hwnd);
            reschedule(hwnd);
            try_show(hwnd).unwrap();
        });
        let outer = try_show(hwnd);
        assert!(ACTION_RAN.get());
        assert!(outer.is_err());
        // SAFETY: 이 스레드가 소유한 시험 창의 표시 여부만 확인한다.
        assert!(unsafe { IsWindowVisible(window.0) }.as_bool());
        flush_deferred();
        assert_eq!(surface(hwnd).unwrap().rect.width, 123);
        assert_eq!(take_counts().overlay_shows, 1);
    }

    #[test]
    fn native_destroy_can_run_after_the_overlay_queues_have_been_dropped() {
        use std::sync::mpsc;
        use std::time::Duration;

        struct LastWindow {
            window: Option<TestWindow>,
            result: mpsc::Sender<(bool, bool)>,
        }
        impl Drop for LastWindow {
            fn drop(&mut self) {
                let gone = OVERLAYS.try_with(|_| ()).is_err() && DEFERRED.try_with(|_| ()).is_err();
                if let Some(window) = self.window.take() {
                    let hwnd = window.hwnd();
                    drop(window);
                    let _ = self.result.send((gone, outer_rect(hwnd).is_none()));
                }
            }
        }
        thread_local! {
            static LAST: RefCell<Option<LastWindow>> = const { RefCell::new(None) };
        }
        let (result, observed) = mpsc::channel();
        std::thread::spawn(move || {
            let window = hidden_test_window();
            let hwnd = window.hwnd();
            LAST.set(Some(LastWindow {
                window: Some(window),
                result,
            }));
            adopt(hwnd, WindowMode::Passive, Some(SurfaceKind::Guide)).unwrap();
            place(hwnd, outer_rect(hwnd).unwrap());
            assert!(has_deferred());
        })
        .join()
        .unwrap();
        assert_eq!(
            observed.recv_timeout(Duration::from_secs(2)).unwrap(),
            (true, true)
        );
    }

    #[test]
    fn native_destroy_forgets_overlay_and_deferred_placement() {
        let h = hidden_test_window();
        let hwnd = h.hwnd();
        adopt(hwnd, WindowMode::Passive, Some(SurfaceKind::Guide)).unwrap();
        place(hwnd, outer_rect(hwnd).unwrap());
        let registered = || {
            (
                OVERLAYS.with_borrow(|windows| windows.iter().any(|w| w.hwnd == hwnd)),
                DEFERRED.with_borrow(|queue| queue.iter().any(|(queued, _)| *queued == hwnd)),
            )
        };
        assert_eq!(registered(), (true, true));
        drop(h);
        assert_eq!(registered(), (false, false));
    }

    #[test]
    fn subclass_blocks_activation_and_reinstalls_cleanly() {
        std::thread::spawn(|| {
            for _ in 0..2 {
                let h = hidden_test_window();
                let hwnd = h.hwnd();
                adopt(hwnd, WindowMode::Interactive, None).unwrap();
                adopt(hwnd, WindowMode::Interactive, None).unwrap();
                place(hwnd, outer_rect(hwnd).unwrap());
                assert_eq!(
                    // SAFETY: 이 스레드가 만든 창이고, 이 메시지는 포인터를 쓰지 않는다.
                    unsafe { SendMessageW(h.0, WM_MOUSEACTIVATE, None, None) },
                    LRESULT(MA_NOACTIVATE as isize),
                );
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn settings_presses_still_reach_the_window_and_the_subclass_goes_away_with_it() {
        std::thread::spawn(|| {
            for _ in 0..2 {
                let h = hidden_test_window();
                commit_composition_on_press(h.0);
                commit_composition_on_press(h.0);
                // SAFETY: 이 스레드가 만든 창이고, 이 메시지들은 포인터를 쓰지 않는다.
                unsafe {
                    for message in [WM_LBUTTONDOWN, WM_NCLBUTTONDOWN, WM_ACTIVATE] {
                        SendMessageW(h.0, message, None, None);
                    }
                }
            }
        })
        .join()
        .unwrap();
    }
}
