#![cfg(windows)]

use exile_platform::hook::{MouseEvent, WheelGate};

fn admit_wheel(gate: &mut WheelGate, up: bool, now: u32, epoch: u32) -> Option<MouseEvent> {
    let mut event = None;
    let _ = gate.try_wheel(up, now, epoch, |candidate| {
        event = Some(candidate);
        true
    });
    event
}

#[test]
fn wheel_throttled_events_blocked_not_sent() {
    let mut gate = WheelGate::new(300, 0);
    let epoch = 1;
    assert_eq!(
        admit_wheel(&mut gate, true, 0, epoch),
        Some(MouseEvent::Wheel { up: true, epoch })
    );
    assert_eq!(admit_wheel(&mut gate, false, 100, epoch), None);
    assert_eq!(admit_wheel(&mut gate, true, 299, epoch), None);
    assert_eq!(
        admit_wheel(&mut gate, false, 300, epoch),
        Some(MouseEvent::Wheel { up: false, epoch })
    );
}

#[test]
fn rejected_notch_does_not_throttle_the_next_admitted_notch() {
    let mut gate = WheelGate::new(300, 0);
    let epoch = 1;
    let (tx, rx) = async_channel::bounded(1);
    let queued = MouseEvent::Wheel {
        up: false,
        epoch: 0,
    };
    tx.try_send(queued).unwrap();
    let admit = |event| tx.try_send(event).is_ok();

    assert_eq!(gate.try_wheel(true, 0, epoch, admit), Some(false));
    assert_eq!(rx.try_recv(), Ok(queued));
    assert_eq!(gate.try_wheel(false, 1, epoch, admit), Some(true));
    assert_eq!(rx.try_recv(), Ok(MouseEvent::Wheel { up: false, epoch }));
    assert_eq!(gate.try_wheel(true, 300, epoch, admit), None);
    assert!(rx.is_empty());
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
    admit_wheel(&mut gate, true, 9_900, 1);
    assert_eq!(admit_wheel(&mut gate, true, 10_000, 1), None);
    assert!(!gate.idle_expired(19_999));
    assert!(gate.idle_expired(20_000));
}

#[test]
fn wraps_across_u32() {
    let mut gate = WheelGate::new(300, u32::MAX - 100);
    let epoch = 1;
    assert_eq!(
        admit_wheel(&mut gate, true, u32::MAX - 100, epoch),
        Some(MouseEvent::Wheel { up: true, epoch })
    );
    assert_eq!(admit_wheel(&mut gate, false, 198, epoch), None);
    assert_eq!(
        admit_wheel(&mut gate, false, 199, epoch),
        Some(MouseEvent::Wheel { up: false, epoch })
    );
    assert!(!gate.idle_expired(10_198));
    assert!(gate.idle_expired(10_199));
}
