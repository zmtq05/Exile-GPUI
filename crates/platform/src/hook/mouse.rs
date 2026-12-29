use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Mode, scene::WheelTo};
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HHOOK, MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN,
};

use super::dispatch::{HookEvent, modifier_bits_from_sides};
use super::foreground::refresh_foreground;
use super::keyboard::{physical_modifier_sides, queue_key_tap};
use super::mode::{end_mode, load_mode, mode_from_token, refresh_wheel, wheel_epoch};
use super::state::{PendingTap, State, with_state};
use super::thread::tick_ms;
use super::wheel::{MouseButton, MouseEvent, TreeMouse};
use crate::INPUT_MARK;

pub(super) fn publish_mouse_state(s: &State) {
    let bits = u8::from(s.mouse_hook.is_some()) | (u8::from(s.wheel.is_some()) << 1);
    s.stats.mouse_state.store(bits, Ordering::Release);
}

pub(super) fn unhook_mouse(hook: HHOOK) {
    // SAFETY: 이 스레드가 설치한 훅을 한 번만 해제한다.
    let _ = unsafe { UnhookWindowsHookEx(hook) };
}

fn wheel_watch_needs_mouse(s: &State) -> bool {
    s.game_foreground && s.controls.scene_active.load(Ordering::Acquire)
}

pub(super) fn overlay_needs_mouse(s: &State) -> bool {
    wheel_watch_needs_mouse(s)
        || (s.game_foreground
            && (s.dispatcher.stash_wheel() || s.controls.stash_tabs.load(Ordering::Acquire) != 0))
}

pub(super) fn remove_mouse_hook(s: &mut State) {
    if !s.tree_mouse.needs_hook(Mode::Default) && !overlay_needs_mouse(s) {
        uninstall_mouse_hook(s);
    }
    publish_mouse_state(s);
}

pub(super) fn uninstall_mouse_hook(s: &mut State) {
    if let Some(hook) = s.mouse_hook.take() {
        s.controls.clear_menu_ready();
        (s.unhook_mouse)(hook);
    }
}

pub(super) fn mouse_button_down(button: MouseButton) -> bool {
    let key = match button {
        MouseButton::Right => VK_RBUTTON,
        MouseButton::Middle => VK_MBUTTON,
    };
    // SAFETY: 물리 버튼의 상태를 상위 비트로 읽는다.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

pub(super) fn install_mouse_hook() -> windows::core::Result<HHOOK> {
    // SAFETY: 콜백은 훅 스레드의 메시지 루프에서 실행한다.
    unsafe { GetModuleHandleW(None) }.and_then(|module| unsafe {
        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), Some(HINSTANCE(module.0)), 0)
    })
}

pub(super) fn finish_mouse_install(
    s: &mut State,
    token: u64,
    result: windows::core::Result<HHOOK>,
) {
    match result {
        Ok(hook) => {
            s.mouse_hook = Some(hook);
            if mode_from_token(token) == Mode::Tree {
                s.tree_mouse.hook_installed();
            }
        }
        Err(_) => {
            if mode_from_token(token) == Mode::Tree {
                end_mode(s, token);
                return;
            }
        }
    }
    publish_mouse_state(s);
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let consumed = code == HC_ACTION as i32
        && catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: WH_MOUSE_LL의 HC_ACTION은 콜백이 끝날 때까지 유효한 MSLLHOOKSTRUCT를 넘긴다.
            unsafe { dispatch_mouse(wparam, lparam, || physical_modifier_sides().reported) }
        }))
        .unwrap_or(false);
    if consumed {
        return LRESULT(1);
    }
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
pub(super) fn handle_mouse(wparam: WPARAM, lparam: LPARAM) -> bool {
    handle_mouse_with_modifiers(wparam, lparam, || physical_modifier_sides().reported)
}

#[cfg(test)]
pub(super) fn handle_mouse_with_modifiers(
    wparam: WPARAM,
    lparam: LPARAM,
    physical: impl FnOnce() -> [u8; 4],
) -> bool {
    // SAFETY: 훅 테스트는 호출이 끝날 때까지 살아 있는 지역 변수의 주소를 넘긴다.
    unsafe { dispatch_mouse(wparam, lparam, physical) }
}

