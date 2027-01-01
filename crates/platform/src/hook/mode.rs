use std::sync::atomic::{AtomicU64, Ordering};

use exile_core::input::Mode;
use windows::Win32::UI::WindowsAndMessaging::HHOOK;

use super::dispatch::{EndedMode, HookEvent};
use super::mouse::{
    finish_mouse_install, install_mouse_hook, overlay_needs_mouse, publish_mouse_state,
    remove_mouse_hook, uninstall_mouse_hook,
};
use super::state::State;
use super::thread::tick_ms;
use super::wheel::WheelGate;

const MOUSE_SILENCE_LIMIT_MS: u32 = 5_000;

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

pub(super) fn enter_from_default(mode: &AtomicU64, ticket: u64, value: Mode) -> Option<u64> {
    if mode_from_token(ticket) != Mode::Default {
        return None;
    }
    change_if_current(mode, ticket, value).ok()
}

pub(super) fn change_if_current(mode: &AtomicU64, ticket: u64, value: Mode) -> Result<u64, u64> {
    let next = next_token(ticket, value);
    mode.compare_exchange(ticket, next, Ordering::AcqRel, Ordering::Acquire)
        .map(|_| next)
}

pub(super) fn sync_mode(s: &mut State) {
    sync_mode_at(s, tick_ms(), install_mouse_hook);
}

pub(super) fn sync_tree_alt(s: &mut State, now: u32) {
    if s.game_foreground && load_mode(&s.controls.mode) == Mode::Tree {
        let action = s.dispatcher.tree_alt_state();
        s.emit_action(action, now);
    }
}

