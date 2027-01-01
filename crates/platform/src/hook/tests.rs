use super::dispatch::KeySync::{Foreground, Recovery};
use exile_core::input::scene::{
    Scene, Surface, SurfaceId, SurfaceKind, TextTarget, Wheel, WheelTo,
};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use exile_core::{
    geometry::PhysicalPoint,
    input::{Action, ActionKey, ActionPhase, Mode, OmniProfile, build_tables},
    settings::Settings,
    state::safety::SafetyCounts,
};
use windows::Win32::Foundation::WPARAM;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_PACKET, VK_RCONTROL, VK_RMENU};
use windows::Win32::UI::WindowsAndMessaging::{
    HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSLLHOOKSTRUCT, SetTimer, UnhookWindowsHookEx,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN,
};

use super::dispatch::{
    Dispatcher, ESC_SCAN, EndedMode, EventRetry, HookEvent, HookStats, InputRecord, KeyEvent,
    LEFT_ALT_SCAN, ModifierSample, ReplayTap, SPACE_SCAN, StashKey, StashKeys, TextKey, note_key,
    stash_key, text_key,
};
use super::wheel::{MouseButton, TreeMouse, WheelGate};
use super::{controls::*, foreground::*, keyboard::*, mode::*, mouse::*, state::*, thread::*};
use crate::hook::MouseEvent;
use crate::{INPUT_MARK, PhysicalRect};
use exile_core::input::scene::{DigitRow, DigitTarget, DigitTarget::Purchase, Digits};

const NO_MODS: ModifierSample = reported([0; 4]);

const fn reported(reported: [u8; 4]) -> ModifierSample {
    ModifierSample {
        reported,
        owned: [0; 4],
    }
}

fn wheel_state() -> (State, async_channel::Receiver<HookEvent>) {
    wheel_state_at(tick_ms())
}

fn wheel_state_at(now: u32) -> (State, async_channel::Receiver<HookEvent>) {
    let settings = Settings::default();
    let (tx, rx) = async_channel::bounded(32);
    let stats = Arc::new(HookStats::default());
    stats.last_event_ms.store(now, Ordering::Relaxed);
    (
        State {
            dispatcher: Dispatcher::new(
                build_tables(&settings, crate::keys::resolve).unwrap(),
                1000,
                200,
                200,
            ),
            tx,
            records: async_channel::bounded(1).0,
            stats,
            target_pid: 1,
            foreground_pid: || None,
            overlay_in_front: || false,
            watched_foreground_pid: None,
            game_foreground: false,
            event_retry: EventRetry::default(),
            debug: false,
            hook: None,
            retry_install: false,
            last_reinstall_ms: now,
            win_event: HWINEVENTHOOK(std::ptr::dangling_mut()),
            desktop_event: HWINEVENTHOOK::default(),
            watchdog_timer: 1,
            deadline_timer: 0,
            pending_key_taps: VecDeque::with_capacity(KEY_TAP_CAPACITY),
            controls: Arc::new(Controls {
                mode: AtomicU64::new(Mode::Wheel as u64),
                omni_profile: AtomicU8::new(OmniProfile::Immediate as u8),
                item_menu: MenuWatch::default(),
                escape_menu: MenuWatch::default(),
                gem_cut: AtomicU64::default(),
                stash_keys: Default::default(),
                stash_tabs: AtomicU64::default(),
                calibration: Default::default(),
                scene_active: Default::default(),
                scene: Default::default(),
                retired_scenes: Default::default(),

                bindings: Default::default(),
            }),
            seen_wheel_epoch: 0,
            wheel_token: Mode::Wheel as u64,
            mouse_hook: None,
            last_mouse_callback_ms: now,
            unhook_mouse: unhook,
            tree_mouse: TreeMouse::default(),
            wheel: Some(WheelGate::new(300, now)),
            wheel_throttle_ms: 300,
            scene: Default::default(),
        },
        rx,
    )
}

fn mouse_install_error() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::core::HRESULT(0x80070005u32 as i32))
}

#[test]
fn an_overlay_taking_the_foreground_counts_once() {
    let (mut s, _) = wheel_state();
    let ours = || Some(std::process::id());
    let other = || Some(std::process::id() + 1);
    for (overlay, expected) in [(false, 0), (true, 1)] {
        s.overlay_in_front = if overlay { || true } else { || false };
        s.foreground_pid = other;
        watch_foreground(&mut s, false);
        s.foreground_pid = ours;
        watch_foreground(&mut s, false);
        watch_foreground(&mut s, false);
        assert_eq!(
            s.stats.take_counts(),
            SafetyCounts {
                focus_taken: expected,
                ..Default::default()
            }
        );
    }
}

#[test]
fn reconcile_counts_a_missed_release_of_a_key_the_game_got() {
    let (mut s, _) = wheel_state();
    for down in [true, true, false, false] {
        reconcile_keyboard(
            &mut s,
            NO_MODS,
            |scan| (scan == 0x3d).then_some(down),
            1,
            Recovery,
        );
    }
    assert_eq!(s.stats.take_counts(), recovered(1));
}

#[test]
fn a_consumed_key_still_held_when_focus_leaves_counts_once() {
    // 전경만 바뀌면 막은 키를 뗄 때까지 맡고, 훅을 복구하면 늦은 뗌은 게임에 넘긴다.
    for (sync, keeps) in [(Foreground, true), (Recovery, false)] {
        let (controls, _rx) = short_long_keyboard();
        controls.watch_calibration(Some(7));
        assert!(key_input(0x1c, true, 100));
        with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 101, sync));
        assert_eq!(key_input(0x1c, false, 102), keeps);
        with_state(|s| assert_eq!(s.stats.take_counts(), consumed(1)));
    }
}

fn recovered(releases_recovered: u64) -> SafetyCounts {
    SafetyCounts {
        releases_recovered,
        ..Default::default()
    }
}

fn consumed(keys_consumed: u64) -> SafetyCounts {
    SafetyCounts {
        keys_consumed,
        ..Default::default()
    }
}

#[test]
fn mouse_install_failure_leaves_keyboard_status_alone() {
    let (mut state, rx) = wheel_state();
    let token = state.observe_mode();
    finish_mouse_install(&mut state, token, Err(mouse_install_error()));
    assert_eq!(snapshot(&state.stats).last_install_error, None);
    assert!(!snapshot(&state.stats).mouse_hook_installed);
    assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
    assert!(rx.try_recv().is_err());
}

#[test]
fn tree_mouse_install_failure_ends_mode_before_next_key() {
    let (controls, rx) = tree_keyboard();
    with_state(|s| {
        let token = s.observe_mode();
        finish_mouse_install(s, token, Err(mouse_install_error()));
    });
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    assert!(!key_input(0x10, true, 100));
    assert!(!key_input(0x10, false, 101));
    assert!(rx.try_recv().is_err());
}

#[test]
fn stale_tree_mouse_install_failure_does_not_end_new_entry() {
    let (controls, rx) = tree_keyboard();
    with_state(|s| {
        let token = s.observe_mode();
        let next = store_mode(&controls.mode, Mode::Tree);
        finish_mouse_install(s, token, Err(mouse_install_error()));
        assert_eq!(controls.mode.load(Ordering::Acquire), next);
    });
    assert!(rx.try_recv().is_err());
}

fn key_input(index: u16, pressed: bool, time: u32) -> bool {
    marked_key_input(index, pressed, time, 0)
}

fn mock_foreground(state: &mut State, game: bool) {
    state.game_foreground = game;
    state.foreground_pid = if game { || Some(1) } else { || Some(2) };
}

fn marked_key_input(index: u16, pressed: bool, time: u32, marker: usize) -> bool {
    virtual_key_input(0, index, pressed, time, marker)
}

fn virtual_key_input(vk: u32, index: u16, pressed: bool, time: u32, marker: usize) -> bool {
    key_input_at(vk, index, pressed, time, marker, || {
        Some(ITEM_RECT.center())
    })
}

fn key_input_at(
    vk: u32,
    index: u16,
    pressed: bool,
    time: u32,
    marker: usize,
    cursor: impl FnOnce() -> Option<PhysicalPoint>,
) -> bool {
    let kb = KBDLLHOOKSTRUCT {
        vkCode: vk,
        scanCode: u32::from(index & 0xff),
        flags: if index & 0x100 != 0 {
            windows::Win32::UI::WindowsAndMessaging::LLKHF_EXTENDED
        } else {
            Default::default()
        },
        time,
        dwExtraInfo: marker,
    };
    let message = if pressed { WM_KEYDOWN } else { WM_KEYUP };
    handle_key(message, &kb, || time, cursor, |_| {})
}

fn short_long_keyboard() -> (Arc<Controls>, async_channel::Receiver<HookEvent>) {
    keyboard_at(Mode::Default, tick_ms())
}

fn keyboard_at(mode: Mode, now: u32) -> (Arc<Controls>, async_channel::Receiver<HookEvent>) {
    let (mut state, rx) = wheel_state_at(now);
    mock_foreground(&mut state, true);
    state.wheel = None;
    store_mode(&state.controls.mode, mode);
    state
        .controls
        .omni_profile
        .store(OmniProfile::ShortLong as u8, Ordering::Relaxed);
    let controls = Arc::clone(&state.controls);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    (controls, rx)
}

const ITEM_RECT: PhysicalRect = PhysicalRect {
    x: -200,
    y: 50,
    width: 30,
    height: 20,
};

#[test]
fn menu_watch_updates_the_active_hit_test_rect() {
    let menu = MenuWatch::default();
    let old_point = PhysicalPoint { x: -190, y: 55 };
    let new_point = PhysicalPoint { x: 40, y: 80 };
    menu.activate(41, ITEM_RECT);
    assert_eq!(menu.outside(old_point), None);
    assert_eq!(menu.outside(new_point), Some(41));

    menu.update_rect(
        41,
        PhysicalRect {
            x: 10,
            y: 75,
            width: 50,
            ..ITEM_RECT
        },
    );
    assert_eq!(menu.outside(old_point), Some(41));
    assert_eq!(menu.outside(new_point), None);

    menu.clear();
    assert_eq!(menu.outside(old_point), None);
    menu.activate(42, ITEM_RECT);
    assert_eq!(menu.outside(old_point), None);
    assert_eq!(menu.outside(new_point), Some(42));
}

fn panel(kind: SurfaceKind, opening: u64) -> Surface {
    Surface::new(SurfaceId { kind, opening }, ITEM_RECT, opening, true)
}

fn text_panel(kind: SurfaceKind, id: u64, rect: PhysicalRect) -> Surface {
    Surface {
        rect,
        text: Some(if kind == SurfaceKind::QuickNote {
            TextTarget::QuickNote(id)
        } else if kind == SurfaceKind::Anoints {
            TextTarget::Anoints(id)
        } else {
            TextTarget::CheatSheet(id)
        }),
        ..panel(kind, id)
    }
}

fn purchase_keys(count: u8, id: u64, region: Option<PhysicalRect>) -> Surface {
    Surface {
        rect: region.unwrap_or(ITEM_RECT),
        digits: Some(Digits {
            keys: DigitRow::first(count),
            target: Purchase(id),
            needs_cursor: region.is_some(),
        }),
        ..panel(SurfaceKind::Acquire, id)
    }
}

#[test]
fn digit_snapshot_never_borrows_the_next_owners_unrestricted_region() {
    let (state, _rx) = wheel_state();
    let controls = &state.controls;
    controls.set_scene(scene([purchase_keys(4, 11, Some(ITEM_RECT))]));
    let outside = PhysicalPoint { x: 0, y: 0 };
    assert!(!ITEM_RECT.contains(outside));
    let first = controls.key_scene().unwrap().digit(1, false, || {
        controls.set_scene(scene([purchase_keys(2, 12, None)]));
        Some(outside)
    });
    assert_eq!(first, None);
    assert_eq!(
        controls.key_scene().unwrap().digit(1, false, || None),
        Some(Purchase(12))
    );
}

#[test]
fn digit_publication_preserves_the_owner_and_caps_the_count() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 1));
    with_state(|s| emit_deadlines(s, 201));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    for target in [
        Purchase(u64::MAX),
        DigitTarget::Layout(73, ActionKey::GuideHint),
        DigitTarget::CheatSheet(73),
        DigitTarget::Rank(73),
        DigitTarget::Stash(73),
    ] {
        for count in 0..=u8::MAX {
            controls.set_scene(scene([Surface {
                digits: Some(Digits {
                    keys: DigitRow::first(count),
                    target,
                    needs_cursor: false,
                }),
                ..panel(SurfaceKind::Acquire, 73)
            }]));
            assert_eq!(
                controls
                    .key_scene()
                    .unwrap()
                    .digit(1, false, || panic!("전체 영역은 커서를 읽지 않는다")),
                (count != 0).then_some(target)
            );
            for row in [1, 9, 10] {
                let index = u16::from(row) + 1;
                let taken = row <= count.min(9);
                assert_eq!(key_input(index, true, 10), taken);
                assert_eq!(key_input(index, false, 20), taken);
                assert_eq!(
                    rx.try_recv().ok(),
                    taken.then_some(HookEvent::Digit { row, target })
                );
            }
        }
    }
}

#[test]
fn digit_rect_lets_digits_through_once_the_cursor_leaves() {
    let (state, _rx) = wheel_state();
    let controls = &state.controls;
    let inside = PhysicalPoint { x: -190, y: 60 };
    let outside = PhysicalPoint { x: 0, y: 0 };
    controls.set_scene(scene([purchase_keys(3, 17, Some(ITEM_RECT))]));
    assert!(ITEM_RECT.contains(inside) && !ITEM_RECT.contains(outside));
    assert_eq!(
        controls
            .key_scene()
            .unwrap()
            .digit(1, false, || Some(inside)),
        Some(Purchase(17))
    );
    assert_eq!(
        controls
            .key_scene()
            .unwrap()
            .digit(1, false, || Some(outside)),
        None
    );
    assert_eq!(controls.key_scene().unwrap().digit(1, false, || None), None);
    let held = controls.scene.write().unwrap();
    assert!(controls.key_scene().is_none());
    drop(held);
    controls.set_scene(scene([purchase_keys(3, 17, None)]));
    assert_eq!(
        controls
            .key_scene()
            .unwrap()
            .digit(1, false, || Some(outside)),
        Some(Purchase(17))
    );
}

#[test]
fn a_closed_popup_cannot_take_a_fresh_flask_press_or_change_a_held_one() {
    let (controls, rx) = short_long_keyboard();
    controls.set_scene(scene([purchase_keys(1, 11, None)]));
    assert!(key_input(2, true, 10));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 1,
            target: Purchase(11)
        })
    );

    controls.set_scene(scene([]));
    assert!(key_input(2, false, 11));
    assert!(!key_input(2, true, 12));
    controls.set_scene(scene([purchase_keys(1, 12, None)]));
    assert!(!key_input(2, true, 13));
    assert!(!key_input(2, false, 14));
    assert!(rx.is_empty());

    let writing = controls.scene.write().unwrap();
    assert!(!key_input(2, true, 15));
    drop(writing);
    assert!(!key_input(2, false, 16));
    assert!(rx.is_empty());
    assert!(key_input(2, true, 17));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 1,
            target: Purchase(12)
        })
    );
    assert!(key_input(2, false, 18));
}

#[test]
fn cursor_lookup_runs_after_releasing_the_digit_lock() {
    let (state, _rx) = wheel_state();
    let controls = &state.controls;
    controls.set_scene(scene([purchase_keys(3, 17, Some(ITEM_RECT))]));
    let inside = PhysicalPoint { x: -190, y: 60 };
    let actual = controls.key_scene().unwrap().digit(1, false, || {
        assert!(controls.scene.try_write().is_ok());
        controls.set_scene(scene([purchase_keys(4, 19, Some(LINKS_RECT))]));
        Some(inside)
    });
    assert_eq!(actual, Some(Purchase(17)));
    assert_eq!(
        controls
            .key_scene()
            .unwrap()
            .digit(1, false, || Some(inside)),
        None
    );
}

#[test]
fn menu_watch_skips_hit_test_during_a_rect_write() {
    let menu = MenuWatch::default();
    let outside = PhysicalPoint { x: 0, y: 0 };
    menu.activate(41, ITEM_RECT);
    assert_eq!(menu.outside(outside), Some(41));

    let guard = menu.rect.write().unwrap();
    assert_eq!(menu.outside(outside), None);
    drop(guard);
    assert_eq!(menu.outside(outside), Some(41));
}

#[test]
fn hidden_menu_keeps_preparation_without_intercepting_input() {
    let menu = MenuWatch::default();
    let outside = PhysicalPoint { x: 0, y: 0 };
    menu.prepare(41);
    menu.report_prepared(41, true);
    menu.activate(41, ITEM_RECT);
    menu.deactivate();
    assert_eq!(menu.id(), 0);
    assert_eq!(menu.outside(outside), None);
    assert_eq!(menu.requested_id(), 41);
    assert_eq!(menu.prepared(41), Some(true));

    menu.activate(41, ITEM_RECT);
    assert_eq!(menu.outside(outside), Some(41));
}

#[test]
fn item_menu_preparation_waits_for_install_and_leaves_input_unchanged_until_armed() {
    let (controls, rx) = short_long_keyboard();
    let menu = &controls.item_menu;
    menu.prepare(41);
    assert_eq!(menu.prepared(41), None);
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert!(key_input(0x01, true, 100));
    assert!(key_input(0x01, false, 101));
    assert!(rx.try_recv().is_err());

    with_state(|state| {
        state.unhook_mouse = |_| Ok(());
        sync_mode_at(state, 102, || {
            assert_eq!(menu.prepared(41), None);
            Ok(HHOOK(std::ptr::dangling_mut()))
        });
    });
    assert_eq!(menu.prepared(41), Some(true));
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert!(rx.try_recv().is_err());

    menu.activate(41, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 41)]));
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
    assert!(key_input(0x01, true, 103));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::ItemMenu, 41).id))
    );

    menu.clear();
    with_state(|state| {
        sync_mode_at(state, 104, || panic!("닫힌 메뉴에는 설치하지 않는다"));
        assert!(state.mouse_hook.is_none());
    });
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert!(rx.try_recv().is_err());
}

#[test]
fn item_menu_preparation_failure_is_acknowledged_for_only_that_window() {
    let (controls, _rx) = short_long_keyboard();
    let menu = &controls.item_menu;
    menu.prepare(41);
    with_state(|state| sync_mode_at(state, 100, || Err(mouse_install_error())));
    assert_eq!(menu.prepared(41), Some(false));
    menu.clear();
    menu.prepare(42);
    assert_eq!(menu.prepared(42), None);
}

#[test]
fn outside_click_notifies_and_passes_to_game() {
    let (controls, rx) = short_long_keyboard();
    controls.item_menu.activate(41, ITEM_RECT);
    for (x, y) in [(-201, 50), (-170, 69), (-171, 70)] {
        assert!(!mouse_input(WM_LBUTTONDOWN, x, y));
        assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
    }
}

#[test]
fn a_menu_without_a_rect_ignores_clicks_and_closes_on_escape() {
    let (controls, rx) = short_long_keyboard();
    controls.item_menu.activate(41, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 41)]));
    controls.item_menu.clear();
    controls.set_scene(scene([]));
    controls.item_menu.activate(42, None::<PhysicalRect>);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 42)]));
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert!(rx.is_empty());
    key_input(ESC_SCAN, true, 100);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::ItemMenu, 42).id))
    );
}

#[test]
fn click_inside_menu_does_not_close() {
    use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;

    let (controls, rx) = short_long_keyboard();
    controls.item_menu.activate(41, ITEM_RECT);
    assert!(!mouse_input(WM_LBUTTONDOWN, -200, 50));
    assert!(!mouse_input(WM_LBUTTONDOWN, -171, 69));
    assert!(!mouse_input(WM_LBUTTONUP, 0, 0));
    assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert!(rx.try_recv().is_err());
}

#[test]
fn escape_closes_only_the_menu_and_the_next_one_works_as_before() {
    let (controls, rx) = short_long_keyboard();
    let token = store_mode(&controls.mode, Mode::Wheel);
    controls.item_menu.activate(41, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 41)]));
    assert!(key_input(0x01, true, 100), "게임은 이 ESC를 받지 않는다");
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::ItemMenu, 41).id))
    );
    controls.item_menu.clear();
    controls.set_scene(scene([]));
    controls.item_menu.activate(42, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 42)]));
    assert!(key_input(0x01, true, 101));
    assert!(key_input(0x01, false, 102));
    assert!(rx.try_recv().is_err());
    assert!(key_input(0x01, true, 103));
    controls.item_menu.clear();
    controls.set_scene(scene([]));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::ItemMenu, 42).id))
    );
    assert!(key_input(0x01, false, 104));
    assert!(key_input(0x01, true, 105));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::ModeEnded(EndedMode::Wheel {
            epoch: wheel_epoch(token)
        }))
    );
}

#[test]
fn full_action_queue_still_ends_wheel_and_retries_the_latest_epoch() {
    let (controls, _) = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    let filler = HookEvent::DismissItemMenu { id: 1 };
    tx.try_send(filler).unwrap();
    with_state(|s| s.tx = tx);

    let mut epoch = 0;
    for at in [100, 200] {
        epoch = wheel_epoch(store_mode(&controls.mode, Mode::Wheel));
        assert!(!key_input(ESC_SCAN, true, at));
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert!(!key_input(ESC_SCAN, true, at + 1));
        assert!(!key_input(ESC_SCAN, false, at + 2));
    }
    assert_eq!(rx.try_recv(), Ok(filler));
    with_state(watchdog);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::ModeEnded(EndedMode::Wheel { epoch }))
    );
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn modified_escape_and_background_input_do_not_dismiss() {
    let (controls, rx) = short_long_keyboard();
    controls.item_menu.activate(41, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 41)]));
    for modifier in [0x1d, 0x2a, 0x38, 0x15b] {
        let _ = key_input(modifier, true, 100);
        assert!(!key_input(0x01, true, 101));
        assert!(!key_input(0x01, false, 102));
        let _ = key_input(modifier, false, 103);
    }
    with_state(|s| mock_foreground(s, false));
    assert!(!key_input(0x01, true, 104));
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_full_queue_leaves_the_menu_escape_to_the_game_and_ends_the_tree() {
    let (controls, _) = tree_keyboard();
    controls.item_menu.activate(41, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 41)]));
    let (tx, rx) = async_channel::bounded(1);
    tx.try_send(HookEvent::EscapeLongPress).unwrap();
    with_state(|s| s.tx = tx);

    assert!(!key_input(ESC_SCAN, true, 100));
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    assert!(!key_input(ESC_SCAN, false, 101));
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
}

#[test]
fn no_events_when_menu_closed() {
    let (controls, rx) = short_long_keyboard();
    for time in [100, 110] {
        assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
        assert!(key_input(0x01, true, time));
        assert!(key_input(0x01, false, time + 1));
        assert!(rx.try_recv().is_err());
        if time == 100 {
            controls.item_menu.activate(41, ITEM_RECT);
            assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
            assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
            controls.item_menu.clear();
        }
    }
}

#[test]
fn short_escape_queues_one_replay_and_marked_inputs_do_not_reenter() {
    let (_, rx) = short_long_keyboard();
    let down = u32::MAX - 120;
    assert!(key_input(ESC_SCAN, true, down));
    let before = down.wrapping_add(249);
    with_state(|s| emit_deadlines(s, before));
    assert!(key_input(ESC_SCAN, false, before));
    with_state(|s| {
        assert_eq!(
            s.pending_key_taps,
            [PendingTap::Key(ReplayTap {
                scan: ESC_SCAN,
                modifiers: 0
            })]
        )
    });
    assert!(!marked_key_input(ESC_SCAN, true, before, INPUT_MARK));
    assert!(!marked_key_input(ESC_SCAN, false, before + 1, INPUT_MARK));
    with_state(|s| {
        emit_deadlines(s, before + 300);
        assert_eq!(
            s.pending_key_taps,
            [PendingTap::Key(ReplayTap {
                scan: ESC_SCAN,
                modifiers: 0
            })]
        );
    });
    assert!(rx.try_recv().is_err());
    with_state(|s| assert_eq!(s.stats.take_counts(), SafetyCounts::default()));
}

#[test]
fn escape_tap_is_not_replayed_after_a_modifier_was_pressed() {
    let (_, rx) = short_long_keyboard();
    for modifier in [0x1d, 0x2a, 0x38, 0x15b] {
        for released_before_escape in [false, true] {
            assert!(key_input(ESC_SCAN, true, 100));
            assert!(!key_input(modifier, true, 110));
            if released_before_escape {
                assert!(!key_input(modifier, false, 120));
            }
            assert!(key_input(ESC_SCAN, false, 130));
            if !released_before_escape {
                assert!(!key_input(modifier, false, 140));
            }
            with_state(|s| assert!(s.pending_key_taps.is_empty()));
            assert!(rx.try_recv().is_err());
        }
    }
    assert!(key_input(ESC_SCAN, true, 200));
    assert!(key_input(ESC_SCAN, false, 230));
    with_state(|s| {
        assert_eq!(
            s.pending_key_taps,
            [PendingTap::Key(ReplayTap {
                scan: ESC_SCAN,
                modifiers: 0
            })]
        )
    });
}

