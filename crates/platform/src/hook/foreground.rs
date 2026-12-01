use std::panic::catch_unwind;
use std::sync::atomic::Ordering;

use exile_core::input::Mode;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, UnhookWindowsHookEx};

use super::dispatch::HookEvent;
use super::keyboard::{async_key_down, physical_modifier_sides, rearm_deadline};
use super::mode::{end_mode, mode_from_token, sync_mode};
use super::mouse::{menu_needs_mouse, remove_mouse_hook};
use super::state::{State, with_state};
use super::thread::{SILENCE_LIMIT_MS, install_hook, record_key_install, tick_ms};

pub(super) fn watchdog(s: &mut State) {
    s.event_retry.flush(&s.tx, s.game_foreground);
    if !s.game_foreground {
        return;
    }
    s.flush_hint_release();
    let now = tick_ms();
    let last = s.stats.last_event_ms.load(Ordering::Relaxed);
    let quiet = now
        .wrapping_sub(last)
        .min(now.wrapping_sub(s.last_reinstall_ms));
    if s.retry_install || quiet >= SILENCE_LIMIT_MS {
        reinstall(s, physical_modifier_sides);
    }
}

pub(super) fn reinstall(s: &mut State, modifier_sides: impl FnOnce() -> [u8; 4]) {
    s.cancel_tap_holds(tick_ms());
    if let Some(hook) = s.hook.take() {
        // SAFETY: 우리가 건 훅이다.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }
    s.last_reinstall_ms = tick_ms();
    match install_hook() {
        Ok(hook) => {
            s.hook = Some(hook);
            s.retry_install = false;
            s.dispatcher.sync_modifiers(modifier_sides());
            // 비활성 데스크톱에서도 GetAsyncKeyState가 0을 반환할 수 있다.
            if (s.foreground_pid)() == Some(s.target_pid) {
                s.dispatcher
                    .reconcile_released_keys(|index| async_key_down(index) == Some(false));
            }
            s.stats.reinstalls.fetch_add(1, Ordering::Relaxed);
            record_key_install(&s.stats, None);
        }
        Err(e) => {
            let code = e.code().0 as u32 & 0xFFFF;
            record_key_install(&s.stats, Some(code));
            s.retry_install = true;
        }
    }
    sync_mode(s);
}

pub(super) unsafe extern "system" fn foreground_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let _ = catch_unwind(|| {
        let mut pid = 0u32;
        if !hwnd.is_invalid() {
            // SAFETY: 잘못된 창이어도 안전하다. `pid`는 쓸 수 있는 자리다.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        }
        with_state(|s| set_foreground(s, pid != 0 && pid == s.target_pid));
    });
}

pub(super) fn set_foreground(s: &mut State, game: bool) {
    set_foreground_with(s, game, physical_modifier_sides);
}

pub(super) fn refresh_foreground(s: &mut State) -> bool {
    if !s.win_event.is_invalid() {
        return true;
    }
    let pid = (s.foreground_pid)();
    set_foreground(s, pid == Some(s.target_pid));
    pid.is_some()
}

pub(super) fn set_foreground_with(
    s: &mut State,
    game: bool,
    modifier_sides: impl FnOnce() -> [u8; 4],
) {
    if game == s.game_foreground {
        return;
    }
    let recovering = s.event_retry.foreground_pending();
    s.game_foreground = game;
    if !game {
        let token = s.controls.mode.load(Ordering::Acquire);
        if mode_from_token(token) != Mode::Default {
            end_mode(s, token);
        } else if !menu_needs_mouse(s) {
            remove_mouse_hook(s);
        }
    }
    s.pending_key_taps.clear();
    s.pending_hint_release = None;
    s.dispatcher.reset();
    rearm_deadline(s);
    if !recovering || s.event_retry.foreground_pending() {
        s.emit(HookEvent::Foreground(game));
    }
    if game {
        reinstall(s, modifier_sides);
    }
}
