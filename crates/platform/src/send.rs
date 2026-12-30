//! Enter는 게임 채팅으로 전송될 수 있어 검색에서 보내지 않는다.
//! 키 누름 직전마다 호출자의 대상 확인을 거친다.
//! 취소, 대상 확인 실패, 송신 실패 시 이 실행이 누른 키를 누른 반대 순서로 뗀다.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, GetLastError, POINT, SetLastError},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS,
            KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
            KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_RIGHTDOWN,
            MOUSEEVENTF_RIGHTUP, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_C,
            VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
            VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::WindowFromPoint,
    },
};

use crate::{INPUT_MARK, PhysicalPoint, game, mouse_pos::cursor_physical};

pub use crate::types::{ChatRun, SendRun, Step};

pub fn paste_steps(paste_delay_ms: u32) -> [Step; 13] {
    use Step::{Down, Up, Wait};
    [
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

#[derive(Debug, PartialEq, Eq)]
enum InputStep {
    Key(Step),
    Unicode(u16),
}

fn chat_inputs(text: &str, delay: u32) -> impl Iterator<Item = InputStep> {
    use Step::{Down, Up, Wait};
    [
        Down(VK_RETURN.0),
        Up(VK_RETURN.0),
        Wait(delay),
        Down(VK_CONTROL.0),
        Down(u16::from(b'A')),
        Up(u16::from(b'A')),
        Up(VK_CONTROL.0),
    ]
    .into_iter()
    .map(InputStep::Key)
    .chain(text.encode_utf16().map(InputStep::Unicode))
    .chain([Down(VK_RETURN.0), Up(VK_RETURN.0)].map(InputStep::Key))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapOutcome {
    NotSent { blocked: bool },
    Complete,
    ReleaseUnconfirmed { blocked: bool },
}

/// 복사한 아이템 아래에 커서가 그대로 있고 게임이 전경일 때만 우클릭한다.
#[must_use = "버튼 해제 실패 시 백그라운드에서 retry_right_release를 호출하세요"]
pub fn right_click_at(pid: u32, point: PhysicalPoint) -> TapOutcome {
    if cursor_physical() != Some(point) {
        return TapOutcome::NotSent { blocked: false };
    }
    // SAFETY: 물리 좌표를 값으로 넘기며 창을 소유하지 않는다.
    let hit = unsafe {
        WindowFromPoint(POINT {
            x: point.x,
            y: point.y,
        })
    };
    if game::window_pid(hit) != Some(pid) || game::foreground_pid() != Some(pid) {
        return TapOutcome::NotSent { blocked: false };
    }
    let inputs = [
        mouse_input(MOUSEEVENTF_RIGHTDOWN),
        mouse_input(MOUSEEVENTF_RIGHTUP),
    ];
    let outcome = send_tap(&inputs, send_inputs);
    if let TapOutcome::NotSent { blocked } = outcome {
        warn_if_blocked(blocked);
    }
    outcome
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                dwExtraInfo: INPUT_MARK,
                ..MOUSEINPUT::default()
            },
        },
    }
}

/// 전경이 바뀌어도 백그라운드에서 미완료된 버튼 해제만 마친다.
pub fn retry_right_release(blocked: bool) -> bool {
    let outcome = retry_release(mouse_input(MOUSEEVENTF_RIGHTUP), blocked, send_inputs);
    if let TapOutcome::ReleaseUnconfirmed { blocked } = outcome {
        log::warn!("마우스 오른쪽 버튼을 떼는 입력을 확인하지 못했습니다");
        warn_if_blocked(blocked);
    }
    outcome == TapOutcome::Complete
}

/// 왼쪽 Ctrl을 직접 누르면 사용자가 뗀다. 뒤늦게 합성 누름이 도착하면 훅이 다시 기록한다.
pub(crate) fn set_lcontrol_release_pending(pending: bool) {
    with_modifiers(|mods| {
        if !pending || !mods.sequence_owns_ctrl() {
            mods.rune_ctrl.store(pending, Ordering::SeqCst);
        }
    });
}

#[cfg(test)]
pub(crate) fn lcontrol_release_pending() -> bool {
    with_modifiers(|mods| mods.rune_ctrl.load(Ordering::SeqCst))
}

pub fn hold_lcontrol(pid: u32) -> bool {
    if game::foreground_pid() != Some(pid) {
        return false;
    }
    if key_held(VK_LCONTROL) {
        return false;
    }
    hold_lcontrol_with(send_inputs)
}

