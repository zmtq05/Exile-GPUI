#![cfg(windows)]

use std::sync::atomic::Ordering;

use exile_core::input::{Action, ActionKey, ActionPhase, Mode, build_tables};
use exile_core::settings::{Hotkey, Settings};
use exile_platform::hook::{Dispatcher, HookEvent, HookStats, KeyEvent, emit};
use exile_platform::keys;

// F4(0x3E) -> GuideNext, Ctrl+F5(0x3F, CTRL) -> GuidePrev.
fn dispatcher() -> Dispatcher {
    let mut s = Settings::default();
    s.hotkeys.guide_prev = Hotkey::parse("Ctrl+F5").unwrap();
    s.hotkeys.guide_next = Hotkey::parse("F4").unwrap();
    let tables = build_tables(&s, keys::resolve).unwrap();
    Dispatcher::new(tables, 1000, 200)
}

fn ev(index: u16, pressed: bool, time: u32) -> KeyEvent {
    KeyEvent {
        index,
        pressed,
        time,
        injected: false,
        ours: false,
    }
}

#[test]
fn f4_short_consumes_both_edges() {
    let mut d = dispatcher();
    let a = d.on_key(ev(0x3E, true, 0), true, Mode::Default).unwrap();
    assert!(a.consume);
    assert_eq!(a.action, None);
    let b = d.on_key(ev(0x3E, false, 80), true, Mode::Default).unwrap();
    assert!(b.consume);
    assert_eq!(b.action.unwrap().phase, ActionPhase::Short);
}

#[test]
fn blocked_release_after_focus_loss() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default);
    let up = d.on_key(ev(0x3E, false, 90), false, Mode::Default).unwrap();
    assert!(up.consume);
    assert_eq!(up.action.unwrap().phase, ActionPhase::Short);
}

#[test]
fn ctrl_released_first_still_short() {
    let mut d = dispatcher();
    d.on_key(ev(0x1D, true, 0), true, Mode::Default);
    assert!(
        d.on_key(ev(0x3F, true, 10), true, Mode::Default)
            .unwrap()
            .consume
    );
    assert!(
        !d.on_key(ev(0x1D, false, 20), true, Mode::Default)
            .unwrap()
            .consume
    );
    let up = d.on_key(ev(0x3F, false, 60), true, Mode::Default).unwrap();
    assert!(up.consume);
    assert_eq!(
        up.action.unwrap(),
        Action {
            key: ActionKey::GuidePrev,
            phase: ActionPhase::Short
        }
    );
}

#[test]
fn extra_modifier_passes() {
    let mut d = dispatcher();
    d.on_key(ev(0x2A, true, 0), true, Mode::Default);
    let v = d.on_key(ev(0x3E, true, 10), true, Mode::Default).unwrap();
    assert!(!v.consume);
    assert_eq!(v.action, None);
}

#[test]
fn not_foreground_passes() {
    let mut d = dispatcher();
    assert!(
        !d.on_key(ev(0x3E, true, 0), false, Mode::Default)
            .unwrap()
            .consume
    );
}

#[test]
fn own_injection_ignored_other_injection_judged() {
    let mut d = dispatcher();
    assert!(
        d.on_key(
            KeyEvent {
                injected: true,
                ours: true,
                ..ev(0x3E, true, 0)
            },
            true,
            Mode::Default
        )
        .is_none()
    );
    assert!(
        d.on_key(
            KeyEvent {
                injected: true,
                ours: false,
                ..ev(0x3E, true, 0)
            },
            true,
            Mode::Default
        )
        .unwrap()
        .consume
    );
}

#[test]
fn reset_keeps_block_but_drops_judgement() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default);
    d.reset();
    let up = d.on_key(ev(0x3E, false, 50), true, Mode::Default).unwrap();
    assert!(up.consume);
    assert_eq!(up.action, None);
}

#[test]
fn deadline_emits_long() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default);
    assert_eq!(d.next_deadline(0), Some(1000));
    let mut got = vec![];
    d.on_deadline(1000, |a| got.push(a));
    assert_eq!(
        got,
        vec![Action {
            key: ActionKey::GuideNext,
            phase: ActionPhase::Long
        }]
    );
}

#[test]
fn emit_counts_overflow() {
    let (tx, _rx) = async_channel::bounded(1);
    let s = HookStats::default();
    emit(&tx, HookEvent::Foreground(true), &s);
    emit(&tx, HookEvent::Foreground(false), &s);
    assert_eq!(s.overflow.load(Ordering::Relaxed), 1);
}

