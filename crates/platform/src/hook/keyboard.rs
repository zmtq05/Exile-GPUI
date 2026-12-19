use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::{mem, num::NonZeroU64};

use exile_core::input::{ActionKey, Mode};
use exile_core::settings::Modifiers;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VK_DECIMAL, VK_NUMPAD0, VK_PACKET,
    VK_PAUSE, VK_RCONTROL, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, KillTimer, LLKHF_EXTENDED, LLKHF_INJECTED,
    PostThreadMessageW, SetTimer, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use super::controls::AcquireDigits;
use super::dispatch::{
    CalibrationKey, ESC_SCAN, EscapeEffect, HookEvent, KeyEvent, StashKey, stash_key,
};
use super::foreground::refresh_foreground;
use super::mode::{end_mode, mode_from_token, next_token};
use super::state::{CalibrationPress, STATE, State};
use super::thread::{WM_REPLAY_KEY_TAPS, tick_ms};
use crate::INPUT_MARK;
use windows::Win32::System::Threading::GetCurrentThreadId;

pub(super) fn physical_modifier_sides() -> [u8; 4] {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
    };
    [
        (VK_LCONTROL, VK_RCONTROL),
        (VK_LSHIFT, VK_RSHIFT),
        (VK_LMENU, VK_RMENU),
        (VK_LWIN, VK_RWIN),
    ]
    .map(|(left, right)| unsafe {
        u8::from(GetAsyncKeyState(left.0.into()) < 0)
            | (u8::from(GetAsyncKeyState(right.0.into()) < 0) << 1)
    })
}

pub(super) fn scan_virtual_key(index: u16) -> u32 {
    let scan = u32::from(index & 0xff);
    let scan = if index & 0x100 != 0 {
        0xe000 | scan
    } else {
        scan
    };
    // SAFETY: 포인터 없이 스캔 코드만 조회한다.
    unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX) }
}

pub(super) fn async_key_down(index: u16) -> Option<bool> {
    let vk = scan_virtual_key(index);
    if vk == 0 {
        return None;
    }
    // 숫자 키패드는 Num Lock과 Shift에 따라 탐색 키나 숫자 키로 보고된다.
    // Pause도 확장 비트 없는 0x45로 들어올 수 있다.
    let alternate = match index {
        0x45 => Some(VK_PAUSE.0),
        0x47..=0x49 => Some(VK_NUMPAD0.0 + 7 + index - 0x47),
        0x4b..=0x4d => Some(VK_NUMPAD0.0 + 4 + index - 0x4b),
        0x4f..=0x51 => Some(VK_NUMPAD0.0 + 1 + index - 0x4f),
        0x52 => Some(VK_NUMPAD0.0),
        0x53 => Some(VK_DECIMAL.0),
        // 한국어 배열에서는 같은 확장 스캔 코드가 한자/한영 키로 매핑될 수 있다.
        0x11d => Some(VK_RCONTROL.0),
        0x138 => Some(VK_RMENU.0),
        _ => None,
    };
    // SAFETY: 가상 키의 현재 상태를 상위 비트로 읽는다.
    Some(unsafe {
        GetAsyncKeyState(vk as i32) < 0
            || alternate
                .is_some_and(|key| u32::from(key) != vk && GetAsyncKeyState(i32::from(key)) < 0)
    })
}

pub(super) unsafe extern "system" fn keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let consumed = code == HC_ACTION as i32
        && catch_unwind(AssertUnwindSafe(|| {
            handle_key(wparam, lparam, rearm_deadline)
        }))
        .unwrap_or(false);
    if consumed {
        return LRESULT(1);
    }
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

thread_local! {
    static MISSED_CALIBRATION_RELEASES: Cell<u8> = const { Cell::new(0) };
}

const CALIBRATION_SCANS: [u16; 7] = [0x14b, 0x14d, 0x148, 0x150, 0x1c, 0x11c, ESC_SCAN];
const _: () = const {
    assert!(CALIBRATION_SCANS.len() <= u8::BITS as usize);
};

