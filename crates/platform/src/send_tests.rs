use super::*;
use std::cell::RefCell;

#[test]
fn paste_steps_match_design_order_for_each_delay() {
    use Step::{Down, Up, Wait};
    for delay in [0, 100, 250] {
        assert_eq!(
            paste_steps(delay),
            [
                Down(0x11),
                Down(0x46),
                Up(0x46),
                Wait(10),
                Up(0x11),
                Wait(delay),
                Down(0x2E),
                Up(0x2E),
                Down(0x11),
                Down(0x56),
                Up(0x56),
                Wait(10),
                Up(0x11),
            ],
        );
    }
}

#[test]
fn copy_steps_are_ctrl_c_without_enter() {
    use Step::{Down, Up, Wait};
    assert_eq!(
        copy_steps(),
        [Down(0x11), Down(0x43), Up(0x43), Wait(10), Up(0x11)]
    );
}

#[derive(Default)]
struct Capture {
    keys: Vec<(u16, bool, bool)>,
    scans: Vec<u16>,
    batches: Vec<usize>,
    partial_tap_blocked: Option<bool>,
    cancel_after: Option<usize>,
    fail_at: Option<usize>,
    extra_failures: Vec<usize>,
    after_v: Option<Box<dyn FnOnce()>>,
}

thread_local! {
    static CAPTURE: RefCell<Capture> = RefCell::new(Capture::default());
    static CANCEL: AtomicBool = const { AtomicBool::new(false) };
}

fn capture(inputs: &[INPUT]) -> Result<(), SendFailure> {
    CAPTURE.with_borrow_mut(|state| {
        state.batches.push(inputs.len());
        for input in inputs {
            assert_eq!(input.r#type, INPUT_KEYBOARD);
            // SAFETY: 바로 위에서 키보드 입력임을 확인했으므로 `ki`가 활성 필드다.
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
        if inputs.len() == 2
            && let Some(blocked) = state.partial_tap_blocked.take()
        {
            return Err(SendFailure { sent: 1, blocked });
        }
        if state.fail_at == Some(state.keys.len())
            || state.extra_failures.contains(&state.keys.len())
        {
            Err(SendFailure {
                sent: 0,
                blocked: false,
            })
        } else {
            Ok(())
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interrupt {
    BeforeV,
    PanicBeforeV,
    AfterV,
    CancelAndFailRelease,
}

#[test]
#[ignore = "대화형 데스크톱 필요. 키 전송은 대역을 쓰고 클립보드는 잠금만 검사한다"]
fn shutdown_before_v_releases_ctrl_and_clipboard_in_either_window_order() {
    shutdown_during_paste(Interrupt::BeforeV);
    shutdown_during_paste(Interrupt::PanicBeforeV);
}

#[test]
#[ignore = "대화형 데스크톱 필요. 키 전송은 대역을 쓰고 클립보드는 잠금만 검사한다"]
fn shutdown_after_v_never_repeats_delivery_even_when_release_fails() {
    shutdown_during_paste(Interrupt::AfterV);
    shutdown_during_paste(Interrupt::CancelAndFailRelease);
}

fn check_interrupted_paste(
    interrupt: Interrupt,
    cancel: &AtomicBool,
    active: impl Fn() -> bool,
    wait_for_shutdown: impl FnOnce() + 'static,
) {
    use crate::clipboard;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    const V: u16 = b'V' as u16;
    fn send(inputs: &[INPUT]) -> Result<(), SendFailure> {
        capture_blocked(inputs)?;
        let pause = CAPTURE.with_borrow_mut(|state| {
            if state.keys.last() == Some(&(V, false, false)) {
                state.after_v.take()
            } else {
                None
            }
        });
        if let Some(pause) = pause {
            pause();
        }
        Ok(())
    }

    reset(None, None);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _timer = clipboard::FineTimer::begin();
        let _clipboard = clipboard::test_lock().unwrap();
        let mut pause = Some(move || {
            assert!(owns_modifier(VK_LCONTROL));
            wait_for_shutdown();
        });
        let steps = paste_steps(0);
        let mut presses = steps.iter().filter(|step| matches!(step, Step::Down(_)));
        let before_down = || {
            if presses.next() == Some(&Step::Down(V)) {
                let pause = pause.take().unwrap();
                match interrupt {
                    Interrupt::BeforeV => pause(),
                    Interrupt::PanicBeforeV => {
                        pause();
                        panic!("injected target failure");
                    }
                    Interrupt::AfterV | Interrupt::CancelAndFailRelease => {
                        CAPTURE.with_borrow_mut(|state| {
                            state.after_v = Some(Box::new(pause));
                            if interrupt == Interrupt::CancelAndFailRelease {
                                state.fail_at = Some(state.keys.len() + 2);
                            }
                        });
                    }
                }
            }
            active()
        };
        run_paste_with(&steps, cancel, before_down, |_| false, send)
    }));
    assert!(!active());
    assert!(!owns_modifier(VK_LCONTROL));
    let ctrl_up = (VK_CONTROL.0, true, false);
    let v_down = (V, false, false);
    let v_up = (V, true, false);
    let expected = match interrupt {
        Interrupt::BeforeV => {
            assert_eq!(result.unwrap(), (false, SendRun::Stopped));
            assert!(cancel.load(Ordering::Relaxed));
            vec![ctrl_up]
        }
        Interrupt::PanicBeforeV => {
            assert_eq!(
                result.unwrap_err().downcast_ref::<&str>(),
                Some(&"injected target failure")
            );
            vec![ctrl_up]
        }
        Interrupt::AfterV => {
            assert_eq!(result.unwrap(), (true, SendRun::Done));
            vec![v_down, v_up, ctrl_up]
        }
        Interrupt::CancelAndFailRelease => {
            assert_eq!(result.unwrap(), (true, SendRun::Blocked));
            vec![v_down, v_up, ctrl_up, v_up]
        }
    };
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            state.keys.iter().filter(|&&key| key == v_down).count(),
            usize::from(expected.contains(&v_down))
        );
        let ctrl = state
            .keys
            .iter()
            .rposition(|&key| key == (VK_CONTROL.0, false, false))
            .unwrap();
        assert_eq!(&state.keys[ctrl + 1..], expected, "{interrupt:?}");
    });
    assert!(hold_lcontrol_with(|_| Ok(())));
    assert!(release_lcontrol_with(|_| Ok(())));
}

