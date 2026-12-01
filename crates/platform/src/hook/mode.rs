use std::sync::atomic::{AtomicU64, Ordering};

use exile_core::input::Mode;
use windows::Win32::UI::WindowsAndMessaging::HHOOK;

use super::dispatch::{EndedMode, HookEvent};
use super::mouse::{
    finish_mouse_install, install_mouse_hook, menu_needs_mouse, publish_mouse_state,
    remove_mouse_hook,
};
use super::state::State;
use super::thread::tick_ms;
use super::wheel::WheelGate;

pub(super) fn mode_from_token(token: u64) -> Mode {
    match token as u8 {
        n if n == Mode::Tree as u8 => Mode::Tree,
        n if n == Mode::Wheel as u8 => Mode::Wheel,
        _ => Mode::Default,
    }
}

pub(super) fn load_mode(mode: &AtomicU64) -> Mode {
    mode_from_token(mode.load(Ordering::Acquire))
}

pub fn wheel_epoch(token: u64) -> u32 {
    (token >> 32) as u32
}

pub(super) fn next_token(token: u64, mode: Mode) -> u64 {
    // 하위 32비트는 모드(8비트)와 갱신 번호, 상위 32비트는 휠 진입 세대다.
    let mode_token = ((token as u32).wrapping_add(0x100) & !0xFF) | mode as u32;
    let epoch = wheel_epoch(token).wrapping_add(u32::from(mode == Mode::Wheel));
    (u64::from(epoch) << 32) | u64::from(mode_token)
}

pub(super) fn store_mode(mode: &AtomicU64, value: Mode) -> u64 {
    let old = mode
        .try_update(Ordering::AcqRel, Ordering::Acquire, |token| {
            Some(next_token(token, value))
        })
        .expect("모드 갱신은 항상 허용한다");
    next_token(old, value)
}

pub(super) fn sync_mode(s: &mut State) {
    sync_mode_at(s, tick_ms(), install_mouse_hook);
}

pub(super) fn refresh_wheel(s: &mut State, token: u64, now: u32) {
    if s.wheel.is_none() || s.wheel_token != token {
        s.wheel = Some(WheelGate::new(s.wheel_throttle_ms, now));
        s.wheel_token = token;
        publish_mouse_state(s);
    }
}

pub(super) fn sync_mode_at(
    s: &mut State,
    now: u32,
    install: impl FnOnce() -> windows::core::Result<HHOOK>,
) {
    let token = s.observe_mode();
    let mode = mode_from_token(token);
    let menu_requests = [&s.controls.item_menu, &s.controls.escape_menu].map(|menu| {
        let id = menu.requested.load(Ordering::Acquire);
        let prepared = if id == 0 { None } else { menu.prepared(id) };
        (id, prepared)
    });
    let menu_needs_mouse = menu_requests
        .iter()
        .any(|&(id, prepared)| id != 0 && prepared != Some(false));
    if mode == Mode::Wheel {
        if s.wheel_token != token && !menu_needs_mouse {
            remove_mouse_hook(s);
        }
        refresh_wheel(s, token, now);
    } else {
        s.wheel = None;
    }
    if !s.tree_mouse.needs_hook(mode) && !menu_needs_mouse {
        remove_mouse_hook(s);
    } else if s.mouse_hook.is_none() {
        finish_mouse_install(s, token, install());
    } else {
        publish_mouse_state(s);
    }
    for (menu, (id, prepared)) in [&s.controls.item_menu, &s.controls.escape_menu]
        .into_iter()
        .zip(menu_requests)
    {
        if id != 0 && prepared.is_none() {
            // 설치 중 다른 요청이 올라와도 시작할 때 관측한 ID에만 응답한다.
            let result = if s.mouse_hook.is_some() {
                &menu.ready
            } else {
                &menu.failed
            };
            result.store(id, Ordering::Release);
        }
    }
}

pub(super) fn end_mode(s: &mut State, token: u64) {
    let mode = match mode_from_token(token) {
        Mode::Default => return,
        Mode::Tree => EndedMode::Tree,
        Mode::Wheel => EndedMode::Wheel {
            epoch: wheel_epoch(token),
        },
    };
    if s.controls
        .mode
        .compare_exchange(
            token,
            next_token(token, Mode::Default),
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return;
    }
    s.wheel = None;
    if menu_needs_mouse(s) {
        publish_mouse_state(s);
    } else {
        remove_mouse_hook(s);
    }
    s.emit(HookEvent::ModeEnded(mode));
}
