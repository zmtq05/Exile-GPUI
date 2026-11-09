#![cfg(windows)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use exile_platform::INPUT_MARK;
use exile_platform::send::{Step, paste_steps};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_KEYBOARD, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP};

#[path = "../src/send.rs"]
#[allow(dead_code)]
mod execution;

#[test]
fn paste_steps_match_design_order() {
    use Step::{Down, Up, Wait};
    assert_eq!(paste_steps(100), vec![
        Down(0x11), Down(0x46), Up(0x46), Wait(10), Up(0x11), Wait(100),
        Down(0x2E), Up(0x2E), Down(0x11), Down(0x56), Up(0x56), Wait(10),
        Up(0x11), Down(0x0D), Up(0x0D),
    ]);
}

#[test]
fn paste_delay_is_configurable() {
    assert_eq!(paste_steps(250)[5], Step::Wait(250));
}

#[derive(Default)]
struct Capture {
    keys: Vec<(u16, bool, bool)>,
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
            state.keys.push((key.wVk.0, key.dwFlags.contains(KEYEVENTF_KEYUP), key.dwFlags.contains(KEYEVENTF_EXTENDEDKEY)));
        }
        if state.cancel_after == Some(state.keys.len()) {
            CANCEL.with(|cancel| cancel.store(true, Ordering::Relaxed));
        }
        if state.fail_at == Some(state.keys.len()) { 0 } else { inputs.len() as u32 }
    })
}

fn reset(cancel_after: Option<usize>, fail_at: Option<usize>) {
    CAPTURE.with_borrow_mut(|state| *state = Capture { cancel_after, fail_at, ..Capture::default() });
    CANCEL.with(|cancel| cancel.store(false, Ordering::Relaxed));
}

#[test]
fn run_stops_and_releases_when_cancelled() {
    use execution::Step::{Down, Up};
    reset(Some(2), None);
    let result = CANCEL.with(|cancel| execution::run_with(&[Down(0x11), Down(0x46), Up(0x46), Up(0x11), Down(0x0D)], cancel, capture));
    assert!(!result);
    CAPTURE.with_borrow(|state| {
        assert_eq!(&state.keys[..2], &[(0x11, false, false), (0x46, false, false)]);
        let mut released = state.keys[2..].to_vec();
        released.sort_unstable();
        assert_eq!(released, vec![(0x11, true, false), (0x46, true, false)]);
    });
}

#[test]
fn already_cancelled_run_sends_nothing() {
    reset(None, None);
    CANCEL.with(|cancel| {
        cancel.store(true, Ordering::Relaxed);
        assert!(!execution::run_with(&[execution::Step::Down(0x11)], cancel, capture));
    });
    CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
}

#[test]
fn delete_is_extended_and_all_inputs_are_marked() {
    reset(None, None);
    let steps = [execution::Step::Down(0x2E), execution::Step::Up(0x2E)];
    assert!(CANCEL.with(|cancel| execution::run_with(&steps, cancel, capture)));
    CAPTURE.with_borrow(|state| assert_eq!(state.keys, vec![(0x2E, false, true), (0x2E, true, true)]));
}

#[test]
fn failed_send_stops_and_releases_held_keys() {
    reset(None, Some(2));
    let steps = [execution::Step::Down(0x11), execution::Step::Down(0x56), execution::Step::Down(0x0D)];
    assert!(!CANCEL.with(|cancel| execution::run_with(&steps, cancel, capture)));
    CAPTURE.with_borrow(|state| assert_eq!(state.keys, vec![(0x11, false, false), (0x56, false, false), (0x11, true, false)]));
}

#[test]
fn cancellation_after_last_step_releases_key() {
    reset(Some(1), None);
    assert!(!CANCEL.with(|cancel| execution::run_with(&[execution::Step::Down(0x11)], cancel, capture)));
    CAPTURE.with_borrow(|state| assert_eq!(state.keys, vec![(0x11, false, false), (0x11, true, false)]));
}