pub(super) fn mouse_watchdog(
    s: &mut State,
    now: u32,
    install: impl FnOnce() -> windows::core::Result<HHOOK>,
    is_down: impl FnMut(super::wheel::MouseButton) -> bool,
) {
    let mode = load_mode(&s.controls.mode);
    let menu_active = s.controls.any_menu_active();
    let held_buttons = s.tree_mouse.needs_hook(Mode::Default);
    let wanted = held_buttons
        || overlay_needs_mouse(s)
        || (s.game_foreground && (mode != Mode::Default || menu_active));
    if wanted
        && (s.mouse_hook.is_none()
            || now.wrapping_sub(s.last_mouse_callback_ms) >= MOUSE_SILENCE_LIMIT_MS)
        && (s.foreground_pid)().is_some()
    {
        // 차단한 누름은 GetAsyncKeyState에 안 잡힐 수 있어 무입력만으로 드래그를 취소하지 않는다.
        let keep_drag = mode == Mode::Tree && s.mouse_hook.is_some();
        if let Some(event) = s.tree_mouse.reconcile_held_buttons(keep_drag, is_down) {
            s.emit(HookEvent::Mouse(event));
        }
        uninstall_mouse_hook(s);
        sync_mode_at(s, now, install);
    } else if mode == Mode::Default && !held_buttons {
        sync_mode_at(s, now, install);
    }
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
    let menu_requests = s.controls.menus().map(|menu| {
        let id = menu.requested_id();
        let prepared = if id == 0 { None } else { menu.prepared(id) };
        (id, prepared, id != 0 && menu.id() == id)
    });
    let menu_needs_mouse = menu_requests
        .iter()
        .any(|&(id, prepared, active)| id != 0 && (active || prepared != Some(false)));
    if mode == Mode::Wheel {
        if s.wheel_token != token && !menu_needs_mouse {
            remove_mouse_hook(s);
        }
        refresh_wheel(s, token, now);
    } else {
        s.wheel = None;
    }
    if !s.tree_mouse.needs_hook(mode) && !menu_needs_mouse && !overlay_needs_mouse(s) {
        remove_mouse_hook(s);
    } else if s.mouse_hook.is_none() {
        finish_mouse_install(s, token, install());
        s.last_mouse_callback_ms = now;
    } else {
        publish_mouse_state(s);
    }
    let installed = s.mouse_hook.is_some();
    for (menu, (id, prepared, active)) in s.controls.menus().into_iter().zip(menu_requests) {
        if id != 0 && (prepared.is_none() || (active && prepared != Some(installed))) {
            menu.report_prepared(id, installed);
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
    if change_if_current(&s.controls.mode, token, Mode::Default).is_err() {
        return;
    }
    s.wheel = None;
    if s.controls.any_menu_requested() {
        publish_mouse_state(s);
    } else {
        remove_mouse_hook(s);
    }
    s.emit(HookEvent::ModeEnded(mode));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use exile_core::input::build_tables;
    use exile_core::settings::Settings;
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{MSLLHOOKSTRUCT, WM_LBUTTONDOWN};

    use super::*;
    use crate::PhysicalRect;
    use crate::hook::controls::Controls;
    use crate::hook::dispatch::Dispatcher;
    use crate::hook::mouse::handle_mouse;
    use crate::hook::state::STATE;

    #[test]
    fn late_exit_reports_the_current_ticket_without_ending_the_new_wheel() {
        let mode = AtomicU64::new(Mode::Default as u64);
        let old = store_mode(&mode, Mode::Wheel);
        let current = store_mode(&mode, Mode::Wheel);
        assert_eq!(change_if_current(&mode, old, Mode::Default), Err(current));
        assert_eq!(mode.load(Ordering::Acquire), current);
        let ended = change_if_current(&mode, current, Mode::Default).unwrap();
        assert_eq!(mode_from_token(ended), Mode::Default);
        assert_eq!(wheel_epoch(ended), wheel_epoch(current));
    }

    #[test]
    fn late_paste_after_escape_cannot_enter_wheel() {
        let ticket = Mode::Default as u64;
        let mode = AtomicU64::new(ticket);
        let escaped = store_mode(&mode, Mode::Default);
        assert_eq!(wheel_epoch(escaped), wheel_epoch(ticket));

        assert_eq!(enter_from_default(&mode, ticket, Mode::Wheel), None);
        assert_eq!(load_mode(&mode), Mode::Default);
        assert_eq!(mode.load(Ordering::Acquire), escaped);

        let wheel = enter_from_default(&mode, escaped, Mode::Wheel).unwrap();
        assert_eq!(load_mode(&mode), Mode::Wheel);
        assert_eq!(wheel_epoch(wheel), 1);
        assert_eq!(enter_from_default(&mode, wheel, Mode::Wheel), None);
        let tree = store_mode(&mode, Mode::Tree);
        assert_eq!(enter_from_default(&mode, escaped, Mode::Wheel), None);
        assert_eq!(enter_from_default(&mode, tree, Mode::Wheel), None);
        assert_eq!(mode.load(Ordering::Acquire), tree);
    }

    #[test]
    fn mouse_watchdog_restores_active_menu_dismissal_in_default_mode() {
        let id = 42;
        for (item, dismissal) in [
            (true, HookEvent::DismissItemMenu { id }),
            (false, HookEvent::ClickOutsideWidget { id }),
        ] {
            let controls = Arc::new(Controls {
                mode: AtomicU64::new(Mode::Default as u64),
                omni_profile: Default::default(),
                item_menu: Default::default(),
                escape_menu: Default::default(),
                gem_cut: Default::default(),
                stash_keys: Default::default(),
                stash_tabs: Default::default(),
                calibration: Default::default(),
                scene_active: Default::default(),
                scene: Default::default(),
                retired_scenes: Default::default(),

                bindings: Default::default(),
            });
            let menu = if item {
                &controls.item_menu
            } else {
                &controls.escape_menu
            };
            menu.prepare(id);
            menu.report_prepared(id, true);
            menu.activate(
                id,
                PhysicalRect {
                    x: 10,
                    y: 10,
                    width: 10,
                    height: 10,
                },
            );
            let (tx, rx) = async_channel::bounded(1);
            let mut state = State {
                dispatcher: Dispatcher::new(
                    build_tables(&Settings::default(), crate::keys::resolve).unwrap(),
                    1_000,
                    200,
                    200,
                ),
                tx,
                records: async_channel::bounded(1).0,
                stats: Default::default(),
                target_pid: 1,
                foreground_pid: || Some(1),
                overlay_in_front: || false,
                watched_foreground_pid: Some(1),
                game_foreground: true,
                event_retry: Default::default(),
                debug: false,
                hook: None,
                retry_install: false,
                last_reinstall_ms: 0,
                win_event: Default::default(),
                desktop_event: Default::default(),
                watchdog_timer: 0,
                deadline_timer: 0,
                pending_key_taps: Default::default(),
                controls: controls.clone(),
                seen_wheel_epoch: 0,
                mouse_hook: Some(HHOOK(std::ptr::dangling_mut())),
                last_mouse_callback_ms: 0,
                unhook_mouse: |hook| {
                    assert_eq!(hook, HHOOK(std::ptr::dangling_mut()));
                    Ok(())
                },
                tree_mouse: Default::default(),
                wheel: None,
                wheel_token: 0,
                wheel_throttle_ms: 300,
                scene: Default::default(),
            };

            mouse_watchdog(
                &mut state,
                MOUSE_SILENCE_LIMIT_MS,
                || {
                    Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                        0x80070005u32 as i32,
                    )))
                },
                |_| panic!("menu-only mode has no held buttons"),
            );
            assert!(state.mouse_hook.is_none());
            assert_eq!(menu.prepared(id), Some(false));

            let replacement = HHOOK(std::ptr::without_provenance_mut(2));
            let now = MOUSE_SILENCE_LIMIT_MS + 1;
            mouse_watchdog(&mut state, now, || Ok(replacement), |_| false);
            assert_eq!(state.mouse_hook, Some(replacement));
            assert_eq!(state.last_mouse_callback_ms, now);
            assert_eq!(state.stats.mouse_state.load(Ordering::Acquire), 1);
            assert_eq!(menu.prepared(id), Some(true));
            assert_eq!(load_mode(&controls.mode), Mode::Default);

            STATE.with(|slot| *slot.borrow_mut() = Some(state));
            let mouse = MSLLHOOKSTRUCT::default();
            assert!(!handle_mouse(WPARAM(WM_LBUTTONDOWN as usize), &mouse,));
            assert_eq!(rx.try_recv(), Ok(dismissal));
            STATE.with(|slot| *slot.borrow_mut() = None);
        }
    }
}