#[test]
fn hold_opens_once_and_swallows_repeats_and_release() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(ESC_SCAN, true, 100));
    assert!(key_input(ESC_SCAN, true, 300));
    with_state(|s| emit_deadlines(s, 349));
    assert!(rx.try_recv().is_err());
    with_state(|s| emit_deadlines(s, 350));
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    controls.escape_menu.activate(72, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::MenuWidget, 72)]));
    assert!(key_input(ESC_SCAN, true, 351));
    assert!(key_input(ESC_SCAN, false, 370));
    with_state(|s| {
        emit_deadlines(s, 700);
        assert!(s.pending_key_taps.is_empty());
        assert_eq!(s.stats.take_counts(), consumed(1));
    });
    assert!(rx.try_recv().is_err());
}

#[test]
fn release_at_the_deadline_opens_even_if_the_timer_has_not_run() {
    let (_, rx) = short_long_keyboard();
    for (down, elapsed) in [(100, 250), (500, 260)] {
        assert!(key_input(ESC_SCAN, true, down));
        assert!(key_input(ESC_SCAN, false, down + elapsed));
        assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    }
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
    assert!(rx.try_recv().is_err());
}

#[test]
fn visible_escape_menu_only_dismisses_and_keeps_the_escape_pair() {
    let (controls, rx) = short_long_keyboard();
    controls.escape_menu.activate(72, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::MenuWidget, 72)]));
    assert!(!mouse_input(WM_RBUTTONDOWN, ITEM_RECT.x, ITEM_RECT.y));
    assert!(rx.try_recv().is_err());
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ClickOutsideWidget { id: 72 }));
    assert!(key_input(ESC_SCAN, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::MenuWidget, 72).id))
    );
    controls.escape_menu.clear();
    controls.set_scene(scene([]));
    assert!(key_input(ESC_SCAN, true, 120));
    assert!(key_input(ESC_SCAN, false, 130));
    with_state(|s| {
        emit_deadlines(s, 400);
        assert!(s.pending_key_taps.is_empty());
    });
    assert!(rx.try_recv().is_err());
}

#[test]
fn gem_cut_alt_passes_to_game_and_escape_closes_only_the_panel() {
    let (controls, rx) = short_long_keyboard();
    controls.gem_cut.store(72, Ordering::Release);
    controls.set_scene(scene([panel(SurfaceKind::GemCut, 72)]));
    assert!(!key_input(0x38, true, 90));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::GemCutAlt { id: 72, held: true })
    );
    assert!(!key_input(0x138, true, 91));
    assert!(!key_input(0x38, false, 92));
    assert!(rx.try_recv().is_err());
    assert!(!key_input(0x138, false, 93));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::GemCutAlt {
            id: 72,
            held: false
        })
    );
    assert!(key_input(ESC_SCAN, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::GemCut, 72).id))
    );
    controls.gem_cut.store(0, Ordering::Release);
    controls.set_scene(scene([]));
    assert!(key_input(ESC_SCAN, true, 120));
    assert!(key_input(ESC_SCAN, false, 130));
    with_state(|s| {
        emit_deadlines(s, 400);
        assert!(s.pending_key_taps.is_empty());
    });
    assert!(rx.try_recv().is_err());
}

#[test]
fn covered_stash_does_not_receive_clicks_or_item_keys() {
    let (controls, rx) = keyboard_at(Mode::Default, 0);
    controls.stash_tabs.store(41, Ordering::Release);
    controls.watch_stash_keys(Some(stash_keys()));
    let rect = stash_keys().rect;
    for kind in [SurfaceKind::ItemMenu, SurfaceKind::CheatSheet] {
        controls.set_scene(scene([front(kind, rect)]));
        assert!(!mouse_input(WM_LBUTTONDOWN, STASH_BUTTON.x, STASH_BUTTON.y));
        assert!(rx.is_empty(), "{kind:?} 누름이 창고에 전달됨");
        for scan in [SPACE_SCAN, LEFT_ALT_SCAN] {
            assert!(!key_input_at(0, scan, true, 100, 0, || Some(STASH_ITEM)));
            assert!(!key_input(scan, false, 101));
            assert!(rx.is_empty());
        }
    }
    controls.set_scene(scene([front(SurfaceKind::Stash, rect)]));
    assert!(
        controls
            .stash_press(SPACE_SCAN, 0, || Some(STASH_ITEM))
            .is_some()
    );
    controls.item_menu.activate(42, rect);
    assert!(
        controls
            .stash_press(SPACE_SCAN, 0, || Some(STASH_ITEM))
            .is_none()
    );
    // 누르고 있는 맵 정보는 영역을 옮겨도 바깥 클릭으로 닫히지 않는다.
    controls.item_menu.deactivate();
    controls.item_menu.activate(43, None);
    assert!(
        controls
            .stash_press(SPACE_SCAN, 0, || Some(STASH_ITEM))
            .is_some()
    );
    controls.item_menu.update_rect(43, rect);
    for scan in [SPACE_SCAN, LEFT_ALT_SCAN] {
        assert!(controls.stash_press(scan, 0, || Some(STASH_ITEM)).is_none());
    }
    controls.item_menu.update_rect(43, ITEM_RECT);
    assert_eq!(controls.item_menu.outside(STASH_ITEM), None);
    assert!(
        controls
            .stash_press(SPACE_SCAN, 0, || Some(STASH_ITEM))
            .is_some()
    );
}

#[test]
fn quick_stash_click_passes_through_and_reports_only_the_press() {
    use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;

    let (controls, rx) = keyboard_at(Mode::Default, 0);
    controls.stash_tabs.store(41, Ordering::Release);
    with_state(|s| {
        s.unhook_mouse = |_| Ok(());
        sync_mode_at(s, 100, || Ok(HHOOK(std::ptr::dangling_mut())));
        assert!(s.mouse_hook.is_some());
    });

    // 커서를 다시 확인하기 전에 누르고 떼도 누른 위치가 한 번 전달돼야 한다.
    assert!(!mouse_input(WM_LBUTTONDOWN, 279, 212));
    assert!(!mouse_input(WM_LBUTTONUP, 145, 320));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::StashPress {
            id: 41,
            point: PhysicalPoint { x: 279, y: 212 },
        }))
    );
    assert!(!mouse_input(WM_RBUTTONDOWN, 279, 212));
    assert!(!mouse_input(WM_RBUTTONUP, 279, 212));
    with_state(|s| {
        assert!(s.mouse_hook.is_some());
        mock_foreground(s, false);
    });
    assert!(!mouse_input(WM_LBUTTONDOWN, 279, 212));
    assert!(rx.is_empty());

    with_state(|s| mock_foreground(s, true));
    controls.stash_tabs.store(0, Ordering::Release);
    with_state(|s| {
        sync_mode_at(s, 101, || panic!("창고가 닫혔다"));
        assert!(s.mouse_hook.is_none());
    });
    assert!(!mouse_input(WM_LBUTTONDOWN, 279, 212));
    assert!(rx.is_empty());
}

// 1080p 화폐 탭의 두루마리 조각과 첫 하위 탭 버튼. 게임 창은 왼쪽 모니터에 있다.
const STASH_ITEM: PhysicalPoint = PhysicalPoint { x: -1840, y: 250 };
const STASH_BUTTON: PhysicalPoint = PhysicalPoint { x: -1800, y: 200 };

fn stash_keys() -> StashKeys {
    use exile_core::stash_ninja::{Layout, Tab, config::TabConfig, view::OpenTab};
    let layout = Layout::poe1();
    let rect = PhysicalRect {
        x: -1920,
        y: 50,
        width: 1920,
        height: 1080,
    };
    let tab = layout.tab(Tab::Currency1).unwrap();
    StashKeys {
        id: 41,
        rect,
        tab: Arc::new(OpenTab::new(
            &layout,
            tab,
            rect.size(),
            false,
            &TabConfig::new(layout.game),
        )),
    }
}

#[test]
fn stash_keys_take_shift_digits_and_space_and_observe_left_alt() {
    let (controls, rx) = keyboard_at(Mode::Default, 0);
    let keys = stash_keys();
    let item = Some(STASH_ITEM);
    let empty = Some(PhysicalPoint {
        x: keys.rect.x,
        y: keys.rect.y,
    });
    let press = |scan, time, cursor| key_input_at(0, scan, true, time, 0, || cursor);
    controls.watch_stash_keys(Some(keys));
    // Shift나 Ctrl과 함께 누른 1~5만 묶음을 고른다. 뗄 때까지 게임에 가지 않는다.
    for (modifier, digit, set) in [(0x2a, 0x02, 1), (0x1d, 0x06, 5)] {
        let _ = key_input(modifier, true, 100);
        assert!(key_input(digit, true, 101));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::StashKey {
                id: 41,
                key: StashKey::Bookmark(set),
                cursor: None,
            })
        );
        assert!(key_input(digit, true, 102), "자동 반복도 막는다");
        assert!(rx.try_recv().is_err(), "자동 반복은 알리지 않는다");
        assert!(key_input(digit, false, 103));
        let _ = key_input(modifier, false, 104);
    }
    // Alt와 함께나 6은 보지 않는다. 커서가 칸 위가 아니면 Space도 넘긴다.
    let _ = key_input(0x38, true, 110);
    assert!(!key_input(0x02, true, 111));
    assert!(!key_input(0x02, false, 112));
    let _ = key_input(0x38, false, 113);
    let _ = key_input(0x2a, true, 114);
    assert!(!key_input(0x07, true, 115));
    assert!(!key_input(0x07, false, 116));
    let _ = key_input(0x2a, false, 117);
    assert!(!press(SPACE_SCAN, 118, empty));
    assert!(!key_input(SPACE_SCAN, false, 119));
    assert!(rx.try_recv().is_err());

    // 커서만 옮겨도 누른 순간의 칸으로 결정한다.
    controls.set_scene(scene([text_panel(SurfaceKind::CheatSheet, 51, ITEM_RECT)]));
    assert!(key_input_at(0, SPACE_SCAN, true, 120, 0, || {
        assert!(controls.stash_keys.try_write().is_ok());
        item
    }));
    controls.set_scene(scene([]));
    assert!(press(SPACE_SCAN, 120, empty));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::StashKey {
            id: 41,
            key: StashKey::Add,
            cursor: item,
        })
    );
    assert!(key_input(SPACE_SCAN, false, 121));
    assert!(!press(LEFT_ALT_SCAN, 122, item), "왼쪽 Alt는 게임에도 간다");
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::StashKey {
            id: 41,
            key: StashKey::Remove,
            cursor: item,
        })
    );
    assert!(!press(LEFT_ALT_SCAN, 123, item));
    assert!(rx.try_recv().is_err(), "누르고 있는 Alt는 한 번만 알린다");
    assert!(!key_input(LEFT_ALT_SCAN, false, 124));
    assert!(!press(0x138, 125, item), "오른쪽 Alt는 보지 않는다");
    assert!(!key_input(0x138, false, 126));
    assert!(rx.try_recv().is_err());

    for cursor in [empty, Some(STASH_BUTTON), None] {
        assert!(!press(SPACE_SCAN, 127, cursor));
        assert!(!press(SPACE_SCAN, 128, item));
        assert!(!key_input(SPACE_SCAN, false, 129));
        assert!(!press(LEFT_ALT_SCAN, 130, cursor));
        assert!(!key_input(LEFT_ALT_SCAN, false, 131));
        assert!(rx.try_recv().is_err());
    }
    let writing = controls.stash_keys.write().unwrap();
    assert!(!press(SPACE_SCAN, 132, item));
    drop(writing);
    assert!(!key_input(SPACE_SCAN, false, 133));
    // 커서를 읽는 사이 같은 자리에 열린 새 탭이 이전 탭의 누름을 가져가면 안 된다.
    assert!(!key_input_at(0, SPACE_SCAN, true, 134, 0, || {
        controls.watch_stash_keys(Some(StashKeys {
            id: 1 << 40,
            ..stash_keys()
        }));
        item
    }));
    assert!(!key_input(SPACE_SCAN, false, 135));
    assert_eq!(
        controls.stash_press(SPACE_SCAN, 0, || item),
        Some((1 << 40, StashKey::Add, item))
    );
    controls.watch_stash_keys(None);
    assert!(!press(SPACE_SCAN, 136, item));
    assert!(!key_input(SPACE_SCAN, false, 137));
    assert!(rx.try_recv().is_err());
}

#[test]
fn search_field_takes_typing_keys_only_while_it_is_published() {
    let (controls, rx) = short_long_keyboard();
    let keys = text_panel(
        SurfaceKind::CheatSheet,
        51,
        PhysicalRect {
            x: -100_000,
            y: -100_000,
            width: 200_000,
            height: 200_000,
        },
    );
    // 검색칸을 누르기 전부터 누르던 키는 뗄 때까지 게임의 것이다.
    assert!(!key_input(0x11, true, 90));
    controls.set_scene(scene([keys]));
    assert!(!key_input(0x11, true, 91));
    assert!(!key_input(0x11, false, 92));
    for (scan, key) in [
        (0x14, TextKey::Char('t')),
        (0x03, TextKey::Char('2')),
        (SPACE_SCAN, TextKey::Char(' ')),
        (0x0e, TextKey::Backspace),
        (0x1c, TextKey::Enter),
        (ESC_SCAN, TextKey::Escape),
    ] {
        assert!(key_input(scan, true, 100));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Text {
                target: TextTarget::CheatSheet(51),
                key
            })
        );
        assert!(key_input(scan, true, 101), "자동 반복도 막는다");
        if key == TextKey::Backspace {
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Text {
                    target: TextTarget::CheatSheet(51),
                    key
                })
            );
        }
        // 누르는 동안 입력이 끝나도 뗌이 게임으로 새지 않는다.
        controls.set_scene(scene([]));
        assert!(key_input(scan, false, 102));
        assert!(rx.try_recv().is_err());
        controls.set_scene(scene([keys]));
    }
    controls.set_scene(scene([]));
    assert!(!key_input(0x14, true, 110));
    assert!(!key_input(0x14, false, 111));
    assert!(rx.try_recv().is_err());
}

/// 시험하는 컴퓨터의 커서가 어디 있든 안에 드는 영역.
const EVERYWHERE: PhysicalRect = PhysicalRect {
    x: -100_000,
    y: -100_000,
    width: 200_000,
    height: 200_000,
};

#[test]
fn a_modified_digit_goes_to_the_layout_behind_a_hovered_sheet() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    settings.hotkeys.toggle_guide = Some(exile_core::settings::Hotkey::parse("Ctrl+2").unwrap());
    with_state(|s| {
        s.dispatcher = Dispatcher::new(
            build_tables(&settings, crate::keys::resolve).unwrap(),
            1000,
            200,
            200,
        );
    });
    assert!(key_input(0x0f, true, 1));
    with_state(|s| emit_deadlines(s, 201));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    let digits = |target, needs_cursor| {
        Some(Digits {
            keys: DigitRow::first(3),
            target,
            needs_cursor,
        })
    };
    controls.set_scene(scene([
        Surface {
            digits: digits(DigitTarget::Layout(11, ActionKey::GuideHint), false),
            ..panel(SurfaceKind::Layout, 11)
        },
        Surface {
            rect: EVERYWHERE,
            digits: digits(DigitTarget::CheatSheet(12), true),
            ..panel(SurfaceKind::CheatSheet, 12)
        },
    ]));
    let digit = |target| Ok(HookEvent::Digit { row: 1, target });

    assert!(!key_input(0x2a, true, 100));
    assert!(key_input(2, true, 101));
    assert_eq!(
        rx.try_recv(),
        digit(DigitTarget::Layout(11, ActionKey::GuideHint))
    );
    assert!(key_input(2, true, 102), "자동 반복도 막는다");
    assert!(key_input(2, false, 103));
    // 배치도에 없는 번호는 뒤 창으로 넘기지 않고 게임에 보낸다.
    assert!(!key_input(5, true, 104));
    assert!(!key_input(5, false, 105));
    assert!(!key_input(0x2a, false, 106));
    assert!(rx.is_empty());

    assert!(key_input(2, true, 110));
    assert_eq!(rx.try_recv(), digit(DigitTarget::CheatSheet(12)));
    assert!(key_input(2, false, 111));

    assert!(!key_input(0x1d, true, 120));
    assert!(key_input(3, true, 121));
    expect_action(&rx, ActionKey::ToggleGuide, ActionPhase::Press);
}

#[test]
fn an_escape_held_while_a_scene_is_written_still_ends_as_usual() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(ESC_SCAN, true, 100));
    let writing = controls.scene.write().unwrap();
    assert!(key_input(ESC_SCAN, false, 130));
    drop(writing);
    with_state(|s| {
        assert_eq!(s.pending_key_taps.len(), 1, "짧은 ESC는 게임에 다시 보낸다");
        s.pending_key_taps.clear();
    });
    assert!(rx.is_empty());

    assert!(key_input(ESC_SCAN, true, 500));
    let writing = controls.scene.write().unwrap();
    with_state(|s| emit_deadlines(s, 750));
    drop(writing);
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    assert!(key_input(ESC_SCAN, false, 760));
}

#[test]
fn an_escape_pressed_after_a_window_closed_is_not_held_back_by_that_window() {
    let (controls, rx) = short_long_keyboard();
    let cut = panel(SurfaceKind::GemCut, 72);
    for (time, long) in [(100, false), (1000, true)] {
        controls.set_scene(scene([cut]));
        assert!(key_input(ESC_SCAN, true, time));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Close(cut.id)));
        assert!(key_input(ESC_SCAN, false, time + 10));

        controls.set_scene(scene([]));
        assert!(key_input(ESC_SCAN, true, time + 100));
        let writing = controls.scene.write().unwrap();
        if long {
            with_state(|s| emit_deadlines(s, time + 350));
        } else {
            assert!(key_input(ESC_SCAN, false, time + 130));
        }
        drop(writing);
        if long {
            assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
        } else {
            with_state(|s| {
                assert_eq!(s.pending_key_taps.len(), 1, "게임이 ESC를 받는다");
                s.pending_key_taps.clear();
            });
        }
        assert!(rx.is_empty());
    }
}

#[test]
fn a_field_being_typed_in_takes_digits_and_escape_before_the_front_window() {
    let (controls, rx) = short_long_keyboard();
    // 시세 창은 커서를 가리지 않으므로 검색칸보다 앞에 있어도 검색칸이 커서 아래다.
    let stash = Surface {
        digits: Some(Digits {
            keys: DigitRow::first(5),
            target: DigitTarget::Stash(90),
            needs_cursor: false,
        }),
        ..panel(SurfaceKind::Stash, 90)
    };
    for (field, target) in [
        (
            text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT),
            TextTarget::QuickNote(60),
        ),
        (
            text_panel(SurfaceKind::CheatSheet, 61, EVERYWHERE),
            TextTarget::CheatSheet(61),
        ),
        (
            text_panel(SurfaceKind::Anoints, 62, EVERYWHERE),
            TextTarget::Anoints(62),
        ),
    ] {
        controls.set_scene(scene([field, stash]));
        for (scan, key) in [(2, TextKey::Char('1')), (ESC_SCAN, TextKey::Escape)] {
            assert!(key_input(scan, true, 100));
            assert_eq!(rx.try_recv(), Ok(HookEvent::Text { target, key }));
            assert!(key_input(scan, false, 101));
        }
        assert!(rx.is_empty());
    }
}

#[test]
fn held_backspace_does_not_edit_the_replacement_field() {
    let (controls, rx) = short_long_keyboard();
    let rect = EVERYWHERE;
    controls.set_scene(scene([text_panel(SurfaceKind::CheatSheet, 51, rect)]));
    assert!(key_input(0x0e, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Text {
            target: TextTarget::CheatSheet(51),
            key: TextKey::Backspace
        })
    );
    controls.set_scene(scene([text_panel(SurfaceKind::Anoints, 52, rect)]));
    assert!(key_input(0x0e, true, 101));
    assert!(key_input(0x0e, false, 102));
    assert!(rx.is_empty());
    assert!(key_input(0x0e, true, 103));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Text {
            target: TextTarget::Anoints(52),
            key: TextKey::Backspace
        })
    );
    assert!(key_input(0x0e, false, 104));
}

#[test]
fn search_field_distinguishes_korean_keys_from_right_alt_and_ctrl() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_HANGUL, VK_HANJA};
    let (controls, rx) = keyboard_at(Mode::Default, 0);
    controls.set_scene(scene([text_panel(SurfaceKind::CheatSheet, 51, ITEM_RECT)]));
    let q = |typing| {
        assert_eq!(key_input(0x10, true, 101), typing);
        assert_eq!(key_input(0x10, false, 102), typing);
        if typing {
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Text {
                    target: TextTarget::CheatSheet(51),
                    key: TextKey::Char('q')
                })
            );
        }
        assert!(rx.is_empty());
    };
    for (language, modifier, scan) in [(VK_HANGUL, VK_RMENU, 0x138), (VK_HANJA, VK_RCONTROL, 0x11d)]
    {
        let language_key =
            |down| assert!(!virtual_key_input(language.0.into(), scan, down, 100, 0));
        let modifier_key =
            |down| assert!(!virtual_key_input(modifier.0.into(), scan, down, 100, 0));
        language_key(true);
        q(true);
        language_key(false);
        modifier_key(true);
        q(false);
        // 재진입 동안 같은 스캔 코드로 수정키를 떼고 언어 키를 누른다.
        with_state(|_| {
            modifier_key(false);
            language_key(true);
        });
        q(true);
        language_key(false);
        with_state(|_| modifier_key(true));
        q(false);
        modifier_key(false);
        q(true);
    }
    let (_, rx) = keyboard_at(Mode::Tree, 0);
    assert!(!virtual_key_input(VK_HANGUL.0.into(), 0x138, true, 110, 0));
    assert!(!virtual_key_input(VK_HANGUL.0.into(), 0x138, false, 111, 0));
    assert!(rx.is_empty(), "한/영 키로 트리를 숨기지 않는다");
}

#[test]
fn search_field_needs_the_cursor_inside_its_window() {
    let (controls, _rx) = short_long_keyboard();
    controls.set_scene(scene([text_panel(SurfaceKind::CheatSheet, 51, ITEM_RECT)]));
    let inside = PhysicalPoint { x: -190, y: 55 };
    assert_eq!(
        controls.key_scene().unwrap().text(|| Some(inside)),
        Some(TextTarget::CheatSheet(51))
    );
    assert_eq!(
        controls
            .key_scene()
            .unwrap()
            .text(|| Some(PhysicalPoint { x: 0, y: 0 })),
        None
    );
    assert_eq!(controls.key_scene().unwrap().text(|| None), None);
}

#[test]
fn text_keys_leave_shortcuts_and_other_keys_alone() {
    use exile_core::settings::Modifiers;
    assert_eq!(text_key(0x10, 0), Some(TextKey::Char('q')));
    assert_eq!(text_key(0x32, Modifiers::SHIFT), Some(TextKey::Char('M')));
    assert_eq!(text_key(0x0b, 0), Some(TextKey::Char('0')));
    for modifiers in [
        Modifiers::CTRL,
        Modifiers::ALT,
        Modifiers::SHIFT | Modifiers::CTRL,
    ] {
        assert_eq!(text_key(0x10, modifiers), None);
    }
    for scan in [0x0f, 0x1a, 0x27, 0x33, 0x3a, 0x3b, 0x110] {
        assert_eq!(text_key(scan, 0), None, "{scan:#x}");
    }
}

#[test]
fn quick_note_takes_the_keyboard_wherever_the_cursor_is_and_before_a_search_field() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_HANGUL;
    let (controls, rx) = keyboard_at(Mode::Default, 0);
    // 입력칸을 열기 전부터 누르던 이동 키는 뗄 때까지 게임의 것이다.
    assert!(!key_input(0x11, true, 90));
    controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT)]));
    assert!(!key_input(0x11, true, 91));
    assert!(!key_input(0x11, false, 92));
    let search = text_panel(
        SurfaceKind::CheatSheet,
        51,
        PhysicalRect {
            x: -100_000,
            y: -100_000,
            width: 200_000,
            height: 200_000,
        },
    );
    controls.set_scene(scene([
        search,
        text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT),
    ]));
    for (scan, key) in [
        (0x03, TextKey::Char('2')),
        (0x33, TextKey::Char(',')),
        (0x1c, TextKey::Enter),
        (ESC_SCAN, TextKey::Escape),
    ] {
        assert!(key_input(scan, true, 100));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Text {
                target: TextTarget::QuickNote(60),
                key
            })
        );
        assert!(key_input(scan, false, 101));
    }
    let language = HookEvent::Text {
        target: TextTarget::QuickNote(60),
        key: TextKey::Language,
    };
    let hangul = VK_HANGUL.0.into();
    // 훅이 시작되기 전에 게임으로 간 한/영은 뗌을 확인한 뒤에야 메모가 받는다.
    with_state(|s| {
        s.dispatcher
            .seed_held_keys(|i| scan_virtual_key(i) == hangul)
    });
    assert!(!virtual_key_input(hangul, 0x138, true, 108, 0));
    assert!(rx.is_empty());
    with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 109, Recovery));
    // 한/영을 겸하는 오른쪽 Alt는 뗄 때까지 막고, 자동 반복으로 다시 바꾸지 않는다.
    assert!(virtual_key_input(hangul, 0x138, true, 110, 0));
    assert_eq!(rx.try_recv(), Ok(language));
    // 한/영 키가 막혀 있어도 실제 오른쪽 Alt의 양쪽 입력은 게임으로 간다.
    assert!(!virtual_key_input(VK_RMENU.0.into(), 0x138, true, 111, 0));
    assert!(!virtual_key_input(VK_RMENU.0.into(), 0x138, false, 111, 0));
    assert!(virtual_key_input(hangul, 0x138, true, 111, 0));
    assert!(key_input(0x10, true, 111));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Text {
            target: TextTarget::QuickNote(60),
            key: TextKey::Char('q')
        })
    );
    assert!(key_input(0x10, false, 111));
    assert!(virtual_key_input(hangul, 0x138, false, 112, 0));
    assert!(rx.try_recv().is_err());
    // 전용 키는 뗌이 오지 않아도 다음 누름을 받는다.
    for time in [120, 121] {
        assert!(virtual_key_input(hangul, 0x72, true, time, 0));
        assert_eq!(rx.try_recv(), Ok(language));
    }
    controls.set_scene(scene([]));
    assert!(!key_input(0x14, true, 130));
    assert!(!virtual_key_input(hangul, 0x72, true, 131, 0));
    assert!(rx.try_recv().is_err());
}

