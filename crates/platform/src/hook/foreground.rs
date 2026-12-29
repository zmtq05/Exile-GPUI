use std::panic::catch_unwind;
use std::sync::atomic::Ordering;

use exile_core::input::Mode;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_DESKTOPSWITCH, UnhookWindowsHookEx};

use super::dispatch::{HookEvent, KEY_SLOTS, KeySync, ModifierSample};
use super::keyboard::{async_key_down, drain_missed_keys, physical_modifier_sides, rearm_deadline};
use super::mode::{end_mode, load_mode, mode_from_token, sync_mode, sync_tree_alt};
use super::mouse::{mouse_button_down, remove_mouse_hook};
use super::state::{State, with_state};
use super::thread::{install_hook, record_key_install, tick_ms};

pub(super) fn watchdog(s: &mut State) {
    drain_missed_keys(s, tick_ms());
    s.event_retry.flush(&s.tx, s.game_foreground);
    if !s.game_foreground {
        return;
    }
    if s.keyboard_reinstall_due(tick_ms()) {
        reinstall(s, physical_modifier_sides, KeySync::Recovery);
    }
}

pub(super) fn reconcile_keyboard(
    s: &mut State,
    modifiers: ModifierSample,
    mut is_down: impl FnMut(u16) -> Option<bool>,
    now: u32,
    sync: KeySync,
) {
    drain_missed_keys(s, now);
    let was_alt_held = s.dispatcher.alt_held();
    s.dispatcher.sync_modifiers(modifiers);
    if s.dispatcher.modifier_down(0x1d) == Some(false) {
        super::keyboard::PHYSICAL_LCTRL.set(false);
    }
    for index in 0..KEY_SLOTS as u16 {
        let Some(down) = s.dispatcher.modifier_down(index).or_else(|| is_down(index)) else {
            continue;
        };
        let passed = s.dispatcher.is_passed(index);
        let held = !s.dispatcher.is_fresh(index);
        let action = s.dispatcher.reconcile_key(index, down, sync);
        if held && s.dispatcher.is_fresh(index) {
            // 막은 키는 누르고 있어도 뗀 것으로 읽혀, 놓친 뗌인지 알 수 없다. 뒤에 올 뗌은 게임으로 간다.
            let count = if passed {
                &s.stats.releases_recovered
            } else {
                &s.stats.keys_consumed
            };
            count.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(action) = action {
            s.emit_action(action, now);
        }
    }
    sync_tree_alt(s, now);
    s.sync_gem_cut_alt(was_alt_held);
}

fn reconcile_input(s: &mut State, modifiers: ModifierSample, sync: KeySync) {
    reconcile_keyboard(s, modifiers, async_key_down, tick_ms(), sync);
    // 훅이 차단한 누름은 GetAsyncKeyState에 안 잡힐 수 있어 트리에서는 마우스 훅 복구 때만 정리한다.
    if load_mode(&s.controls.mode) != Mode::Tree {
        let _ = s
            .tree_mouse
            .reconcile_held_buttons(false, mouse_button_down);
    }
    rearm_deadline(s);
}

pub(super) fn reinstall(
    s: &mut State,
    modifier_sides: impl FnOnce() -> ModifierSample,
    sync: KeySync,
) {
    s.cancel_tap_holds(tick_ms());
    // 핸들이 남아 있어도 Windows가 훅을 이미 제거했을 수 있다.
    let had_hook = s.hook.take().is_some_and(|hook| {
        // SAFETY: 우리가 건 훅이다.
        unsafe { UnhookWindowsHookEx(hook) }.is_ok()
    });
    s.last_reinstall_ms = tick_ms();
    match install_hook() {
        Ok(hook) => {
            s.hook = Some(hook);
            s.retry_install = false;
            // 비활성 데스크톱에서도 GetAsyncKeyState가 0을 반환할 수 있다.
            if (s.foreground_pid)() == Some(s.target_pid) {
                let sync = if had_hook { sync } else { KeySync::Recovery };
                reconcile_input(s, modifier_sides(), sync);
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
    event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let _ = catch_unwind(|| {
        // 지연된 WinEvent의 HWND는 이미 갱신한 전경 상태를 되돌릴 수 있다.
        with_state(|s| {
            // 보안 데스크톱에서는 전경 이탈 알림이나 키 뗌을 놓칠 수 있다.
            if event == EVENT_SYSTEM_DESKTOPSWITCH {
                s.watched_foreground_pid = None;
            }
            watch_foreground(s, false);
        });
    });
}

pub(super) fn watch_foreground(s: &mut State, polling: bool) {
    let pid = (s.foreground_pid)();
    let previous = s.watched_foreground_pid;
    let was_game = s.game_foreground;
    let game = pid == Some(s.target_pid);
    if polling && previous == pid && was_game == game {
        return;
    }
    if previous != pid && pid == Some(std::process::id()) && (s.overlay_in_front)() {
        s.stats.focus_taken.fetch_add(1, Ordering::Relaxed);
    }
    set_foreground(s, game);
    s.watched_foreground_pid = pid;
    if pid.is_some()
        && (was_game || (!game && (previous.is_none() || previous == Some(s.target_pid))))
    {
        let sync = if previous.is_none() {
            KeySync::Recovery
        } else {
            KeySync::Foreground
        };
        reconcile_input(s, physical_modifier_sides(), sync);
        if !game && !s.controls.any_menu_requested() {
            remove_mouse_hook(s);
        }
    }
}

pub(super) fn set_foreground(s: &mut State, game: bool) {
    set_foreground_with(s, game, |s, sync| {
        reinstall(s, physical_modifier_sides, sync)
    });
}

pub(super) fn refresh_foreground(s: &mut State) -> bool {
    let pid = (s.foreground_pid)();
    set_foreground(s, pid == Some(s.target_pid));
    pid.is_some()
}

pub(super) fn set_foreground_with(
    s: &mut State,
    game: bool,
    on_return: impl FnOnce(&mut State, KeySync),
) {
    if game == s.game_foreground {
        return;
    }
    let recovering = s.event_retry.foreground_pending();
    s.game_foreground = game;
    if !game {
        s.event_retry.lost_foreground();
        let token = s.controls.mode.load(Ordering::Acquire);
        if mode_from_token(token) != Mode::Default {
            end_mode(s, token);
        } else if !s.controls.any_menu_requested() {
            remove_mouse_hook(s);
        }
    }
    s.pending_key_taps.clear();
    s.dispatcher.reset();
    rearm_deadline(s);
    if !recovering || s.event_retry.foreground_pending() {
        s.emit(HookEvent::Foreground(game));
    }
    if game {
        on_return(
            s,
            if s.watched_foreground_pid.is_none() {
                KeySync::Recovery
            } else {
                KeySync::Foreground
            },
        );
    }
}
