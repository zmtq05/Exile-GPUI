#![cfg(windows)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use exile_platform::INPUT_MARK;
use exile_platform::send::{Step, copy_steps, paste_steps};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_KEYBOARD, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_RETURN,
};

#[path = "../src/send.rs"]
#[allow(dead_code)]
mod execution;

#[test]
fn paste_steps_match_design_order() {
    use Step::{Down, Up, Wait};
    assert_eq!(
        paste_steps(100),
        vec![
            Down(0x11),
            Down(0x46),
            Up(0x46),
            Wait(10),
            Up(0x11),
            Wait(100),
            Down(0x2E),
            Up(0x2E),
            Down(0x11),
            Down(0x56),
            Up(0x56),
            Wait(10),
            Up(0x11),
        ]
    );
}

#[test]
fn paste_steps_never_send_enter() {
    for delay in [0, 100, 250] {
        assert!(
            paste_steps(delay).iter().all(|step| {
                !matches!(step, Step::Down(vk) | Step::Up(vk) if *vk == VK_RETURN.0)
            })
        );
    }
}

#[test]
fn paste_delay_is_configurable() {
    assert_eq!(paste_steps(250)[5], Step::Wait(250));
}

#[test]
fn copy_steps_are_ctrl_c_without_enter() {
    use Step::{Down, Up, Wait};
    assert_eq!(
        copy_steps(),
        vec![Down(0x11), Down(0x43), Up(0x43), Wait(10), Up(0x11)]
    );
}

#[derive(Default)]
struct Capture {
    keys: Vec<(u16, bool, bool)>,
    scans: Vec<u16>,
    cancel_after: Option<usize>,
    fail_at: Option<usize>,
}

thread_local! {
    static CAPTURE: RefCell<Capture> = RefCell::new(Capture::default());
    static CANCEL: AtomicBool = const { AtomicBool::new(false) };
}

fn capture(inputs: &[INPUT]) -> u32 {
    CAPTURE.with_borrow_mut(|state| {
        for input in inputs {
            assert_eq!(input.r#type, INPUT_KEYBOARD);
            let key = unsafe { input.Anonymous.ki };
            assert_eq!(key.dwExtraInfo, INPUT_MARK);
            assert_ne!(key.wScan, 0);
            state.scans.push(key.wScan);
            state.keys.push((
                key.wVk.0,
                key.dwFlags.contains(KEYEVENTF_KEYUP),
                key.dwFlags.contains(KEYEVENTF_EXTENDEDKEY),
            ));
        }
        if state.cancel_after == Some(state.keys.len()) {
            CANCEL.with(|cancel| cancel.store(true, Ordering::Relaxed));
        }
        if state.fail_at == Some(state.keys.len()) {
            0
        } else {
            inputs.len() as u32
        }
    })
}

fn reset(cancel_after: Option<usize>, fail_at: Option<usize>) {
    CAPTURE.with_borrow_mut(|state| {
        *state = Capture {
            cancel_after,
            fail_at,
            ..Capture::default()
        }
    });
    CANCEL.with(|cancel| cancel.store(false, Ordering::Relaxed));
}

#[test]
fn run_stops_and_releases_when_cancelled() {
    use execution::Step::{Down, Up};
    for letter in [0x46, 0x56] {
        reset(Some(2), None);
        let result = CANCEL.with(|cancel| {
            execution::run_with(
                &[Down(0x11), Down(letter), Up(letter), Up(0x11), Down(0x0D)],
                cancel,
                || true,
                capture,
            )
        });
        assert!(!result);
        CAPTURE.with_borrow(|state| {
            assert_eq!(
                state.keys,
                vec![
                    (0x11, false, false),
                    (letter, false, false),
                    (letter, true, false),
                    (0x11, true, false),
                ]
            )
        });
    }
}

#[test]
fn sent_copy_key_still_requires_cleanup_after_cancellation() {
    let steps = execution::copy_steps();
    for (cancel_after, fail_at, sent_c) in [
        (Some(1), None, false),
        (None, Some(2), false),
        (Some(2), None, true),
        (None, Some(3), true),
    ] {
        reset(cancel_after, fail_at);
        assert_eq!(
            CANCEL.with(|cancel| execution::run_copy_with(&steps, cancel, || true, capture)),
            sent_c
        );
    }
}

#[test]
fn already_cancelled_run_sends_nothing() {
    reset(None, None);
    CANCEL.with(|cancel| {
        cancel.store(true, Ordering::Relaxed);
        assert!(!execution::run_with(
            &[execution::Step::Down(0x11)],
            cancel,
            || true,
            capture
        ));
    });
    CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
}

#[test]
fn delete_and_paste_key_have_expected_scans_and_flags() {
    use execution::Step::{Down, Up};
    reset(None, None);
    let steps = [Down(0x2E), Up(0x2E), Down(0x56), Up(0x56)];
    assert!(CANCEL.with(|cancel| execution::run_with(&steps, cancel, || true, capture)));
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            state.keys,
            vec![
                (0x2E, false, true),
                (0x2E, true, true),
                (0x56, false, false),
                (0x56, true, false),
            ]
        );
        assert_eq!(state.scans, vec![0x53, 0x53, 0x2F, 0x2F]);
    });
}