#[test]
fn quick_note_takes_numpad_digits_but_leaves_navigation_and_ctrl_to_the_game() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_DECIMAL, VK_END, VK_NUMPAD0, VK_NUMPAD1, VK_NUMPAD9,
    };

    let (controls, rx) = short_long_keyboard();
    controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT)]));
    for (vk, scan, digit) in [
        (VK_NUMPAD1, 0x4f, '1'),
        (VK_NUMPAD0, 0x52, '0'),
        (VK_NUMPAD9, 0x49, '9'),
        (VK_DECIMAL, 0x53, '.'),
    ] {
        assert!(virtual_key_input(vk.0.into(), scan, true, 100, 0));
        assert!(virtual_key_input(vk.0.into(), scan, true, 101, 0));
        assert!(virtual_key_input(vk.0.into(), scan, false, 102, 0));
        let key = TextKey::Char(digit);
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Text {
                target: TextTarget::QuickNote(60),
                key
            })
        );
        assert!(rx.is_empty());
    }

    let one = u32::from(VK_NUMPAD1.0);
    for pressed in [true, false] {
        assert!(!virtual_key_input(VK_END.0.into(), 0x4f, pressed, 102, 0));
    }
    assert!(!key_input(0x1d, true, 103));
    for pressed in [true, false] {
        assert!(!virtual_key_input(
            VK_DECIMAL.0.into(),
            0x53,
            pressed,
            104,
            0
        ));
    }
    assert!(!virtual_key_input(one, 0x4f, true, 104, 0));
    assert!(!virtual_key_input(one, 0x4f, false, 105, 0));
    assert!(!key_input(0x1d, false, 106));
    assert!(rx.try_recv().is_err());
}

#[test]
fn quick_note_takes_fresh_enter_and_escape_over_calibration() {
    use super::dispatch::CalibrationKey;

    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    for (scan, key, text) in [
        (0x1c, CalibrationKey::Save, TextKey::Enter),
        (0x11c, CalibrationKey::Save, TextKey::Enter),
        (ESC_SCAN, CalibrationKey::Cancel, TextKey::Escape),
    ] {
        assert!(key_input(scan, true, 100));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Calibration { id: 7, key }));

        controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT)]));
        assert!(key_input(scan, true, 101));
        assert!(key_input(scan, false, 102));
        assert!(rx.is_empty());

        assert!(key_input(scan, true, 103));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Text {
                target: TextTarget::QuickNote(60),
                key: text
            })
        );
        controls.set_scene(scene([]));
        assert!(key_input(scan, true, 104));
        assert!(key_input(scan, false, 105));
        assert!(rx.is_empty());
    }
}

#[test]
fn calibration_does_not_take_fresh_note_keys_during_publication() {
    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    for scan in [0x1c, 0x11c, ESC_SCAN] {
        assert!(key_input(scan, true, 100));
        assert!(matches!(
            rx.try_recv(),
            Ok(HookEvent::Calibration { id: 7, .. })
        ));
        let writing = controls.scene.write().unwrap();
        assert!(key_input(scan, true, 101));
        assert!(key_input(scan, false, 102));
        assert!(!key_input(scan, true, 103));
        drop(writing);
        assert!(!key_input(scan, true, 104));
        assert!(!key_input(scan, false, 105));
        assert!(rx.is_empty());
    }
}

#[test]
fn quick_note_shortcut_does_not_save_calibration() {
    for (binding, modifier, scan) in [
        ("Shift+Enter", 0x2a, 0x1c),
        ("Ctrl+Enter", 0x1d, 0x1c),
        ("Shift+Right", 0x2a, 0x14d),
    ] {
        let (controls, rx) = short_long_keyboard();
        let mut settings = Settings::default();
        settings.hotkeys.quick_note = Some(exile_core::settings::Hotkey::parse(binding).unwrap());
        publish_bindings(&controls, &settings, 200);
        with_state(|s| take_bindings(s, 99));
        controls.watch_calibration(Some(7));
        controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT)]));

        assert!(!key_input(modifier, true, 100));
        assert!(key_input(scan, true, 101));
        expect_action(&rx, ActionKey::QuickNote, ActionPhase::Press);
        assert!(key_input(scan, false, 102));
        expect_action(&rx, ActionKey::QuickNote, ActionPhase::Release);
        assert!(!key_input(modifier, false, 103));
        assert!(rx.is_empty());
    }
}

#[test]
fn quick_note_types_over_the_tree_and_its_own_shortcut_ends_it() {
    for mode in [Mode::Default, Mode::Tree] {
        let (controls, rx) = short_long_keyboard();
        let mut settings = Settings::default();
        settings.hotkeys.quick_note = Some(exile_core::settings::Hotkey::parse("Shift+N").unwrap());
        with_state(|s| {
            s.dispatcher = Dispatcher::new(
                build_tables(&settings, crate::keys::resolve).unwrap(),
                1000,
                200,
                200,
            );
        });
        store_mode(&controls.mode, mode);
        controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT)]));
        for (scan, key) in [
            (0x31, TextKey::Char('n')),
            (0x10, TextKey::Char('q')),
            (ESC_SCAN, TextKey::Escape),
        ] {
            assert!(key_input(scan, true, 100));
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Text {
                    target: TextTarget::QuickNote(60),
                    key
                })
            );
            assert!(key_input(scan, false, 101));
            assert!(rx.try_recv().is_err());
        }
        assert_eq!(load_mode(&controls.mode), mode);
        key_input(0x2a, true, 110);
        assert!(key_input(0x31, true, 111));
        expect_action(&rx, ActionKey::QuickNote, ActionPhase::Press);
        key_input(0x31, false, 112);
        key_input(0x2a, false, 113);
    }
}

#[test]
fn quick_note_reads_punctuation_that_a_search_field_leaves_to_the_game() {
    use exile_core::settings::Modifiers;
    for (scan, plain, shifted) in [
        (0x02, '1', '!'),
        (0x0b, '0', ')'),
        (0x06, '5', '%'),
        (0x0c, '-', '_'),
        (0x35, '/', '?'),
        (0x10, 'q', 'Q'),
    ] {
        assert_eq!(note_key(scan, 0), Some(TextKey::Char(plain)));
        assert_eq!(
            note_key(scan, Modifiers::SHIFT),
            Some(TextKey::Char(shifted))
        );
        assert_eq!(note_key(scan, Modifiers::CTRL), None);
    }
    for scan in [0x0f, 0x3a, 0x3b, 0x148] {
        assert_eq!(note_key(scan, 0), None, "{scan:#x}");
    }
}

#[test]
fn stash_key_needs_shift_or_ctrl_alone() {
    use exile_core::settings::Modifiers;
    let mut keys = stash_keys();
    assert_eq!(
        stash_key(&keys, 0x03, Modifiers::SHIFT | Modifiers::CTRL, None),
        Some(StashKey::Bookmark(2))
    );
    assert_eq!(
        stash_key(&keys, 0x03, 0, None),
        None,
        "맨 숫자는 프로필이다"
    );
    assert_eq!(
        stash_key(&keys, 0x03, Modifiers::SHIFT | Modifiers::ALT, None),
        None
    );
    assert_eq!(
        stash_key(&keys, SPACE_SCAN, Modifiers::SHIFT, Some(STASH_ITEM)),
        None
    );
    keys.id = 0;
    assert_eq!(stash_key(&keys, SPACE_SCAN, 0, Some(STASH_ITEM)), None);
}

#[test]
fn a_yielding_overlay_leaves_escape_to_the_tree_menu_and_search_field() {
    let (controls, rx) = short_long_keyboard();
    let sheet = panel(SurfaceKind::CheatSheet, 42);
    controls.set_scene(scene([sheet]));

    controls.item_menu.activate(72, ITEM_RECT);
    controls.set_scene(scene([sheet, panel(SurfaceKind::ItemMenu, 72)]));
    assert!(key_input(ESC_SCAN, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::ItemMenu, 72).id))
    );
    key_input(ESC_SCAN, false, 105);
    controls.item_menu.clear();
    controls.set_scene(scene([sheet]));

    store_mode(&controls.mode, Mode::Tree);
    key_input(ESC_SCAN, true, 110);
    key_input(ESC_SCAN, false, 115);
    let seen: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(!seen.contains(&HookEvent::Close(sheet.id)), "{seen:?}");
    assert!(
        seen.contains(&HookEvent::ModeEnded(EndedMode::Tree)),
        "{seen:?}"
    );

    controls.set_scene(scene([text_panel(
        SurfaceKind::CheatSheet,
        51,
        PhysicalRect {
            x: -100_000,
            y: -100_000,
            width: 200_000,
            height: 200_000,
        },
    )]));
    assert!(key_input(ESC_SCAN, true, 120));
    key_input(ESC_SCAN, false, 125);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Text {
            target: TextTarget::CheatSheet(51),
            key: TextKey::Escape
        })
    );
    controls.set_scene(scene([sheet]));

    assert!(key_input(ESC_SCAN, true, 130));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Close(sheet.id)));
    key_input(ESC_SCAN, false, 135);

    // 메뉴보다 뒤에 올린 시세 창은 메뉴 위에서도 ESC를 받는다.
    let stash = panel(SurfaceKind::Stash, 41);
    controls.set_scene(scene([stash, sheet]));
    assert!(key_input(ESC_SCAN, true, 140));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Close(sheet.id)));
    key_input(ESC_SCAN, false, 145);
    controls.item_menu.activate(72, ITEM_RECT);
    controls.set_scene(scene([
        Surface {
            raised: 1,
            ..panel(SurfaceKind::ItemMenu, 72)
        },
        stash,
        sheet,
    ]));
    assert!(key_input(ESC_SCAN, true, 150));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Close(stash.id)));
}

#[test]
fn escape_closes_the_watched_overlay_after_the_escape_menu() {
    let (controls, rx) = short_long_keyboard();
    let stash = panel(SurfaceKind::Stash, 41);
    controls.set_scene(scene([stash]));
    controls.escape_menu.activate(72, ITEM_RECT);
    controls.set_scene(scene([stash, panel(SurfaceKind::MenuWidget, 72)]));
    assert!(key_input(ESC_SCAN, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::MenuWidget, 72).id))
    );
    key_input(ESC_SCAN, false, 105);
    controls.escape_menu.clear();
    controls.set_scene(scene([stash]));
    assert!(key_input(ESC_SCAN, true, 110));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Close(stash.id)));
    key_input(ESC_SCAN, false, 115);
    // 감시를 끄면 짧은 Esc는 다른 창이 없을 때처럼 게임에 한 번 다시 보낸다.
    controls.set_scene(scene([]));
    assert!(key_input(ESC_SCAN, true, 120));
    assert!(key_input(ESC_SCAN, false, 130));
    with_state(|s| {
        assert_eq!(
            s.pending_key_taps,
            [PendingTap::Key(ReplayTap {
                scan: ESC_SCAN,
                modifiers: 0
            })]
        )
    });
    assert!(rx.try_recv().is_err());
}

#[test]
fn losing_foreground_cancels_tap_holds_even_when_the_pid_is_unknown() {
    for scan in [ESC_SCAN, 0x0f] {
        let (_, rx) = short_long_keyboard();
        let down = tick_ms();
        assert!(key_input(scan, true, down));
        with_state(|s| {
            s.win_event = HWINEVENTHOOK::default();
            s.foreground_pid = || None;
        });
        assert!(key_input(scan, true, down.wrapping_add(10)));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
        with_state(|s| emit_deadlines(s, down.wrapping_add(300)));
        assert!(key_input(scan, false, down.wrapping_add(310)));
        assert!(!key_input(scan, true, down.wrapping_add(320)));
        with_state(|s| assert!(s.pending_key_taps.is_empty()));
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn losing_hook_releases_an_open_hint_without_replaying_the_abandoned_press() {
    let (_, rx) = short_long_keyboard();
    let scan = 0x0f;
    let hint = |phase, at| HookEvent::Action {
        action: Action {
            key: ActionKey::GuideHint,
            phase,
        },
        at,
        mode_ticket: 0x100,
        alt: false,
    };
    assert!(key_input(scan, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    assert_eq!(rx.try_recv(), Ok(hint(ActionPhase::Long, 300)));
    with_state(|s| s.cancel_tap_holds(301));
    assert_eq!(rx.try_recv(), Ok(hint(ActionPhase::Release, 301)));

    assert!(key_input(scan, true, 302));
    assert!(key_input(scan, false, 320));
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
    assert!(key_input(scan, true, 400));
    assert!(key_input(scan, false, 410));
    with_state(|s| {
        assert_eq!(
            s.pending_key_taps,
            [PendingTap::Key(ReplayTap { scan, modifiers: 0 })]
        )
    });
    assert!(rx.try_recv().is_err());
}

#[test]
fn full_action_queue_passes_new_key_presses_until_release() {
    for scan in [0x3d, 0x3a, 0x0f, ESC_SCAN, 2] {
        let (controls, _) = short_long_keyboard();
        controls.set_scene(scene([purchase_keys(1, 73, None)]));
        let (tx, rx) = async_channel::bounded(1);
        let filler = HookEvent::DismissItemMenu { id: 1 };
        tx.try_send(filler).unwrap();
        with_state(|s| s.tx = tx);

        assert!(!key_input(scan, true, 100), "scan={scan:x}");
        assert_eq!(rx.try_recv(), Ok(filler));
        if scan == ESC_SCAN {
            controls.escape_menu.activate(42, ITEM_RECT);
            controls.set_scene(scene([panel(SurfaceKind::MenuWidget, 42)]));
        }
        assert!(!key_input(scan, true, 101));
        with_state(|s| emit_deadlines(s, 1200));
        assert!(!key_input(scan, false, 1201));
        assert!(rx.is_empty());
        with_state(|s| {
            assert!(s.pending_key_taps.is_empty());
            assert_eq!(snapshot(&s.stats).passthrough, 1);
            assert_eq!(snapshot(&s.stats).overflow, 0);
        });
    }
}

#[test]
fn key_already_held_at_hook_start_passes_until_its_first_release() {
    let (_, rx) = short_long_keyboard();
    let omni = 0x3a;
    with_state(|s| s.dispatcher.seed_held_keys(|index| index == omni));
    assert!(!key_input(omni, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    assert!(!key_input(omni, false, 301));
    assert!(rx.is_empty());
    assert!(key_input(omni, true, 302));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
}

#[test]
fn key_first_pressed_during_outage_passes_repeat_and_release() {
    let (_, rx) = short_long_keyboard();
    let omni = 0x3a;
    with_state(|s| reconcile_keyboard(s, NO_MODS, |index| Some(index == omni), 99, Recovery));
    assert!(!key_input(omni, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    assert!(!key_input(omni, false, 301));
    assert!(rx.is_empty());
    assert!(key_input(omni, true, 302));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
}

#[test]
fn physical_key_recovery_cancels_a_missed_escape_without_opening_the_menu() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(ESC_SCAN, true, 100));
    with_state(|s| {
        reconcile_keyboard(s, NO_MODS, |_| Some(false), 110, Recovery);
        emit_deadlines(s, 400);
        assert!(s.pending_key_taps.is_empty());
    });
    assert!(rx.is_empty());
}

#[test]
fn physical_key_recovery_closes_only_an_open_guide_picture() {
    for open in [false, true] {
        let (_, rx) = short_long_keyboard();
        assert!(key_input(0x0f, true, 100));
        if open {
            with_state(|s| emit_deadlines(s, 301));
            expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
        }
        with_state(|s| {
            reconcile_keyboard(s, NO_MODS, |_| Some(false), 302, Recovery);
            reconcile_keyboard(s, NO_MODS, |_| Some(false), 303, Recovery);
            assert!(s.pending_key_taps.is_empty());
        });
        if open {
            expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
        }
        assert!(rx.is_empty());
    }
}

#[test]
fn pending_picture_release_precedes_the_next_hotkey() {
    let _ = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    assert!(key_input(0x0f, true, 100));
    with_state(|s| emit_deadlines(s, 301));
    assert!(key_input(0x0f, false, 302));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    // 마지막 한 칸은 앞선 키의 뗌에 쓴다. 새 키는 게임으로 통과한다.
    assert!(!key_input(0x3a, true, 303));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(!key_input(0x3a, false, 304));
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn recovering_an_omni_hold_releases_it_without_replaying_a_tap() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    with_state(|s| {
        s.cancel_tap_holds(301);
        reconcile_keyboard(s, NO_MODS, |_| Some(false), 302, Recovery);
        reconcile_keyboard(s, NO_MODS, |_| Some(false), 303, Recovery);
    });
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert!(rx.is_empty());
}

#[test]
fn a_consumed_omni_press_keeps_ownership_and_retries_its_release() {
    let (controls, _) = short_long_keyboard();
    controls
        .omni_profile
        .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);

    assert!(key_input(0x3a, true, 100));
    assert!(key_input(0x3a, true, 101));
    assert!(key_input(0x3a, false, 102));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Press);
    assert!(rx.is_empty());
    with_state(|s| {
        assert_eq!(snapshot(&s.stats).overflow, 1);
        assert_eq!(snapshot(&s.stats).passthrough, 0);
    });
    with_state(watchdog);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Action {
            action: Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Release
            },
            at: 102,
            mode_ticket: 0x100,
            alt: false,
        })
    );
}

#[test]
fn a_retried_omni_short_arrives_before_the_next_omni_press() {
    let _ = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);

    assert!(key_input(0x3a, true, 100));
    assert!(key_input(0x3a, false, 150));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(rx.is_empty());

    // 다시 보낸 Short가 큐를 채우므로 이 누름은 게임으로 넘어간다.
    assert!(!key_input(0x3a, true, 200));
    assert!(!key_input(0x3a, false, 210));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Short);
    assert!(rx.is_empty());

    assert!(key_input(0x3a, true, 300));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
}

#[test]
fn a_late_omni_release_retries_both_long_and_release_in_order() {
    let _ = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);

    assert!(key_input(0x3a, true, 100));
    assert!(key_input(0x3a, false, 400));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(rx.is_empty());

    with_state(watchdog);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    with_state(watchdog);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn an_omni_release_after_a_dropped_deadline_long_still_follows_it() {
    let _ = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);

    assert!(key_input(0x3a, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    assert!(key_input(0x3a, false, 400));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);

    with_state(watchdog);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    with_state(watchdog);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn hint_release_retries_if_the_event_queue_fills_after_opening() {
    let _ = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);

    assert!(key_input(0x0f, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    assert!(key_input(0x0f, false, 301));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    with_state(watchdog);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Action {
            action: Action {
                key: ActionKey::GuideHint,
                phase: ActionPhase::Release
            },
            at: 301,
            mode_ticket: 0x100,
            alt: false,
        })
    );

    assert!(key_input(0x0f, true, 400));
    with_state(|s| s.emit(HookEvent::EscapeLongPress));
    assert!(key_input(0x0f, false, 600));
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    with_state(watchdog);
    assert!(rx.try_recv().is_err());
}

#[test]
fn modified_escape_does_not_start_a_hold_or_dismiss_the_widget() {
    let (controls, rx) = short_long_keyboard();
    for id in [None, Some(72)] {
        if let Some(id) = id {
            controls.escape_menu.activate(id, ITEM_RECT);
            controls.set_scene(scene([panel(SurfaceKind::MenuWidget, id)]));
        }
        for modifier in [0x1d, 0x2a, 0x38, 0x15b] {
            let _ = key_input(modifier, true, 100);
            assert!(!key_input(ESC_SCAN, true, 101));
            with_state(|s| emit_deadlines(s, 351));
            assert!(!key_input(ESC_SCAN, false, 352));
            let _ = key_input(modifier, false, 353);
            assert!(rx.try_recv().is_err());
        }
    }
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
}

#[test]
fn escape_as_the_game_tree_key_is_only_observed_in_tree_mode() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    settings.hotkeys.game_passive_tree = exile_core::settings::Hotkey::parse("Esc").unwrap();
    with_state(|s| {
        s.dispatcher = Dispatcher::new(
            build_tables(&settings, crate::keys::resolve).unwrap(),
            1000,
            200,
            200,
        );
    });
    store_mode(&controls.mode, Mode::Tree);
    assert!(!key_input(ESC_SCAN, true, 100));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    expect_action(&rx, ActionKey::TreeClose, ActionPhase::Press);
    assert!(!key_input(ESC_SCAN, false, 101));
    expect_action(&rx, ActionKey::TreeClose, ActionPhase::Release);
    assert!(key_input(ESC_SCAN, true, 102));
    with_state(|s| emit_deadlines(s, 352));
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
}

#[test]
fn menu_widget_key_replaces_the_escape_long_press() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    settings.hotkeys.menu_widget = Some(exile_core::settings::Hotkey::parse("F7").unwrap());
    with_state(|s| {
        s.dispatcher = Dispatcher::new(
            build_tables(&settings, crate::keys::resolve).unwrap(),
            1000,
            200,
            200,
        );
    });
    assert!(!key_input(ESC_SCAN, true, 100));
    with_state(|s| emit_deadlines(s, 400));
    assert!(!key_input(ESC_SCAN, false, 410));
    assert!(rx.try_recv().is_err());
    with_state(|s| assert!(s.pending_key_taps.is_empty()));

    let f7 = crate::keys::resolve(&exile_core::settings::Hotkey::parse("F7").unwrap()).unwrap();
    assert!(key_input(f7.index(), true, 500));
    expect_action(&rx, ActionKey::MenuWidget, ActionPhase::Press);
    assert!(key_input(f7.index(), false, 510));
    expect_action(&rx, ActionKey::MenuWidget, ActionPhase::Release);

    controls.escape_menu.activate(72, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::MenuWidget, 72)]));
    assert!(key_input(ESC_SCAN, true, 600));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::MenuWidget, 72).id))
    );
}

#[test]
fn replaced_bindings_take_effect_without_restarting_the_hook() {
    let (_controls, rx) = short_long_keyboard();
    let f7 = crate::keys::resolve(&exile_core::settings::Hotkey::parse("F7").unwrap()).unwrap();
    assert!(!key_input(f7.index(), true, 100));
    assert!(!key_input(f7.index(), false, 110));
    assert!(rx.try_recv().is_err());

    let mut settings = Settings::default();
    settings.hotkeys.menu_widget = Some(exile_core::settings::Hotkey::parse("F7").unwrap());
    with_state(|s| {
        s.dispatcher.replace_bindings(
            build_tables(&settings, crate::keys::resolve).unwrap(),
            1000,
            200,
            200,
        );
    });
    assert!(key_input(f7.index(), true, 200));
    expect_action(&rx, ActionKey::MenuWidget, ActionPhase::Press);
    assert!(key_input(f7.index(), false, 210));
    expect_action(&rx, ActionKey::MenuWidget, ActionPhase::Release);
    assert!(!key_input(ESC_SCAN, true, 300));
    with_state(|s| emit_deadlines(s, 600));
    assert!(!key_input(ESC_SCAN, false, 610));
    assert!(rx.try_recv().is_err());
}

#[track_caller]
fn expect_action(rx: &async_channel::Receiver<HookEvent>, key: ActionKey, phase: ActionPhase) {
    let Ok(HookEvent::Action { action, .. }) = rx.try_recv() else {
        panic!("훅 동작이 전달되지 않았습니다");
    };
    assert_eq!(action, Action { key, phase });
}

fn tree_keyboard() -> (Arc<Controls>, async_channel::Receiver<HookEvent>) {
    keyboard_at(Mode::Tree, tick_ms())
}

#[test]
fn tree_ascendancy_takes_precedence_over_active_acquire_digits() {
    let (controls, rx) = tree_keyboard();
    controls.set_scene(scene([purchase_keys(5, 73, None)]));
    for row in 1..=4 {
        let scan = u16::from(row) + 1;
        assert!(key_input(scan, true, 100));
        expect_action(&rx, ActionKey::TreeAscendancy(row), ActionPhase::Press);
        assert!(key_input(scan, false, 101));
        expect_action(&rx, ActionKey::TreeAscendancy(row), ActionPhase::Release);
    }
    assert!(key_input(6, true, 102));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 5,
            target: Purchase(73)
        })
    );
    assert!(key_input(6, false, 103));
    assert!(rx.try_recv().is_err());

    store_mode(&controls.mode, Mode::Default);
    assert!(key_input(2, true, 104));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 1,
            target: Purchase(73)
        })
    );
    assert!(key_input(2, false, 105));
    assert!(rx.try_recv().is_err());
}