fn shutdown_during_paste(interrupt: Interrupt) {
    use crate::hook::{GameTarget, HookThread};
    use crate::{Hwnd, clipboard, window};
    use exile_core::input::scene::{Scene, SurfaceKind};
    use std::sync::{Arc, mpsc};

    for window_first in [true, false] {
        let settings = exile_core::settings::Settings::default();
        let (hook, inbox) = HookThread::start(
            GameTarget {
                pid: u32::MAX,
                hwnd: Hwnd(0),
            },
            exile_core::input::build_tables(&settings, crate::keys::resolve).unwrap(),
            &settings.timing,
        )
        .unwrap();
        let active = hook.mode_guard(hook.mode_ticket());
        let overlay = window::hidden_test_window();
        let hwnd = overlay.hwnd();
        window::adopt(hwnd, window::WindowMode::Passive, Some(SurfaceKind::Search)).unwrap();
        window::try_show(hwnd).unwrap();
        let scene = Arc::new(Scene::new(vec![window::surface(hwnd).unwrap()]));
        let retired = Arc::downgrade(&scene);
        hook.set_scene(scene);
        assert!(retired.upgrade().is_some());
        window::place(hwnd, window::outer_rect(hwnd).unwrap());
        assert!(window::has_deferred());

        let (pressed, ready) = mpsc::channel();
        let (closed, resume) = mpsc::channel();
        let (released, unlocked) = mpsc::channel();
        let (reopened, exit) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker = std::thread::spawn(move || {
            check_interrupted_paste(interrupt, &worker_cancel, active, move || {
                pressed.send(()).unwrap();
                resume.recv_timeout(Duration::from_secs(5)).unwrap();
            });
            released.send(()).unwrap();
            exit.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        if window_first {
            window::hide(hwnd);
            assert!(window::surface(hwnd).is_none());
            hook.set_scene(Arc::default());
            drop(overlay);
            hook.join().unwrap();
        } else {
            hook.join().unwrap();
            drop(overlay);
        }
        assert!(inbox.events.is_closed() && inbox.records.is_closed());
        assert!(retired.upgrade().is_none());
        assert!(!window::has_deferred());
        assert!(window::outer_rect(hwnd).is_none());
        if interrupt == Interrupt::CancelAndFailRelease {
            cancel.store(true, Ordering::Relaxed);
        }
        closed.send(()).unwrap();
        unlocked.recv_timeout(Duration::from_secs(5)).unwrap();
        // 스레드 종료로 잠금이 풀리는 경우를 배제한다.
        drop(clipboard::test_lock().unwrap());
        reopened.send(()).unwrap();
        worker.join().unwrap();
    }
}

#[test]
fn tap_with_no_inputs_accepted_does_not_send_release() {
    let inputs = [key_input(0x56, false), key_input(0x56, true)];
    for blocked in [false, true] {
        reset(None, Some(2));
        let send = if blocked { capture_blocked } else { capture };
        assert_eq!(send_tap(&inputs, send), TapOutcome::NotSent { blocked });
        CAPTURE.with_borrow(|state| assert_eq!(state.batches, [2]));
    }
}

#[test]
fn tap_with_both_inputs_accepted_is_complete() {
    let inputs = [key_input(0x56, false), key_input(0x56, true)];
    reset(None, None);
    assert_eq!(send_tap(&inputs, capture), TapOutcome::Complete);
    CAPTURE.with_borrow(|state| assert_eq!(state.batches, [2]));
}

#[test]
fn partial_tap_is_complete_if_retrying_only_release_succeeds() {
    let inputs = [key_input(0x56, false), key_input(0x56, true)];
    reset(None, None);
    CAPTURE.with_borrow_mut(|state| state.partial_tap_blocked = Some(true));
    assert_eq!(send_tap(&inputs, capture), TapOutcome::Complete);
    CAPTURE.with_borrow(|state| {
        assert_eq!(state.batches, [2, 1]);
        assert_eq!(&state.keys[2..], &[(0x56, true, false)]);
    });
}

#[test]
fn partial_tap_returns_before_delayed_release_retries() {
    let inputs = [key_input(0x56, false), key_input(0x56, true)];
    for blocked in [false, true] {
        reset(None, Some(3));
        CAPTURE.with_borrow_mut(|state| state.partial_tap_blocked = Some(blocked));
        assert_eq!(
            send_tap(&inputs, capture),
            TapOutcome::ReleaseUnconfirmed { blocked }
        );
        CAPTURE.with_borrow(|state| {
            assert_eq!(state.batches, [2, 1]);
            assert_eq!(&state.keys[2..], &[(0x56, true, false)]);
        });
    }
}

#[test]
fn partial_tap_can_recover_on_final_release_retry() {
    let inputs = [key_input(0x56, false), key_input(0x56, true)];
    reset(None, Some(3));
    CAPTURE.with_borrow_mut(|state| {
        state.partial_tap_blocked = Some(false);
        state.extra_failures = vec![4];
    });
    let TapOutcome::ReleaseUnconfirmed { blocked } = send_tap(&inputs, capture) else {
        panic!("release should remain pending");
    };
    assert_eq!(
        retry_release(inputs[1], blocked, capture),
        TapOutcome::Complete
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(state.batches, [2, 1, 1, 1]);
        assert_eq!(&state.keys[2..], &[(0x56, true, false); 3]);
    });
}

#[test]
fn partial_tap_with_failed_release_preserves_blocked_from_either_attempt() {
    let inputs = [key_input(0x56, false), key_input(0x56, true)];
    for initial_blocked in [false, true] {
        for repair_blocked in [false, true] {
            reset(None, Some(3));
            CAPTURE.with_borrow_mut(|state| {
                state.partial_tap_blocked = Some(initial_blocked);
                state.extra_failures = vec![4, 5];
            });
            let send = if repair_blocked {
                capture_repair_blocked
            } else {
                capture
            };
            let TapOutcome::ReleaseUnconfirmed { blocked } = send_tap(&inputs, send) else {
                panic!("release should remain pending");
            };
            assert_eq!(
                retry_release(inputs[1], blocked, send),
                TapOutcome::ReleaseUnconfirmed {
                    blocked: initial_blocked || repair_blocked,
                }
            );
            CAPTURE.with_borrow(|state| {
                assert_eq!(state.batches, [2, 1, 1, 1]);
                assert_eq!(&state.keys[2..], &[(0x56, true, false); 3]);
            });
        }
    }
}

#[test]
fn run_stops_and_releases_when_cancelled() {
    use Step::{Down, Up};
    for letter in [0x46, 0x56] {
        reset(Some(2), None);
        let result = CANCEL.with(|cancel| {
            run_with(
                &[Down(0x11), Down(letter), Up(letter), Up(0x11), Down(0x0D)],
                cancel,
                || true,
                capture,
            )
        });
        assert_eq!(result, SendRun::Stopped);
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
    let steps = copy_steps();
    for (cancel_after, fail_at, sent_c) in [
        (Some(1), None, false),
        (None, Some(2), false),
        (Some(2), None, true),
        (None, Some(3), true),
    ] {
        reset(cancel_after, fail_at);
        assert_eq!(
            CANCEL.with(|cancel| run_copy_with(&steps, cancel, || true, |_| false, capture)),
            sent_c
        );
    }
}

#[test]
fn already_cancelled_run_sends_nothing() {
    reset(None, None);
    CANCEL.with(|cancel| {
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            run_with(&[Step::Down(0x11)], cancel, || true, capture),
            SendRun::Stopped
        );
    });
    CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
}

#[test]
fn delete_and_paste_key_have_expected_scans_and_flags() {
    use Step::{Down, Up};
    reset(None, None);
    let steps = [Down(0x2E), Up(0x2E), Down(0x56), Up(0x56)];
    assert_eq!(
        CANCEL.with(|cancel| run_with(&steps, cancel, || true, capture)),
        SendRun::Done
    );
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
    let steps = [Step::Down(0x11), Step::Down(0x56), Step::Down(0x0D)];
    assert_eq!(
        CANCEL.with(|cancel| run_with(&steps, cancel, || true, capture)),
        SendRun::Stopped
    );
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
fn reentrant_release_cannot_take_over_a_pending_press() {
    assert!(hold_lcontrol_with(|_| {
        assert!(owns_modifier(VK_LCONTROL));
        assert!(!release_lcontrol_with(|_| Ok(())));
        Ok(())
    }));
    assert!(owns_modifier(VK_LCONTROL));
    assert!(release_lcontrol_with(|_| Ok(())));
    assert!(!owns_modifier(VK_LCONTROL));
}

#[test]
fn physical_takeover_during_send_cannot_acknowledge_a_late_rune_press() {
    assert!(hold_lcontrol_with(|_| {
        set_lcontrol_release_pending(false);
        assert!(!release_lcontrol_with(|_| panic!("press still in flight")));
        set_lcontrol_release_pending(true);
        Ok(())
    }));
    assert!(!hold_lcontrol_with(|_| panic!("already pressed")));
    let mut releases = 0;
    assert!(release_lcontrol_with(|_| {
        releases += 1;
        Ok(())
    }));
    assert_eq!(releases, 1);
}

#[test]
fn manual_takeover_blocks_copy_until_physical_ctrl_is_up() {
    reset(None, None);
    assert!(hold_lcontrol_with(|_| Ok(())));
    set_lcontrol_release_pending(false);
    for down in [true, false] {
        assert_eq!(
            run_copy_with(
                &copy_steps(),
                &AtomicBool::new(false),
                || true,
                |key| down && key == VK_LCONTROL,
                capture,
            ),
            !down
        );
        if down {
            CAPTURE.with_borrow(|s| assert!(s.keys.is_empty()));
        }
    }
}

#[test]
fn manual_takeover_finishes_rune_release_between_paste_chords() {
    assert!(hold_lcontrol_with(|_| Ok(())));
    set_lcontrol_release_pending(false);
    reset(None, None);
    let mut checked = false;
    let before_down = || {
        if CAPTURE.with_borrow(|s| s.keys.last() == Some(&(VK_CONTROL.0, true, false))) {
            assert!(release_lcontrol_with(|_| panic!("already released")));
            checked = true;
        }
        true
    };
    assert_eq!(
        run_with(
            &paste_steps(0),
            &AtomicBool::new(false),
            before_down,
            capture
        ),
        SendRun::Done
    );
    assert!(checked);
}

#[test]
fn a_failed_duplicate_press_does_not_lose_the_first_hold() {
    assert!(hold_lcontrol_with(|_| Ok(())));
    assert!(!hold_lcontrol_with(
        |_| Err(SendFailure::blocked_for_test())
    ));
    assert!(owns_modifier(VK_LCONTROL));
    assert!(release_lcontrol_with(|_| Ok(())));
}

#[test]
fn repeated_release_sends_only_one_key_up() {
    assert!(release_lcontrol_with(|_| panic!("no hold")));
    assert!(hold_lcontrol_with(|_| Ok(())));
    let mut sent = 0;
    for _ in 0..2 {
        assert!(release_lcontrol_with(|_| {
            sent += 1;
            Ok(())
        }));
    }
    assert_eq!(sent, 1);
}

#[test]
fn paste_and_rune_ctrl_cannot_release_each_others_press() {
    reset(None, None);
    with_test_key_held(VK_CONTROL, || {
        assert!(!hold_lcontrol_with(|_| Ok(())));
        set_lcontrol_release_pending(true);
        assert!(release_lcontrol_with(|_| panic!("paste owns Ctrl")));
        assert!(owns_modifier(VK_LCONTROL));
    });
    assert!(hold_lcontrol_with(|_| {
        let cancel = AtomicBool::new(false);
        let result = run_paste_with(&paste_steps(0), &cancel, || true, |_| false, capture);
        assert_eq!(result, (false, SendRun::Stopped));
        CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
        Ok(())
    }));
    assert!(release_lcontrol_with(|_| Ok(())));
}

#[test]
fn a_rune_press_cannot_modify_delete_or_enter_during_send() {
    fn race_rune(inputs: &[INPUT]) -> Result<(), SendFailure> {
        assert_eq!(inputs[0].r#type, INPUT_KEYBOARD);
        // SAFETY: run_steps가 key_input으로 만든 키보드 입력이다.
        let key = unsafe { inputs[0].Anonymous.ki };
        if [VK_DELETE, VK_RETURN].contains(&key.wVk) || key.dwFlags.contains(KEYEVENTF_UNICODE) {
            with_modifiers(|mods| {
                std::thread::scope(|scope| {
                    let acquired = scope
                        .spawn(|| mods.send_rune_ctrl(false, |_| Ok(())))
                        .join()
                        .unwrap();
                    assert!(!acquired, "Ctrl modified key {:#x}", key.wVk.0);
                });
            });
        }
        capture(inputs)
    }

    reset(None, None);
    let cancel = AtomicBool::new(false);
    assert_eq!(
        run_with(&paste_steps(0), &cancel, || true, race_rune),
        SendRun::Done
    );
    assert!(hold_lcontrol_with(|_| Ok(())));
    assert!(release_lcontrol_with(|_| Ok(())));
    reset(None, None);
    assert_eq!(
        run_chat_with("가", 0, &cancel, || true, |_| false, race_rune),
        (ChatRun::Sent, SendRun::Done)
    );
    assert!(hold_lcontrol_with(|_| Ok(())));
    assert!(release_lcontrol_with(|_| Ok(())));
    // Delete를 누른 뒤 취소하고 첫 해제도 실패시킨다. 재시도까지 키 조합이 바뀌면 안 된다.
    reset(Some(1), Some(2));
    let delete = [Step::Down(VK_DELETE.0), Step::Up(VK_DELETE.0)];
    assert_eq!(
        CANCEL.with(|cancel| run_with(&delete, cancel, || true, race_rune)),
        SendRun::Stopped
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            state.keys,
            [(0x2e, false, true), (0x2e, true, true), (0x2e, true, true)]
        );
    });
    assert!(hold_lcontrol_with(|_| Ok(())));
    assert!(release_lcontrol_with(|_| Ok(())));
}

#[test]
fn a_reentrant_copy_cannot_release_the_outer_pastes_ctrl() {
    reset(None, None);
    let mut nested = None;
    let result = run_steps(
        &paste_steps(0),
        &AtomicBool::new(false),
        || true,
        |_| false,
        capture,
        |vk| {
            if vk == VK_CONTROL.0 && nested.is_none() {
                let cancel = AtomicBool::new(false);
                nested = Some(run_copy_with(
                    &copy_steps(),
                    &cancel,
                    || true,
                    |_| false,
                    capture,
                ));
            }
        },
    );
    assert_eq!(nested, Some(false));
    assert_eq!(result, SendRun::Done);
    CAPTURE.with_borrow(|state| assert!(!state.keys.iter().any(|event| event.0 == VK_C.0)));
    assert!(!owns_modifier(VK_LCONTROL));
    assert!(run_copy_with(
        &copy_steps(),
        &AtomicBool::new(false),
        || true,
        |_| false,
        capture,
    ));
}

#[test]
fn another_thread_cannot_release_an_inflight_ctrl() {
    let mods = SyntheticModifiers::new();
    assert!(mods.send_rune_ctrl(false, |_| {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(!mods.send_rune_ctrl(true, |_| panic!("concurrent release")));
                assert!(mods.rune_ctrl.load(Ordering::SeqCst));
            });
        });
        Ok(())
    }));
    assert!(mods.send_rune_ctrl(true, |_| Ok(())));
    assert!(!mods.rune_ctrl.load(Ordering::SeqCst));
}

