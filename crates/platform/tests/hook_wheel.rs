#![cfg(windows)]

use exile_platform::hook::{MouseEvent, WheelGate};

#[test]
fn wheel_throttled_events_blocked_not_sent() {
    let mut gate = WheelGate::new(300, 0);
    assert_eq!(gate.on_wheel(true, 0), Some(MouseEvent::Wheel { up: true }));
    assert_eq!(gate.on_wheel(false, 100), None);
    assert_eq!(gate.on_wheel(true, 299), None);
    assert_eq!(
        gate.on_wheel(false, 300),
        Some(MouseEvent::Wheel { up: false })
    );
}

#[test]
fn idle_expires_after_10s_from_entry() {
    let gate = WheelGate::new(300, 500);
    assert!(!gate.idle_expired(10_499));
    assert!(gate.idle_expired(10_500));
}

#[test]
fn idle_resets_on_wheel_even_when_throttled() {
    let mut gate = WheelGate::new(300, 0);
    gate.on_wheel(true, 9_900);
    assert_eq!(gate.on_wheel(true, 10_000), None);
    assert!(!gate.idle_expired(19_999));
    assert!(gate.idle_expired(20_000));
}

#[test]
fn wraps_across_u32() {
    let mut gate = WheelGate::new(300, u32::MAX - 100);
    assert_eq!(
        gate.on_wheel(true, u32::MAX - 100),
        Some(MouseEvent::Wheel { up: true })
    );
    assert_eq!(gate.on_wheel(false, 198), None);
    assert_eq!(
        gate.on_wheel(false, 199),
        Some(MouseEvent::Wheel { up: false })
    );
    assert!(!gate.idle_expired(10_198));
    assert!(gate.idle_expired(10_199));
}