pub(super) fn reconcile_calibration_keys(
    state: &mut State,
    mut is_down: impl FnMut(u16) -> Option<bool>,
) {
    for (pressed, scan) in state.calibration_pressed.iter_mut().zip(CALIBRATION_SCANS) {
        if *pressed != CalibrationPress::Up && is_down(scan) == Some(false) {
            *pressed = CalibrationPress::Up;
        }
    }
}

fn calibration_slot(index: u16) -> Option<usize> {
    CALIBRATION_SCANS.iter().position(|&scan| scan == index)
}

fn calibration_key(state: &mut State, event: KeyEvent) -> bool {
    let resize = state.dispatcher.modifier_bits() & Modifiers::SHIFT != 0;
    let Some(slot) = calibration_slot(event.index) else {
        return false;
    };
    let pressed = &mut state.calibration_pressed[slot];
    if !event.pressed {
        return match mem::take(pressed) {
            CalibrationPress::Up | CalibrationPress::Passed => false,
            CalibrationPress::Owned(_) => true,
        };
    }

    let active = NonZeroU64::new(state.controls.calibration_id()).filter(|_| state.game_foreground);
    let repeat = *pressed != CalibrationPress::Up;
    if !repeat {
        *pressed = active.map_or(CalibrationPress::Passed, CalibrationPress::Owned);
    }
    let owner = match *pressed {
        CalibrationPress::Up | CalibrationPress::Passed => return false,
        CalibrationPress::Owned(owner) => owner,
    };
    let key = match event.index {
        0x14b => CalibrationKey::Adjust {
            x: -1,
            y: 0,
            resize,
        },
        0x14d => CalibrationKey::Adjust { x: 1, y: 0, resize },
        0x148 => CalibrationKey::Adjust {
            x: 0,
            y: -1,
            resize,
        },
        0x150 => CalibrationKey::Adjust { x: 0, y: 1, resize },
        0x1c | 0x11c => CalibrationKey::Save,
        ESC_SCAN => CalibrationKey::Cancel,
        _ => unreachable!(),
    };
    if active == Some(owner) && (!repeat || matches!(key, CalibrationKey::Adjust { .. })) {
        state.emit(HookEvent::Calibration {
            id: owner.get(),
            key,
        });
    }
    true
}