#[test]
fn after_a_panicking_sender_only_the_uncertain_release_is_retried() {
    let result = std::panic::catch_unwind(|| hold_lcontrol_with(|_| panic!("uncertain press")));
    assert!(result.is_err());
    assert!(owns_modifier(VK_LCONTROL));
    assert!(release_lcontrol_with(|_| Ok(())));
    assert!(!owns_modifier(VK_LCONTROL));
    assert!(release_lcontrol_with(|_| panic!("already released")));
    with_test_key_held(VK_DELETE, || {
        assert!(release_lcontrol_with(|_| panic!("already released")));
    });
}

#[test]
fn unfinished_sequence_releases_each_key_once() {
    use Step::Down;
    reset(None, None);
    let steps = [Down(0x11), Down(0x56), Down(0x56)];
    let result = CANCEL.with(|cancel| run_with(&steps, cancel, || true, capture));
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[3..],
            &[(0x56, true, false), (0x11, true, false)]
        );
    });
    assert_eq!(result, SendRun::Stopped);
    assert!(!owns_modifier(VK_LCONTROL));
}

#[test]
fn cancellation_during_target_or_modifier_check_prevents_the_next_press() {
    for during_target in [true, false] {
        reset(None, None);
        let sent = CANCEL.with(|cancel| {
            let cancel_during = |target| {
                if target == during_target {
                    cancel.store(true, Ordering::Relaxed);
                }
                target
            };
            run_copy_with(
                &copy_steps(),
                cancel,
                || cancel_during(true),
                |_| cancel_during(false),
                capture,
            )
        });
        assert!(!sent);
        CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
    }
}

