use std::panic::catch_unwind;
use std::sync::atomic::Ordering;

use exile_core::input::Mode;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, UnhookWindowsHookEx};

use super::dispatch::{ForegroundRetry, HookEvent};
use super::keyboard::{async_key_down, physical_modifier_sides, rearm_deadline};
use super::mode::{end_mode, mode_from_token, sync_mode};
use super::mouse::{menu_needs_mouse, remove_mouse_hook};
use super::state::{State, with_state};
use super::thread::{SILENCE_LIMIT_MS, install_hook, record_key_install, tick_ms};

/// 마지막 입력 후 10초라는 원래 규칙만 쓰면 재설치 직후에도 곧바로 또 걸리므로, 마지막 재설치 시각도 함께 봐서 둘 중 더 최근 것으로부터 10초가 지났을 때만 다시 건다.
pub(super) fn watchdog(s: &mut State) {
    s.foreground_retry.flush(&s.tx, s.game_foreground);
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

/// 키 훅을 다시 걸고 통과한 키의 놓친 뗌을 정리한다. 실패하면 다음 감시 주기에 다시 시도한다.
/// `WH_KEYBOARD_LL`·`WH_MOUSE_LL`이 차단한 누름은 `GetAsyncKeyState`에 기록되지 않는다.
/// 차단된 키·트리 버튼은 소유권을 유지하며, 뗌을 놓쳤으면 다음 누름의 뗌에서 해제한다.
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
            // 지금 걸려 있으니 지난 실패는 현재 상태가 아니다.
            record_key_install(&s.stats, None);
        }
        Err(e) => {
            // Win32 오류는 `HRESULT_FROM_WIN32`로 감싸여 있어 아래 16비트가 `GetLastError` 값이다.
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

/// 전경 알림을 받을 수 없으면 입력·기한을 판정하기 전에 PID를 확인한다.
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
    let recovering = s.foreground_retry != ForegroundRetry::None;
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
    // 모드 종료를 알리는 동안 이미 전경 상태를 복구했을 수 있다.
    if !recovering || s.foreground_retry != ForegroundRetry::None {
        s.emit(HookEvent::Foreground(game));
    }
    if game {
        reinstall(s, modifier_sides);
    }
}
