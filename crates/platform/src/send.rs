//! 게임에서 복사, 검색창 붙여넣기, 채팅 명령에 쓸 키 순서와 주입 입력 실행.
//! Enter는 게임 채팅으로 전송될 수 있어 검색에서 보내지 않는다.
//! 키 누름 직전마다 호출자의 대상 확인을 거친다.
//! 취소, 대상 확인 실패, 송신 실패 시 이 실행이 누른 키를 누른 반대 순서로 뗀다.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, GetLastError, POINT, SetLastError},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS,
            KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
            MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
            MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_DELETE,
            VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT,
            VK_RWIN,
        },
        WindowsAndMessaging::{GetWindowThreadProcessId, WindowFromPoint},
    },
};

use crate::{INPUT_MARK, PhysicalPoint, game, mouse_pos::cursor_physical};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down(u16),
    Up(u16),
    Wait(u32),
}

/// 설계 43번의 순서. 기본 대기값 100ms는 호출자가 설정에서 전달한다.
pub fn paste_steps(paste_delay_ms: u32) -> Vec<Step> {
    use Step::{Down, Up, Wait};
    vec![
        Down(VK_CONTROL.0),
        Down(u16::from(b'F')),
        Up(u16::from(b'F')),
        Wait(10),
        Up(VK_CONTROL.0),
        Wait(paste_delay_ms),
        Down(VK_DELETE.0),
        Up(VK_DELETE.0),
        Down(VK_CONTROL.0),
        Down(u16::from(b'V')),
        Up(u16::from(b'V')),
        Wait(10),
        Up(VK_CONTROL.0),
    ]
}

/// 채팅창을 열고 `paste_delay_ms`만큼 기다린 뒤 남아 있던 입력을 바꾸고 명령을 전송한다.
pub fn chat_steps(paste_delay_ms: u32) -> [Step; 11] {
    use Step::{Down, Up, Wait};
    [
        Down(VK_RETURN.0),
        Up(VK_RETURN.0),
        Wait(paste_delay_ms),
        Down(VK_CONTROL.0),
        Down(u16::from(b'A')),
        Up(u16::from(b'A')),
        Down(u16::from(b'V')),
        Up(u16::from(b'V')),
        Up(VK_CONTROL.0),
        Down(VK_RETURN.0),
        Up(VK_RETURN.0),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapOutcome {
    NotSent { blocked: bool },
    Complete,
    ReleaseUnconfirmed { blocked: bool },
}

/// 복사한 아이템 아래에 커서가 그대로 있고 게임이 전경일 때만 우클릭한다.
pub fn right_click_at(pid: u32, point: PhysicalPoint) -> TapOutcome {
    if cursor_physical() != Some(point) {
        return TapOutcome::NotSent { blocked: false };
    }
    let mut hit_pid = 0;
    // SAFETY: 포인터는 쓰기 가능한 지역 변수이며, 사라진 창은 PID를 남기지 않는다.
    unsafe {
        let hit = WindowFromPoint(POINT {
            x: point.x,
            y: point.y,
        });
        GetWindowThreadProcessId(hit, Some(&mut hit_pid));
    }
    if hit_pid != pid || game::foreground_pid() != Some(pid) {
        return TapOutcome::NotSent { blocked: false };
    }
    let click = |flags: MOUSE_EVENT_FLAGS| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                dwExtraInfo: INPUT_MARK,
                ..MOUSEINPUT::default()
            },
        },
    };
    let inputs = [click(MOUSEEVENTF_RIGHTDOWN), click(MOUSEEVENTF_RIGHTUP)];
    let outcome = send_tap(&inputs, send_inputs);
    if let TapOutcome::NotSent { blocked } | TapOutcome::ReleaseUnconfirmed { blocked } = outcome {
        warn_if_blocked(blocked);
    }
    outcome
}

pub fn alt_held() -> bool {
    // SAFETY: 물리 키의 현재 상태만 읽는다.
    unsafe {
        GetAsyncKeyState(i32::from(VK_LMENU.0)) < 0 || GetAsyncKeyState(i32::from(VK_RMENU.0)) < 0
    }
}