#[test]
fn panic_after_press_or_at_next_target_check_releases_before_unwinding() {
    for during_press in [true, false] {
        reset(None, None);
        let result = std::panic::catch_unwind(|| {
            let mut checks = 0;
            run_steps(
                &copy_steps(),
                &AtomicBool::new(false),
                || {
                    checks += 1;
                    assert!(checks == 1, "target failed");
                    true
                },
                |_| false,
                capture,
                |_| assert!(!during_press, "press callback failed"),
            )
        });
        assert!(result.is_err());
        CAPTURE.with_borrow(|state| {
            assert_eq!(state.keys, [(0x11, false, false), (0x11, true, false)]);
        });
        assert!(!owns_modifier(VK_LCONTROL));
        assert!(hold_lcontrol_with(|_| Ok(())));
        assert!(release_lcontrol_with(|_| Ok(())));
    }
}

#[test]
fn cancellation_after_last_step_releases_key() {
    reset(Some(1), None);
    assert_eq!(
        CANCEL.with(|cancel| run_with(&[Step::Down(0x11)], cancel, || true, capture)),
        SendRun::Stopped
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(state.keys, vec![(0x11, false, false), (0x11, true, false)])
    });
}

#[test]
fn cancellation_after_final_key_up_keeps_paste_and_chat_complete() {
    reset(Some(10), None);
    assert_eq!(
        CANCEL.with(|cancel| run_paste_with(&paste_steps(0), cancel, || true, |_| false, capture)),
        (true, SendRun::Done)
    );
    assert!(CANCEL.with(|cancel| cancel.load(Ordering::Relaxed)));
    CAPTURE.with_borrow(|state| assert_eq!(state.keys.last(), Some(&(0x11, true, false))));

    reset(Some(10), None);
    assert_eq!(
        CANCEL.with(|cancel| run_chat_with("가", 0, cancel, || true, |_| false, capture)),
        (ChatRun::Sent, SendRun::Done)
    );
    assert!(CANCEL.with(|cancel| cancel.load(Ordering::Relaxed)));
    CAPTURE.with_borrow(|state| assert_eq!(state.keys.last(), Some(&(0x0D, true, false))));
}