#[test]
fn omni_keeps_capslock_from_windows_while_a_modifier_is_held() {
    for modifier in [0x1d, 0x2a, 0x38] {
        let (_, rx) = short_long_keyboard();
        assert!(!key_input(modifier, true, 90));
        assert!(key_input(0x3a, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        // 수정키를 먼저 떼도 누름을 받은 쪽이 뗌까지 받는다.
        assert!(!key_input(modifier, false, 110));
        assert!(key_input(0x3a, false, 150));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Short);
        assert!(rx.is_empty());
    }
}

#[test]
fn shortlong_omni_emits_pending_then_short() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(key_input(0x3a, true, 101));
    assert!(rx.try_recv().is_err());
    controls
        .omni_profile
        .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
    assert!(key_input(0x3a, false, 299));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Short);
    assert!(rx.try_recv().is_err());
}

#[test]
fn shortlong_omni_emits_pending_then_long_then_release() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| emit_deadlines(s, 299));
    assert!(rx.try_recv().is_err());
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    assert!(key_input(0x3a, false, 301));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert!(rx.try_recv().is_err());
}

#[test]
fn shortlong_omni_released_before_its_timer_emits_long_then_release() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(key_input(0x3a, false, 301));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert!(rx.try_recv().is_err());
}

#[test]
fn timer_zero_cannot_deliver_a_cancelled_or_missing_timer() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, tick_ms().wrapping_sub(201)));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    on_timer(0);
    assert!(rx.is_empty());
    with_state(|s| emit_deadlines(s, tick_ms()));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
}

#[test]
fn watchdog_recovers_an_expired_hold_when_deadline_timer_creation_failed() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, tick_ms().wrapping_sub(201)));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| {
        s.watched_foreground_pid = Some(s.target_pid);
        assert_eq!(s.deadline_timer, 0);
    });
    on_timer(1);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    on_timer(1);
    assert!(rx.is_empty());
}

#[test]
fn deadline_checks_foreground_when_win_event_hook_is_unavailable() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, tick_ms().wrapping_sub(200)));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    let mut timer = 0;
    with_state(|s| {
        s.win_event = HWINEVENTHOOK::default();
        s.foreground_pid = || Some(2);
        assert_ne!(s.target_pid, 2);
        // SAFETY: A real thread timer gives on_timer an ID it can safely remove.
        timer = unsafe { SetTimer(None, 0, 100, None) };
        assert_ne!(timer, 0);
        s.deadline_timer = timer;
    });
    on_timer(timer);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert!(rx.try_recv().is_err());
    with_state(|s| assert_eq!(s.deadline_timer, 0));
}

#[test]
fn stale_win_event_foreground_passes_new_key_and_pairs_held_release() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| {
        assert!(!s.win_event.is_invalid());
        assert!(s.game_foreground);
        s.foreground_pid = || Some(2);
    });

    assert!(!key_input(ESC_SCAN, true, 101));
    assert!(!key_input(ESC_SCAN, false, 102));
    assert!(key_input(0x3a, false, 103));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert!(rx.is_empty());
}

#[test]
fn delayed_foreground_event_preserves_game_return_detected_by_refresh() {
    use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, GetDesktopWindow};

    let (_, rx) = short_long_keyboard();
    with_state(|s| {
        mock_foreground(s, false);
        s.foreground_pid = || Some(1);
        assert!(refresh_foreground(s));
        assert!(s.game_foreground);
        if let Some(hook) = s.hook.take() {
            // SAFETY: refresh_foreground가 이 스레드에 설치한 훅이다.
            unsafe { UnhookWindowsHookEx(hook) }.unwrap();
        }
    });
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));

    // SAFETY: 이전 비게임 창의 WinEvent를 같은 훅 스레드에서 전달한다.
    unsafe {
        foreground_proc(
            HWINEVENTHOOK::default(),
            EVENT_SYSTEM_FOREGROUND,
            GetDesktopWindow(),
            0,
            0,
            0,
            0,
        );
    }

    with_state(|s| assert!(s.game_foreground));
    assert!(rx.is_empty());
}

#[test]
fn stale_win_event_foreground_cancels_overdue_hold_during_rearm() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, tick_ms().wrapping_sub(200)));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| {
        assert!(!s.win_event.is_invalid());
        assert!(s.game_foreground);
        s.foreground_pid = || Some(2);
        rearm_deadline(s);
        assert_eq!(s.deadline_timer, 0);
    });
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert!(rx.is_empty());
    assert!(key_input(0x3a, false, tick_ms()));
    assert!(rx.is_empty());
}

#[test]
fn unknown_foreground_preserves_a_blocked_key_pair() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| {
        s.win_event = HWINEVENTHOOK::default();
        s.foreground_pid = || None;
    });
    assert!(key_input(0x3a, true, 101));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert!(key_input(0x3a, false, 102));
    assert!(!key_input(0x3a, false, 103));
    assert!(rx.try_recv().is_err());
}

#[test]
fn immediate_omni_emits_press_and_release() {
    let (controls, rx) = short_long_keyboard();
    controls
        .omni_profile
        .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Press);
    controls
        .omni_profile
        .store(OmniProfile::ShortLong as u8, Ordering::Relaxed);
    with_state(|s| emit_deadlines(s, 300));
    assert!(rx.try_recv().is_err());
    assert!(key_input(0x3a, false, 301));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert!(rx.try_recv().is_err());
}

#[test]
fn queued_omni_keeps_alt_as_it_was_at_key_down() {
    let mut settings = Settings::default();
    settings.stash_ninja.enabled = true;
    for (profile, phase) in [
        (OmniProfile::Immediate, ActionPhase::Press),
        (OmniProfile::ShortLong, ActionPhase::Pending),
    ] {
        let action = Action {
            key: ActionKey::Omni,
            phase,
        };
        for alt in [true, false] {
            let (controls, rx) = short_long_keyboard();
            publish_bindings(&controls, &settings, 200);
            with_state(|s| take_bindings(s, 0));
            controls
                .omni_profile
                .store(profile as u8, Ordering::Relaxed);
            if alt {
                assert!(!key_input(LEFT_ALT_SCAN, true, 99));
            }
            assert!(key_input(0x3a, true, 100));
            assert!(!key_input(LEFT_ALT_SCAN, !alt, 101));
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Action {
                    action,
                    at: 100,
                    mode_ticket: 0x100,
                    alt
                })
            );
        }
    }
}

#[test]
fn omni_delivers_physical_key_times_with_both_events_queued() {
    let (controls, rx) = short_long_keyboard();
    controls
        .omni_profile
        .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
    assert!(key_input(0x3a, true, 100));
    assert!(key_input(0x3a, false, 350));
    for (phase, at) in [(ActionPhase::Press, 100), (ActionPhase::Release, 350)] {
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Action {
                action: Action {
                    key: ActionKey::Omni,
                    phase
                },
                at,
                mode_ticket: 0x100,
                alt: false,
            }),
        );
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn guide_keys_never_emit_pending() {
    let (_, rx) = short_long_keyboard();
    for (index, key) in [(0x3d, ActionKey::GuidePrev), (0x3e, ActionKey::GuideNext)] {
        assert!(key_input(index, true, 100));
        assert!(rx.try_recv().is_err());
        assert!(key_input(index, false, 101));
        expect_action(&rx, key, ActionPhase::Short);
    }
}

#[test]
fn synthetic_ctrl_during_recovery_does_not_change_physical_ctrl() {
    use crate::send::with_test_key_held;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LCONTROL};

    for sync in [Recovery, Foreground] {
        for physical in [false, true] {
            let (controls, _rx) = short_long_keyboard();
            controls.set_scene(scene([purchase_keys(1, 73, None)]));
            if physical {
                assert!(!key_input(0x1d, true, 90));
            }
            for ctrl in [VK_LCONTROL, VK_CONTROL] {
                with_test_key_held(ctrl, || {
                    assert!(!marked_key_input(0x1d, true, 100, INPUT_MARK));
                    with_state(|s| {
                        let sample = sample_modifier_sides(|key| key == VK_LCONTROL);
                        reconcile_keyboard(s, sample, |i| Some(i == 0x1d), 101, sync);
                    });
                });
                assert!(!marked_key_input(0x1d, false, 102, INPUT_MARK));
                with_state(|s| {
                    assert_eq!(s.dispatcher.modifier_bits(), u8::from(physical));
                    assert_eq!(s.dispatcher.is_fresh(0x1d), !physical);
                });
                assert_eq!(key_input(2, true, 103), !physical);
                assert_eq!(key_input(2, false, 104), !physical);
            }
            if physical {
                assert!(!key_input(0x1d, false, 105));
            }
        }
    }
}

#[test]
fn ctrl_released_after_sampling_is_not_seeded_as_a_physical_press() {
    use crate::send::with_test_key_held;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_LCONTROL;

    let _keyboard = short_long_keyboard();
    let mut sample = NO_MODS;
    with_test_key_held(VK_LCONTROL, || {
        sample = sample_modifier_sides(|key| key == VK_LCONTROL || key == VK_RCONTROL);
    });
    with_state(|s| {
        s.dispatcher.sync_modifiers(sample);
        s.dispatcher.seed_held_keys(|i| i == 0x1d || i == 0x11d);
        assert!(
            s.dispatcher.is_fresh(0x1d),
            "synthetic left Ctrl was seeded"
        );
        assert!(!s.dispatcher.is_fresh(0x11d));
    });
    assert!(!key_input(0x11d, false, 100));
    with_state(|s| {
        assert_eq!(s.dispatcher.modifier_bits(), 0);
        let sample = sample_modifier_sides(|key| key == VK_LCONTROL);
        reconcile_keyboard(s, sample, |i| Some(i == 0x1d), 101, Recovery);
        assert_eq!(s.dispatcher.modifier_bits(), 1);
    });
}

#[test]
fn manual_left_ctrl_recovery_unblocks_shortcuts_without_another_release_retry() {
    use crate::send::{
        SendFailure, hold_lcontrol_with, owns_modifier, release_lcontrol_with, with_test_key_held,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LCONTROL};

    assert!(hold_lcontrol_with(|_| Ok(())));
    for _ in 0..=5 {
        assert!(!release_lcontrol_with(|_| Err(
            SendFailure::blocked_for_test()
        )));
    }
    assert!(owns_modifier(VK_LCONTROL));
    let ctrl = u32::from(VK_LCONTROL.0);
    assert!(!virtual_key_input(ctrl, 0x1d, true, 1, 0));
    assert!(!virtual_key_input(ctrl, 0x1d, false, 2, 0));

    with_test_key_held(VK_CONTROL, || assert!(owns_modifier(VK_LCONTROL)));
    assert!(!owns_modifier(VK_LCONTROL));
    assert!(release_lcontrol_with(|_| panic!("duplicate Ctrl up")));
}

#[test]
fn only_physical_left_ctrl_takes_over_a_rune_hold() {
    use crate::send::{
        SendFailure, hold_lcontrol_with, lcontrol_release_pending, owns_modifier,
        release_lcontrol_with,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_LCONTROL;

    let ctrl = u32::from(VK_LCONTROL.0);
    assert!(!hold_lcontrol_with(
        |_| Err(SendFailure::blocked_for_test())
    ));
    assert!(!owns_modifier(VK_LCONTROL));
    assert!(hold_lcontrol_with(|_| Ok(())));
    assert!(!release_lcontrol_with(|_| Err(
        SendFailure::blocked_for_test()
    )));
    assert!(owns_modifier(VK_LCONTROL));
    assert!(!virtual_key_input(ctrl, 0x1d, true, 1, INPUT_MARK));
    assert!(!virtual_key_input(
        u32::from(VK_RCONTROL.0),
        0x11d,
        true,
        2,
        0
    ));
    assert!(!injected_key(0x1d, true));
    assert!(lcontrol_release_pending());
    assert!(!virtual_key_input(ctrl, 0x1d, true, 3, 0));
    assert!(!lcontrol_release_pending());
    assert!(crate::send::release_lcontrol_with(|_| panic!(
        "physical Ctrl"
    )));
    assert!(!owns_modifier(VK_LCONTROL));
    assert!(!virtual_key_input(ctrl, 0x1d, false, 4, 0));
    assert!(!lcontrol_release_pending());
    assert!(crate::send::release_lcontrol_with(|_| panic!(
        "already released"
    )));

    // 물리 키를 눌렀다 뗀 뒤에야 합성 누름이 도착했다.
    assert!(!virtual_key_input(ctrl, 0x1d, true, 5, INPUT_MARK));
    let mut sent = false;
    assert!(crate::send::release_lcontrol_with(|inputs| {
        use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP;
        assert_eq!(inputs.len(), 1);
        // SAFETY: 왼쪽 Ctrl 해제는 키보드 입력 하나다.
        let key = unsafe { inputs[0].Anonymous.ki };
        assert_eq!(key.wVk, VK_LCONTROL);
        assert!(key.dwFlags.contains(KEYEVENTF_KEYUP));
        sent = true;
        Ok(())
    }));
    assert!(sent);

    assert!(!virtual_key_input(ctrl, 0x1d, true, 6, 0));
    assert!(!virtual_key_input(ctrl, 0x1d, true, 7, INPUT_MARK));
    assert!(crate::send::release_lcontrol_with(|_| panic!("still held")));
    assert!(!virtual_key_input(ctrl, 0x1d, false, 8, 0));
    crate::send::set_lcontrol_release_pending(true);

    // 훅이 뗌을 놓친 물리 누름은 상태를 복구할 때 잊는다.
    let _keyboard = short_long_keyboard();
    assert!(!virtual_key_input(ctrl, 0x1d, true, 6, 0));
    with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 7, Recovery));
    assert!(!virtual_key_input(ctrl, 0x1d, true, 8, INPUT_MARK));
    assert!(lcontrol_release_pending());
}

#[test]
fn unicode_packet_passes_without_touching_a_colliding_key_slot() {
    let (_, rx) = short_long_keyboard();
    let packet = KBDLLHOOKSTRUCT {
        vkCode: u32::from(VK_PACKET.0),
        scanCode: u32::from('='),
        flags: LLKHF_INJECTED,
        time: 100,
        ..Default::default()
    };
    let send_packet = |message| {
        assert!(!handle_key(
            message,
            &packet,
            || packet.time,
            || None,
            |_| panic!("packet reached keyboard dispatch")
        ));
    };
    with_state(|s| s.stats.last_event_ms.store(0, Ordering::Relaxed));
    send_packet(WM_KEYDOWN);
    send_packet(WM_KEYUP);
    with_state(|s| assert_eq!(s.stats.last_event_ms.load(Ordering::Relaxed), 0));
    assert!(rx.try_recv().is_err());

    assert!(key_input(0x3d, true, 90));
    send_packet(WM_KEYUP);
    assert!(key_input(0x3d, false, 110));
    expect_action(&rx, ActionKey::GuidePrev, ActionPhase::Short);
    assert!(rx.try_recv().is_err());
}

#[test]
fn queued_omni_press_distinguishes_escape_before_delivery() {
    let pending = |escape_first| {
        let (_, rx) = short_long_keyboard();
        if escape_first {
            assert!(key_input(ESC_SCAN, true, 90));
            assert!(key_input(ESC_SCAN, false, 91));
        }
        assert!(key_input(0x3a, true, 100));
        if !escape_first {
            assert!(key_input(ESC_SCAN, true, 110));
            assert!(key_input(ESC_SCAN, false, 111));
        }
        let event = rx.try_recv().unwrap();
        assert!(matches!(
            event,
            HookEvent::Action {
                action: Action {
                    key: ActionKey::Omni,
                    phase: ActionPhase::Pending
                },
                ..
            }
        ));
        event
    };
    assert_ne!(pending(false), pending(true));
}

#[test]
fn default_tree_close_gestures_expire_the_pending_open_ticket() {
    for key in [0x01, 0x19] {
        let (controls, _) = short_long_keyboard();
        let ticket = controls.mode.load(Ordering::Acquire);
        assert_eq!(key_input(key, true, 100), key == ESC_SCAN);
        assert_ne!(controls.mode.load(Ordering::Acquire), ticket);
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert_eq!(key_input(key, false, 101), key == ESC_SCAN);
    }
}

#[test]
fn full_action_queue_escape_still_invalidates_pending_tree_open() {
    // 닫을 창이 열려 있어도 ESC가 게임으로 가면 트리가 닫힌다.
    for watched in [None, Some(42)] {
        let (controls, _) = short_long_keyboard();
        controls.set_scene(scene(watched.map(|id| panel(SurfaceKind::CheatSheet, id))));
        let ticket = controls.mode.load(Ordering::Acquire);
        let (tx, rx) = async_channel::bounded(1);
        let filler = HookEvent::DismissItemMenu { id: 1 };
        tx.try_send(filler).unwrap();
        with_state(|s| s.tx = tx);

        assert!(!key_input(ESC_SCAN, true, 100));
        assert_eq!(
            controls.mode.compare_exchange(
                ticket,
                next_token(ticket, Mode::Tree),
                Ordering::AcqRel,
                Ordering::Acquire
            ),
            Err(next_token(ticket, Mode::Default)),
            "{watched:?}"
        );
        assert_eq!(rx.try_recv(), Ok(filler));
        with_state(|s| emit_deadlines(s, 350));
        assert!(!key_input(ESC_SCAN, false, 351));
        assert!(rx.is_empty());
    }
}

#[test]
fn escape_the_text_field_could_not_take_closes_the_tree_like_any_other() {
    let everywhere = PhysicalRect {
        x: -30_000,
        y: -30_000,
        width: 60_000,
        height: 60_000,
    };
    // 검색칸은 기본 모드에서만, 퀵메모는 모든 모드에서 키를 받는다.
    for (note, tree) in [(false, false), (true, false), (true, true)] {
        let (controls, _) = if tree {
            tree_keyboard()
        } else {
            short_long_keyboard()
        };
        if note {
            controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 51, ITEM_RECT)]));
        } else {
            controls.set_scene(scene([text_panel(SurfaceKind::CheatSheet, 51, everywhere)]));
        }
        let ticket = controls.mode.load(Ordering::Acquire);
        let (tx, _rx) = async_channel::bounded(1);
        tx.try_send(HookEvent::DismissItemMenu { id: 1 }).unwrap();
        with_state(|s| s.tx = tx);

        assert!(!key_input(ESC_SCAN, true, 100));
        assert_ne!(
            controls.mode.load(Ordering::Acquire),
            ticket,
            "퀵메모 {note}, 트리 모드 {tree}"
        );
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert!(!key_input(ESC_SCAN, false, 101));
    }
}

#[test]
fn tree_mode_ends_on_esc_passed_to_game() {
    for index in [0x01, 0x19] {
        let (controls, rx) = tree_keyboard();
        assert!(!key_input(index, true, 100));
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
        expect_action(&rx, ActionKey::TreeClose, ActionPhase::Press);
        assert!(!key_input(index, true, 101));
        assert!(rx.try_recv().is_err());
        assert!(!key_input(index, false, 102));
        expect_action(&rx, ActionKey::TreeClose, ActionPhase::Release);
        assert!(!key_input(0x10, true, 103));
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn escape_closes_the_item_menu_before_the_tree() {
    let (controls, rx) = tree_keyboard();
    controls.item_menu.activate(41, ITEM_RECT);
    controls.set_scene(scene([panel(SurfaceKind::ItemMenu, 41)]));

    assert!(key_input(ESC_SCAN, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Close(panel(SurfaceKind::ItemMenu, 41).id))
    );
    assert!(rx.is_empty(), "게임의 트리가 열려 있으므로 도식도 남는다");
    assert_eq!(load_mode(&controls.mode), Mode::Tree);
    controls.item_menu.clear();
    controls.set_scene(scene([]));
    assert!(key_input(ESC_SCAN, false, 101));

    assert!(!key_input(ESC_SCAN, true, 102));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    assert!(!key_input(ESC_SCAN, false, 103));
    while rx.try_recv().is_ok() {}

    assert!(!key_input(0x10, true, 102));
    assert!(!key_input(0x10, false, 103));
    assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert!(!mouse_input(WM_RBUTTONUP, 0, 0));
    assert!(rx.is_empty());
}

#[test]
fn tree_mode_omni_closes_without_action() {
    for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
        let (controls, rx) = tree_keyboard();
        controls
            .omni_profile
            .store(profile as u8, Ordering::Relaxed);
        assert!(key_input(0x3a, true, 100));
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
        assert!(key_input(0x3a, true, 101));
        with_state(|s| emit_deadlines(s, 300));
        assert!(key_input(0x3a, false, 301));
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn tree_key_release_stays_blocked_after_mode_end() {
    let (_, rx) = tree_keyboard();
    assert!(key_input(0x10, true, 100));
    expect_action(&rx, ActionKey::TreePrev, ActionPhase::Press);
    assert!(!key_input(0x01, true, 101));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    expect_action(&rx, ActionKey::TreeClose, ActionPhase::Press);
    assert!(key_input(0x10, true, 102));
    assert!(rx.try_recv().is_err());
    assert!(key_input(0x10, false, 103));
    expect_action(&rx, ActionKey::TreePrev, ActionPhase::Release);
    assert!(!key_input(0x10, true, 104));
}

#[test]
fn observed_alt_updates_modifiers_and_pairs_release_across_modes() {
    let (controls, rx) = tree_keyboard();
    assert!(!key_input(0x38, true, 100));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(!key_input(0x38, true, 101));
    assert!(rx.try_recv().is_err());
    assert!(!key_input(0x10, true, 102));
    assert!(!key_input(0x10, false, 103));
    store_mode(&controls.mode, Mode::Default);
    assert!(!key_input(0x38, false, 104));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
    store_mode(&controls.mode, Mode::Tree);
    assert!(key_input(0x10, true, 105));
    expect_action(&rx, ActionKey::TreePrev, ActionPhase::Press);
}

#[test]
fn recovering_with_keys_up_releases_held_tree_screens() {
    let (_, rx) = tree_keyboard();
    assert!(key_input(0x11, true, 100));
    expect_action(&rx, ActionKey::TreeOverview, ActionPhase::Press);
    assert!(key_input(0x03, true, 101));
    expect_action(&rx, ActionKey::TreeAscendancy(2), ActionPhase::Press);

    with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 150, Recovery));
    expect_action(&rx, ActionKey::TreeAscendancy(2), ActionPhase::Release);
    expect_action(&rx, ActionKey::TreeOverview, ActionPhase::Release);
    // Recovery always ends by publishing the Alt (hide) state.
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
    assert!(rx.is_empty());

    assert!(key_input(0x11, true, 151));
    expect_action(&rx, ActionKey::TreeOverview, ActionPhase::Press);
}

#[test]
fn second_alt_does_not_change_tree_visibility_while_first_is_held() {
    let (_, _) = tree_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    assert!(!key_input(0x38, true, 100));
    assert!(!key_input(0x138, true, 101));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(!key_input(0x138, false, 102));
    assert!(rx.is_empty());

    assert!(!key_input(0x38, false, 103));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
    assert!(rx.is_empty());
}

#[test]
fn recovering_with_alt_up_publishes_visible_tree_state() {
    let (_, rx) = tree_keyboard();
    assert!(!key_input(0x38, true, 100));
    assert!(!key_input(0x138, true, 101));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(rx.is_empty());

    with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 150, Recovery));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
    assert!(rx.is_empty());

    assert!(!key_input(0x38, true, 151));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(!key_input(0x38, false, 152));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
}

#[test]
fn tree_entry_reports_alt_held_before_entry_until_both_sides_release() {
    let (controls, rx) = short_long_keyboard();
    assert!(!key_input(0x38, true, 100));
    assert!(!key_input(0x138, true, 101));
    assert!(rx.is_empty());
    store_mode(&controls.mode, Mode::Tree);
    with_state(|s| sync_tree_alt(s, 102));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(!key_input(0x38, false, 103));
    assert!(rx.is_empty());
    assert!(!key_input(0x138, false, 104));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
}

fn mouse_input(message: u32, x: i32, y: i32) -> bool {
    let mouse = MSLLHOOKSTRUCT {
        pt: windows::Win32::Foundation::POINT { x, y },
        ..Default::default()
    };
    handle_mouse(WPARAM(message as usize), &mouse)
}

#[test]
fn stale_win_event_foreground_passes_new_button_and_pairs_held_release() {
    let (_, rx) = tree_keyboard();
    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));
    with_state(|s| {
        assert!(!s.win_event.is_invalid());
        assert!(s.game_foreground);
        s.foreground_pid = || Some(2);
    });

    assert!(!mouse_input(WM_MBUTTONDOWN, 0, 0));
    assert!(!mouse_input(WM_MBUTTONUP, 0, 0));
    assert!(mouse_input(WM_RBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
    assert!(rx.is_empty());
}

#[test]
fn full_action_queue_passes_tree_button_until_release() {
    let (_, _) = tree_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    let filler = HookEvent::DismissItemMenu { id: 1 };
    tx.try_send(filler).unwrap();
    with_state(|s| s.tx = tx);

    assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(filler));
    assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert!(!mouse_input(WM_RBUTTONUP, 0, 0));
    assert!(rx.is_empty());
    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));
}