/// Ctrl+C만 보낸다. C를 떼고 Ctrl을 떼기 전 10ms 기다린다.
pub fn copy_steps() -> Vec<Step> {
    use Step::{Down, Up, Wait};
    vec![
        Down(VK_CONTROL.0),
        Down(VK_C.0),
        Up(VK_C.0),
        Wait(10),
        Up(VK_CONTROL.0),
    ]
}

/// 좌우 Shift, Ctrl, Alt, Win이 모두 떼어질 때까지 최대 지정 시간 동안 5ms 간격으로 확인한다.
pub fn wait_modifiers_released(timeout_ms: u32) -> bool {
    let started = Instant::now();
    let timeout = Duration::from_millis(u64::from(timeout_ms));
    loop {
        let pressed = [
            VK_LSHIFT,
            VK_RSHIFT,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_LMENU,
            VK_RMENU,
            VK_LWIN,
            VK_RWIN,
        ]
        .iter()
        // SAFETY: 키 상태 조회는 포인터나 자원 소유권을 받지 않는다.
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
        if !pressed {
            return true;
        }
        let Some(remaining) = timeout.checked_sub(started.elapsed()) else {
            return false;
        };
        if remaining.is_zero() {
            return false;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    let mut flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if vk == VK_DELETE.0 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    // SAFETY: 가상 키를 스캔 코드로 변환하는 순수 조회다.
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
    keyboard_input(vk, scan, flags)
}

fn keyboard_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INPUT_MARK,
            },
        },
    }
}

pub(crate) fn replay_key_tap(index: u16) -> TapOutcome {
    let mut flags = KEYEVENTF_SCANCODE;
    if index & 0x100 != 0 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = index & 0xff;
    let inputs = [
        keyboard_input(0, scan, flags),
        keyboard_input(0, scan, flags | KEYEVENTF_KEYUP),
    ];
    send_tap(&inputs, send_inputs)
}