#[test]
fn cleanup_preserves_order_after_release_and_repress() {
    use Step::{Down, Up};
    reset(Some(5), None);
    let steps = [
        Down(0x11),
        Down(0x46),
        Up(0x11),
        Down(0x11),
        Down(0x11),
        Down(0x0D),
    ];
    assert_eq!(
        CANCEL.with(|cancel| run_with(&steps, cancel, || true, capture)),
        SendRun::Stopped
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[5..],
            &[(0x11, true, false), (0x46, true, false),]
        )
    });
}

#[test]
fn lost_target_before_key_down_stops_and_releases_in_reverse() {
    use Step::{Down, Up};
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
        run_with(
            &steps,
            cancel,
            || {
                checks += 1;
                checks < 4
            },
            capture,
        )
    });
    assert_eq!(sent, SendRun::Stopped);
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
            run_with(
                &paste_steps(0),
                cancel,
                || {
                    checks += 1;
                    checks < lost_at
                },
                capture,
            )
        });
        assert_eq!(sent, SendRun::Stopped);
        assert!(CANCEL.with(|cancel| cancel.load(Ordering::Relaxed)));
        CAPTURE.with_borrow(|state| assert_eq!(state.keys, expected, "{lost_at}"));
    }
}

#[test]
fn chat_releases_ctrl_before_typing_and_submits_after_all_utf16_units() {
    use InputStep::{Key, Unicode};
    use Step::{Down, Up, Wait};
    assert_eq!(
        chat_inputs("/가𐀀", 100).collect::<Vec<_>>(),
        [
            Key(Down(0x0D)),
            Key(Up(0x0D)),
            Key(Wait(100)),
            Key(Down(0x11)),
            Key(Down(0x41)),
            Key(Up(0x41)),
            Key(Up(0x11)),
            Unicode(0x2f),
            Unicode(0xac00),
            Unicode(0xd800),
            Unicode(0xdc00),
            Key(Down(0x0D)),
            Key(Up(0x0D)),
        ]
    );

    fn check_unicode(inputs: &[INPUT]) -> Result<(), SendFailure> {
        capture(inputs)?;
        if inputs.len() == 2 {
            assert!(!owns_modifier(VK_LCONTROL));
            for (input, flags) in inputs
                .iter()
                .zip([KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP])
            {
                // SAFETY: capture에서 키보드 입력임을 확인했다.
                let key = unsafe { input.Anonymous.ki };
                assert_eq!(key.wVk.0, 0);
                assert_eq!(key.dwFlags, flags);
            }
        }
        Ok(())
    }
    reset(None, None);
    assert_eq!(
        CANCEL.with(|cancel| run_chat_with("/가𐀀", 0, cancel, || true, |_| false, check_unicode)),
        (ChatRun::Sent, SendRun::Done)
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(state.batches, [1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 1, 1]);
        assert_eq!(
            &state.scans[6..14],
            &[0x2f, 0x2f, 0xac00, 0xac00, 0xd800, 0xd800, 0xdc00, 0xdc00]
        );
    });
}