#[test]
fn keyboard_resync_keeps_the_tree_drag_until_release() {
    let (_, rx) = tree_keyboard();
    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));

    // 같은 게임의 전경 알림도 키보드 훅 재설치와 같은 입력 동기화를 거친다.
    with_state(|s| watch_foreground(s, false));
    assert!(mouse_input(WM_RBUTTONUP, 0, 0));
    assert!(matches!(rx.try_recv(), Ok(HookEvent::Action { .. })));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
    assert!(rx.is_empty());
}

fn recovered_tree_drag(hook: Option<HHOOK>, held: bool) -> async_channel::Receiver<HookEvent> {
    let (_, rx) = tree_keyboard();
    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));

    with_state(|s| {
        let replacement = HHOOK(std::ptr::without_provenance_mut(2));
        s.mouse_hook = hook;
        s.unhook_mouse = |_| Ok(());
        s.last_mouse_callback_ms = 0;
        mouse_watchdog(s, 6_000, || Ok(replacement), |_| held);
        assert_eq!(s.mouse_hook, Some(replacement));
    });
    assert!(rx.is_empty());
    rx
}

#[test]
fn tree_drag_survives_a_pause_until_the_right_button_release() {
    // 누름을 훅에서 차단했으므로 버튼을 누른 채 멈춰 있어도 비동기 조회는 해제로 나올 수 있다.
    let rx = recovered_tree_drag(Some(HHOOK(std::ptr::dangling_mut())), false);
    mouse_input(WM_MOUSEMOVE, 20, 30);
    let blocked = mouse_input(WM_RBUTTONUP, 25, 35);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::Button {
            button: MouseButton::Right,
            down: false,
            point: PhysicalPoint { x: 25, y: 35 },
        })),
        "잠시 멈췄다가 다시 끌어도 실제로 버튼을 뗀 위치가 전달되어야 한다"
    );
    assert!(blocked, "차단한 누름에 대응하는 뗌도 차단해야 한다");
}

#[test]
fn right_click_after_hook_recovery_cancels_the_unfinished_tree_drag() {
    // 핸들이 남은 경우와 훅이 사라졌지만 버튼이 눌린 것으로 조회된 경우 모두 누름을 보존한다.
    let old = HHOOK(std::ptr::dangling_mut());
    for (hook, held) in [(Some(old), false), (None, true)] {
        let rx = recovered_tree_drag(hook, held);
        assert!(mouse_input(WM_RBUTTONDOWN, 300, 200));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Mouse(MouseEvent::CancelDrag)));
        assert!(mouse_input(WM_RBUTTONUP, 300, 200));
        assert!(rx.is_empty());

        assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));
        assert!(mouse_input(WM_RBUTTONUP, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
    }
}

#[test]
fn full_action_queue_retries_a_drag_release_at_its_original_point() {
    let (_, _) = tree_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));

    let filler = HookEvent::DismissItemMenu { id: 1 };
    with_state(|s| s.emit(filler));
    assert!(mouse_input(WM_RBUTTONUP, 20, 30));
    assert_eq!(rx.try_recv(), Ok(filler));
    with_state(watchdog);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::Button {
            button: MouseButton::Right,
            down: false,
            point: PhysicalPoint { x: 20, y: 30 },
        }))
    );
    assert!(!mouse_input(WM_RBUTTONUP, 20, 30));
    assert!(rx.is_empty());
}

#[test]
fn unknown_foreground_passes_button_down_and_releases_owned_tree_button() {
    let (controls, rx) = tree_keyboard();
    with_state(|s| {
        s.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
        s.unhook_mouse = |_| Ok(());
    });
    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));
    with_state(|s| {
        s.win_event = HWINEVENTHOOK::default();
        s.foreground_pid = || None;
    });
    assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert!(mouse_input(WM_RBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
    with_state(|s| assert!(s.mouse_hook.is_none()));
    assert!(!mouse_input(WM_RBUTTONUP, 0, 0));
    assert!(rx.try_recv().is_err());
}

#[test]
fn right_button_blocked_regardless_of_cursor_and_paired() {
    let (controls, rx) = tree_keyboard();
    use std::cell::Cell;
    thread_local! { static REMOVED: Cell<u32> = const { Cell::new(0) }; }
    with_state(|s| {
        s.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
        s.unhook_mouse = |_| {
            REMOVED.with(|count| count.set(count.get() + 1));
            Ok(())
        };
    });
    assert!(mouse_input(WM_RBUTTONDOWN, -1000, 2000));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::Button {
            button: MouseButton::Right,
            down: true,
            point: PhysicalPoint { x: -1000, y: 2000 }
        }))
    );
    assert!(mouse_input(WM_MBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, true)));
    with_state(|s| {
        s.foreground_pid = || Some(2);
        set_foreground(s, false);
    });
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    with_state(|s| assert!(s.tree_mouse.needs_hook(Mode::Default)));
    assert!(mouse_input(WM_RBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
    REMOVED.with(|count| assert_eq!(count.get(), 0));
    assert!(mouse_input(WM_MBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, false)));
    REMOVED.with(|count| assert_eq!(count.get(), 1));
    assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert!(!mouse_input(WM_RBUTTONUP, 0, 0));
    assert!(rx.try_recv().is_err());
}

#[test]
fn left_button_and_wheel_pass_in_tree_mode() {
    use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;

    let (controls, rx) = tree_keyboard();
    for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL] {
        assert!(!mouse_input(message, 0, 0));
    }
    assert_eq!(load_mode(&controls.mode), Mode::Tree);
    assert!(rx.try_recv().is_err());
}

#[test]
fn ctrl_and_shift_wheel_adjust_tree_while_plain_wheel_passes() {
    use super::wheel::TreeWheel;

    let wheel = |delta: i16| {
        let mouse = MSLLHOOKSTRUCT {
            mouseData: u32::from(delta as u16) << 16,
            ..Default::default()
        };
        handle_mouse(WPARAM(WM_MOUSEWHEEL as usize), &mouse)
    };
    let (controls, rx) = tree_keyboard();
    assert!(!wheel(120));
    assert!(!wheel(-120));
    assert!(rx.try_recv().is_err());

    assert!(!key_input(0x1D, true, 100));
    assert!(wheel(120));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::TreeWheel {
            kind: TreeWheel::Resize,
            up: true,
        }))
    );
    assert!(wheel(-120));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::TreeWheel {
            kind: TreeWheel::Resize,
            up: false,
        }))
    );

    assert!(!key_input(0x2A, true, 101));
    assert!(!wheel(120));
    assert!(rx.try_recv().is_err());

    assert!(!key_input(0x1D, false, 102));
    assert!(wheel(120));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::TreeWheel {
            kind: TreeWheel::Opacity,
            up: true,
        }))
    );
    assert!(wheel(-120));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::TreeWheel {
            kind: TreeWheel::Opacity,
            up: false,
        }))
    );

    with_state(|s| {
        s.foreground_pid = || Some(2);
        set_foreground(s, false);
    });
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert!(!wheel(120));
    assert!(!key_input(0x2A, false, 103));
    assert!(rx.try_recv().is_err());
}

fn button_event(button: MouseButton, down: bool) -> HookEvent {
    HookEvent::Mouse(MouseEvent::Button {
        button,
        down,
        point: PhysicalPoint { x: 0, y: 0 },
    })
}

#[test]
fn middle_button_emits_button_event() {
    let (_, rx) = tree_keyboard();
    assert!(!mouse_input(WM_MBUTTONUP, 0, 0));
    assert!(mouse_input(WM_MBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, true)));
    assert!(mouse_input(WM_MBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, false)));
    assert!(rx.try_recv().is_err());
}

#[test]
fn alt_hidden_tree_passes_middle_click_but_keeps_right_drag() {
    let (_, rx) = tree_keyboard();
    assert!(!key_input(LEFT_ALT_SCAN, true, 100));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(!mouse_input(WM_MBUTTONDOWN, 20, 30));
    assert!(!mouse_input(WM_MBUTTONUP, 20, 30));
    assert!(rx.is_empty());

    assert!(mouse_input(WM_RBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));
    assert!(mouse_input(WM_RBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
    assert!(!key_input(LEFT_ALT_SCAN, false, 101));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);

    assert!(mouse_input(WM_MBUTTONDOWN, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, true)));
    assert!(!key_input(LEFT_ALT_SCAN, true, 102));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert!(mouse_input(WM_MBUTTONUP, 0, 0));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, false)));
}

#[test]
fn tree_mouse_keeps_hook_until_both_blocked_buttons_are_up() {
    let mut mouse = TreeMouse::default();
    let (right, middle) = (MouseButton::Right, MouseButton::Middle);
    let point = PhysicalPoint { x: 1, y: 2 };
    let edge = |button, down| {
        (
            true,
            Some(MouseEvent::Button {
                button,
                down,
                point,
            }),
        )
    };
    assert!(mouse.needs_hook(Mode::Tree));
    assert_eq!(
        mouse.on_button(right, true, true, point, || true),
        edge(right, true)
    );
    assert_eq!(
        mouse.on_button(middle, true, true, point, || true),
        edge(middle, true)
    );
    assert!(mouse.needs_hook(Mode::Default));
    assert_eq!(
        mouse.on_button(right, true, false, point, || true),
        (true, None)
    );
    assert_eq!(
        mouse.on_button(right, false, false, point, || true),
        edge(right, false)
    );
    assert!(mouse.needs_hook(Mode::Default));
    assert_eq!(
        mouse.on_button(right, true, false, point, || true),
        (false, None)
    );
    assert_eq!(
        mouse.on_button(middle, false, false, point, || true),
        edge(middle, false)
    );
    assert!(!mouse.needs_hook(Mode::Default));
}

#[test]
fn reconcile_clears_released_keys_and_keeps_held_ownership() {
    let (mut state, _) = wheel_state();
    let d = &mut state.dispatcher;
    let count = std::cell::Cell::new(1);
    let key = |d: &mut Dispatcher, index, pressed, time| {
        d.on_key(
            KeyEvent {
                index,
                pressed,
                time,
                injected: false,
                ours: false,
                digit: scene([purchase_keys(count.get(), 73, None)]).digit(
                    (index as u8).wrapping_sub(1),
                    false,
                    || None,
                ),
            },
            true,
            Mode::Default,
            OmniProfile::Immediate,
            || true,
        )
        .unwrap()
    };
    assert!(key(d, 2, true, 10).consume);
    assert!(!key(d, 3, true, 10).consume);
    assert!(!key(d, 4, true, 10).consume);
    assert!(!key(d, 5, true, 10).consume);
    assert!(key(d, 0x3d, true, 10).consume);

    for index in [2, 4, 0x3e] {
        assert_eq!(d.reconcile_key(index, true, Recovery), None);
    }
    for index in [3, 0x3d] {
        assert_eq!(d.reconcile_key(index, false, Recovery), None);
    }

    assert_eq!(d.next_deadline(20), None);
    count.set(4);
    let repeat = key(d, 2, true, 30);
    assert!(repeat.consume && repeat.digit.is_none());
    assert!(key(d, 2, false, 31).consume);
    assert_eq!(key(d, 2, true, 32).digit, Some((1, Purchase(73))));
    assert_eq!(key(d, 3, true, 30).digit, Some((2, Purchase(73))));
    for index in [4, 5] {
        assert!(!key(d, index, true, 30).consume);
        assert!(!key(d, index, false, 31).consume);
        assert!(key(d, index, true, 32).consume);
    }

    assert!(key(d, 0x3d, true, 40).consume);
    assert_eq!(
        key(d, 0x3d, false, 41).action.unwrap().phase,
        ActionPhase::Short
    );
    assert!(!key(d, 0x3e, true, 42).consume);
    assert!(!key(d, 0x3e, false, 43).consume);
    assert_eq!(d.next_deadline(41), None);
}

#[test]
fn mouse_motion_does_not_postpone_keyboard_reinstall() {
    let (mut state, _) = wheel_state();
    mock_foreground(&mut state, true);
    let now = tick_ms();
    let past = now.wrapping_sub(SILENCE_LIMIT_MS);
    state.last_reinstall_ms = past;
    state.stats.last_event_ms.store(past, Ordering::Relaxed);
    state.last_mouse_callback_ms = past;
    STATE.with(|slot| *slot.borrow_mut() = Some(state));

    assert!(!mouse_input(WM_MOUSEMOVE, 4, 8));
    with_state(|s| {
        assert_ne!(s.last_mouse_callback_ms, past);
        assert!(s.keyboard_reinstall_due(tick_ms()));
    });
}

#[test]
fn unhook_failure_keeps_original_handle_until_removal_is_confirmed() {
    let (mut state, _) = wheel_state();
    let old_hook = HHOOK(std::ptr::dangling_mut());
    state.mouse_hook = Some(old_hook);
    state.unhook_mouse = |_| Err(mouse_install_error());
    uninstall_mouse_hook(&mut state);
    assert_eq!(state.mouse_hook, Some(old_hook));
    state.unhook_mouse = |hook| {
        assert_eq!(hook, HHOOK(std::ptr::dangling_mut()));
        Ok(())
    };
    uninstall_mouse_hook(&mut state);
    assert!(state.mouse_hook.is_none());
    state.unhook_mouse = |_| panic!("already removed");
    uninstall_mouse_hook(&mut state);
}

#[test]
fn mouse_watchdog_replaces_idle_hook_and_retries_cancellation_after_hook_loss() {
    use std::cell::Cell;
    thread_local! { static UNHOOKS: Cell<usize> = const { Cell::new(0) }; }
    let (mut state, _) = wheel_state();
    let (tx, rx) = async_channel::bounded(1);
    state.tx = tx;
    mock_foreground(&mut state, true);
    store_mode(&state.controls.mode, Mode::Tree);
    let old_hook = HHOOK(std::ptr::dangling_mut());
    state.mouse_hook = Some(old_hook);
    state.unhook_mouse = |hook| {
        assert_eq!(hook, HHOOK(std::ptr::dangling_mut()));
        UNHOOKS.with(|count| count.set(count.get() + 1));
        Ok(())
    };
    state.last_mouse_callback_ms = 10;
    let point = PhysicalPoint { x: 0, y: 0 };
    let (blocked, press) =
        state
            .tree_mouse
            .on_button(MouseButton::Right, true, true, point, || true);
    assert!(blocked);
    state.emit(HookEvent::Mouse(press.unwrap()));
    mouse_watchdog(
        &mut state,
        11,
        || panic!("mouse is still live"),
        |_| panic!("not recovering"),
    );
    let next_hook = HHOOK(std::ptr::without_provenance_mut(2));
    mouse_watchdog(&mut state, 10_010, || Ok(next_hook), |_| true);
    assert_eq!(state.mouse_hook, Some(next_hook));
    assert_eq!(state.last_mouse_callback_ms, 10_010);
    UNHOOKS.with(|count| assert_eq!(count.get(), 1));
    assert!(state.tree_mouse.needs_hook(Mode::Default));

    // 훅이 없는 동안 뗌을 놓치면 큐가 빌 때 취소를 전달한다.
    state.mouse_hook = None;
    mouse_watchdog(
        &mut state,
        10_011,
        || Ok(next_hook),
        |button| {
            assert_eq!(button, MouseButton::Right);
            false
        },
    );
    assert!(!state.tree_mouse.needs_hook(Mode::Default));
    assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, true)));
    assert!(state.event_retry.flush(&state.tx, state.game_foreground));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Mouse(MouseEvent::CancelDrag)));
    let (blocked, event) =
        state
            .tree_mouse
            .on_button(MouseButton::Right, true, true, point, || true);
    assert!(blocked);
    assert_eq!(
        event.map(HookEvent::Mouse),
        Some(button_event(MouseButton::Right, true))
    );
}

#[test]
fn scan_mapping_preserves_modifier_sides_and_extended_keys() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_DIVIDE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RSHIFT, VK_RWIN,
    };
    for (index, key) in [
        (0x01d, VK_LCONTROL),
        (0x11d, VK_RCONTROL),
        (0x02a, VK_LSHIFT),
        (0x036, VK_RSHIFT),
        (0x038, VK_LMENU),
        (0x138, VK_RMENU),
        (0x15b, VK_LWIN),
        (0x15c, VK_RWIN),
        (0x135, VK_DIVIDE),
    ] {
        assert_eq!(scan_virtual_key(index), u32::from(key.0), "{index:#x}");
    }
}

#[test]
#[ignore = "대화형 데스크톱 필요: 실제 전역 키보드 훅 설치"]
fn missed_control_release_during_hook_gap_does_not_modify_digits() {
    let (controls, rx) = short_long_keyboard();
    controls.set_scene(scene([purchase_keys(1, 73, None)]));
    assert!(!key_input(0x1d, true, 10));
    with_state(|s| {
        record_key_install(&s.stats, Some(1428));
        assert_eq!(snapshot(&s.stats).last_install_error, Some(1428));
        reinstall(s, || NO_MODS, Recovery);
        assert!(s.hook.is_some());
        assert_eq!(snapshot(&s.stats).last_install_error, None);
    });
    assert!(key_input(2, true, 20));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 1,
            target: Purchase(73)
        })
    );
    with_state(|s| {
        if let Some(hook) = s.hook.take() {
            // SAFETY: 이 시험이 건 훅이며 `take`로 꺼내 한 번만 푼다.
            unsafe { UnhookWindowsHookEx(hook) }.unwrap();
        }
    });
}

#[test]
fn debug_records_exclude_other_apps_between_game_keys() {
    let (_, _events) = short_long_keyboard();
    let rx = debug_records(8);
    assert!(!key_input(0x1e, true, 10));
    with_state(|s| {
        s.foreground_pid = || Some(2);
        set_foreground(s, false);
    });
    assert!(!key_input(0x30, true, 20));
    assert!(!key_input(0x30, false, 30));
    with_state(|s| mock_foreground(s, true));
    assert!(!key_input(0x20, true, 40));
    let records: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok().map(|r| r.index)).collect();
    assert_eq!(records, [0x1e, 0x20]);
}

fn debug_records(capacity: usize) -> async_channel::Receiver<InputRecord> {
    let (tx, rx) = async_channel::bounded(capacity);
    with_state(|s| {
        s.debug = true;
        s.records = tx;
    });
    rx
}

#[test]
fn overflowing_debug_records_does_not_fill_the_action_queue() {
    let (controls, _) = short_long_keyboard();
    controls
        .omni_profile
        .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    let records = debug_records(1);
    for time in 0..64 {
        assert!(!key_input(0x1e, time % 2 == 0, time));
    }

    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Press);
    assert!(key_input(0x3a, false, 101));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert_eq!(records.try_recv().unwrap().index, 0x1e);
    with_state(|s| {
        assert_eq!(snapshot(&s.stats).overflow, 0);
        assert_eq!(snapshot(&s.stats).passthrough, 0);
    });
}

#[test]
fn wheel_entry_preserves_release_after_omni_long() {
    for round_trip in [false, true] {
        let (controls, rx) = short_long_keyboard();
        assert!(key_input(0x3a, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        with_state(|s| emit_deadlines(s, 300));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Long);

        store_mode(&controls.mode, Mode::Wheel);
        if round_trip {
            store_mode(&controls.mode, Mode::Default);
        }
        assert!(key_input(0x3a, false, 301));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
        assert!(rx.is_empty());
    }
}

#[test]
fn unobserved_wheel_round_trip_cancels_omni_before_keyup() {
    let (controls, rx) = short_long_keyboard();
    let index = crate::keys::resolve(&Settings::default().hotkeys.omni)
        .unwrap()
        .index();

    assert!(key_input(index, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    store_mode(&controls.mode, Mode::Wheel);
    store_mode(&controls.mode, Mode::Default);
    assert!(key_input(index, false, 299));
    assert!(rx.try_recv().is_err());

    assert!(key_input(index, true, 400));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(key_input(index, false, 599));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Action {
            action: Action {
                key: ActionKey::Omni,
                phase: ActionPhase::Short
            },
            at: 599,
            mode_ticket: controls.mode.load(Ordering::Acquire),
            alt: false,
        }),
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn unobserved_wheel_round_trip_cancels_only_omni_at_deadline() {
    let (controls, rx) = short_long_keyboard();
    let settings = Settings::default();
    let index = crate::keys::resolve(&settings.hotkeys.omni)
        .unwrap()
        .index();
    let guide = crate::keys::resolve(&settings.hotkeys.guide_next)
        .unwrap()
        .index();

    assert!(key_input(index, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(key_input(guide, true, 100));
    assert!(rx.try_recv().is_err());
    store_mode(&controls.mode, Mode::Wheel);
    store_mode(&controls.mode, Mode::Default);
    with_state(|s| emit_deadlines(s, 300));
    assert!(rx.try_recv().is_err());
    assert!(key_input(index, false, 301));
    assert!(rx.try_recv().is_err());

    with_state(|s| emit_deadlines(s, 1100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Action {
            action: Action {
                key: ActionKey::GuideNext,
                phase: ActionPhase::Long
            },
            at: 1100,
            mode_ticket: controls.mode.load(Ordering::Acquire),
            alt: false,
        }),
    );
    assert!(key_input(guide, false, 1101));
    assert!(rx.try_recv().is_err());
}

#[test]
fn watchdog_tick_preserves_no_event_reinstall_delay() {
    let (state, _rx) = wheel_state();
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    on_timer(1);
    let mut state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
    let attempted = state.mouse_hook.is_some() || state.retry_install;
    remove_mouse_hook(&mut state);
    assert!(!attempted);
}

fn missed_game_return() -> async_channel::Receiver<HookEvent> {
    let (_, rx) = short_long_keyboard();
    with_state(|s| {
        assert!(!s.win_event.is_invalid());
        mock_foreground(s, false);
        s.foreground_pid = || Some(1);
    });
    rx
}

fn unhook_after_game_return() {
    with_state(|s| {
        if let Some(hook) = s.hook.take() {
            // SAFETY: 이 스레드가 전경 복귀 때 설치한 훅을 한 번만 해제한다.
            unsafe { UnhookWindowsHookEx(hook) }.unwrap();
        }
    });
}

#[test]
fn watchdog_recovers_missed_game_return_without_keyboard_input() {
    let rx = missed_game_return();
    on_timer(1);
    on_timer(1);
    unhook_after_game_return();
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
    assert!(rx.is_empty());
}

#[test]
fn first_inventory_key_passes_on_game_return_before_or_after_watchdog() {
    let inventory =
        crate::keys::resolve(&exile_core::settings::Hotkey::parse("I").unwrap()).unwrap();
    let input =
        |down, time| virtual_key_input(inventory.vk.into(), inventory.index(), down, time, 0);
    for watchdog_first in [true, false] {
        let rx = missed_game_return();
        let (down, returned) = if watchdog_first {
            on_timer(1);
            let returned = rx.try_recv();
            (input(true, 100), returned)
        } else {
            (input(true, 100), rx.try_recv())
        };
        let repeat = input(true, 101);
        let up = input(false, 102);
        if !watchdog_first {
            on_timer(1);
        }
        unhook_after_game_return();

        assert_eq!(
            [down, repeat, up],
            [false; 3],
            "watchdog_first={watchdog_first}"
        );
        assert_eq!(returned, Ok(HookEvent::Foreground(true)));
        assert!(rx.is_empty());
    }
}

#[test]
fn watchdog_reports_missed_foreground_loss_once() {
    for registered in [true, false] {
        let (_, rx) = short_long_keyboard();
        with_state(|s| {
            if !registered {
                s.win_event = HWINEVENTHOOK::default();
            }
            s.foreground_pid = || Some(2);
        });
        on_timer(1);
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
        on_timer(1);
        assert!(rx.is_empty());
    }
}

#[test]
fn dropped_foreground_loss_replays_before_return_with_one_queue_slot() {
    let (mut state, _) = wheel_state();
    let (tx, rx) = async_channel::bounded(1);
    state.tx = tx;
    state.game_foreground = true;
    store_mode(&state.controls.mode, Mode::Default);

    let menu = HookEvent::DismissItemMenu { id: 1 };
    state.emit(menu);
    set_foreground(&mut state, false);
    assert_eq!(state.stats.overflow.load(Ordering::Relaxed), 1);
    state.game_foreground = true;
    state.emit(HookEvent::Foreground(true));
    assert_eq!(rx.try_recv(), Ok(menu));

    watchdog(&mut state);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    state.emit(menu);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
    state.emit(menu);
    assert_eq!(rx.try_recv(), Ok(menu));
    assert!(rx.is_empty());
}

#[test]
fn dropped_foreground_return_replays_after_loss_used_last_queue_slot() {
    let (mut state, _) = wheel_state();
    let (tx, rx) = async_channel::bounded(1);
    state.tx = tx;
    state.game_foreground = true;
    store_mode(&state.controls.mode, Mode::Default);

    set_foreground(&mut state, false);
    assert_eq!(state.stats.overflow.load(Ordering::Relaxed), 0);
    state.game_foreground = true;
    state.emit(HookEvent::Foreground(true));
    assert_eq!(state.stats.overflow.load(Ordering::Relaxed), 1);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));

    watchdog(&mut state);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
    assert!(rx.is_empty());
}

#[test]
#[ignore = "대화형 데스크톱 필요: 실제 전역 키보드 훅 설치"]
fn held_ctrl_survives_focus_loss_and_return_before_popup_digit() {
    let (controls, rx) = short_long_keyboard();
    controls.set_scene(scene([purchase_keys(1, 73, None)]));
    assert!(!key_input(0x1d, true, 10));
    with_state(|s| {
        set_foreground(s, false);
        set_foreground_with(s, true, |s, sync| {
            reinstall(s, || reported([1, 0, 0, 0]), sync)
        });
        if let Some(hook) = s.hook.take() {
            // SAFETY: 이 시험이 건 훅이며 `take`로 꺼내 한 번만 푼다.
            unsafe { UnhookWindowsHookEx(hook) }.unwrap();
        }
    });
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
    assert!(!key_input(2, true, 20), "Ctrl+1 belongs to the game");
    assert!(!key_input(2, false, 30));
    assert!(rx.try_recv().is_err());
    assert!(!key_input(0x1d, false, 40));
    assert!(key_input(2, true, 50));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 1,
            target: Purchase(73)
        })
    );
}

