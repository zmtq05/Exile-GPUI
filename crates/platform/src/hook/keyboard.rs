use std::cell::{LazyCell, RefCell};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{
    ActionKey, KEYS, Mode,
    scene::{DigitRow, DigitTarget, TextTarget},
};
use exile_core::settings::Modifiers;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VIRTUAL_KEY, VK_DECIMAL, VK_HANGUL,
    VK_HANJA, VK_NUMPAD0, VK_NUMPAD9, VK_PACKET, VK_PAUSE, VK_RCONTROL, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, KillTimer, LLKHF_EXTENDED, LLKHF_INJECTED,
    PostThreadMessageW, SetTimer, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use super::dispatch::{
    CalibrationKey, ESC_SCAN, EscapeEffect, HANGUL_SLOT, HANJA_SLOT, HookEvent, KEY_SLOTS,
    KeyEvent, ModifierSample, StashKey, TextKey, note_key, text_key,
};
use super::foreground::refresh_foreground;
use super::mode::{end_mode, mode_from_token, next_token};
use super::state::{PendingTap, STATE, State};
use super::thread::{WM_REPLAY_KEY_TAPS, tick_ms};
use crate::INPUT_MARK;
use crate::mouse_pos::cursor_physical;
use windows::Win32::System::Threading::GetCurrentThreadId;

const RIGHT_ALT_SCAN: u16 = 0x138;
const RIGHT_CTRL_SCAN: u16 = 0x11d;

pub(super) fn physical_modifier_sides() -> ModifierSample {
    // SAFETY: 가상 키 번호를 값으로 넘겨 키 상태만 읽는다.
    sample_modifier_sides(|key| unsafe { GetAsyncKeyState(key.0.into()) < 0 })
}

pub(super) fn sample_modifier_sides(down: impl Fn(VIRTUAL_KEY) -> bool) -> ModifierSample {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
    };
    let sample = |key| {
        let owned = crate::send::owns_modifier(key);
        let pressed = down(key);
        let owned = owned || crate::send::owns_modifier(key);
        (pressed, owned)
    };
    let pairs = [
        (VK_LCONTROL, VK_RCONTROL),
        (VK_LSHIFT, VK_RSHIFT),
        (VK_LMENU, VK_RMENU),
        (VK_LWIN, VK_RWIN),
    ];
    let mut result = ModifierSample::default();
    for (index, (left, right)) in pairs.into_iter().enumerate() {
        let (left_down, left_owned) = sample(left);
        let (right_down, right_owned) = sample(right);
        result.reported[index] = u8::from(left_down) | (u8::from(right_down) << 1);
        result.owned[index] = u8::from(left_owned) | (u8::from(right_owned) << 1);
    }
    result
}

pub(super) fn scan_virtual_key(index: u16) -> u32 {
    // 배열에 따라 같은 스캔 코드가 언어 키로 매핑된다. 복구할 때도 두 키를 따로 본다.
    match index {
        RIGHT_ALT_SCAN => return VK_RMENU.0.into(),
        RIGHT_CTRL_SCAN => return VK_RCONTROL.0.into(),
        HANGUL_SLOT => return VK_HANGUL.0.into(),
        HANJA_SLOT => return VK_HANJA.0.into(),
        _ => {}
    }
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
            // SAFETY: HC_ACTION의 lparam은 콜백 동안 유효한 KBDLLHOOKSTRUCT를 가리킨다.
            let kb = unsafe { (lparam.0 as *const KBDLLHOOKSTRUCT).as_ref() };
            kb.is_some_and(|kb| {
                handle_key(
                    wparam.0 as u32,
                    kb,
                    tick_ms,
                    cursor_physical,
                    rearm_deadline,
                )
            })
        }))
        .unwrap_or(false);
    if consumed {
        return LRESULT(1);
    }
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

// 재진입 중에는 입력을 게임에 넘긴다. 게임에 전달한 누름이 있었는지와 마지막 뗌을 기록한다.
#[derive(Clone, Copy, Default)]
struct MissedKey {
    pressed: bool,
    released: bool,
}

thread_local! {
    pub(super) static PHYSICAL_LCTRL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MISSED_KEYS: RefCell<Option<[[MissedKey; KEY_SLOTS]; 2]>> = const { RefCell::new(None) };
}