#[test]
fn chat_types_legacy_tabs_as_spaces_without_sending_control_keys() {
    reset(None, None);
    assert_eq!(
        CANCEL.with(|cancel| run_chat_with(
            "/a\t\t가\u{1b}\u{7f}",
            0,
            cancel,
            || true,
            |_| false,
            capture
        )),
        (ChatRun::Sent, SendRun::Done)
    );
    CAPTURE.with_borrow(|state| {
        let expected: Vec<_> = "/a  가��"
            .encode_utf16()
            .flat_map(|unit| [unit; 2])
            .collect();
        assert_eq!(&state.scans[6..state.scans.len() - 2], expected);
    });
}

#[test]
fn chat_rejects_empty_or_multiline_text_before_opening() {
    for text in [
        "",
        " ",
        "a\0",
        "a\n",
        "a\r",
        "a\u{85}",
        "a\u{2028}",
        "a\u{2029}",
    ] {
        reset(None, None);
        assert_eq!(
            CANCEL.with(|cancel| run_chat_with(text, 0, cancel, || true, |_| false, capture)),
            (ChatRun::Untouched, SendRun::Stopped)
        );
        CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
    }
}

#[test]
fn partial_unicode_tap_only_retries_the_release_and_never_submits() {
    for (blocked, result) in [(false, SendRun::Stopped), (true, SendRun::Blocked)] {
        reset(None, None);
        CAPTURE.with_borrow_mut(|state| state.partial_tap_blocked = Some(blocked));
        assert_eq!(
            CANCEL.with(|cancel| run_chat_with("가나", 0, cancel, || true, |_| false, capture)),
            (ChatRun::Stranded, result)
        );
        CAPTURE.with_borrow(|state| {
            assert_eq!(&state.batches[6..], &[2, 1]);
            assert_eq!(&state.scans[6..], &[0xac00; 3]);
            assert_eq!(
                &state.keys[6..],
                &[(0, false, false), (0, true, false), (0, true, false)]
            );
        });
    }
}

#[test]
fn chat_rechecks_target_modifiers_and_cancellation_between_characters() {
    for interrupt in ["focus", "modifier", "cancel"] {
        let typed_first = || CAPTURE.with_borrow(|s| s.keys.len() == 8);
        reset((interrupt == "cancel").then_some(8), None);
        let target = || interrupt != "focus" || !typed_first();
        let held = |key| interrupt == "modifier" && key == VK_LCONTROL && typed_first();
        assert_eq!(
            CANCEL.with(|cancel| run_chat_with("가나", 0, cancel, target, held, capture)),
            (ChatRun::Stranded, SendRun::Stopped)
        );
        assert!(CANCEL.with(|cancel| cancel.load(Ordering::Relaxed)));
        CAPTURE.with_borrow(|state| assert_eq!(&state.scans[6..], &[0xac00; 2]));
    }
}