/// 단계마다 취소를 확인하고, 키 누름 직전마다 `still_ok`로 대상이 아직 맞는지 확인한다.
/// 대상 확인이 실패하면 남은 키를 보내지 않고 `cancel`을 켜서 취소로 기록한다.
/// 취소, 대상 확인 실패, 송신 실패이면 누른 키를 떼고 멈춘 이유를 돌려준다.
/// Wait 단계 자체는 지정한 대기가 끝난 뒤 다음 취소 확인으로 넘어간다.
pub fn run(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> SendRun {
    run_with(steps, cancel, still_ok, send_inputs)
}

/// 붙여넣기 V 누름을 송신했는지와 전체 송신 결과를 알린다.
pub fn run_paste(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
) -> (bool, SendRun) {
    run_paste_with(steps, cancel, still_ok, send_inputs)
}

/// C 누름이 송신됐으면 이후 취소나 키 뗌 실패와 관계없이 클립보드를 확인해야 한다.
pub fn run_copy(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> bool {
    run_copy_with(steps, cancel, still_ok, send_inputs)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendRun {
    Done,
    Stopped,
    Blocked,
}

/// 채팅 명령이 어디까지 송신됐는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRun {
    /// 첫 Enter를 보내지 않았다. 채팅 입력란은 그대로다.
    Untouched,
    /// 첫 Enter만 보냈다. 채팅 입력란에 명령이 남았을 수 있다.
    Stranded,
    /// 마지막 Enter 누름까지 보냈다.
    Sent,
}

/// Enter 누름 횟수로 판단한 채팅 송신 단계와 전체 송신 결과를 알린다.
pub fn run_chat(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
) -> (ChatRun, SendRun) {
    run_chat_with(steps, cancel, still_ok, send_inputs)
}

fn run_chat_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> (ChatRun, SendRun) {
    let mut enters = 0;
    let result = run_steps(steps, cancel, still_ok, send, |vk| {
        enters += u32::from(vk == VK_RETURN.0);
    });
    let progress = match enters {
        0 => ChatRun::Untouched,
        1 => ChatRun::Stranded,
        _ => ChatRun::Sent,
    };
    (progress, result)
}

const BLOCKED_REASON: &str = ": ERROR_ACCESS_DENIED (UIPI 가능성)";

struct SendFailure {
    sent: u32,
    blocked: bool,
}

fn send_inputs(inputs: &[INPUT]) -> Result<(), SendFailure> {
    // SAFETY: INPUT 배열의 수명과 크기가 호출 동안 유효하다.
    let (sent, error) = unsafe {
        // SendInput이 오류를 설정하지 않았을 때 이전 호출의 오류를 차단으로 오인하지 않는다.
        SetLastError(ERROR_SUCCESS);
        let sent = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        if sent as usize == inputs.len() {
            return Ok(());
        }
        (sent, GetLastError())
    };
    Err(SendFailure {
        sent,
        blocked: error == ERROR_ACCESS_DENIED,
    })
}

fn send_tap(inputs: &[INPUT; 2], send: fn(&[INPUT]) -> Result<(), SendFailure>) -> TapOutcome {
    match send(inputs) {
        Ok(()) => TapOutcome::Complete,
        Err(SendFailure { sent: 1, blocked }) => match send(&inputs[1..]) {
            Ok(()) => TapOutcome::Complete,
            Err(repair) => TapOutcome::ReleaseUnconfirmed {
                blocked: blocked || repair.blocked,
            },
        },
        Err(SendFailure { blocked, .. }) => TapOutcome::NotSent { blocked },
    }
}

fn warn_if_blocked(blocked: bool) {
    if blocked {
        log::warn!("SendInput 입력 차단{BLOCKED_REASON}");
    }
}

fn run_paste_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> (bool, SendRun) {
    let mut sent_v = false;
    let result = run_steps(steps, cancel, still_ok, send, |vk| {
        sent_v |= vk == u16::from(b'V')
    });
    (sent_v, result)
}

fn run_copy_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> bool {
    let mut sent_c = false;
    run_steps(steps, cancel, still_ok, send, |vk| sent_c |= vk == VK_C.0);
    sent_c
}

fn run_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> SendRun {
    run_steps(steps, cancel, still_ok, send, |_| {})
}

fn run_steps(
    steps: &[Step],
    cancel: &AtomicBool,
    mut still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
    mut on_down: impl FnMut(u16),
) -> SendRun {
    let mut held = Vec::with_capacity(4);
    for step in steps {
        if cancel.load(Ordering::Relaxed) {
            return release_held(&held, send, false);
        }
        let (vk, up) = match *step {
            Step::Down(vk) => {
                if !still_ok() {
                    cancel.store(true, Ordering::Relaxed);
                    return release_held(&held, send, false);
                }
                (vk, false)
            }
            Step::Up(vk) => (vk, true),
            Step::Wait(ms) => {
                std::thread::sleep(Duration::from_millis(u64::from(ms)));
                continue;
            }
        };
        if let Err(failure) = send(&[key_input(vk, up)]) {
            return release_held(&held, send, failure.blocked);
        }
        if let Some(index) = held.iter().position(|&key| key == vk) {
            held.remove(index);
        }
        if !up {
            on_down(vk);
            held.push(vk);
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return release_held(&held, send, false);
    }
    SendRun::Done
}

fn release_held(
    held: &[u16],
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
    send_blocked: bool,
) -> SendRun {
    let mut blocked = send_blocked;
    for &vk in held.iter().rev() {
        blocked |= matches!(
            send(&[key_input(vk, true)]),
            Err(SendFailure { blocked: true, .. })
        );
    }
    warn_if_blocked(blocked);
    if blocked {
        SendRun::Blocked
    } else {
        SendRun::Stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;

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
            assert!(paste_steps(delay).iter().all(|step| {
                !matches!(step, Step::Down(vk) | Step::Up(vk) if *vk == VK_RETURN.0)
            }));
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
        batches: Vec<usize>,
        partial_tap_blocked: Option<bool>,
        cancel_after: Option<usize>,
        fail_at: Option<usize>,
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
            if state.fail_at == Some(state.keys.len()) {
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
    fn partial_tap_with_failed_release_preserves_blocked_from_either_attempt() {
        let inputs = [key_input(0x56, false), key_input(0x56, true)];
        for initial_blocked in [false, true] {
            for repair_blocked in [false, true] {
                reset(None, Some(3));
                CAPTURE.with_borrow_mut(|state| state.partial_tap_blocked = Some(initial_blocked));
                let send = if repair_blocked {
                    capture_repair_blocked
                } else {
                    capture
                };
                assert_eq!(
                    send_tap(&inputs, send),
                    TapOutcome::ReleaseUnconfirmed {
                        blocked: initial_blocked || repair_blocked,
                    }
                );
                CAPTURE.with_borrow(|state| {
                    assert_eq!(state.batches, [2, 1]);
                    assert_eq!(&state.keys[2..], &[(0x56, true, false)]);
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
                CANCEL.with(|cancel| run_copy_with(&steps, cancel, || true, capture)),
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
    fn chat_steps_wait_after_opening_chat() {
        use Step::{Down, Up, Wait};
        assert_eq!(
            chat_steps(100),
            [
                Down(0x0D),
                Up(0x0D),
                Wait(100),
                Down(0x11),
                Down(0x41),
                Up(0x41),
                Down(0x56),
                Up(0x56),
                Up(0x11),
                Down(0x0D),
                Up(0x0D),
            ]
        );
    }

    #[test]
    fn chat_run_reports_how_far_it_got() {
        let steps = chat_steps(0);
        for (cancel_after, fail_at, expected) in [
            (None, Some(1), ChatRun::Untouched),
            (Some(1), None, ChatRun::Stranded),
            (None, Some(2), ChatRun::Stranded),
            (Some(4), None, ChatRun::Stranded),
            (None, Some(9), ChatRun::Stranded),
            (Some(9), None, ChatRun::Sent),
            (None, Some(10), ChatRun::Sent),
            (None, None, ChatRun::Sent),
        ] {
            reset(cancel_after, fail_at);
            assert_eq!(
                CANCEL
                    .with(|cancel| run_chat_with(&steps, cancel, || true, capture))
                    .0,
                expected,
                "{cancel_after:?} {fail_at:?}"
            );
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
                (10, true, &[v_down, v_up, ctrl_up, ctrl_up][..]),
            ] {
                reset(None, Some(fail_at));
                assert_eq!(
                    CANCEL.with(|cancel| run_paste_with(&steps, cancel, || true, send)),
                    (delivered, result),
                    "failed input {fail_at}"
                );
                CAPTURE.with_borrow(|state| assert_eq!(&state.keys[7..], attempts));
            }
        }
    }

    #[test]
    fn cancelling_after_v_down_keeps_delivery_and_releases_in_reverse() {
        reset(Some(8), None);
        assert_eq!(
            CANCEL.with(|cancel| run_paste_with(&paste_steps(0), cancel, || true, capture)),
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
    fn blocked_final_enter_down_strands_chat_and_blocked_up_preserves_delivery() {
        for (fail_at, expected) in [(9, ChatRun::Stranded), (10, ChatRun::Sent)] {
            reset(None, Some(fail_at));
            assert_eq!(
                CANCEL.with(|cancel| run_chat_with(
                    &chat_steps(0),
                    cancel,
                    || true,
                    capture_blocked
                )),
                (expected, SendRun::Blocked)
            );
        }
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
                &[(0x41, true, false), (0x11, true, false)]
            );
        });
    }

    #[test]
    fn blocked_chat_releases_held_keys_in_reverse_and_preserves_progress() {
        use Step::{Down, Up};
        reset(None, Some(5));
        let steps = [
            Down(0x0D),
            Up(0x0D),
            Down(0x11),
            Down(0x41),
            Down(0x56),
            Down(0x0D),
        ];
        let run = CANCEL.with(|cancel| run_chat_with(&steps, cancel, || true, capture_blocked));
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
            CANCEL.with(|cancel| run_chat_with(&chat_steps(0), cancel, || false, capture)),
            (ChatRun::Untouched, SendRun::Stopped)
        );
        CAPTURE.with_borrow(|state| assert!(state.keys.is_empty()));
    }
}
