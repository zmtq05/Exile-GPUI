//! 게임에서 복사와 검색창 붙여넣기에 쓸 키 순서와 주입 입력 실행.
//! 실기 관문에서 Enter 없이 검색·강조가 적용되고 Enter는 채팅으로 전송함을 확인하여 보내지 않는다.
//! 키 누름 직전마다 호출자의 대상 확인을 거친다.
//! 취소, 대상 확인 실패, 송신 실패 시 이 실행이 누른 키를 누른 반대 순서로 뗀다.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput,
    VIRTUAL_KEY, VK_C, VK_CONTROL, VK_DELETE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
};

use crate::INPUT_MARK;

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
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                // SAFETY: 가상 키를 스캔 코드로 변환하는 순수 조회다.
                wScan: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INPUT_MARK,
            },
        },
    }
}

/// 단계마다 취소를 확인하고, 키 누름 직전마다 `still_ok`로 대상이 아직 맞는지 확인한다.
/// 대상 확인이 실패하면 남은 키를 보내지 않고 `cancel`을 켜서 취소로 기록한다.
/// 취소, 대상 확인 실패, 송신 실패이면 누른 키를 모두 떼고 false를 돌려준다.
/// Wait 단계 자체는 지정한 대기가 끝난 뒤 다음 취소 확인으로 넘어간다.
pub fn run(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> bool {
    run_with(steps, cancel, still_ok, send_inputs)
}

/// C 누름이 송신됐으면 이후 취소나 키 뗌 실패와 관계없이 클립보드를 확인해야 한다.
pub fn run_copy(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> bool {
    run_copy_with(steps, cancel, still_ok, send_inputs)
}

fn send_inputs(inputs: &[INPUT]) -> u32 {
    // SAFETY: INPUT 배열의 수명과 크기가 호출 동안 유효하다.
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) }
}

pub(crate) fn run_copy_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> u32,
) -> bool {
    let mut sent_c = false;
    run_steps(steps, cancel, still_ok, send, |vk| sent_c |= vk == VK_C.0);
    sent_c
}

pub(crate) fn run_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> u32,
) -> bool {
    run_steps(steps, cancel, still_ok, send, |_| {})
}

fn run_steps(
    steps: &[Step],
    cancel: &AtomicBool,
    mut still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> u32,
    mut on_down: impl FnMut(u16),
) -> bool {
    // u16 키 공간 전체를 담아 추가 할당 없이 성공한 누름의 순서를 보존한다.
    let mut held = [0u16; 65536];
    let mut held_len = 0;
    for step in steps {
        if cancel.load(Ordering::Relaxed) {
            release_held(&held[..held_len], send);
            return false;
        }
        let (vk, up) = match *step {
            Step::Down(vk) => {
                if !still_ok() {
                    cancel.store(true, Ordering::Relaxed);
                    release_held(&held[..held_len], send);
                    return false;
                }
                (vk, false)
            }
            Step::Up(vk) => (vk, true),
            Step::Wait(ms) => {
                std::thread::sleep(Duration::from_millis(u64::from(ms)));
                continue;
            }
        };
        if send(&[key_input(vk, up)]) != 1 {
            release_held(&held[..held_len], send);
            return false;
        }
        if let Some(index) = held[..held_len].iter().position(|&key| key == vk) {
            held.copy_within(index + 1..held_len, index);
            held_len -= 1;
        }
        if !up {
            on_down(vk);
            held[held_len] = vk;
            held_len += 1;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        release_held(&held[..held_len], send);
        return false;
    }
    true
}

fn release_held(held: &[u16], send: fn(&[INPUT]) -> u32) {
    for &vk in held.iter().rev() {
        let _ = send(&[key_input(vk, true)]);
    }
}