#[test]
fn chat_run_reports_how_far_it_got() {
    for (cancel_after, fail_at, expected) in [
        (None, Some(1), ChatRun::Untouched),
        (Some(1), None, ChatRun::Stranded),
        (None, Some(2), ChatRun::Stranded),
        (Some(4), None, ChatRun::Stranded),
        (None, Some(6), ChatRun::Stranded),
        (None, Some(8), ChatRun::Stranded),
        (Some(8), None, ChatRun::Stranded),
        (None, Some(9), ChatRun::Stranded),
        (Some(9), None, ChatRun::Sent),
        (None, Some(10), ChatRun::Sent),
        (None, None, ChatRun::Sent),
    ] {
        reset(cancel_after, fail_at);
        assert_eq!(
            CANCEL
                .with(|cancel| run_chat_with("가", 0, cancel, || true, |_| false, capture))
                .0,
            expected,
            "{cancel_after:?} {fail_at:?}"
        );
    }
}

#[test]
fn cancelling_chat_after_opening_enter_leaves_text_unsent() {
    reset(Some(2), None);
    assert_eq!(
        CANCEL.with(|cancel| run_chat_with("가", 0, cancel, || true, |_| false, capture)),
        (ChatRun::Stranded, SendRun::Stopped)
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(state.keys, [(0x0D, false, false), (0x0D, true, false)]);
    });
}

#[test]
fn paste_stops_before_shift_delete_or_modified_v() {
    for (after, modifier) in [(4, VK_LSHIFT), (7, VK_RMENU), (7, VK_RCONTROL)] {
        reset(None, None);
        let held = |key| key == modifier && CAPTURE.with_borrow(|s| s.keys.len() >= after);
        assert_eq!(
            CANCEL.with(|cancel| run_paste_with(&paste_steps(0), cancel, || true, held, capture)),
            (false, SendRun::Stopped)
        );
        CAPTURE.with_borrow(|s| {
            let cleanup = [(VK_CONTROL.0, true, false)];
            assert_eq!(
                &s.keys[after..],
                if after == 7 { &cleanup[..] } else { &[] }
            );
        });
    }
}

#[test]
fn copy_releases_its_ctrl_if_another_modifier_arrives_before_c() {
    for shift in [true, false] {
        reset(None, None);
        let held = |key| {
            (key == VK_LCONTROL || (shift && key == VK_RSHIFT))
                && CAPTURE.with_borrow(|s| !s.keys.is_empty())
        };
        let sent =
            CANCEL.with(|cancel| run_copy_with(&copy_steps(), cancel, || true, held, capture));
        assert_eq!(sent, !shift);
        if shift {
            CAPTURE.with_borrow(|s| {
                assert_eq!(
                    s.keys,
                    [(VK_CONTROL.0, false, false), (VK_CONTROL.0, true, false)]
                )
            });
        }
    }
}

#[test]
fn chat_stops_when_alt_is_pressed_after_opening_enter() {
    let opening = [(VK_RETURN.0, false, false), (VK_RETURN.0, true, false)];
    for alt_pressed in [false, true] {
        reset(None, None);
        let held = |key| {
            CAPTURE.with_borrow(|s| {
                // 정상 경로에서도 Ctrl을 누른 뒤 뗄 때까지는 눌림으로 관측된다.
                (key == VK_LCONTROL && (3..6).contains(&s.keys.len()))
                    || (key == VK_LMENU && alt_pressed && s.keys.starts_with(&opening))
            })
        };
        let run = CANCEL.with(|cancel| run_chat_with("가", 0, cancel, || true, held, capture));
        if alt_pressed {
            assert_eq!(run, (ChatRun::Stranded, SendRun::Stopped));
            CAPTURE.with_borrow(|s| assert_eq!(s.keys, opening));
        } else {
            assert_eq!(run, (ChatRun::Sent, SendRun::Done));
        }
    }
}

#[test]
fn chat_checks_alt_before_both_enters_and_during_ctrl() {
    let ctrl_up = [(VK_CONTROL.0, true, false)];
    for (after, progress, cleanup) in [
        (0, ChatRun::Untouched, &[][..]),
        (3, ChatRun::Stranded, &ctrl_up[..]),
        (6, ChatRun::Stranded, &[][..]),
        (8, ChatRun::Stranded, &[][..]),
    ] {
        reset(None, None);
        let held = |key| key == VK_RMENU && CAPTURE.with_borrow(|s| s.keys.len() >= after);
        assert_eq!(
            CANCEL.with(|cancel| run_chat_with("가", 0, cancel, || true, held, capture)),
            (progress, SendRun::Stopped)
        );
        CAPTURE.with_borrow(|s| assert_eq!(&s.keys[after..], cleanup));
    }
}

fn capture_blocked(inputs: &[INPUT]) -> Result<(), SendFailure> {
    capture(inputs).map_err(|failure| SendFailure {
        blocked: true,
        ..failure
    })
}