/// # Safety
/// `lparam`은 null이거나 호출이 끝날 때까지 읽을 수 있는 정렬된 MSLLHOOKSTRUCT의 주소여야 한다.
unsafe fn dispatch_mouse(
    wparam: WPARAM,
    lparam: LPARAM,
    physical: impl FnOnce() -> [u8; 4],
) -> bool {
    // SAFETY: 호출자가 구조체의 수명과 정렬을 보장하며 null은 아래에서 거른다.
    let Some(mouse) = (unsafe { (lparam.0 as *const MSLLHOOKSTRUCT).as_ref() }) else {
        return false;
    };
    let mut consumed = false;
    with_state(|s| {
        let now = tick_ms();
        s.last_mouse_callback_ms = now;
        if mouse.dwExtraInfo == INPUT_MARK {
            return;
        }
        let message = wparam.0 as u32;
        let point = PhysicalPoint {
            x: mouse.pt.x,
            y: mouse.pt.y,
        };
        if message != WM_MOUSEMOVE
            && !refresh_foreground(s)
            && !matches!(message, WM_RBUTTONUP | WM_MBUTTONUP)
        {
            return;
        }
        if message == WM_LBUTTONDOWN && s.game_foreground {
            if let Some(id) = s.controls.item_menu.outside(point) {
                s.emit(HookEvent::DismissItemMenu { id });
            }
            // 커서 표본 사이에 끝난 클릭도 누른 위치로 알리고 게임에 그대로 넘긴다.
            let id = s.controls.stash_tabs.load(Ordering::Acquire);
            if id != 0 && s.controls.stash_uncovered(point) {
                s.emit(HookEvent::Mouse(MouseEvent::StashPress { id, point }));
            }
        }
        if matches!(
            message,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        ) && s.game_foreground
            && let Some(id) = s.controls.escape_menu.outside(point)
        {
            s.emit(HookEvent::ClickOutsideWidget { id });
        }
        let token = s.observe_mode();
        let mode = mode_from_token(token);
        if let Some((button, down)) = match message {
            WM_RBUTTONDOWN => Some((MouseButton::Right, true)),
            WM_RBUTTONUP => Some((MouseButton::Right, false)),
            WM_MBUTTONDOWN => Some((MouseButton::Middle, true)),
            WM_MBUTTONUP => Some((MouseButton::Middle, false)),
            _ => None,
        } {
            let (blocked, event) = s.tree_mouse.on_button(
                button,
                down,
                mode == Mode::Tree && s.game_foreground,
                point,
                || {
                    (button != MouseButton::Middle || s.dispatcher.modifier_bits() == 0)
                        && s.event_retry
                            .accepts_input(&s.tx, &s.stats, s.game_foreground)
                },
            );
            if blocked {
                consumed = true;
                if let Some(event) = event {
                    s.emit(HookEvent::Mouse(event));
                }
            }
            if !down
                && !s.tree_mouse.needs_hook(load_mode(&s.controls.mode))
                && !s.controls.any_menu_requested()
            {
                remove_mouse_hook(s);
            }
            if blocked {
                return;
            }
        }
        if message == WM_MOUSEWHEEL && mode == Mode::Tree {
            let delta = (mouse.mouseData >> 16) as u16 as i16;
            if delta != 0 {
                let (blocked, event) =
                    TreeMouse::on_wheel(s.game_foreground, s.dispatcher.modifier_bits(), delta > 0);
                if blocked {
                    consumed = s
                        .event_retry
                        .accepts_input(&s.tx, &s.stats, s.game_foreground);
                    if consumed && let Some(event) = event {
                        s.emit(HookEvent::Mouse(event));
                    }
                    return;
                }
            }
        }
        if message == WM_MOUSEWHEEL
            && mode != Mode::Tree
            && s.game_foreground
            && s.dispatcher.stash_wheel()
        {
            let delta = (mouse.mouseData >> 16) as u16 as i16;
            let sides = physical();
            if modifier_bits_from_sides(sides) != exile_core::settings::Modifiers::CTRL {
                s.dispatcher.clear_stash_remainder();
                return;
            }
            let scan = s.dispatcher.stash_arrow(delta > 0);
            if delta != 0 && s.dispatcher.is_fresh(scan) {
                consumed = queue_key_tap(s, |dispatcher| {
                    let steps = dispatcher.stash_steps(delta);
                    (steps > 0).then_some(PendingTap::Stash { scan, steps })
                });
            }
            return;
        }
        if message == WM_MOUSEWHEEL && mode == Mode::Default && wheel_watch_needs_mouse(s) {
            let delta = (mouse.mouseData >> 16) as u16 as i16;
            if delta == 0 || s.dispatcher.modifier_bits() != 0 {
                return;
            }
            let up = delta > 0;
            let event = match s.controls.read_scene(&mut s.scene).wheel(point) {
                WheelTo::Pass => return,
                WheelTo::Note { id, index } => MouseEvent::NotepadWheel { id, index, up },
                WheelTo::Sets(id) => MouseEvent::LinksWheel { id, up },
            };
            consumed = s
                .event_retry
                .accepts_input(&s.tx, &s.stats, s.game_foreground);
            if consumed {
                s.emit(HookEvent::Mouse(event));
            }
            return;
        }
        if mode != Mode::Wheel {
            return;
        }
        if !s.game_foreground {
            return;
        }
        refresh_wheel(s, token, now);
        if matches!(message, WM_MOUSEWHEEL | WM_LBUTTONDOWN)
            && s.controls
                .read_scene(&mut s.scene)
                .passes_during_paste(point, message == WM_LBUTTONDOWN)
        {
            return;
        }
        match message {
            // Ctrl+휠(창고 탭 전환)처럼 수정키가 눌린 휠은 게임 조작이므로 넘긴다.
            WM_MOUSEWHEEL if s.dispatcher.modifier_bits() != 0 => {}
            WM_MOUSEWHEEL => {
                let up = (mouse.mouseData >> 16) as u16 as i16 > 0;
                let ready = s
                    .event_retry
                    .accepts_input(&s.tx, &s.stats, s.game_foreground);
                if let Some(gate) = &mut s.wheel {
                    consumed = gate
                        .try_wheel(up, now, wheel_epoch(token), |event| {
                            ready
                                && s.event_retry.emit(
                                    &s.tx,
                                    HookEvent::Mouse(event),
                                    &s.stats,
                                    s.game_foreground,
                                )
                        })
                        .unwrap_or(ready);
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => end_mode(s, token),
            _ => {}
        }
    });
    consumed
}