pub(super) fn drain_missed_keys(state: &mut State, now: u32) {
    let Some(keys) = MISSED_KEYS.with(RefCell::take) else {
        return;
    };
    let was_alt_held = state.dispatcher.alt_held();
    for (source, keys) in keys.iter().enumerate() {
        for (index, key) in keys.iter().enumerate() {
            let held = !state.dispatcher.is_fresh(index as u16);
            let blocked = held && !state.dispatcher.is_passed(index as u16);
            for (seen, down) in [(key.pressed, true), (key.released, false)] {
                if seen
                    && let Some(action) =
                        state.dispatcher.missed_key(index as u16, source != 0, down)
                {
                    state.emit_action(action, now);
                }
            }
            if held && state.dispatcher.is_fresh(index as u16) {
                let stats = &state.stats;
                stats.releases_recovered.fetch_add(1, Ordering::Relaxed);
                let consumed = u64::from(blocked);
                stats.keys_consumed.fetch_add(consumed, Ordering::Relaxed);
            }
        }
    }
    let in_tree =
        state.game_foreground && super::mode::load_mode(&state.controls.mode) == Mode::Tree;
    if let Some(action) = state.dispatcher.tree_alt_change(in_tree) {
        state.emit_action(action, now);
    }
    state.sync_gem_cut_alt(was_alt_held);
}

fn calibration_key(state: &mut State, event: KeyEvent, available: bool) -> bool {
    let resize = state.dispatcher.modifier_bits() & Modifiers::SHIFT != 0;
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
        _ => return false,
    };
    let active = NonZeroU64::new(state.controls.calibration_id())
        .filter(|_| state.game_foreground && available);
    let Some((owner, repeat)) = state.dispatcher.calibration_press(event.index, active) else {
        return false;
    };
    if active == Some(owner) && (!repeat || matches!(key, CalibrationKey::Adjust { .. })) {
        state.emit(HookEvent::Calibration {
            id: owner.get(),
            key,
        });
    }
    true
}