#[test]
fn keyboard_observes_popup_open_and_close_without_a_message_pump_turn() {
    let (controls, rx) = short_long_keyboard();
    assert!(!key_input(3, true, 1));
    controls.set_scene(scene([purchase_keys(2, 73, None)]));
    assert!(!key_input(3, false, 2));
    assert!(key_input(2, true, 10));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Digit {
            row: 1,
            target: Purchase(73)
        })
    );
    controls.set_scene(scene([]));
    assert!(key_input(2, false, 20));
    assert!(!key_input(2, true, 30));
    assert!(rx.try_recv().is_err());
}

#[test]
fn wheel_passes_only_over_overflowing_popup() {
    let (mut state, _rx) = wheel_state();
    mock_foreground(&mut state, true);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    let rect = crate::PhysicalRect {
        x: -200,
        y: 30,
        width: 180,
        height: 100,
    };
    let wheel = |x, y| {
        let mouse = MSLLHOOKSTRUCT {
            pt: windows::Win32::Foundation::POINT { x, y },
            mouseData: 120 << 16,
            ..Default::default()
        };
        handle_mouse(WPARAM(WM_MOUSEWHEEL as usize), &mouse)
    };
    for (visible, overflow, consumed) in [
        (true, false, true),
        (true, true, false),
        (false, true, true),
    ] {
        with_state(|s| {
            s.controls
                .set_scene(scene(visible.then(|| acquire(rect, overflow))));
        });
        assert_eq!(wheel(-200, 30), consumed);
        assert!(wheel(-20, 40));
        assert!(wheel(-150, 130));
    }
    STATE.with(|slot| slot.borrow_mut().take());
}

#[test]
fn mouse_wheel_blocks_and_throttles_but_marked_input_passes() {
    let (mut state, rx) = wheel_state();
    mock_foreground(&mut state, true);
    let epoch = wheel_epoch(store_mode(&state.controls.mode, Mode::Wheel));
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    let mut mouse = MSLLHOOKSTRUCT {
        mouseData: 120 << 16,
        ..Default::default()
    };
    let message = WPARAM(WM_MOUSEWHEEL as usize);
    assert!(handle_mouse(message, &mouse));
    assert!(handle_mouse(message, &mouse));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::Wheel { up: true, epoch }))
    );
    assert!(rx.try_recv().is_err());
    mouse.dwExtraInfo = INPUT_MARK;
    assert!(!handle_mouse(message, &mouse));
    let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
    assert!(state.mouse_hook.is_none());
    assert!(!state.retry_install);
}

#[test]
fn queued_stash_arrow_tolerates_ctrl_release_but_never_releases_a_held_arrow() {
    let (mut s, _rx) = wheel_state();
    let scan = 0x14b;
    let tap = PendingTap::Stash { scan, steps: 1 };
    s.pending_key_taps.push_back(tap);
    assert_eq!(
        next_key_tap(&mut s, 0, |_| Some(false), |_| false),
        Some(scan)
    );
    for (mods, down) in [(0, true), (2, false)] {
        s.pending_key_taps.push_back(tap);
        assert_eq!(next_key_tap(&mut s, mods, |_| Some(down), |_| false), None);
    }
    s.pending_key_taps
        .push_back(PendingTap::Key(ReplayTap { scan, modifiers: 1 }));
    assert_eq!(next_key_tap(&mut s, 0, |_| Some(false), |_| true), None);
    assert!(
        s.pending_key_taps.is_empty(),
        "stale key survived release retry"
    );
    s.dispatcher.seed_held_keys(|key| key == scan);
    s.pending_key_taps.push_back(tap);
    assert_eq!(next_key_tap(&mut s, 0, |_| Some(false), |_| false), None);
}

#[test]
fn stash_wheel_only_needs_a_hook_while_the_game_has_ctrl() {
    let (mut state, _rx) = wheel_state();
    store_mode(&state.controls.mode, Mode::Default);
    mock_foreground(&mut state, true);
    state.unhook_mouse = |_| Ok(());
    state.dispatcher.sync_modifiers(reported([2, 0, 0, 0]));
    assert!(!overlay_needs_mouse(&state));
    let mut settings = Settings::default();
    settings.qol.stash_wheel = true;
    state.dispatcher.replace_bindings(
        build_tables(&settings, crate::keys::resolve).unwrap(),
        1000,
        200,
        200,
    );
    sync_mode_at(&mut state, 100, || Ok(HHOOK(std::ptr::dangling_mut())));
    assert!(state.mouse_hook.is_some());
    mock_foreground(&mut state, false);
    assert!(!overlay_needs_mouse(&state));
    mock_foreground(&mut state, true);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    assert!(!key_input(0x11d, false, 101));
    let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
    assert!(state.mouse_hook.is_none());
}

#[test]
fn stash_wheel_queues_one_arrow_only_for_ctrl_and_releases_the_hook() {
    let (mut state, rx) = wheel_state();
    mock_foreground(&mut state, true);
    store_mode(&state.controls.mode, Mode::Default);
    let mut settings = Settings::default();
    settings.qol.stash_wheel = true;
    state.dispatcher = Dispatcher::new(
        build_tables(&settings, crate::keys::resolve).unwrap(),
        1000,
        200,
        200,
    );
    state.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
    state.unhook_mouse = |_| Ok(());
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    let ctrl = std::cell::Cell::new(0);
    let wheel = |delta: i16| {
        let mouse = MSLLHOOKSTRUCT {
            mouseData: u32::from(delta as u16) << 16,
            ..Default::default()
        };
        handle_mouse_with_modifiers(WPARAM(WM_MOUSEWHEEL as usize), &mouse, || {
            [ctrl.get(), 0, 0, 0]
        })
    };
    assert!(!wheel(120));
    assert!(!key_input(0x1d, true, 100));
    assert!(!wheel(120), "tracked Ctrl alone must not consume a wheel");
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
    ctrl.set(1);
    with_state(|s| assert!(overlay_needs_mouse(s)));
    assert!(!wheel(0));
    with_state(|s| {
        s.pending_key_taps.resize(
            KEY_TAP_CAPACITY,
            PendingTap::Stash {
                scan: 0x14b,
                steps: 1,
            },
        )
    });
    assert!(!wheel(210));
    with_state(|s| s.pending_key_taps.clear());
    assert!(wheel(30));
    with_state(|s| assert_eq!(s.pending_key_taps.len(), 0, "partial notch"));
    assert!(wheel(90));
    assert!(wheel(-120));
    with_state(|s| {
        for scan in [0x14b, 0x14d] {
            assert_eq!(
                s.pending_key_taps.pop_front(),
                Some(PendingTap::Stash { scan, steps: 1 })
            );
        }
        assert!(s.pending_key_taps.is_empty());
        settings.qol.stash_wheel_reverse = true;
        publish_bindings(&s.controls, &settings, 200);
        take_bindings(s, 101);
    });
    assert!(wheel(240));
    assert!(wheel(-120));
    with_state(|s| {
        let next = |s: &mut State| next_key_tap(s, 1, |_| Some(false), |_| false);
        assert_eq!(next(s), Some(0x14d));
        assert_eq!(next(s), Some(0x14d));
        assert_eq!(next(s), Some(0x14b));
        assert_eq!(next(s), None);
        store_mode(&s.controls.mode, Mode::Tree);
    });
    assert!(wheel(120));
    assert!(matches!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::TreeWheel { .. }))
    ));
    with_state(|s| {
        store_mode(&s.controls.mode, Mode::Default);
    });
    assert!(!key_input(0x2a, true, 101));
    assert!(!wheel(120));
    assert!(!key_input(0x1d, false, 102));
    let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
    assert!(state.mouse_hook.is_none());
    assert!(state.pending_key_taps.is_empty());
}

#[test]
fn modified_wheel_passes_in_wheel_mode_and_plain_wheel_is_consumed_after_release() {
    // Ctrl, Shift, Alt를 누른 휠은 게임의 창고 탭 전환 등으로 넘긴다.
    for modifier in [0x1d, 0x2a, 0x38] {
        let (mut state, rx) = wheel_state();
        mock_foreground(&mut state, true);
        let epoch = wheel_epoch(store_mode(&state.controls.mode, Mode::Wheel));
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        let wheel = |delta: i16| {
            let mouse = MSLLHOOKSTRUCT {
                mouseData: u32::from(delta as u16) << 16,
                ..Default::default()
            };
            handle_mouse(WPARAM(WM_MOUSEWHEEL as usize), &mouse)
        };

        assert!(!key_input(modifier, true, 100));
        assert!(!wheel(120));
        assert!(!wheel(-120));
        with_state(|s| assert_eq!(load_mode(&s.controls.mode), Mode::Wheel));
        assert!(rx.try_recv().is_err());

        assert!(!key_input(modifier, false, 101));
        assert!(wheel(120));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Mouse(MouseEvent::Wheel { up: true, epoch }))
        );
        assert!(rx.try_recv().is_err());
        let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
    }
}

#[test]
fn mouse_buttons_pass_and_end_wheel_once() {
    for message in [
        WM_LBUTTONDOWN,
        WM_RBUTTONDOWN,
        WM_MBUTTONDOWN,
        WM_XBUTTONDOWN,
    ] {
        let (mut state, rx) = wheel_state();
        mock_foreground(&mut state, true);
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        let mouse = MSLLHOOKSTRUCT::default();
        assert!(!handle_mouse(WPARAM(message as usize), &mouse));
        assert!(!handle_mouse(WPARAM(message as usize), &mouse));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::ModeEnded(EndedMode::Wheel { epoch: 0 }))
        );
        assert!(rx.try_recv().is_err());
        let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        assert_eq!(load_mode(&state.controls.mode), Mode::Default);
        assert!(state.wheel.is_none());
    }
}

#[test]
fn wheel_exit_keys_block_repeat_and_release_without_actions() {
    for hotkey in ["Esc", "F2", "F6"] {
        let (mut state, rx) = wheel_state();
        let mut settings = Settings::default();
        settings.hotkeys.omni = exile_core::settings::Hotkey::parse("F2").unwrap();
        settings.hotkeys.universal = Some(exile_core::settings::Hotkey::parse("F6").unwrap());
        state.dispatcher = Dispatcher::new(
            build_tables(&settings, crate::keys::resolve).unwrap(),
            1000,
            200,
            200,
        );
        mock_foreground(&mut state, true);
        state
            .controls
            .omni_profile
            .store(OmniProfile::ShortLong as u8, Ordering::Relaxed);
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        let key =
            crate::keys::resolve(&exile_core::settings::Hotkey::parse(hotkey).unwrap()).unwrap();
        assert!(key_input(key.index(), true, 100));
        assert!(key_input(key.index(), true, 110));
        assert!(key_input(key.index(), false, 400));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::ModeEnded(EndedMode::Wheel { epoch: 0 }))
        );
        assert!(rx.try_recv().is_err());
        let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        assert_eq!(load_mode(&state.controls.mode), Mode::Default);
    }
}

#[test]
fn rapid_ui_reentry_resets_idle_and_throttle() {
    for age in [9_999u32, 1] {
        let (mut state, _rx) = wheel_state();
        let now = tick_ms();
        let mut old = WheelGate::new(300, now.wrapping_sub(age));
        assert_eq!(
            old.try_wheel(true, now.wrapping_sub(age), 0, |_| true),
            Some(true)
        );
        state.wheel = Some(old);
        store_mode(&state.controls.mode, Mode::Default);
        let epoch = wheel_epoch(store_mode(&state.controls.mode, Mode::Wheel));
        state.unhook_mouse = |_| Ok(());
        sync_mode_at(&mut state, now, || Ok(HHOOK(std::ptr::dangling_mut())));
        remove_mouse_hook(&mut state);
        let gate = state.wheel.as_mut().unwrap();
        assert!(!gate.idle_expired(now.wrapping_add(1)));
        assert_eq!(
            gate.try_wheel(true, now, epoch, |event| {
                assert_eq!(event, MouseEvent::Wheel { up: true, epoch });
                true
            }),
            Some(true)
        );
        assert!(!gate.idle_expired(now.wrapping_add(9_999)));
        assert!(gate.idle_expired(now.wrapping_add(10_000)));
    }
}

#[test]
fn stale_idle_expiry_cannot_end_new_wheel_generation() {
    let (mut state, rx) = wheel_state();
    let now = tick_ms();
    state.wheel = Some(WheelGate::new(300, now.wrapping_sub(10_000)));
    store_mode(&state.controls.mode, Mode::Default);
    store_mode(&state.controls.mode, Mode::Wheel);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    on_timer(1);
    let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
    assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
    assert!(rx.try_recv().is_err());
}

#[test]
fn queued_mode_end_keeps_the_epoch_of_the_ended_wheel() {
    let (mut state, rx) = wheel_state();
    let ended = store_mode(&state.controls.mode, Mode::Wheel);
    end_mode(&mut state, ended);
    let active = store_mode(&state.controls.mode, Mode::Wheel);
    end_mode(&mut state, ended);

    assert_ne!(wheel_epoch(ended), wheel_epoch(active));
    assert_eq!(state.observe_mode(), active);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::ModeEnded(EndedMode::Wheel {
            epoch: wheel_epoch(ended)
        }))
    );
    assert!(rx.is_empty());
}

#[test]
fn background_mouse_input_passes_without_ending_wheel() {
    use windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE;
    for message in [WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_LBUTTONDOWN] {
        let (state, rx) = wheel_state();
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        let mouse = MSLLHOOKSTRUCT::default();
        assert!(!handle_mouse(WPARAM(message as usize), &mouse));
        let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        assert_eq!(
            load_mode(&state.controls.mode),
            Mode::Wheel,
            "배경 입력 {message:#x}"
        );
        assert!(state.wheel.is_some());
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn background_foreground_notification_is_not_game_focus_loss() {
    let (mut state, rx) = wheel_state();
    set_foreground(&mut state, false);
    assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
    assert!(state.wheel.is_some());
    assert!(rx.try_recv().is_err());
    state.game_foreground = true;
    set_foreground(&mut state, false);
    assert_eq!(load_mode(&state.controls.mode), Mode::Default);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::ModeEnded(EndedMode::Wheel { epoch: 0 }))
    );
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
}

#[test]
fn a_held_key_is_one_consumed_press() {
    let (controls, _rx) = short_long_keyboard();
    assert!(!key_input(0x148, true, 100));
    assert!(!key_input(0x148, false, 101));
    controls.watch_calibration(Some(7));
    for time in [102, 103, 104] {
        assert!(key_input(0x148, true, time));
    }
    assert!(key_input(0x148, false, 105));
    with_state(|s| assert_eq!(s.stats.take_counts(), consumed(1)));
}

#[test]
fn calibration_hook_consumes_only_watched_keys_and_their_releases() {
    use super::dispatch::CalibrationKey;

    let (controls, rx) = short_long_keyboard();
    assert!(!key_input(0x148, true, 100));
    assert!(!key_input(0x148, false, 101));
    controls.calibration.store(7, Ordering::Release);
    assert!(!key_input(0x2a, true, 102));
    assert!(key_input(0x148, true, 103));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Calibration {
            id: 7,
            key: CalibrationKey::Adjust {
                x: 0,
                y: -1,
                resize: true
            },
        })
    );
    assert!(key_input(0x1c, true, 104));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Calibration {
            id: 7,
            key: CalibrationKey::Save
        })
    );
    assert!(key_input(ESC_SCAN, true, 105));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Calibration {
            id: 7,
            key: CalibrationKey::Cancel
        })
    );
    controls.calibration.store(0, Ordering::Release);
    assert!(key_input(0x148, false, 106));
    assert!(key_input(0x1c, false, 107));
    assert!(key_input(ESC_SCAN, false, 108));
    assert!(!key_input(0x2a, false, 109));
    assert!(!key_input(0x148, true, 110));
    assert!(rx.try_recv().is_err());
}

fn injected_key(scan: u16, pressed: bool) -> bool {
    let injected = KBDLLHOOKSTRUCT {
        vkCode: scan_virtual_key(scan),
        scanCode: u32::from(scan),
        flags: LLKHF_INJECTED,
        time: 105,
        ..Default::default()
    };
    let message = if pressed { WM_KEYDOWN } else { WM_KEYUP };
    handle_key(message, &injected, || injected.time, || None, |_| {})
}

fn send_key(scan: u16, injected: bool, pressed: bool) -> bool {
    if injected {
        injected_key(scan, pressed)
    } else {
        key_input(scan, pressed, 105)
    }
}

fn injected_pair(scan: u16) {
    assert!(!injected_key(scan, true));
    assert!(!injected_key(scan, false));
}

#[test]
fn overlapping_key_keeps_passing_until_its_own_release() {
    for injected_first in [false, true] {
        let (controls, rx) = short_long_keyboard();
        let send = |injected, pressed| send_key(0x1c, injected, pressed);
        assert!(!send(injected_first, true));
        assert!(!send(!injected_first, true));
        controls.watch_calibration(Some(7));
        assert!(!send(injected_first, false));
        assert!(!send(!injected_first, true));
        assert!(!send(!injected_first, false));
        assert!(rx.is_empty());
        assert!(key_input(0x1c, true, 110));
    }
}

#[test]
fn overlapping_digit_never_turns_a_repeat_into_a_second_purchase() {
    for injected_first in [false, true] {
        let (controls, rx) = short_long_keyboard();
        controls.set_scene(scene([purchase_keys(1, 73, None)]));
        let send = |injected, pressed| send_key(2, injected, pressed);
        assert!(send(injected_first, true));
        assert!(!send(!injected_first, true));
        assert!(send(injected_first, false));
        assert!(!send(!injected_first, true));
        assert!(!send(!injected_first, false));
        assert_eq!(rx.len(), 1);
        assert!(key_input(2, true, 110));
    }
}

#[test]
fn injected_enter_does_not_release_the_games_physical_enter() {
    let (controls, rx) = short_long_keyboard();
    assert!(!key_input(0x1c, true, 100));
    controls.watch_calibration(Some(7));
    injected_pair(0x1c);
    assert!(!key_input(0x1c, true, 110));
    assert!(!key_input(0x1c, false, 111));
    assert!(rx.is_empty());
}

#[test]
fn reentrant_down_passes_until_release_even_after_an_old_release_in_the_same_gap() {
    for already_down in [false, true] {
        let (controls, rx) = short_long_keyboard();
        controls.watch_calibration(Some(7));
        if already_down {
            assert!(key_input(0x1c, true, 100));
            rx.try_recv().unwrap();
        }
        with_state(|_| {
            if already_down {
                assert!(!key_input(0x1c, false, 101));
            }
            assert!(!key_input(0x1c, true, 102));
        });
        assert!(!key_input(0x1c, true, 103));
        assert!(!key_input(0x1c, false, 104));
        assert!(rx.is_empty());
        assert!(key_input(0x1c, true, 105));
        assert_eq!(rx.len(), 1);
    }
}

#[test]
fn missed_modifier_down_still_modifies_the_next_digit() {
    let (controls, rx) = short_long_keyboard();
    controls.set_scene(scene([purchase_keys(1, 73, None)]));
    with_state(|_| assert!(!key_input(0x1d, true, 100)));
    assert!(!key_input(2, true, 101));
    assert!(!key_input(2, false, 102));
    assert!(!key_input(0x1d, false, 103));
    assert!(rx.is_empty());
    assert!(key_input(2, true, 104));
}

#[test]
fn keyboard_recovery_reports_both_alt_edges_to_gem_cut() {
    let (controls, rx) = short_long_keyboard();
    controls.gem_cut.store(72, Ordering::Release);
    for held in [true, true, false, false] {
        with_state(|s| {
            reconcile_keyboard(
                s,
                reported([0, 0, u8::from(held), 0]),
                |i| Some(held && i == 0x38),
                100,
                Recovery,
            )
        });
    }
    for held in [true, false] {
        assert_eq!(rx.try_recv(), Ok(HookEvent::GemCutAlt { id: 72, held }));
    }
    assert!(rx.is_empty());
}

#[test]
fn a_repeat_passed_during_reentry_returns_the_release_to_the_game() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|_| assert!(!key_input(0x3a, true, 110)));
    assert!(!key_input(0x3a, false, 120));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert!(rx.is_empty());
}

#[test]
fn modifier_tapped_during_reentry_still_suppresses_escape_replay() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(ESC_SCAN, true, 100));
    with_state(|_| {
        assert!(!key_input(0x1d, true, 101));
        assert!(!key_input(0x1d, false, 102));
    });
    assert!(key_input(ESC_SCAN, false, 103));
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
    assert!(rx.is_empty());
}

#[test]
fn reentrant_injected_release_ends_only_its_own_press() {
    let (controls, rx) = short_long_keyboard();
    controls.set_scene(scene([purchase_keys(1, 73, None)]));
    assert!(injected_key(2, true));
    with_state(|_| assert!(!injected_key(2, false)));
    assert!(key_input(2, true, 110));
    with_state(|_| assert!(!injected_key(2, false)));
    assert!(key_input(2, false, 111));
    assert_eq!(rx.len(), 2);
}

#[test]
fn missed_modifier_release_cannot_change_the_next_digit() {
    for scan in [0x1d, 0x11d, 0x2a, 0x36, 0x38, 0x138, 0x15b, 0x15c] {
        let (controls, rx) = short_long_keyboard();
        controls.set_scene(scene([purchase_keys(1, 73, None)]));
        assert!(!key_input(scan, true, 100));
        with_state(|_| assert!(!key_input(scan, false, 101)));
        assert!(key_input(2, true, 102), "{scan:#x}");
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Digit {
                row: 1,
                target: Purchase(73)
            })
        );
    }
}

#[test]
fn missed_last_alt_release_restores_tree_and_gem_cut() {
    let (controls, rx) = tree_keyboard();
    controls.gem_cut.store(72, Ordering::Release);
    assert!(!key_input(0x38, true, 100));
    assert!(!key_input(0x138, true, 101));
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::GemCutAlt { id: 72, held: true })
    );
    with_state(|_| assert!(!key_input(0x38, false, 102)));
    with_state(watchdog);
    assert!(rx.is_empty());
    with_state(|_| assert!(!key_input(0x138, false, 103)));
    with_state(watchdog);
    expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::GemCutAlt {
            id: 72,
            held: false
        })
    );
    assert!(rx.is_empty());
}

#[test]
fn injected_modifier_pair_does_not_lift_a_physical_modifier() {
    for scan in [0x1d, 0x2a, 0x38] {
        let (controls, rx) = short_long_keyboard();
        controls.set_scene(scene([purchase_keys(1, 73, None)]));
        assert!(!key_input(scan, true, 100));
        injected_pair(scan);
        assert!(!key_input(2, true, 110), "{scan:#x}");
        assert!(!key_input(2, false, 111));
        assert!(rx.is_empty());
        assert!(!key_input(scan, false, 112));
        assert!(key_input(2, true, 113));
    }
}

#[test]
fn missed_reentrant_releases_take_effect_before_timers_and_new_presses() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(ESC_SCAN, true, 100));
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| {
        assert!(!key_input(ESC_SCAN, false, 101));
        assert!(!key_input(0x3a, false, 102));
        emit_deadlines(s, 350);
    });
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    assert!(rx.is_empty());
    assert!(key_input(0x3a, true, 351));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|_| assert!(!key_input(0x3a, false, 352)));
    assert!(key_input(0x3a, true, 353));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    assert!(rx.is_empty());
}

#[test]
fn map_recall_release_survives_a_full_queue_and_a_missed_keyup() {
    for missed in [false, true] {
        let (controls, _) = short_long_keyboard();
        let (tx, rx) = async_channel::bounded(1);
        let mut settings = Settings::default();
        settings.map_info.enabled = true;
        let key = exile_core::settings::Hotkey::parse("G").unwrap();
        let scan = crate::keys::resolve(&key).unwrap().index();
        settings.hotkeys.map_info_recall = Some(key);
        publish_bindings(&controls, &settings, 200);
        with_state(|s| {
            s.tx = tx;
            take_bindings(s, 90);
        });
        assert!(key_input(scan, true, 100));
        if missed {
            with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 101, Recovery));
        } else {
            assert!(key_input(scan, false, 101));
        }
        expect_action(&rx, ActionKey::MapInfoRecall, ActionPhase::Press);
        with_state(watchdog);
        expect_action(&rx, ActionKey::MapInfoRecall, ActionPhase::Release);
        with_state(watchdog);
        assert!(rx.is_empty());
    }
}

#[test]
fn injected_escape_does_not_claim_a_physical_calibration_press() {
    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    assert!(key_input(ESC_SCAN, true, 100));
    rx.try_recv().unwrap();
    injected_pair(ESC_SCAN);
    assert!(key_input(ESC_SCAN, false, 110));
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
    assert!(rx.is_empty());
}