pub(crate) fn hold_lcontrol_with(send: impl FnOnce(&[INPUT]) -> Result<(), SendFailure>) -> bool {
    with_modifiers(|mods| mods.send_rune_ctrl(false, send))
}

pub fn release_lcontrol() -> bool {
    release_lcontrol_with(send_inputs)
}

pub(crate) fn release_lcontrol_with(
    send: impl FnOnce(&[INPUT]) -> Result<(), SendFailure>,
) -> bool {
    with_modifiers(|mods| mods.send_rune_ctrl(true, send))
}

pub fn escape_held() -> bool {
    key_held(VK_ESCAPE)
}

fn key_held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: 키 상태 조회는 포인터나 자원 소유권을 받지 않는다.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

pub fn alt_held() -> bool {
    key_held(VK_LMENU) || key_held(VK_RMENU)
}

/// Ctrl+C만 보낸다. C를 떼고 Ctrl을 떼기 전 10ms 기다린다.
pub fn copy_steps() -> [Step; 5] {
    use Step::{Down, Up, Wait};
    [
        Down(VK_CONTROL.0),
        Down(VK_C.0),
        Up(VK_C.0),
        Wait(10),
        Up(VK_CONTROL.0),
    ]
}

const MODIFIERS: [VIRTUAL_KEY; 8] = [
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LMENU,
    VK_RMENU,
    VK_LWIN,
    VK_RWIN,
];

struct SyntheticModifiers {
    rune_ctrl: AtomicBool,
    pressing_rune_ctrl: AtomicBool,
    keyboard_send: Mutex<()>,
    counts: [AtomicU32; MODIFIERS.len()],
}

struct RunePress<'a>(&'a AtomicBool);

impl Drop for RunePress<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl SyntheticModifiers {
    const fn new() -> Self {
        Self {
            rune_ctrl: AtomicBool::new(false),
            pressing_rune_ctrl: AtomicBool::new(false),
            keyboard_send: Mutex::new(()),
            counts: [const { AtomicU32::new(0) }; MODIFIERS.len()],
        }
    }

    fn sequence_owns_ctrl(&self) -> bool {
        modifier_index(VK_LCONTROL).is_some_and(|i| self.counts[i].load(Ordering::SeqCst) != 0)
    }

    // SendInput 중 훅은 이 잠금을 잡지 않는다. 재진입한 송신자도 기다리지 않는다.
    fn try_send(&self) -> Option<MutexGuard<'_, ()>> {
        match self.keyboard_send.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
        }
    }

    fn send_rune_ctrl(
        &self,
        up: bool,
        send: impl FnOnce(&[INPUT]) -> Result<(), SendFailure>,
    ) -> bool {
        let Some(_guard) = self.try_send() else {
            // 물리 Ctrl이 먼저 눌려도 송신 중인 룬 누름이 뒤늦게 도착할 수 있다.
            return up
                && !self.pressing_rune_ctrl.load(Ordering::SeqCst)
                && !self.rune_ctrl.load(Ordering::SeqCst);
        };
        if up {
            if !self.rune_ctrl.load(Ordering::SeqCst) {
                return true;
            }
            if send(&[key_input(VK_LCONTROL.0, true)]).is_err() {
                return false;
            }
        } else {
            self.pressing_rune_ctrl.store(true, Ordering::SeqCst);
            let _press = RunePress(&self.pressing_rune_ctrl);
            if self.rune_ctrl.swap(true, Ordering::SeqCst) {
                return false;
            }
            if send(&[key_input(VK_LCONTROL.0, false)]).is_ok() {
                return true;
            }
        }
        self.rune_ctrl.store(false, Ordering::SeqCst);
        up
    }
}

fn with_modifiers<T>(f: impl FnOnce(&SyntheticModifiers) -> T) -> T {
    #[cfg(not(test))]
    {
        static HELD: SyntheticModifiers = SyntheticModifiers::new();
        f(&HELD)
    }
    #[cfg(test)]
    {
        thread_local! { static HELD: SyntheticModifiers = const { SyntheticModifiers::new() }; }
        HELD.with(f)
    }
}

fn modifier_index(vk: VIRTUAL_KEY) -> Option<usize> {
    let side = match vk {
        VK_CONTROL => VK_LCONTROL,
        VK_SHIFT => VK_LSHIFT,
        VK_MENU => VK_LMENU,
        _ => vk,
    };
    MODIFIERS.iter().position(|&key| key == side)
}