pub(super) fn queue_key_tap(
    state: &mut State,
    tap: impl FnOnce(&mut super::dispatch::Dispatcher) -> Option<PendingTap>,
) -> bool {
    let pending = &mut state.pending_key_taps;
    if pending.len() == pending.capacity() {
        state.stats.overflow.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    let Some(tap) = tap(&mut state.dispatcher) else {
        return true;
    };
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
    true
}

pub(super) fn handle_key(
    message: u32,
    kb: &KBDLLHOOKSTRUCT,
    now: impl FnOnce() -> u32,
    cursor: impl FnOnce() -> Option<PhysicalPoint>,
    rearm: impl FnOnce(&mut State),
) -> bool {
    if kb.vkCode == u32::from(VK_PACKET.0) || kb.scanCode >= KEYS as u32 {
        return false;
    }
    let extended = kb.flags.0 & LLKHF_EXTENDED.0 != 0;
    let scan = kb.scanCode as u16 | if extended { 0x100 } else { 0 };
    let index = match scan {
        RIGHT_ALT_SCAN if kb.vkCode == u32::from(VK_HANGUL.0) => HANGUL_SLOT,
        RIGHT_CTRL_SCAN if kb.vkCode == u32::from(VK_HANJA.0) => HANJA_SLOT,
        _ => scan,
    };
    let event = KeyEvent {
        index,
        pressed: message == WM_KEYDOWN || message == WM_SYSKEYDOWN,
        time: kb.time,
        injected: kb.flags.0 & LLKHF_INJECTED.0 != 0,
        ours: kb.dwExtraInfo == INPUT_MARK,
        digit: None,
    };
    if kb.vkCode == u32::from(windows::Win32::UI::Input::KeyboardAndMouse::VK_LCONTROL.0) {
        // 합성 누름보다 앞서 끝난 물리 입력은 이번 누름을 해제하지 않는다.
        if event.ours && event.pressed {
            crate::send::LCONTROL_TAKEN.store(PHYSICAL_LCTRL.get(), Ordering::Relaxed);
        } else if !event.ours && !event.injected {
            PHYSICAL_LCTRL.set(event.pressed);
            if event.pressed {
                crate::send::LCONTROL_TAKEN.store(true, Ordering::Relaxed);
            }
        }
    }
    if event.ours {
        return false;
    }
    STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            MISSED_KEYS.with_borrow_mut(|pending| {
                let keys = pending.get_or_insert_with(|| [[MissedKey::default(); KEY_SLOTS]; 2]);
                let key = &mut keys[usize::from(event.injected)][usize::from(index)];
                key.pressed |= event.pressed;
                key.released = !event.pressed;
            });
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        refresh_foreground(state);
        drain_missed_keys(state, event.time);
        if !state
            .dispatcher
            .accepts_source(event.index, event.injected, event.pressed)
        {
            return false;
        }
        state.stats.last_event_ms.store(now(), Ordering::Relaxed);
        let token = state.observe_mode();
        let mode = mode_from_token(token);
        let profile = state.controls.omni_profile();
        // 이미 막은 키의 뗌은 게시 중이어도 마지막으로 읽은 화면으로 끝낸다. 누를 때 본 화면보다
        // 오래된 것이 남지 않게 누름도 읽은 화면을 남긴다.
        let scene = if event.pressed {
            let scene = state.controls.key_scene();
            if let Some(scene) = &scene {
                state.scene = std::sync::Arc::clone(scene);
            }
            scene
        } else {
            state.controls.read_scene(&mut state.scene);
            Some(std::sync::Arc::clone(&state.scene))
        };
        let stash_wheel = state.dispatcher.stash_wheel();
        let modifiers = state.dispatcher.modifier_bits();
        let cursor = LazyCell::new(cursor);
        let digit = if let Some(row) = DigitRow::from_scan(event.index).filter(|_| event.pressed) {
            scene
                .as_ref()
                .and_then(|s| s.digit(row, modifiers != 0, || *cursor))
                .filter(|target| {
                    !matches!(target, DigitTarget::Layout(_, owner) if !state.dispatcher.picture_held(*owner))
                })
        } else {
            None
        };
        let menus_open = mode != Mode::Default
            || (event.index == ESC_SCAN && scene.as_ref().is_some_and(|s| s.has_item_menu()));
        let close = if event.index == ESC_SCAN {
            scene.as_ref().and_then(|s| s.escape(menus_open))
        } else {
            None
        };
        let alt = matches!(event.index, 0x38 | RIGHT_ALT_SCAN);
        let was_alt_held = alt && state.dispatcher.alt_held();
        let typing = state.game_foreground && event.pressed && !event.injected;
        let stash_press = if typing && state.dispatcher.is_fresh(index) {
            state.controls.stash_press(index, modifiers, || *cursor)
        } else {
            None
        };
        let text = if typing {
            scene.as_ref().and_then(|s| s.text(|| *cursor))
        } else {
            None
        };
        let ends_note = matches!(text, Some(TextTarget::QuickNote(_)))
            && state.dispatcher.ends_quick_note(mode, event.index);
        let text_press = match text {
            Some(target @ TextTarget::QuickNote(_)) if !ends_note => {
                let key = if kb.vkCode == u32::from(VK_HANGUL.0) {
                    if event.index != HANGUL_SLOT {
                        // 한/영 전용 키는 뗌을 보내지 않는 키보드가 있다.
                        state.emit(HookEvent::Text {
                            target,
                            key: TextKey::Language,
                        });
                        return true;
                    }
                    Some(TextKey::Language)
                } else if modifiers & !Modifiers::SHIFT == 0 && kb.vkCode == u32::from(VK_DECIMAL.0)
                {
                    Some(TextKey::Char('.'))
                } else if modifiers & !Modifiers::SHIFT == 0
                    && (u32::from(VK_NUMPAD0.0)..=u32::from(VK_NUMPAD9.0)).contains(&kb.vkCode)
                {
                    let digit = (kb.vkCode - u32::from(VK_NUMPAD0.0)) as u8;
                    Some(TextKey::Char(char::from(b'0' + digit)))
                } else {
                    note_key(event.index, modifiers)
                };
                key.map(|key| (target, key))
            }
            Some(target @ (TextTarget::CheatSheet(_) | TextTarget::Anoints(_)))
                if mode == Mode::Default =>
            {
                text_key(event.index, modifiers).map(|key| (target, key))
            }
            Some(TextTarget::QuickNote(_) | TextTarget::CheatSheet(_) | TextTarget::Anoints(_))
            | None => None,
        };
        // 게시 중에는 새 저장·취소를 시작하지 않는다. 이미 잡은 키는 원래 보정 몫이다.
        let calibration_available = !ends_note
            && !matches!(text_press, Some((TextTarget::QuickNote(_), _)))
            && (scene.is_some() || !matches!(event.index, 0x1c | 0x11c | ESC_SCAN));
        if event.pressed && !event.injected && calibration_key(state, event, calibration_available) {
            return true;
        }
        // 누르고 있는 Backspace는 자동 반복마다 한 글쇠씩 더 지운다.
        let text_repeat = text_press.filter(|&(id, key)| {
            key == TextKey::Backspace && state.dispatcher.repeats_text(event.index, id)
        });
        let tree_close_pressed = state.game_foreground
            && event.pressed
            && state.dispatcher.new_tree_close_key(event.index);
        let mut accepts_input = || {
            state
                .event_retry
                .accepts_input(&state.tx, &state.stats, state.game_foreground)
        };
        let mut invalidate_tree = false;
        let verdict = if let Some((id, key)) = text_press
            && let Some(verdict) = state
                .dispatcher
                .take_key(event, Some(id), &mut accepts_input)
        {
            if verdict.consume {
                state.emit(HookEvent::Text { target: id, key });
            }
            Some(verdict)
        } else if event.index == ESC_SCAN
            && let Some((verdict, effect)) = state.dispatcher.widget_escape(
                event,
                state.game_foreground,
                !menus_open && scene.is_some(),
                close.is_some(),
                &mut accepts_input,
            )
        {
            match effect {
                EscapeEffect::None => {}
                EscapeEffect::InvalidateTree => invalidate_tree = true,
                EscapeEffect::SkipModifiedReplay => {
                    log::debug!("ESC를 누르는 동안 수정키가 눌려 재생하지 않습니다");
                }
                EscapeEffect::Open => state.emit(HookEvent::EscapeLongPress),
                EscapeEffect::Dismiss => {
                    if let Some(id) = close {
                        state.emit(HookEvent::Close(id));
                    }
                }
            }
            Some(verdict)
        } else if let Some((id, key, cursor)) =
            stash_press.filter(|&(_, key, _)| key != StashKey::Remove)
            && let Some(verdict) = state.dispatcher.take_key(event, None, &mut accepts_input)
        {
            if verdict.consume {
                state.emit(HookEvent::StashKey { id, key, cursor });
            }
            Some(verdict)
        } else {
            state.dispatcher.on_key(
                KeyEvent { digit, ..event },
                state.game_foreground,
                mode,
                profile,
                accepts_input,
            )
        };
        let Some(verdict) = verdict else {
            return false;
        };
        if state.game_foreground && stash_wheel != state.dispatcher.stash_wheel() {
            super::mode::sync_mode(state);
        }
        if let Some(tap) = verdict.replay_tap {
            queue_key_tap(state, |_| Some(PendingTap::Key(tap)));
        }
        // 입력칸이나 닫을 창이 대기열이 가득 차 받지 못한 키도 게임으로 가면 트리를 닫는다.
        let game_closes_tree = tree_close_pressed && !verdict.consume;
        let ends_mode = verdict.ends_mode || (mode == Mode::Tree && game_closes_tree);
        if (invalidate_tree || (mode == Mode::Default && game_closes_tree))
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
        // 왼쪽 Alt는 게임에도 넘긴다.
        if let Some((id, StashKey::Remove, cursor)) = stash_press {
            state.emit(HookEvent::StashKey {
                id,
                key: StashKey::Remove,
                cursor,
            });
        }
        if let Some((id, key)) = text_repeat {
            state.emit(HookEvent::Text { target: id, key });
        }
        if let Some((row, target)) = verdict.digit {
            state.emit(HookEvent::Digit { row, target });
        }
        if ends_mode {
            if verdict.consume {
                state.dispatcher.cancel_key(event.index);
            }
            end_mode(state, token);
        }
        // 못 보낸 Omni Long은 재전송 대기에 남으므로 뒤따르는 Release도 그 뒤에 남긴다.
        if let Some(action) = verdict
            .action
            .filter(|action| !ends_mode || action.key == ActionKey::TreeClose)
            && (state.emit_action(action, event.time) || action.key == ActionKey::Omni)
            && let Some(action) = verdict.trailing_action
        {
            state.emit_action(action, event.time);
        }
        if alt {
            state.sync_gem_cut_alt(was_alt_held);
        }
        if state.debug && state.game_foreground {
            let mut record = verdict.record;
            record.index = scan;
            let _ = state.records.try_send(record);
        }
        rearm(state);
        // 누를 때는 게임에 다시 보낼 짧은 누름인지 모르고 자동 반복도 섞이므로 뗄 때 센다.
        if verdict.consume && !event.pressed && verdict.replay_tap.is_none() {
            state.stats.keys_consumed.fetch_add(1, Ordering::Relaxed);
        }
        verdict.consume
    })
}

pub(super) fn emit_deadlines(state: &mut State, now: u32) {
    if !refresh_foreground(state) || !state.game_foreground {
        return;
    }
    drain_missed_keys(state, now);
    let token = state.observe_mode();
    if mode_from_token(token) != Mode::Default
        || state
            .controls
            .read_scene(&mut state.scene)
            .escape(false)
            .is_some()
    {
        state.dispatcher.cancel_escape();
    }
    // 지연된 타이머도 제때 따로 처리했을 때와 같은 순서로 메뉴를 연다.
    while let Some(due) = state.dispatcher.next_deadline(now)
        && due.wrapping_sub(now) as i32 <= 0
    {
        if state.dispatcher.expire_escape(due) {
            state.emit(HookEvent::EscapeLongPress);
        }
        let alt = state.dispatcher.alt_held();
        state.dispatcher.on_deadline(due, |action| {
            state.event_retry.emit(
                &state.tx,
                HookEvent::Action {
                    action,
                    at: now,
                    alt,
                    mode_ticket: token,
                },
                &state.stats,
                state.game_foreground,
            );
        });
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