#[test]
fn losing_focus_drops_a_picture_release_before_ending_a_mode() {
    let (controls, _) = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    assert!(key_input(0x0f, true, 100));
    with_state(|s| emit_deadlines(s, 301));
    assert!(key_input(0x0f, false, 302));
    store_mode(&controls.mode, Mode::Tree);
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    with_state(|s| set_foreground(s, false));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    with_state(watchdog);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn delayed_timer_keeps_macro_menu_order_even_across_tick_wrap() {
    for start in [100_u32, u32::MAX - 210] {
        for delayed in [false, true] {
            let (controls, rx) = short_long_keyboard();
            let mut settings = Settings::default();
            settings.chat_macros.enabled = true;
            settings.chat_macros.groups[0].key =
                Some(exile_core::settings::Hotkey::parse("F5").unwrap());
            settings
                .chat_macros
                .groups
                .push(exile_core::chat_macros::ChatGroup {
                    name: "사용자".into(),
                    key: Some(exile_core::settings::Hotkey::parse("F9").unwrap()),
                    commands: vec!["/exit".into()],
                    ..Default::default()
                });
            let macro_key = |index| ActionKey::ChatMacro(settings.chat_macros.id(index).unwrap());
            publish_bindings(&controls, &settings, 200);
            with_state(|s| take_bindings(s, start));
            assert!(key_input(0x43, true, start));
            assert!(key_input(0x3f, true, start.wrapping_add(20)));
            if !delayed {
                with_state(|s| emit_deadlines(s, start.wrapping_add(200)));
            }
            with_state(|s| emit_deadlines(s, start.wrapping_add(225)));
            expect_action(&rx, macro_key(1), ActionPhase::Long);
            expect_action(&rx, macro_key(0), ActionPhase::Long);
            assert!(rx.is_empty());
        }
    }
}

#[test]
fn delayed_timer_merges_picture_omni_and_escape_by_deadline() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(ESC_SCAN, true, 100));
    assert!(key_input(0x0f, true, 110));
    assert!(key_input(0x3a, true, 120));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| emit_deadlines(s, 355));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    assert!(rx.is_empty());
}

#[test]
fn simultaneous_omni_and_picture_holds_report_omni_first() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    assert!(key_input(0x3a, true, 100));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    assert!(rx.is_empty());
}

#[test]
fn calibration_escape_held_through_recovery_does_not_steal_the_next_press() {
    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    assert!(key_input(ESC_SCAN, true, 100));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Calibration {
            id: 7,
            key: super::dispatch::CalibrationKey::Cancel,
        })
    );
    with_state(|s| reconcile_keyboard(s, NO_MODS, |scan| Some(scan == ESC_SCAN), 101, Recovery));
    controls.watch_calibration(None);
    assert!(key_input(ESC_SCAN, false, 102));
    assert!(key_input(ESC_SCAN, true, 200));
    assert!(key_input(ESC_SCAN, false, 450));
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    assert!(rx.is_empty());
}

#[test]
fn losing_focus_discards_commands_before_ending_a_mode() {
    let (controls, _) = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    let filler = HookEvent::DismissItemMenu { id: 1 };
    tx.try_send(filler).unwrap();
    with_state(|s| s.tx = tx);
    controls.watch_calibration(Some(7));
    assert!(key_input(0x1c, true, 100));
    assert!(key_input(0x1c, false, 101));
    store_mode(&controls.mode, Mode::Tree);
    assert_eq!(rx.try_recv(), Ok(filler));
    with_state(|s| set_foreground(s, false));
    assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
    with_state(watchdog);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn losing_focus_discards_queued_escape_and_calibration_commands() {
    let (controls, _) = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    assert!(key_input(ESC_SCAN, true, 100));
    let filler = HookEvent::DismissItemMenu { id: 1 };
    with_state(|s| {
        s.tx.try_send(filler).unwrap();
        emit_deadlines(s, 351);
    });
    assert!(key_input(ESC_SCAN, false, 352));
    controls.watch_calibration(Some(7));
    assert!(key_input(0x1c, true, 353));
    assert!(key_input(0x1c, false, 354));
    with_state(|s| set_foreground(s, false));
    assert_eq!(rx.try_recv(), Ok(filler));
    with_state(watchdog);
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn full_queue_retries_a_completed_escape_hold_even_after_remapping() {
    let (controls, _) = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    with_state(|s| s.tx = tx);
    assert!(key_input(ESC_SCAN, true, 100));
    let filler = HookEvent::DismissItemMenu { id: 1 };
    with_state(|s| {
        s.tx.try_send(filler).unwrap();
        emit_deadlines(s, 351);
    });
    let mut settings = Settings::default();
    settings.hotkeys.menu_widget = Some(exile_core::settings::Hotkey::parse("G").unwrap());
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 352));
    assert!(key_input(ESC_SCAN, false, 352));
    assert_eq!(rx.try_recv(), Ok(filler));
    with_state(watchdog);
    assert_eq!(rx.try_recv(), Ok(HookEvent::EscapeLongPress));
    assert!(rx.is_empty());
}

#[test]
fn full_queue_retries_consumed_calibration_commands_once() {
    use super::dispatch::CalibrationKey;

    for (scan, key) in [
        (ESC_SCAN, CalibrationKey::Cancel),
        (0x1c, CalibrationKey::Save),
        (0x11c, CalibrationKey::Save),
    ] {
        let (controls, _) = short_long_keyboard();
        let (tx, rx) = async_channel::bounded(1);
        controls.watch_calibration(Some(7));
        let filler = HookEvent::DismissItemMenu { id: 1 };
        tx.try_send(filler).unwrap();
        with_state(|s| s.tx = tx);
        assert!(key_input(scan, true, 100));
        assert!(key_input(scan, true, 101));
        assert!(key_input(scan, false, 102));
        assert_eq!(rx.try_recv(), Ok(filler));
        with_state(watchdog);
        assert_eq!(rx.try_recv(), Ok(HookEvent::Calibration { id: 7, key }));
        assert!(rx.is_empty());
    }
}

#[test]
fn retry_preserves_the_first_calibration_decision() {
    use super::dispatch::CalibrationKey;

    let (controls, _) = short_long_keyboard();
    let (tx, rx) = async_channel::bounded(1);
    let filler = HookEvent::DismissItemMenu { id: 1 };
    tx.try_send(filler).unwrap();
    with_state(|s| s.tx = tx);
    controls.watch_calibration(Some(7));
    for (scan, time) in [(ESC_SCAN, 100), (0x1c, 102), (ESC_SCAN, 104)] {
        assert!(key_input(scan, true, time));
        assert!(key_input(scan, false, time + 1));
    }
    assert_eq!(rx.try_recv(), Ok(filler));
    for key in [CalibrationKey::Cancel, CalibrationKey::Save] {
        with_state(watchdog);
        assert_eq!(rx.try_recv(), Ok(HookEvent::Calibration { id: 7, key }));
    }
    with_state(watchdog);
    assert!(rx.is_empty());
}

#[test]
fn calibration_recovery_accounts_for_a_missed_release_before_a_new_held_key() {
    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    assert!(key_input(0x1c, true, 100));
    rx.try_recv().unwrap();
    with_state(|s| {
        assert!(!key_input(0x1c, false, 101));
        reconcile_keyboard(s, NO_MODS, |scan| Some(scan == 0x1c), 102, Recovery);
        let expected = SafetyCounts {
            keys_consumed: 1,
            ..recovered(1)
        };
        assert_eq!(s.stats.take_counts(), expected);
    });
    assert!(!key_input(0x1c, true, 103));
    assert!(!key_input(0x1c, false, 104));
    assert!(rx.is_empty());
}

#[test]
fn a_missed_release_without_its_own_press_recovers_nothing() {
    let (_controls, _rx) = short_long_keyboard();
    assert!(!key_input(0x1c, true, 100));
    with_state(|s| {
        assert!(!key_input(0x3d, false, 101));
        assert!(!injected_key(0x1c, false));
        drain_missed_keys(s, 102);
        assert_eq!(s.stats.take_counts(), SafetyCounts::default());
    });
}

#[test]
fn calibration_does_not_save_on_a_repeat_after_a_hook_gap() {
    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    with_state(|s| reconcile_keyboard(s, NO_MODS, |scan| Some(scan == 0x1c), 99, Recovery));
    assert!(!key_input(0x1c, true, 100));
    assert!(!key_input(0x1c, false, 101));
    assert!(rx.is_empty());
    assert!(key_input(0x1c, true, 102));
    assert!(key_input(0x1c, false, 103));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Calibration {
            id: 7,
            key: super::dispatch::CalibrationKey::Save,
        })
    );
}

#[test]
fn calibration_does_not_take_over_a_held_game_arrow() {
    let (controls, rx) = short_long_keyboard();
    assert!(!key_input(0x148, true, 100));
    controls.calibration.store(7, Ordering::Release);
    with_state(|s| reconcile_keyboard(s, NO_MODS, |index| Some(index == 0x148), 101, Recovery));
    assert!(!key_input(0x148, true, 101));
    assert!(!key_input(0x148, false, 102));
    assert!(rx.try_recv().is_err());
    assert!(key_input(0x148, true, 103));
    assert!(matches!(
        rx.try_recv(),
        Ok(HookEvent::Calibration { id: 7, .. })
    ));
    assert!(key_input(0x148, false, 104));
}

#[test]
fn missed_calibration_release_during_reentry_does_not_own_the_next_press() {
    use super::dispatch::CalibrationKey;

    for (old_id, next_id) in [(7, 0), (7, 7), (0, 7)] {
        let (controls, rx) = short_long_keyboard();
        controls.watch_calibration(Some(old_id));
        assert_eq!(key_input(0x1c, true, 100), old_id != 0);
        if old_id != 0 {
            rx.try_recv().unwrap();
        }

        with_state(|_| assert!(!key_input(0x1c, false, 101)));
        controls.watch_calibration(Some(next_id));
        assert_eq!(key_input(0x1c, true, 102), next_id != 0);
        if next_id != 0 {
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Calibration {
                    id: next_id,
                    key: CalibrationKey::Save
                })
            );
        }
        assert_eq!(key_input(0x1c, false, 103), next_id != 0);
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn calibration_reconcile_preserves_held_save_and_clears_released_save() {
    use super::dispatch::CalibrationKey;

    let (controls, rx) = short_long_keyboard();
    controls.watch_calibration(Some(7));
    assert!(key_input(0x1c, true, 100));
    assert!(key_input(0x11c, true, 101));
    let save = HookEvent::Calibration {
        id: 7,
        key: CalibrationKey::Save,
    };
    assert_eq!(rx.try_recv(), Ok(save));
    assert_eq!(rx.try_recv(), Ok(save));

    with_state(|state| {
        reconcile_keyboard(state, NO_MODS, |index| Some(index == 0x1c), 102, Recovery);
        assert!(!state.dispatcher.is_fresh(0x1c));
        assert!(state.dispatcher.is_fresh(0x11c));
    });
    assert!(key_input(0x1c, true, 103));
    assert!(rx.try_recv().is_err());
    assert!(key_input(0x1c, false, 104));
    assert!(key_input(0x11c, true, 105));
    assert_eq!(rx.try_recv(), Ok(save));
}

#[test]
fn calibration_tracks_main_and_keypad_enter_until_each_release() {
    use super::dispatch::CalibrationKey;

    let (controls, rx) = short_long_keyboard();
    controls.calibration.store(7, Ordering::Release);
    assert!(key_input(0x1c, true, 100));
    assert!(key_input(0x11c, true, 101));
    for _ in 0..2 {
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Calibration {
                id: 7,
                key: CalibrationKey::Save
            })
        );
    }
    controls.calibration.store(0, Ordering::Release);
    assert!(key_input(0x11c, false, 102));
    assert!(key_input(0x1c, false, 103));
    assert!(rx.try_recv().is_err());
}

const LINKS_RECT: PhysicalRect = PhysicalRect {
    x: 100,
    y: 100,
    width: 200,
    height: 300,
};

const LINKS_ID: SurfaceId = SurfaceId {
    kind: SurfaceKind::GemLinks,
    opening: 2,
};
const NOTE_ID: SurfaceId = SurfaceId {
    kind: SurfaceKind::StickyNote,
    opening: 1,
};

fn scene(surfaces: impl IntoIterator<Item = Surface>) -> Arc<Scene> {
    Arc::new(Scene::new(surfaces.into_iter().collect()))
}
fn links(takes: bool) -> Surface {
    Surface {
        wheel: Wheel::Sets { takes },
        ..Surface::new(LINKS_ID, LINKS_RECT, 2, true)
    }
}
fn note(rect: PhysicalRect, index: usize) -> Surface {
    Surface {
        wheel: Wheel::Note { index },
        ..Surface::new(NOTE_ID, rect, 1, false)
    }
}
fn front(kind: SurfaceKind, rect: PhysicalRect) -> Surface {
    Surface::new(
        SurfaceId { kind, opening: 3 },
        rect,
        3,
        kind != SurfaceKind::Stash,
    )
}
fn acquire(rect: PhysicalRect, scrollable: bool) -> Surface {
    let mut popup = front(SurfaceKind::Acquire, rect);
    if scrollable {
        popup.wheel = Wheel::Takes;
    }
    popup
}

fn links_wheel_state(scrollable: bool) -> (Arc<Controls>, async_channel::Receiver<HookEvent>) {
    let (mut state, rx) = wheel_state();
    mock_foreground(&mut state, true);
    state.wheel = None;
    store_mode(&state.controls.mode, Mode::Default);
    assert!(state.controls.set_scene(scene([links(scrollable)])));
    state.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
    state.unhook_mouse = |_| Ok(());
    let controls = Arc::clone(&state.controls);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    (controls, rx)
}

fn wheel_at(delta: i16, x: i32, y: i32) -> bool {
    let mouse = MSLLHOOKSTRUCT {
        pt: windows::Win32::Foundation::POINT { x, y },
        mouseData: u32::from(delta as u16) << 16,
        ..Default::default()
    };
    handle_mouse(WPARAM(WM_MOUSEWHEEL as usize), &mouse)
}

fn links_wheel_event(up: bool) -> Result<HookEvent, async_channel::TryRecvError> {
    Ok(HookEvent::Mouse(MouseEvent::LinksWheel {
        id: LINKS_ID,
        up,
    }))
}

#[test]
fn scene_and_tree_wheels_leave_the_last_slot_for_pending_completions() {
    for mode in [Mode::Default, Mode::Tree] {
        let (controls, _) = links_wheel_state(false);
        if mode == Mode::Tree {
            store_mode(&controls.mode, mode);
            assert!(!key_input(0x2a, true, 100));
        }
        let (tx, rx) = async_channel::bounded(1);
        let filler = HookEvent::DismissItemMenu { id: 1 };
        let completion = HookEvent::ModeEnded(EndedMode::Wheel { epoch: 7 });
        tx.try_send(filler).unwrap();
        with_state(|s| {
            s.tx = tx;
            s.emit(completion);
        });
        assert_eq!(rx.try_recv(), Ok(filler));
        assert!(!wheel_at(120, 0, 0));
        assert_eq!(rx.try_recv(), Ok(completion));
        assert!(wheel_at(-120, 0, 0));
        match mode {
            Mode::Tree => assert!(matches!(
                rx.try_recv(),
                Ok(HookEvent::Mouse(MouseEvent::TreeWheel { up: false, .. }))
            )),
            Mode::Default => assert_eq!(rx.try_recv(), links_wheel_event(false)),
            Mode::Wheel => unreachable!(),
        }
        assert!(rx.is_empty());
        STATE.with(|slot| *slot.borrow_mut() = None);
    }
}

#[test]
fn plain_wheel_outside_gem_links_steps_sets_and_modified_wheel_passes() {
    let (controls, rx) = links_wheel_state(false);
    assert!(wheel_at(120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(true));
    assert!(wheel_at(-120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(false));

    for (time, scan) in (200..).zip([0x1D, 0x2A, 0x38]) {
        key_input(scan, true, time);
        while rx.try_recv().is_ok() {}
        assert!(!wheel_at(120, 0, 0));
        assert!(!wheel_at(-120, 150, 150));
        assert!(rx.try_recv().is_err());
        key_input(scan, false, time + 10);
        while rx.try_recv().is_ok() {}
    }

    // 클릭은 창고·소켓 조작이므로 감시를 끝내지 않는다.
    assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
    assert!(wheel_at(-120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(false));
    assert_eq!(load_mode(&controls.mode), Mode::Default);
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn plain_wheel_inside_unscrollable_gem_links_is_consumed_once() {
    let (_, rx) = links_wheel_state(false);
    assert!(wheel_at(120, 150, 150));
    assert_eq!(rx.try_recv(), links_wheel_event(true));
    assert!(rx.try_recv().is_err());
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn scrollable_gem_links_keeps_wheel_inside_the_window() {
    let (_, rx) = links_wheel_state(true);
    assert!(!wheel_at(-120, 150, 150));
    assert!(rx.try_recv().is_err());
    assert!(wheel_at(-120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(false));
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn plain_wheel_over_a_paged_note_turns_that_note_and_clearing_passes_wheel() {
    let (mut state, rx) = wheel_state();
    mock_foreground(&mut state, true);
    state.wheel = None;
    store_mode(&state.controls.mode, Mode::Default);
    let second = PhysicalRect {
        y: 400,
        ..LINKS_RECT
    };
    let pages = scene([note(LINKS_RECT, 0), note(second, 1)]);
    assert!(state.controls.set_scene(pages.clone()));
    assert!(!state.controls.set_scene(pages));
    state.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
    state.unhook_mouse = |_| Ok(());
    let controls = Arc::clone(&state.controls);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));

    assert!(wheel_at(120, 150, 150));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::NotepadWheel {
            id: NOTE_ID,
            index: 0,
            up: true
        }))
    );
    assert!(wheel_at(-120, 150, 450));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::NotepadWheel {
            id: NOTE_ID,
            index: 1,
            up: false
        }))
    );
    // 메모 밖의 휠과 Ctrl+휠은 게임 조작이다.
    assert!(!wheel_at(120, 0, 0));
    key_input(0x1D, true, 200);
    while rx.try_recv().is_ok() {}
    assert!(!wheel_at(120, 150, 150));
    key_input(0x1D, false, 210);
    while rx.try_recv().is_ok() {}
    assert!(rx.try_recv().is_err());

    assert!(controls.set_scene(scene([])));
    with_state(|s| {
        sync_mode_at(s, tick_ms(), || panic!("notepad wheel is off"));
        assert!(s.mouse_hook.is_none());
    });
    assert!(!wheel_at(120, 150, 150));
    assert!(rx.try_recv().is_err());
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn gem_links_window_over_a_paged_note_keeps_its_wheel() {
    for scrollable in [false, true] {
        let (controls, rx) = links_wheel_state(scrollable);
        let behind = PhysicalRect {
            x: 50,
            y: 150,
            width: 400,
            height: 100,
        };
        assert!(!controls.set_scene(scene([note(behind, 0), links(scrollable)])));
        // 겹친 곳은 앞의 젬 링크 창 몫이다.
        assert_eq!(wheel_at(120, 150, 200), !scrollable);
        if scrollable {
            assert!(rx.try_recv().is_err());
        } else {
            assert_eq!(rx.try_recv(), links_wheel_event(true));
        }
        // 젬 링크 창 밖의 메모 부분은 메모 페이지를 넘긴다.
        assert!(wheel_at(-120, 60, 200));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Mouse(MouseEvent::NotepadWheel {
                id: NOTE_ID,
                index: 0,
                up: false
            }))
        );
        STATE.with(|slot| *slot.borrow_mut() = None);
    }
}

#[test]
fn single_set_gem_links_window_over_a_paged_note_keeps_its_wheel() {
    // 세트가 하나라 세트 넘김 휠은 없지만, 창 영역은 앞에 있다.
    check_cover(SurfaceKind::GemLinks);
}

#[test]
fn essence_table_over_a_paged_note_keeps_its_wheel() {
    check_cover(SurfaceKind::Essence);
}

#[test]
fn front_window_over_a_paged_note_keeps_its_wheel() {
    check_cover(SurfaceKind::ItemMenu);
}