#[test]
fn failed_send_stops_and_releases_held_keys() {
    reset(None, Some(2));
    let steps = [
        execution::Step::Down(0x11),
        execution::Step::Down(0x56),
        execution::Step::Down(0x0D),
    ];
    assert!(!CANCEL.with(|cancel| execution::run_with(&steps, cancel, || true, capture)));
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            state.keys,
            vec![
                (0x11, false, false),
                (0x56, false, false),
                (0x11, true, false)
            ]
        )
    });
}

#[test]
fn cancellation_after_last_step_releases_key() {
    reset(Some(1), None);
    assert!(!CANCEL.with(|cancel| execution::run_with(
        &[execution::Step::Down(0x11)],
        cancel,
        || true,
        capture
    )));
    CAPTURE.with_borrow(|state| {
        assert_eq!(state.keys, vec![(0x11, false, false), (0x11, true, false)])
    });
}

#[test]
fn cleanup_preserves_order_after_release_and_repress() {
    use execution::Step::{Down, Up};
    reset(Some(5), None);
    let steps = [
        Down(0x11),
        Down(0x46),
        Up(0x11),
        Down(0x11),
        Down(0x11),
        Down(0x0D),
    ];
    assert!(!CANCEL.with(|cancel| execution::run_with(&steps, cancel, || true, capture)));
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[5..],
            &[(0x11, true, false), (0x46, true, false),]
        )
    });
}

// 키 누름 직전마다 대상 전경을 확인한다. 실패하면 남은 누름 없이 누른 반대 순서로 떼고 취소로 기록한다.
#[test]
fn lost_target_before_key_down_stops_and_releases_in_reverse() {
    use execution::Step::{Down, Up};
    reset(None, None);
    let steps = [
        Down(0x11),
        Down(0x10),
        Up(0x10),
        Down(0x10),
        Down(0x56),
        Up(0x56),
        Up(0x10),
        Up(0x11),
    ];
    let mut checks = 0;
    let sent = CANCEL.with(|cancel| {
        execution::run_with(
            &steps,
            cancel,
            || {
                checks += 1;
                checks < 4
            },
            capture,
        )
    });
    assert!(!sent);
    assert_eq!(checks, 4, "누름마다 한 번씩만 확인한다");
    assert!(CANCEL.with(|cancel| cancel.load(Ordering::Relaxed)));
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            state.keys,
            vec![
                (0x11, false, false),
                (0x10, false, false),
                (0x10, true, false),
                (0x10, false, false),
                (0x10, true, false),
                (0x11, true, false),
            ]
        )
    });
}

// 실제 붙여넣기 순서에서 Delete나 Ctrl+V 직전에 전경을 잃으면 그 키부터 보내지 않는다.
#[test]
fn lost_target_in_paste_sequence_sends_no_later_key() {
    let before_delete = vec![
        (0x11, false, false),
        (0x46, false, false),
        (0x46, true, false),
        (0x11, true, false),
    ];
    let before_paste = vec![
        (0x11, false, false),
        (0x46, false, false),
        (0x46, true, false),
        (0x11, true, false),
        (0x2E, false, true),
        (0x2E, true, true),
    ];
    for (lost_at, expected) in [(3, before_delete), (4, before_paste)] {
        reset(None, None);
        let mut checks = 0;
        let sent = CANCEL.with(|cancel| {
            execution::run_with(
                &execution::paste_steps(0),
                cancel,
                || {
                    checks += 1;
                    checks < lost_at
                },
                capture,
            )
        });
        assert!(!sent);
        assert!(CANCEL.with(|cancel| cancel.load(Ordering::Relaxed)));
        CAPTURE.with_borrow(|state| assert_eq!(state.keys, expected, "{lost_at}"));
    }
}