pub(crate) fn owns_modifier(key: VIRTUAL_KEY) -> bool {
    with_modifiers(|mods| {
        (key == VK_LCONTROL && mods.rune_ctrl.load(Ordering::SeqCst))
            || modifier_index(key).is_some_and(|i| mods.counts[i].load(Ordering::SeqCst) != 0)
    })
}

struct HeldKey(u16);

impl HeldKey {
    fn new(vk: u16) -> Self {
        if let Some(i) = modifier_index(VIRTUAL_KEY(vk)) {
            with_modifiers(|mods| mods.counts[i].fetch_add(1, Ordering::SeqCst));
        }
        Self(vk)
    }
}

impl Drop for HeldKey {
    fn drop(&mut self) {
        if let Some(i) = modifier_index(VIRTUAL_KEY(self.0)) {
            with_modifiers(|mods| mods.counts[i].fetch_sub(1, Ordering::SeqCst));
        }
    }
}

/// 좌우 Shift, Ctrl, Alt, Win이 모두 떼어질 때까지 최대 지정 시간 동안 5ms 간격으로 확인한다.
pub fn wait_modifiers_released(timeout_ms: u32) -> bool {
    let started = Instant::now();
    let timeout = Duration::from_millis(u64::from(timeout_ms));
    loop {
        if !MODIFIERS.into_iter().any(key_held) {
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

fn replay_key_input(index: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if index & 0x100 != 0 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    keyboard_input(0, index & 0xff, flags)
}

pub(crate) fn replay_key_tap_once(index: u16) -> TapOutcome {
    let inputs = [
        replay_key_input(index, false),
        replay_key_input(index, true),
    ];
    send_tap_once(&inputs, send_inputs)
}

pub(crate) fn replay_key_up_once(index: u16) -> Result<(), SendFailure> {
    send_inputs(&[replay_key_input(index, true)])
}

/// 단계마다 취소를 확인하고, 키 누름 직전마다 `still_ok`로 대상이 아직 맞는지 확인한다.
/// 대상 확인이 실패하면 남은 키를 보내지 않고 `cancel`을 켜서 취소로 기록한다.
/// 취소, 대상 확인 실패, 송신 실패이면 누른 키를 떼고 멈춘 이유를 돌려준다.
/// Wait 중에도 취소를 확인한다. 마지막에 덜 뗀 키가 있으면 모두 떼고 중단으로 처리한다.
pub fn run(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> SendRun {
    run_with(steps, cancel, still_ok, send_inputs)
}

/// 붙여넣기 V 누름을 송신했는지와 전체 송신 결과를 알린다.
pub fn run_paste(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
) -> (bool, SendRun) {
    run_paste_with(steps, cancel, still_ok, key_held, send_inputs)
}

/// C 누름이 송신됐으면 이후 취소나 키 뗌 실패와 관계없이 클립보드를 확인해야 한다.
pub fn run_copy(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> bool {
    run_copy_with(steps, cancel, still_ok, key_held, send_inputs)
}

/// 채팅창을 열고 기존 입력을 선택한 뒤 명령을 직접 입력하고 Enter로 전송한다.
pub fn run_chat(
    text: &str,
    delay: u32,
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
) -> (ChatRun, SendRun) {
    run_chat_with(text, delay, cancel, still_ok, key_held, send_inputs)
}

fn run_chat_with(
    text: &str,
    delay: u32,
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    is_down: impl Fn(VIRTUAL_KEY) -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> (ChatRun, SendRun) {
    if text.chars().any(char::is_control)
        || exile_core::chat_macros::normalize_command(text).is_err()
    {
        return (ChatRun::Untouched, SendRun::Stopped);
    }
    let mut progress = ChatRun::Untouched;
    let result = run_inputs(
        chat_inputs(text, delay),
        cancel,
        still_ok,
        is_down,
        send,
        |vk| {
            if vk == VK_RETURN.0 {
                progress = if progress == ChatRun::Untouched {
                    ChatRun::Stranded
                } else {
                    ChatRun::Sent
                };
            }
        },
    );
    (progress, result)
}

const BLOCKED_REASON: &str = ": ERROR_ACCESS_DENIED (UIPI 가능성)";
pub(crate) const RELEASE_RETRIES: usize = 2;
pub(crate) const RELEASE_RETRY_DELAY: Duration = Duration::from_millis(15);

pub(crate) struct SendFailure {
    sent: u32,
    pub(crate) blocked: bool,
}

#[cfg(test)]
impl SendFailure {
    pub(crate) fn blocked_for_test() -> Self {
        Self {
            sent: 0,
            blocked: true,
        }
    }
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

fn send_tap_once(inputs: &[INPUT; 2], send: fn(&[INPUT]) -> Result<(), SendFailure>) -> TapOutcome {
    match send(inputs) {
        Ok(()) => TapOutcome::Complete,
        Err(SendFailure { sent: 1, blocked }) => TapOutcome::ReleaseUnconfirmed { blocked },
        Err(SendFailure { blocked, .. }) => TapOutcome::NotSent { blocked },
    }
}

fn send_tap(inputs: &[INPUT; 2], send: fn(&[INPUT]) -> Result<(), SendFailure>) -> TapOutcome {
    let outcome = send_tap_once(inputs, send);
    let TapOutcome::ReleaseUnconfirmed { blocked } = outcome else {
        return outcome;
    };
    match send(&inputs[1..]) {
        Ok(()) => TapOutcome::Complete,
        Err(failure) => TapOutcome::ReleaseUnconfirmed {
            blocked: blocked || failure.blocked,
        },
    }
}

fn retry_release(
    up: INPUT,
    mut blocked: bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> TapOutcome {
    for _ in 0..RELEASE_RETRIES {
        wait_for_release_retry();
        match send(&[up]) {
            Ok(()) => return TapOutcome::Complete,
            Err(failure) => blocked |= failure.blocked,
        }
    }
    TapOutcome::ReleaseUnconfirmed { blocked }
}

fn wait_for_release_retry() {
    #[cfg(not(test))]
    std::thread::sleep(RELEASE_RETRY_DELAY);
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
    is_down: impl Fn(VIRTUAL_KEY) -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> (bool, SendRun) {
    let mut sent_v = false;
    let on_down = |vk| sent_v |= vk == u16::from(b'V');
    let result = run_steps(steps, cancel, still_ok, is_down, send, on_down);
    (sent_v, result)
}

fn run_copy_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    is_down: impl Fn(VIRTUAL_KEY) -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> bool {
    let mut sent_c = false;
    let on_down = |vk| sent_c |= vk == VK_C.0;
    run_steps(steps, cancel, still_ok, is_down, send, on_down);
    sent_c
}

fn run_with(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
) -> SendRun {
    run_steps(steps, cancel, still_ok, |_| false, send, |_| {})
}

#[cfg(test)]
pub(crate) fn with_test_key_held(key: VIRTUAL_KEY, mut while_held: impl FnMut()) {
    assert_eq!(
        run_steps(
            &[Step::Down(key.0), Step::Up(key.0)],
            &AtomicBool::new(false),
            || true,
            |_| false,
            |_| Ok(()),
            |_| while_held(),
        ),
        SendRun::Done
    );
}

fn run_steps(
    steps: &[Step],
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    is_down: impl Fn(VIRTUAL_KEY) -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
    on_down: impl FnMut(u16),
) -> SendRun {
    run_inputs(
        steps.iter().copied().map(InputStep::Key),
        cancel,
        still_ok,
        is_down,
        send,
        on_down,
    )
}

fn run_inputs(
    steps: impl Iterator<Item = InputStep>,
    cancel: &AtomicBool,
    still_ok: impl FnMut() -> bool,
    is_down: impl Fn(VIRTUAL_KEY) -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
    on_down: impl FnMut(u16),
) -> SendRun {
    with_modifiers(|mods| {
        let Some(_guard) = mods
            .try_send()
            .filter(|_| !mods.rune_ctrl.load(Ordering::SeqCst))
        else {
            cancel.store(true, Ordering::Relaxed);
            return SendRun::Stopped;
        };
        run_sequence(steps, cancel, still_ok, is_down, send, on_down)
    })
}

fn run_sequence(
    steps: impl Iterator<Item = InputStep>,
    cancel: &AtomicBool,
    mut still_ok: impl FnMut() -> bool,
    is_down: impl Fn(VIRTUAL_KEY) -> bool,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
    mut on_down: impl FnMut(u16),
) -> SendRun {
    let mut pending = PendingKeys {
        keys: Vec::with_capacity(4),
        send,
    };
    let held = &mut pending.keys;
    let mut steps = steps.peekable();
    while let Some(step) = steps.next() {
        if cancel.load(Ordering::Relaxed) {
            return pending.release_held(false, false);
        }
        if matches!(step, InputStep::Key(Step::Down(_)) | InputStep::Unicode(_)) {
            let owns_left_ctrl = held.iter().any(|key| key.0 == VK_CONTROL.0);
            if !still_ok()
                || MODIFIERS
                    .into_iter()
                    .filter(|&key| key != VK_LCONTROL || !owns_left_ctrl)
                    .any(&is_down)
                || cancel.load(Ordering::Relaxed)
            {
                cancel.store(true, Ordering::Relaxed);
                return pending.release_held(false, false);
            }
        }
        let (vk, up) = match step {
            InputStep::Unicode(unit) => {
                let down = keyboard_input(0, unit, KEYEVENTF_UNICODE);
                let up = keyboard_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
                let mut blocked = match send_tap_once(&[down, up], send) {
                    TapOutcome::Complete => continue,
                    TapOutcome::NotSent { blocked } => return pending.release_held(blocked, false),
                    TapOutcome::ReleaseUnconfirmed { blocked } => blocked,
                };
                if let TapOutcome::ReleaseUnconfirmed {
                    blocked: still_blocked,
                } = retry_release(up, blocked, send)
                {
                    log::warn!("채팅 입력 키를 떼지 못했습니다");
                    blocked = still_blocked;
                }
                return pending.release_held(blocked, false);
            }
            InputStep::Key(Step::Down(vk)) => {
                if held.try_reserve(1).is_err() {
                    return pending.release_held(false, false);
                }
                (vk, false)
            }
            InputStep::Key(Step::Up(vk)) => (vk, true),
            InputStep::Key(Step::Wait(ms)) => {
                wait_unless_cancelled(ms, cancel);
                continue;
            }
        };
        // SendInput이 돌아오기 전에 훅이 키 상태를 복구할 수 있다.
        let pressed = (!up).then(|| HeldKey::new(vk));
        if let Err(failure) = send(&[key_input(vk, up)]) {
            let is_final_release =
                steps.peek().is_none() && up && held.len() == 1 && held[0].0 == vk;
            return pending.release_held(failure.blocked, is_final_release);
        }
        if let Some(index) = held.iter().position(|key| key.0 == vk) {
            held.remove(index);
        }
        if let Some(key) = pressed {
            held.push(key);
            on_down(vk);
        }
    }
    if !held.is_empty() {
        return pending.release_held(false, false);
    }
    SendRun::Done
}

fn wait_unless_cancelled(ms: u32, cancel: &AtomicBool) {
    let started = Instant::now();
    let duration = Duration::from_millis(u64::from(ms));
    while !cancel.load(Ordering::Relaxed) {
        let remaining = duration.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

struct PendingKeys {
    keys: Vec<HeldKey>,
    send: fn(&[INPUT]) -> Result<(), SendFailure>,
}

impl Drop for PendingKeys {
    fn drop(&mut self) {
        if !self.keys.is_empty() {
            // 대상 확인이나 진행 콜백에서 패닉이 나도 원래 패닉을 보존한다.
            crate::ffi_callback(|| {
                self.release_held(false, false);
            });
        }
    }
}

impl PendingKeys {
    fn release_held(&mut self, send_blocked: bool, is_final_release: bool) -> SendRun {
        let mut held = std::mem::take(&mut self.keys);
        let send = self.send;
        let mut blocked = send_blocked;
        held.reverse();
        for attempt in 0..=RELEASE_RETRIES {
            if held.is_empty() {
                break;
            }
            if attempt > 0 {
                wait_for_release_retry();
            }
            held.retain(|key| match send(&[key_input(key.0, true)]) {
                Ok(()) => false,
                Err(failure) => {
                    blocked |= failure.blocked;
                    true
                }
            });
        }
        if is_final_release && held.is_empty() {
            return SendRun::Done;
        }
        for HeldKey(vk) in held {
            log::warn!("SendInput 재시도 후에도 키 뗌을 확인하지 못했습니다 (VK {vk:#04x})");
        }
        warn_if_blocked(blocked);
        if blocked {
            SendRun::Blocked
        } else {
            SendRun::Stopped
        }
    }
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