fn capture_repair_blocked(inputs: &[INPUT]) -> Result<(), SendFailure> {
    if inputs.len() == 1 {
        capture_blocked(inputs)
    } else {
        capture(inputs)
    }
}

#[test]
fn paste_delivery_depends_on_v_down_not_the_following_releases() {
    let steps = paste_steps(0);
    let v_down = (0x56, false, false);
    let v_up = (0x56, true, false);
    let ctrl_up = (0x11, true, false);
    for (blocked, result) in [(false, SendRun::Stopped), (true, SendRun::Blocked)] {
        let send = if blocked { capture_blocked } else { capture };
        for (fail_at, delivered, attempts) in [
            (8, false, &[v_down, ctrl_up][..]),
            (9, true, &[v_down, v_up, v_up, ctrl_up][..]),
        ] {
            reset(None, Some(fail_at));
            assert_eq!(
                CANCEL.with(|cancel| run_paste_with(&steps, cancel, || true, |_| false, send)),
                (delivered, result),
                "failed input {fail_at}"
            );
            CAPTURE.with_borrow(|state| assert_eq!(&state.keys[7..], attempts));
        }
    }
}

#[test]
fn recovering_final_ctrl_up_completes_paste() {
    for blocked in [false, true] {
        let send = if blocked { capture_blocked } else { capture };
        reset(None, Some(10));
        assert_eq!(
            CANCEL.with(|cancel| run_paste_with(&paste_steps(0), cancel, || true, |_| false, send)),
            (true, SendRun::Done)
        );
        CAPTURE.with_borrow(|state| {
            assert_eq!(&state.keys[9..], &[(0x11, true, false); 2]);
        });
    }
}

#[test]
fn cancelling_after_v_down_keeps_delivery_and_releases_in_reverse() {
    reset(Some(8), None);
    assert_eq!(
        CANCEL.with(|cancel| run_paste_with(&paste_steps(0), cancel, || true, |_| false, capture)),
        (true, SendRun::Stopped)
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[7..],
            &[
                (0x56, false, false),
                (0x56, true, false),
                (0x11, true, false)
            ]
        );
    });
}

#[test]
fn blocked_final_enter_down_strands_chat_and_recovered_up_completes_it() {
    for (fail_at, progress, result) in [
        (9, ChatRun::Stranded, SendRun::Blocked),
        (10, ChatRun::Sent, SendRun::Done),
    ] {
        reset(None, Some(fail_at));
        assert_eq!(
            CANCEL.with(|cancel| {
                run_chat_with("가", 0, cancel, || true, |_| false, capture_blocked)
            }),
            (progress, result)
        );
    }
}

#[test]
fn unrecovered_final_ctrl_up_still_reports_failure() {
    reset(None, Some(10));
    CAPTURE.with_borrow_mut(|state| state.extra_failures = vec![11, 12, 13]);
    assert_eq!(
        CANCEL.with(|cancel| run_paste_with(
            &paste_steps(0),
            cancel,
            || true,
            |_| false,
            capture_blocked
        )),
        (true, SendRun::Blocked)
    );
    CAPTURE.with_borrow(|state| assert_eq!(&state.keys[9..], &[(0x11, true, false); 4]));
}

#[test]
fn cancellation_still_releases_all_keys_when_cleanup_is_blocked() {
    use Step::Down;
    reset(Some(2), Some(3));
    let steps = [Down(0x11), Down(0x41), Down(0x56)];
    assert_eq!(
        CANCEL.with(|cancel| run_with(&steps, cancel, || true, capture_blocked)),
        SendRun::Blocked
    );
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[2..],
            &[
                (0x41, true, false),
                (0x11, true, false),
                (0x41, true, false)
            ]
        );
    });
}

#[test]
fn cleanup_retries_failed_keys_in_reverse_order_and_stops_after_two_retries() {
    use Step::Down;
    reset(Some(3), Some(4));
    CAPTURE.with_borrow_mut(|state| state.extra_failures = vec![6, 7, 9]);
    let steps = [Down(0x11), Down(0x41), Down(0x56), Down(0x0D)];
    assert_eq!(
        CANCEL.with(|cancel| run_with(&steps, cancel, || true, capture)),
        SendRun::Stopped
    );
    let v_up = (0x56, true, false);
    let ctrl_up = (0x11, true, false);
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[3..],
            &[v_up, (0x41, true, false), ctrl_up, v_up, ctrl_up, v_up]
        );
    });
}

#[test]
fn blocked_chat_releases_held_keys_in_reverse_and_preserves_progress() {
    reset(None, Some(5));
    let run =
        CANCEL.with(|cancel| run_chat_with("가", 0, cancel, || true, |_| false, capture_blocked));
    assert_eq!(run, (ChatRun::Stranded, SendRun::Blocked));
    CAPTURE.with_borrow(|state| {
        assert_eq!(
            &state.keys[5..],
            &[(0x41, true, false), (0x11, true, false)]
        );
    });
}

#[test]
fn chat_run_with_lost_target_before_first_enter_is_untouched() {
    reset(None, None);
    assert_eq!(
        CANCEL.with(|cancel| run_chat_with("가", 0, cancel, || false, |_| false, capture)),
        (ChatRun::Untouched, SendRun::Stopped)
    );
    CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
}