#[test]
fn modes_use_their_own_table_and_modifier_state_survives_focus_loss() {
    let mut d = dispatcher();
    assert!(
        d.on_key(ev(0x3E, true, 0), true, Mode::Tree)
            .unwrap()
            .consume
    );
    d.on_key(ev(0x3E, false, 10), true, Mode::Tree);
    // Alt를 게임 밖에서 뗐어도 상태가 남지 않는다.
    d.on_key(ev(0x38, true, 20), true, Mode::Tree);
    d.on_key(ev(0x38, false, 30), false, Mode::Tree);
    assert!(
        d.on_key(ev(0x3E, true, 40), true, Mode::Tree)
            .unwrap()
            .consume
    );
}

#[test]
fn modifier_key_is_recorded_and_passed() {
    let mut d = dispatcher();
    let v = d.on_key(ev(0x1D, true, 5), true, Mode::Default).unwrap();
    assert!(!v.consume);
    assert_eq!(v.record.index, 0x1D);
    assert_eq!(v.record.time, 5);
    assert!(!v.record.consumed);
}

#[test]
fn auto_repeat_of_blocked_key_is_consumed_without_restarting() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default);
    let r = d.on_key(ev(0x3E, true, 500), true, Mode::Default).unwrap();
    assert!(r.consume);
    assert_eq!(r.action, None);
    let up = d
        .on_key(ev(0x3E, false, 1200), true, Mode::Default)
        .unwrap();
    assert_eq!(up.action.unwrap().phase, ActionPhase::Long);
}

#[test]
fn passed_press_stays_passed_through_repeat_and_release() {
    let mut d = dispatcher();
    d.on_key(ev(0x2A, true, 0), true, Mode::Default);
    assert!(
        !d.on_key(ev(0x3E, true, 10), true, Mode::Default)
            .unwrap()
            .consume
    );
    d.on_key(ev(0x2A, false, 20), true, Mode::Default);
    let rep = d.on_key(ev(0x3E, true, 30), true, Mode::Default).unwrap();
    assert!(!rep.consume);
    assert_eq!(rep.action, None);
    let up = d
        .on_key(ev(0x3E, false, 1500), true, Mode::Default)
        .unwrap();
    assert!(!up.consume);
    assert_eq!(up.action, None);
    let mut got = vec![];
    d.on_deadline(5000, |a| got.push(a));
    assert!(got.is_empty());
    assert_eq!(d.next_deadline(0), None);
}

#[test]
fn key_pressed_outside_game_keeps_passing_after_focus_returns() {
    let mut d = dispatcher();
    assert!(
        !d.on_key(ev(0x3E, true, 0), false, Mode::Default)
            .unwrap()
            .consume
    );
    let rep = d.on_key(ev(0x3E, true, 10), true, Mode::Default).unwrap();
    assert!(!rep.consume);
    assert_eq!(rep.action, None);
    let up = d.on_key(ev(0x3E, false, 20), true, Mode::Default).unwrap();
    assert!(!up.consume);
    assert_eq!(up.action, None);
    // 뗀 뒤의 새 누름은 다시 판정한다.
    assert!(
        d.on_key(ev(0x3E, true, 30), true, Mode::Default)
            .unwrap()
            .consume
    );
}

#[test]
fn next_deadline_returns_overdue_before_later() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, 0), true, Mode::Default);
    d.on_key(ev(0x1D, true, 900), true, Mode::Default);
    d.on_key(ev(0x3F, true, 900), true, Mode::Default);
    assert_eq!(d.next_deadline(1100), Some(1000));
}

#[test]
fn next_deadline_handles_wraparound() {
    let mut d = dispatcher();
    d.on_key(ev(0x3E, true, u32::MAX - 10), true, Mode::Default);
    assert_eq!(d.next_deadline(u32::MAX), Some(989));
}

#[test]
fn wheel_table_used_when_mode_wheel() {
    let mut d = dispatcher();
    let v = d.on_key(ev(0x01, true, 0), true, Mode::Wheel).unwrap();
    assert!(v.consume);
    assert_eq!(
        v.action,
        Some(Action {
            key: ActionKey::WheelExit,
            phase: ActionPhase::Press
        })
    );
    let up = d.on_key(ev(0x01, false, 1), true, Mode::Default).unwrap();
    assert!(up.consume);
}

#[test]
fn esc_passes_in_default_mode() {
    let mut d = dispatcher();
    let v = d.on_key(ev(0x01, true, 0), true, Mode::Default).unwrap();
    assert!(!v.consume);
    assert_eq!(v.action, None);
}

#[test]
fn omni_press_consumed_and_reported() {
    let mut d = dispatcher();
    let index = keys::resolve(&Settings::default().hotkeys.omni)
        .unwrap()
        .index();
    let v = d.on_key(ev(index, true, 0), true, Mode::Default).unwrap();
    assert!(v.consume);
    assert_eq!(
        v.action,
        Some(Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press
        })
    );
}