pub(super) fn handle_key(wparam: WPARAM, lparam: LPARAM, rearm: impl FnOnce(&mut State)) -> bool {
    // SAFETY: `WH_KEYBOARD_LL`의 `HC_ACTION`에서 `lparam`은 유효한 `KBDLLHOOKSTRUCT`를 가리킨다.
    let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    if kb.vkCode == u32::from(VK_PACKET.0) {
        return false;
    }
    let message = wparam.0 as u32;
    let extended = kb.flags.0 & LLKHF_EXTENDED.0 != 0;
    let event = KeyEvent {
        index: kb.scanCode as u16 | if extended { 0x100 } else { 0 },
        pressed: message == WM_KEYDOWN || message == WM_SYSKEYDOWN,
        time: kb.time,
        injected: kb.flags.0 & LLKHF_INJECTED.0 != 0,
        ours: kb.dwExtraInfo == INPUT_MARK,
    };
    if event.ours {
        return false;
    }
    STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            if !event.injected
                && !event.pressed
                && let Some(slot) = calibration_slot(event.index)
            {
                MISSED_CALIBRATION_RELEASES.with(|missed| missed.set(missed.get() | (1 << slot)));
            }
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        refresh_foreground(state);
        let missed = MISSED_CALIBRATION_RELEASES.with(|missed| missed.replace(0));
        if missed != 0 {
            for (slot, pressed) in state.calibration_pressed.iter_mut().enumerate() {
                if missed & (1 << slot) != 0 {
                    *pressed = CalibrationPress::Up;
                }
            }
        }
        state
            .stats
            .last_event_ms
            .store(tick_ms(), Ordering::Relaxed);
        if !event.injected && calibration_key(state, event) {
            return true;
        }
        let token = state.observe_mode();
        let mode = mode_from_token(token);
        let profile = state.controls.omni_profile();
        if (2..=10).contains(&event.index) && event.pressed {
            let AcquireDigits {
                mut count,
                generation,
            } = state.controls.acquire_digits();
            if count != 0
                && !state
                    .controls
                    .digits_cursor_allowed(crate::mouse_pos::cursor_physical)
            {
                count = 0;
            }
            state.dispatcher.set_acquire_digits(count, generation);
        }
        let (menu_id, escape_menu_id) = if event.index == ESC_SCAN {
            (
                state.controls.item_menu.id(),
                state.controls.escape_menu.id(),
            )
        } else {
            (0, 0)
        };
        let alt = matches!(event.index, 0x38 | 0x138);
        let gem_cut_id = if event.index == ESC_SCAN || alt {
            state.controls.gem_cut_id()
        } else {
            0
        };
        let overlay_escape_id = if event.index == ESC_SCAN {
            state.controls.overlay_escape_id()
        } else {
            0
        };
        let was_alt_held =
            alt && gem_cut_id != 0 && state.dispatcher.modifier_bits() & Modifiers::ALT != 0;
        let stash_keys = state.controls.stash_keys();
        let stash_press = (state.game_foreground && event.pressed)
            .then(|| stash_key(stash_keys, event.index, state.dispatcher.modifier_bits()))
            .flatten();
        // 왼쪽 Alt는 게임에도 넘기고, 새로 누른 때만 알린다.
        let stash_remove = stash_press == Some(StashKey::Remove)
            && !event.injected
            && state.dispatcher.is_fresh(event.index);
        let tree_close_pressed = mode == Mode::Default
            && state.game_foreground
            && event.pressed
            && state.dispatcher.new_tree_close_key(event.index);
        let mut queue_rejected = false;
        let mut accepts_input = || {
            queue_rejected =
                !state
                    .event_retry
                    .accepts_input(&state.tx, &state.stats, state.game_foreground);
            !queue_rejected
        };
        let mut invalidate_tree = false;
        let verdict = if event.index == ESC_SCAN
            && let Some((verdict, effect)) = state.dispatcher.widget_escape(
                event,
                state.game_foreground,
                mode == Mode::Default && menu_id == 0,
                escape_menu_id != 0 || gem_cut_id != 0 || overlay_escape_id != 0,
                &mut accepts_input,
            ) {
            match effect {
                EscapeEffect::None => {}
                EscapeEffect::InvalidateTree => invalidate_tree = true,
                EscapeEffect::SkipModifiedReplay => {
                    log::debug!("ESC를 누르는 동안 수정키가 눌려 재생하지 않습니다");
                }
                EscapeEffect::Open => state.emit(HookEvent::EscapeLongPress),
                EscapeEffect::Dismiss if gem_cut_id != 0 => {
                    state.emit(HookEvent::GemCutEscape { id: gem_cut_id });
                }
                EscapeEffect::Dismiss if escape_menu_id == 0 => {
                    state.emit(HookEvent::OverlayEscape {
                        id: overlay_escape_id,
                    });
                }
                EscapeEffect::Dismiss => {
                    state.emit(HookEvent::DismissEscapeMenu { id: escape_menu_id });
                }
            }
            Some(verdict)
        } else if menu_id != 0
            && state.game_foreground
            && event.pressed
            && let Some(verdict) = state.dispatcher.pass_menu_escape(event)
        {
            state.emit(HookEvent::DismissItemMenu { id: menu_id });
            Some(verdict)
        } else if !event.injected
            && let Some(key) = stash_press.filter(|key| *key != StashKey::Remove)
            && let Some(verdict) = state.dispatcher.take_stash_key(event, &mut accepts_input)
        {
            if verdict.consume {
                let cursor = (key == StashKey::Add)
                    .then(crate::mouse_pos::cursor_physical)
                    .flatten();
                state.emit(HookEvent::StashKey {
                    id: stash_keys.id,
                    key,
                    cursor,
                });
            }
            Some(verdict)
        } else {
            state
                .dispatcher
                .on_key(event, state.game_foreground, mode, profile, accepts_input)
        };
        let Some(verdict) = verdict else {
            return false;
        };
        if let Some(tap) = verdict.replay_tap {
            let pending = &mut state.pending_key_taps;
            if pending.len() == pending.capacity() {
                state.stats.overflow.fetch_add(1, Ordering::Relaxed);
            } else {
                pending.push_back(tap);
                if pending.len() == 1 {
                    // SAFETY: 콜백 뒤 재생을 위해 현재 스레드에 인자 없는 메시지를 보낸다.
                    let _ = unsafe {
                        PostThreadMessageW(
                            GetCurrentThreadId(),
                            WM_REPLAY_KEY_TAPS,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                }
            }
        }
        if (invalidate_tree || (tree_close_pressed && !verdict.consume && !queue_rejected))
            && let Err(newer) = state.controls.mode.compare_exchange(
                token,
                next_token(token, Mode::Default),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            && mode_from_token(newer) == Mode::Tree
        {
            end_mode(state, newer);
        }
        if stash_remove {
            state.emit(HookEvent::StashKey {
                id: stash_keys.id,
                key: StashKey::Remove,
                cursor: crate::mouse_pos::cursor_physical(),
            });
        }
        if let Some((row, generation)) = verdict.acquire_digit {
            state.emit(HookEvent::AcquireDigit { row, generation });
        }
        if verdict.ends_mode {
            if verdict.consume {
                state.dispatcher.cancel_key(event.index);
            }
            end_mode(state, token);
        }
        // 못 보낸 Omni Long은 재전송 대기에 남으므로 뒤따르는 Release도 그 뒤에 남긴다.
        if let Some(action) = verdict
            .action
            .filter(|action| !verdict.ends_mode || action.key == ActionKey::TreeClose)
            && (state.emit_action(action, event.time) || action.key == ActionKey::Omni)
            && let Some(action) = verdict.trailing_action
        {
            state.emit_action(action, event.time);
        }
        if alt && gem_cut_id != 0 && state.game_foreground {
            let held = state.dispatcher.modifier_bits() & Modifiers::ALT != 0;
            if held != was_alt_held {
                state.emit(HookEvent::GemCutAlt {
                    id: gem_cut_id,
                    held,
                });
            }
        }
        if state.debug && state.game_foreground {
            let _ = state.records.try_send(verdict.record);
        }
        rearm(state);
        verdict.consume
    })
}

pub(super) fn emit_deadlines(state: &mut State, now: u32) {
    if !refresh_foreground(state) || !state.game_foreground {
        return;
    }
    let token = state.observe_mode();
    if mode_from_token(token) != Mode::Default || state.controls.has_active_overlay_blocker() {
        state.dispatcher.cancel_escape();
    } else if state.dispatcher.expire_escape(now) {
        state.emit(HookEvent::EscapeLongPress);
    }
    let State {
        dispatcher,
        event_retry,
        game_foreground,
        tx,
        stats,
        ..
    } = state;
    let mut hints = [None; 2];
    dispatcher.on_deadline(now, |action| {
        if matches!(action.key, ActionKey::GuideHint | ActionKey::ZoneLayout) {
            hints[usize::from(action.key == ActionKey::ZoneLayout)] = Some(action);
        } else {
            event_retry.emit(
                tx,
                HookEvent::Action { action, at: now },
                stats,
                *game_foreground,
            );
        }
    });
    for action in hints.into_iter().flatten() {
        state.emit_action(action, now);
    }
}

pub(super) fn rearm_deadline(state: &mut State) {
    let mut now = tick_ms();
    if let Some(deadline) = state.dispatcher.next_deadline(now)
        && deadline.wrapping_sub(now) as i32 <= 0
    {
        emit_deadlines(state, now);
        now = tick_ms();
    }
    match state.dispatcher.next_deadline(now) {
        Some(deadline) => {
            let delay = (deadline.wrapping_sub(now) as i32).max(1) as u32;
            // SAFETY: 같은 id를 넘기면 기존 타이머를 바꾼다. 처음엔 0이라 새로 만든다.
            let id = unsafe { SetTimer(None, state.deadline_timer, delay, None) };
            if id != 0 {
                state.deadline_timer = id;
            }
        }
        None => {
            if state.deadline_timer != 0 {
                // SAFETY: 우리가 만든 타이머다.
                let _ = unsafe { KillTimer(None, state.deadline_timer) };
                state.deadline_timer = 0;
            }
        }
    }
}