#[test]
fn search_and_acquire_over_a_paged_note_keep_their_wheel_with_gem_links_open() {
    let (controls, rx) = links_wheel_state(false);
    let rect = PhysicalRect {
        x: 320,
        ..LINKS_RECT
    };
    let publish =
        |window| assert!(!controls.set_scene(scene([note(PAGED_NOTE, 0), links(false), window])));
    // 목록과 메모가 겹치고 젬 링크 창에서는 벗어난 곳이다.
    let scroll = || (wheel_at(-120, 350, 200), rx.try_recv().ok());

    publish(acquire(rect, true));
    let acquire_result = scroll();
    controls.item_menu.activate(41, rect);
    publish(front(SurfaceKind::Search, rect));
    let search = scroll();

    assert!(wheel_at(120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(true));
    controls.item_menu.clear();
    publish(acquire(rect, false));
    let fixed_acquire = scroll();

    STATE.with(|slot| *slot.borrow_mut() = None);
    assert_eq!(
        [acquire_result, search],
        [(false, None); 2],
        "획득함과 검색 목록 위 휠은 각 목록에 전달되고 메모 페이지와 젬 링크 세트는 그대로여야 한다"
    );
    assert_eq!(fixed_acquire, (true, links_wheel_event(false).ok()));
}

const PAGED_NOTE: PhysicalRect = PhysicalRect {
    x: 50,
    y: 150,
    width: 400,
    height: 100,
};

fn check_cover(kind: SurfaceKind) {
    let (mut state, rx) = wheel_state();
    mock_foreground(&mut state, true);
    state.wheel = None;
    store_mode(&state.controls.mode, Mode::Default);
    assert!(state.controls.set_scene(scene([note(PAGED_NOTE, 0)])));
    assert!(
        !state
            .controls
            .set_scene(scene([note(PAGED_NOTE, 0), front(kind, LINKS_RECT)]))
    );
    state.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
    state.unhook_mouse = |_| Ok(());
    let controls = Arc::clone(&state.controls);
    STATE.with(|slot| *slot.borrow_mut() = Some(state));

    assert!(!wheel_at(120, 150, 200));
    assert!(rx.try_recv().is_err());
    assert!(wheel_at(-120, 60, 200));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::NotepadWheel {
            id: NOTE_ID,
            index: 0,
            up: false
        }))
    );
    // 창이 닫히면 겹쳤던 곳도 다시 메모 몫이다.
    assert!(!controls.set_scene(scene([note(PAGED_NOTE, 0)])));
    assert!(wheel_at(120, 150, 200));
    assert_eq!(
        rx.try_recv(),
        Ok(HookEvent::Mouse(MouseEvent::NotepadWheel {
            id: NOTE_ID,
            index: 0,
            up: true
        }))
    );
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn overlay_drag_pairs_the_outside_release_with_its_press_before_a_reclick() {
    use super::PrimaryPress;
    use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;

    let (controls, rx) = short_long_keyboard();
    for kind in [
        SurfaceKind::Guide,
        SurfaceKind::StickyNote,
        SurfaceKind::Alarm,
        SurfaceKind::Acquire,
    ] {
        let mut surface = panel(kind, 1);
        assert!(controls.set_scene(scene([surface])));
        surface.interactive = false;
        assert!(controls.set_scene(scene([surface])));
    }
    assert!(controls.set_scene(scene([panel(SurfaceKind::CheatSheet, 2)])));
    let stats = STATE.with(|s| Arc::clone(&s.borrow().as_ref().unwrap().stats));
    assert!(!stats.mouse_hook_installed());
    with_state(|s| {
        s.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
        s.unhook_mouse = |_| Ok(());
        publish_mouse_state(s);
    });
    assert!(stats.mouse_hook_installed());
    let (down, up) = if crate::mouse_pos::is_primary(false) {
        (WM_LBUTTONDOWN, WM_LBUTTONUP)
    } else {
        (WM_RBUTTONDOWN, WM_RBUTTONUP)
    };
    let first = PrimaryPress {
        time: 0,
        point: PhysicalPoint { x: 100, y: 100 },
    };
    let outside = PhysicalPoint { x: -200, y: -300 };
    let next = PrimaryPress {
        time: 0,
        point: PhysicalPoint { x: 500, y: 400 },
    };
    assert!(!mouse_input(down, first.point.x, first.point.y));
    assert_eq!(stats.primary_buttons().held, Some(first));
    assert!(!mouse_input(up, outside.x, outside.y));
    assert!(!mouse_input(down, next.point.x, next.point.y));
    let buttons = stats.primary_buttons();
    assert_eq!(buttons.held, Some(next));
    assert_eq!(buttons.released(first), Some(outside));
    assert!(!mouse_input(up, next.point.x, next.point.y));
    let buttons = stats.primary_buttons();
    assert_eq!(buttons.released(first), Some(outside));
    assert_eq!(buttons.released(next), Some(next.point));
    assert!(rx.try_recv().is_err());
    assert!(!mouse_input(down, 550, 450));
    let held = stats.primary_buttons().held.unwrap();
    with_state(|s| s.foreground_pid = || Some(2));
    assert!(!mouse_input(up, 700, 600));
    assert!(!stats.mouse_hook_installed());
    let buttons = stats.primary_buttons();
    assert_eq!(buttons.held, None);
    assert_eq!(buttons.released(held), None);
    assert_eq!(buttons.released(first), Some(outside));
    assert_eq!(buttons.released(next), Some(next.point));
    assert!(controls.set_scene(scene([])));
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn overlay_drag_cancels_and_ignores_background_presses_while_menu_keeps_hook() {
    let (controls, _rx) = links_wheel_state(false);
    controls.item_menu.prepare(1);
    with_state(|s| publish_mouse_state(s));
    let stats = STATE.with(|s| Arc::clone(&s.borrow().as_ref().unwrap().stats));
    let down = if crate::mouse_pos::is_primary(false) {
        WM_LBUTTONDOWN
    } else {
        WM_RBUTTONDOWN
    };
    assert!(!mouse_input(down, 100, 100));
    assert!(stats.primary_buttons().held.is_some());
    with_state(|s| s.foreground_pid = || Some(2));
    assert!(!mouse_input(WM_MBUTTONDOWN, 200, 200));
    assert!(stats.mouse_hook_installed());
    assert_eq!(stats.primary_buttons().held, None);
    assert!(!mouse_input(down, 300, 300));
    assert_eq!(stats.primary_buttons().held, None);
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn clearing_gem_links_wheel_removes_mouse_hook_and_passes_wheel() {
    let (controls, rx) = links_wheel_state(false);
    with_state(|s| {
        sync_mode_at(s, tick_ms(), || panic!("hook is already installed"));
        assert!(s.mouse_hook.is_some());
    });
    assert!(controls.set_scene(scene([])));
    assert!(!controls.set_scene(scene([])));
    with_state(|s| {
        sync_mode_at(s, tick_ms(), || panic!("links wheel is off"));
        assert!(s.mouse_hook.is_none());
    });
    assert!(!wheel_at(120, 0, 0));
    assert!(rx.try_recv().is_err());
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn mouse_watchdog_keeps_and_restores_gem_links_wheel_hook() {
    let (mut state, _) = wheel_state();
    mock_foreground(&mut state, true);
    state.wheel = None;
    store_mode(&state.controls.mode, Mode::Default);
    state.unhook_mouse = |_| Ok(());
    state.last_mouse_callback_ms = 0;
    let first = HHOOK(std::ptr::without_provenance_mut(2));
    mouse_watchdog(&mut state, 1, || panic!("links wheel is off"), |_| false);
    assert!(state.mouse_hook.is_none());

    assert!(state.controls.set_scene(scene([links(false)])));
    mouse_watchdog(&mut state, 2, || Ok(first), |_| false);
    assert_eq!(state.mouse_hook, Some(first));
    assert_eq!(state.last_mouse_callback_ms, 2);

    mouse_watchdog(&mut state, 3, || panic!("hook is live"), |_| false);
    assert_eq!(state.mouse_hook, Some(first));

    let second = HHOOK(std::ptr::without_provenance_mut(3));
    mouse_watchdog(&mut state, 10_000, || Ok(second), |_| false);
    assert_eq!(state.mouse_hook, Some(second));

    set_foreground(&mut state, false);
    assert!(state.mouse_hook.is_none());

    mock_foreground(&mut state, true);
    assert!(state.controls.set_scene(scene([])));
    mouse_watchdog(
        &mut state,
        10_001,
        || panic!("links wheel is off"),
        |_| false,
    );
    assert!(state.mouse_hook.is_none());
}

#[test]
fn popup_contention_uses_cached_geometry_for_wheel_and_click() {
    let (mut state, _rx) = wheel_state();
    let controls = state.controls;
    let inside = PhysicalPoint { x: 150, y: 150 };
    let outside = PhysicalPoint { x: 0, y: 0 };
    for scrollable in [false, true] {
        controls.set_scene(scene([acquire(LINKS_RECT, scrollable)]));
        assert!(
            controls
                .read_scene(&mut state.scene)
                .acquire_passes(inside, true)
        );
        let mut writing = controls.scene.write().unwrap();
        *writing = scene([]);
        for click in [false, true] {
            assert_eq!(
                controls
                    .read_scene(&mut state.scene)
                    .acquire_passes(inside, click),
                scrollable || click
            );
            assert!(
                !controls
                    .read_scene(&mut state.scene)
                    .acquire_passes(outside, click)
            );
        }
        drop(writing);
        assert!(
            !controls
                .read_scene(&mut state.scene)
                .acquire_passes(inside, true)
        );
    }
}

#[test]
fn links_wheel_lock_contention_uses_the_last_scene() {
    let (controls, rx) = links_wheel_state(false);
    assert!(wheel_at(120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(true));
    {
        let mut writing = controls.scene.write().unwrap();
        *writing = scene([links(true)]);
        for at in [0, 150] {
            assert!(wheel_at(-120, at, at));
            assert_eq!(rx.try_recv(), links_wheel_event(false));
        }
    }
    assert!(!wheel_at(120, 150, 150));
    assert!(rx.try_recv().is_err());
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn republishing_an_empty_scene_reclaims_the_closed_overlay_after_the_last_read() {
    let (mut state, _) = wheel_state();
    let controls = Arc::clone(&state.controls);
    let visible = scene([links(false)]);
    let retired = Arc::downgrade(&visible);
    controls.set_scene(visible);
    controls.read_scene(&mut state.scene);
    assert!(controls.set_scene(scene([])));
    controls.read_scene(&mut state.scene);
    assert!(
        retired.upgrade().is_some(),
        "콜백에서 마지막 참조를 해제했다"
    );
    assert!(!controls.set_scene(scene([])));
    assert!(
        retired.upgrade().is_none(),
        "닫힌 화면을 다시 게시한 뒤에도 보유했다"
    );
}

#[test]
fn republished_scene_references_cannot_keep_each_other_alive() {
    let (state, _) = wheel_state();
    let visible = scene([links(false)]);
    let retired = Arc::downgrade(&visible);
    for _ in 0..3 {
        state.controls.set_scene(Arc::clone(&visible));
        state.controls.set_scene(scene([]));
    }
    drop(visible);
    state.controls.set_scene(scene([note(PAGED_NOTE, 0)]));
    assert!(retired.upgrade().is_none());
}

#[test]
fn concurrent_scene_publishers_leave_the_mouse_flag_in_sync() {
    let (state, _) = wheel_state();
    let controls = &state.controls;
    let barrier = std::sync::Barrier::new(3);
    let mut mismatches = 0;
    const ROUNDS: usize = 512;
    std::thread::scope(|scope| {
        for visible in [false, true] {
            let barrier = &barrier;
            scope.spawn(move || {
                for _ in 0..ROUNDS {
                    let next = if visible {
                        scene([links(false)])
                    } else {
                        scene([])
                    };
                    barrier.wait();
                    controls.set_scene(next);
                    barrier.wait();
                }
            });
        }
        for _ in 0..ROUNDS {
            barrier.wait();
            barrier.wait();
            let active = controls.scene_active.load(Ordering::Acquire);
            mismatches += usize::from(active != controls.key_scene().unwrap().needs_mouse());
        }
    });
    assert_eq!(mismatches, 0);
}

#[test]
fn a_scene_the_callback_drops_is_still_owned_by_the_publisher() {
    let (mut state, _) = wheel_state();
    let controls = Arc::clone(&state.controls);
    let first = scene([links(false)]);
    let weak = Arc::downgrade(&first);
    controls.set_scene(first);
    controls.read_scene(&mut state.scene);
    // 휠이 오지 않는 동안 여러 번 바뀌어도 콜백이 쥔 화면은 남는다.
    controls.set_scene(scene([links(true)]));
    controls.set_scene(scene([note(PAGED_NOTE, 0)]));
    controls.read_scene(&mut state.scene);
    assert!(
        weak.upgrade().is_some(),
        "콜백이 마지막 소유자면 훅 콜백 안에서 메모리를 해제한다"
    );
    controls.set_scene(scene([]));
    assert!(weak.upgrade().is_none(), "다음 게시가 옛 화면을 해제한다");
}

#[test]
fn links_wheel_callback_with_an_old_active_read_passes_after_close() {
    let (controls, _) = links_wheel_state(false);
    let mut cache = scene([links(false)]);
    assert!(controls.scene_active.load(Ordering::Acquire));
    assert!(controls.set_scene(scene([])));
    assert_eq!(
        controls
            .read_scene(&mut cache)
            .wheel(PhysicalPoint { x: 0, y: 0 }),
        WheelTo::Pass
    );
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn links_wheel_first_install_failure_is_retried_by_the_mouse_watchdog() {
    let (mut state, rx) = wheel_state();
    mock_foreground(&mut state, true);
    state.wheel = None;
    store_mode(&state.controls.mode, Mode::Default);
    state.unhook_mouse = |_| Ok(());
    assert!(state.controls.set_scene(scene([links(false)])));
    sync_mode_at(&mut state, 1, || Err(mouse_install_error()));
    assert!(state.mouse_hook.is_none());

    let hook = HHOOK(std::ptr::without_provenance_mut(4));
    mouse_watchdog(&mut state, 2, || Ok(hook), |_| false);
    assert_eq!(state.mouse_hook, Some(hook));

    STATE.with(|slot| *slot.borrow_mut() = Some(state));
    assert!(wheel_at(-120, 0, 0));
    assert_eq!(rx.try_recv(), links_wheel_event(false));
    STATE.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn a_hold_key_with_nothing_to_show_goes_straight_to_the_game() {
    let (_, rx) = short_long_keyboard();
    let empty = |on| {
        with_state(|s| {
            s.dispatcher
                .empty_holds
                .guide_hint
                .store(on, Ordering::Relaxed)
        })
    };
    empty(true);
    assert!(!key_input(0x0f, true, 100));
    // 누른 뒤에 띄울 것이 생겨도 이 누름은 뗄 때까지 게임의 것이다.
    empty(false);
    assert!(!key_input(0x0f, true, 150));
    with_state(|s| emit_deadlines(s, 400));
    assert!(!key_input(0x0f, false, 401));
    with_state(|s| assert!(s.pending_key_taps.is_empty()));
    assert!(rx.is_empty());

    assert!(key_input(0x0f, true, 500));
    // 누르는 동안 비어도 막은 누름은 끝까지 앱이 맡는다.
    empty(true);
    with_state(|s| emit_deadlines(s, 700));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    assert!(key_input(0x0f, false, 701));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
}

#[test]
fn layout_key_passes_in_town_and_returns_while_tab_stays_held() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    let layout = exile_core::settings::Hotkey::parse("F6").unwrap();
    let scan = crate::keys::resolve(&layout).unwrap().index();
    settings.hotkeys.zone_layout = Some(layout);
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 1));
    assert!(key_input(0x0f, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    let empty = |on| {
        with_state(|s| {
            s.dispatcher
                .empty_holds
                .zone_layout
                .store(on, Ordering::Relaxed)
        })
    };
    empty(true);
    assert!(!key_input(scan, true, 310));
    assert!(!key_input(scan, false, 311));
    empty(false);
    assert!(key_input(scan, true, 320));
    with_state(|s| emit_deadlines(s, 520));
    expect_action(&rx, ActionKey::ZoneLayout, ActionPhase::Long);
    assert!(key_input(scan, false, 521));
    expect_action(&rx, ActionKey::ZoneLayout, ActionPhase::Release);
    assert!(key_input(0x0f, false, 522));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
}

#[test]
fn live_picture_timing_changes_only_the_next_hold() {
    let (_, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    with_state(|s| {
        s.dispatcher.guide_hint_hold_ms.store(25, Ordering::Relaxed);
        emit_deadlines(s, 125);
    });
    assert!(rx.is_empty());
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    assert!(key_input(0x0f, false, 301));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(key_input(0x0f, true, 400));
    with_state(|s| emit_deadlines(s, 425));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    assert!(key_input(0x0f, false, 426));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
}

#[test]
fn replacing_bindings_disarms_the_cancelled_deadline() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    publish_bindings(&controls, &Settings::default(), 50);
    with_state(|s| {
        // SAFETY: 현재 시험 스레드의 메시지 타이머이며 콜백과 창을 넘기지 않는다.
        s.deadline_timer = unsafe { SetTimer(None, 0, 60_000, None) };
        assert_ne!(s.deadline_timer, 0);
        take_bindings(s, 110);
        let remaining = s.deadline_timer;
        rearm_deadline(s);
        assert_eq!(remaining, 0);
    });
    assert!(rx.is_empty());
}

#[test]
fn replacing_bindings_closes_an_open_picture_hold() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);

    publish_bindings(&controls, &Settings::default(), 50);
    with_state(|s| take_bindings(s, 310));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(controls.bindings.lock().unwrap().is_none());
}

fn publish_bindings(controls: &Controls, settings: &Settings, guide_hint_hold_ms: u32) {
    *controls.bindings.lock().unwrap() = Some(Box::new(NewBindings {
        tables: build_tables(settings, crate::keys::resolve).unwrap(),
        long_press_ms: 1000,
        omni_long_press_ms: 200,
        guide_hint_hold_ms,
        wheel_throttle_ms: 300,
    }));
}

#[test]
fn old_picture_release_cannot_finish_the_new_binding() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    let mut settings = Settings::default();
    let new_key = exile_core::settings::Hotkey::parse("G").unwrap();
    let scan = crate::keys::resolve(&new_key).unwrap().index();
    settings.hotkeys.guide_hint = Some(new_key);
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 110));

    assert!(key_input(scan, true, 120));
    assert!(key_input(0x0f, false, 121));
    with_state(|s| {
        assert!(s.pending_key_taps.is_empty());
        emit_deadlines(s, 320);
    });
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    assert!(key_input(scan, false, 321));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(rx.is_empty());
}

#[test]
fn changing_bindings_ends_omni_once_before_the_new_key_can_run() {
    for phase in [ActionPhase::Pending, ActionPhase::Long, ActionPhase::Press] {
        let (controls, rx) = short_long_keyboard();
        if phase == ActionPhase::Press {
            controls
                .omni_profile
                .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
        }
        assert!(key_input(0x3a, true, 100));
        if phase == ActionPhase::Long {
            expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
            with_state(|s| emit_deadlines(s, 300));
        }
        expect_action(&rx, ActionKey::Omni, phase);
        let mut settings = Settings::default();
        settings.hotkeys.omni = exile_core::settings::Hotkey::parse("G").unwrap();
        let scan = crate::keys::resolve(&settings.hotkeys.omni)
            .unwrap()
            .index();
        publish_bindings(&controls, &settings, 200);
        with_state(|s| take_bindings(s, 301));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
        assert!(key_input(scan, true, 310));
        assert!(key_input(0x3a, false, 311));
        if phase == ActionPhase::Press {
            expect_action(&rx, ActionKey::Omni, ActionPhase::Press);
        } else {
            expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
            with_state(|s| emit_deadlines(s, 510));
            expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
        }
        assert!(key_input(scan, false, 511));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
        assert!(rx.is_empty());
    }
}

#[test]
fn unchanged_bindings_keep_a_key_that_is_being_held() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    publish_bindings(&controls, &Settings::default(), 200);
    with_state(|s| take_bindings(s, 150));
    assert!(rx.is_empty());
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    assert!(key_input(0x0f, false, 310));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
}

#[test]
fn removing_a_held_picture_key_still_swallows_its_release() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 100));
    with_state(|s| emit_deadlines(s, 300));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);

    let mut settings = Settings::default();
    settings.hotkeys.guide_hint = None;
    settings.hotkeys.zone_layout = None;
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 310));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(key_input(0x0f, false, 320));
    assert!(rx.is_empty());
}

#[test]
fn seeded_ctrl_released_by_remapper_does_not_trigger_quick_note() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    settings.hotkeys.quick_note = Some(exile_core::settings::Hotkey::parse("Ctrl+N").unwrap());
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 90));
    for reentrant in [false, true] {
        if reentrant {
            with_state(|s| {
                reconcile_keyboard(
                    s,
                    reported([1, 0, 0, 0]),
                    |i| Some(i == 0x1d),
                    100,
                    Recovery,
                );
                assert!(!injected_key(0x1d, false));
            });
        } else {
            with_state(|s| {
                s.dispatcher.sync_modifiers(reported([1, 0, 0, 0]));
                s.dispatcher.seed_held_keys(|scan| scan == 0x1d);
            });
            assert!(!injected_key(0x1d, false));
        }
        assert!(!key_input(0x31, true, 110));
        assert!(!key_input(0x31, false, 111));
        with_state(|s| assert_eq!(s.dispatcher.modifier_bits(), 0));
        assert!(rx.is_empty());
    }
}

#[test]
fn held_enter_does_not_steal_the_other_enter_from_quick_note() {
    for (held, other) in [(0x1c, 0x11c), (0x11c, 0x1c)] {
        for observed in [false, true] {
            let (controls, rx) = short_long_keyboard();
            if observed {
                assert!(!key_input(held, true, 100));
            }
            with_state(|s| {
                let is_down = |scan| Some(scan == held || scan == other);
                reconcile_keyboard(s, NO_MODS, is_down, 101, Recovery);
            });
            assert!(!key_input(held, false, 102));
            controls.set_scene(scene([text_panel(SurfaceKind::QuickNote, 60, ITEM_RECT)]));
            assert!(key_input(other, true, 103));
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Text {
                    target: TextTarget::QuickNote(60),
                    key: TextKey::Enter,
                })
            );
            assert!(key_input(other, false, 104));
            assert!(rx.is_empty());
        }
    }
}

#[test]
fn held_universal_search_fires_once_across_focus_changes() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    let key = exile_core::settings::Hotkey::parse("F8").unwrap();
    let scan = crate::keys::resolve(&key).unwrap().index();
    settings.hotkeys.universal = Some(key);
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 90));

    assert!(key_input(scan, true, 100));
    expect_action(&rx, ActionKey::Universal, ActionPhase::Press);
    with_state(|s| {
        s.watched_foreground_pid = Some(2);
        set_foreground(s, false);
        reconcile_keyboard(s, NO_MODS, |_| Some(false), 110, Foreground);
        set_foreground_with(s, true, |s, sync| {
            reconcile_keyboard(s, NO_MODS, |_| Some(false), 120, sync);
        });
    });
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
    assert!(key_input(scan, true, 130));
    assert!(rx.is_empty());
    assert!(key_input(scan, false, 140));
    expect_action(&rx, ActionKey::Universal, ActionPhase::Release);
    assert!(key_input(scan, true, 150));
    expect_action(&rx, ActionKey::Universal, ActionPhase::Press);

    // 창을 바꿨다 돌아온 뒤 두 알림이 모두 현재 게임 PID를 읽는다.
    with_state(|s| {
        watch_foreground(s, false);
        watch_foreground(s, false);
    });
    assert!(key_input(scan, true, 155));
    assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Empty));

    // 실제 훅 중단으로 뗌을 놓친 경우에는 같은 표본으로 다음 누름을 복구한다.
    with_state(|s| reconcile_keyboard(s, NO_MODS, |_| Some(false), 160, Recovery));
    assert!(key_input(scan, true, 170));
    expect_action(&rx, ActionKey::Universal, ActionPhase::Press);
    assert!(rx.is_empty());

    // SAFETY: 현재 테스트 스레드에서 창 핸들이 없는 데스크톱 전환을 전달한다.
    unsafe {
        foreground_proc(
            HWINEVENTHOOK::default(),
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_DESKTOPSWITCH,
            Default::default(),
            0,
            0,
            0,
            0,
        );
    }
    assert!(key_input(scan, true, 180));
    expect_action(&rx, ActionKey::Universal, ActionPhase::Press);
    assert!(rx.is_empty());
}

#[test]
fn tree_keys_win_over_a_panel_that_wants_the_same_letters() {
    let (controls, rx) = tree_keyboard();
    controls.set_scene(scene([Surface {
        digits: Some(Digits {
            keys: [DigitRow::Q, DigitRow::E].into_iter().collect(),
            target: Purchase(73),
            needs_cursor: false,
        }),
        ..panel(SurfaceKind::Acquire, 73)
    }]));
    for (scan, action) in [(0x10, ActionKey::TreePrev), (0x12, ActionKey::TreeNext)] {
        assert!(key_input(scan, true, 100));
        expect_action(&rx, action, ActionPhase::Press);
        assert!(key_input(scan, false, 101));
        expect_action(&rx, action, ActionPhase::Release);
    }
    assert!(rx.is_empty());
}

#[test]
fn held_tree_digit_stays_blocked_across_focus_changes() {
    // 입력 콜백이 먼저 복귀를 감지하면 마지막 창 알림은 아직 게임 밖 PID다.
    for previous in [1, 2] {
        let (controls, rx) = tree_keyboard();
        assert!(key_input(2, true, 100));
        expect_action(&rx, ActionKey::TreeAscendancy(1), ActionPhase::Press);
        with_state(|s| {
            s.watched_foreground_pid = Some(previous);
            s.foreground_pid = || Some(2);
            watch_foreground(s, false);
            s.foreground_pid = || Some(1);
            set_foreground_with(s, true, |s, sync| {
                reconcile_keyboard(s, NO_MODS, |_| Some(false), 102, sync);
            });
        });
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(EndedMode::Tree)));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
        assert!(key_input(2, true, 103));
        assert!(rx.is_empty());
        assert!(key_input(2, false, 104));
        expect_action(&rx, ActionKey::TreeAscendancy(1), ActionPhase::Release);
        assert!(!key_input(2, true, 105));
        assert!(!key_input(2, false, 106));
        assert!(rx.is_empty());
    }
}

#[test]
fn releasing_the_layout_owner_returns_flask_digits_even_with_another_picture_held() {
    let (controls, rx) = short_long_keyboard();
    let mut settings = Settings::default();
    let zone = exile_core::settings::Hotkey::parse("F8").unwrap();
    let scan = crate::keys::resolve(&zone).unwrap().index();
    settings.hotkeys.zone_layout = Some(zone);
    publish_bindings(&controls, &settings, 200);
    with_state(|s| take_bindings(s, 0));
    assert!(key_input(0x0f, true, 1));
    assert!(key_input(scan, true, 2));
    with_state(|s| emit_deadlines(s, 202));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    expect_action(&rx, ActionKey::ZoneLayout, ActionPhase::Long);
    let target = DigitTarget::Layout(74, ActionKey::ZoneLayout);
    controls.set_scene(scene([Surface {
        digits: Some(Digits {
            keys: DigitRow::first(1),
            target,
            needs_cursor: false,
        }),
        ..panel(SurfaceKind::Layout, 74)
    }]));
    assert!(key_input(2, true, 203));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Digit { row: 1, target }));
    assert!(key_input(2, false, 204));
    assert!(key_input(scan, false, 205));
    expect_action(&rx, ActionKey::ZoneLayout, ActionPhase::Release);
    assert!(!key_input(2, true, 206));
    assert!(!key_input(2, false, 207));
    assert!(rx.is_empty());
}

#[test]
fn layout_letters_are_taken_only_while_it_is_held_and_wants_them() {
    let (controls, rx) = short_long_keyboard();
    assert!(!key_input(0x10, true, 1));
    assert!(!key_input(0x10, false, 2));
    assert!(key_input(0x0f, true, 3));
    with_state(|s| emit_deadlines(s, 203));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    let target = DigitTarget::Layout(73, ActionKey::GuideHint);
    let show = |keys: &[u8]| {
        controls.set_scene(scene([Surface {
            digits: Some(Digits {
                keys: keys.iter().copied().collect(),
                target,
                needs_cursor: false,
            }),
            ..panel(SurfaceKind::Layout, 73)
        }]));
    };
    // 배치도가 쓰지 않는 플라스크 키와 스킬 키는 게임으로 간다.
    show(&[1]);
    for scan in [0x05, 0x06, 0x10, 0x12, 0x13] {
        assert!(!key_input(scan, true, 204));
        assert!(!key_input(scan, false, 205));
    }
    show(&[1, DigitRow::Q, DigitRow::E, DigitRow::R]);
    for (scan, row) in [
        (0x10, DigitRow::Q),
        (0x12, DigitRow::E),
        (0x13, DigitRow::R),
    ] {
        assert!(key_input(scan, true, 206));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Digit { row, target }));
        assert!(key_input(scan, false, 207));
    }
    for scan in [0x05, 0x06, 0x11] {
        assert!(!key_input(scan, true, 208));
        assert!(!key_input(scan, false, 209));
    }
    assert!(key_input(0x0f, false, 210));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(!key_input(0x10, true, 211));
    assert!(!key_input(0x10, false, 212));
    assert!(rx.is_empty());
}

#[test]
fn flask_key_passes_as_soon_as_the_last_picture_key_is_released() {
    let (controls, rx) = short_long_keyboard();
    assert!(key_input(0x0f, true, 1));
    with_state(|s| emit_deadlines(s, 201));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Long);
    let target = DigitTarget::Layout(73, ActionKey::GuideHint);
    controls.set_scene(scene([Surface {
        digits: Some(Digits {
            keys: DigitRow::first(2),
            target,
            needs_cursor: false,
        }),
        ..panel(SurfaceKind::Layout, 73)
    }]));
    assert!(key_input(3, true, 202));
    assert_eq!(rx.try_recv(), Ok(HookEvent::Digit { row: 2, target }));
    assert!(key_input(0x0f, false, 203));
    expect_action(&rx, ActionKey::GuideHint, ActionPhase::Release);
    assert!(key_input(3, true, 204));
    assert!(key_input(3, false, 205));
    assert!(!key_input(2, true, 206));
    assert!(!key_input(2, false, 207));
    assert!(rx.is_empty());
}
