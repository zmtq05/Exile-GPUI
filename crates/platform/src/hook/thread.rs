//! `WH_KEYBOARD_LL` 훅 스레드. 판정은 `Dispatcher`가 하고 이 모듈은 Win32 배선만 맡는다.
//!
//! 콜백 상태는 훅 스레드의 `thread_local!`에만 있다. 콜백은 할당하거나 기다리지 않는다.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use exile_core::input::Bindings;
use exile_core::settings::Timing;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetMessageW,
    GetWindowThreadProcessId, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, KillTimer, LLKHF_EXTENDED,
    LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_APP,
    WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_TIMER,
};

use super::dispatch::{Dispatcher, HookEvent, HookStats, KeyEvent, emit};
use crate::{Hwnd, INPUT_MARK};

const WM_SET_DEBUG: u32 = WM_APP + 1;
const WM_SIMULATE_LOSS: u32 = WM_APP + 2;

const WATCHDOG_PERIOD_MS: u32 = 1000;
const SILENCE_LIMIT_MS: u32 = 10_000;
const CHANNEL_CAPACITY: usize = 1024;

/// 훅이 지켜볼 게임 프로세스.
#[derive(Clone, Copy, Debug)]
pub struct GameTarget {
    pub pid: u32,
    pub hwnd: Hwnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub last_event_ms: u32,
    pub overflow: u32,
    pub reinstalls: u32,
    /// 마지막 설치 실패의 `GetLastError`. 실패한 적이 없으면 `None`.
    pub last_install_error: Option<u32>,
}

/// `GetTickCount`(32비트 밀리초). 차이는 `wrapping_sub`로 구한다.
pub fn tick_ms() -> u32 {
    // SAFETY: 인자가 없다.
    unsafe { GetTickCount() }
}

pub struct HookThread;

pub struct HookHandle {
    thread_id: u32,
    stats: Arc<HookStats>,
    join: JoinHandle<()>,
    stopping: AtomicBool,
}

/// 훅 스레드 안에서만 쓰는 상태.
struct State {
    dispatcher: Dispatcher,
    tx: async_channel::Sender<HookEvent>,
    stats: Arc<HookStats>,
    target_pid: u32,
    game_foreground: bool,
    debug: bool,
    hook: Option<HHOOK>,
    /// 설치 실패 뒤 다음 감시 주기에 다시 시도해야 하는지.
    retry_install: bool,
    last_reinstall_ms: u32,
    win_event: HWINEVENTHOOK,
    watchdog_timer: usize,
    deadline_timer: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

impl HookThread {
    /// 훅 스레드를 시작한다. 첫 훅 설치가 실패하면 `Err`.
    pub fn start(
        target: GameTarget,
        tables: [Bindings; 3],
        timing: &Timing,
    ) -> std::io::Result<(HookHandle, async_channel::Receiver<HookEvent>)> {
        let (tx, rx) = async_channel::bounded(CHANNEL_CAPACITY);
        let stats = Arc::new(HookStats::default());
        let dispatcher = Dispatcher::new(tables, timing.long_press_ms, timing.omni_long_press_ms);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<std::io::Result<u32>>();
        let thread_stats = Arc::clone(&stats);
        let join = std::thread::Builder::new()
            .name("exile-key-hook".into())
            .spawn(move || run(target, dispatcher, tx, thread_stats, ready_tx))?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok((
                HookHandle {
                    thread_id,
                    stats,
                    join,
                    stopping: AtomicBool::new(false),
                },
                rx,
            )),
            Ok(Err(e)) => {
                let _ = join.join();
                Err(e)
            }
            Err(_) => {
                let _ = join.join();
                Err(std::io::Error::other("훅 스레드가 준비 신호 없이 끝났다"))
            }
        }
    }
}

impl HookHandle {
    pub fn set_debug(&self, on: bool) {
        self.post(WM_SET_DEBUG, WPARAM(on as usize));
    }

    pub fn stats(&self) -> StatsSnapshot {
        let error = self.stats.last_install_error.load(Ordering::Relaxed);
        StatsSnapshot {
            last_event_ms: self.stats.last_event_ms.load(Ordering::Relaxed),
            overflow: self.stats.overflow.load(Ordering::Relaxed),
            reinstalls: self.stats.reinstalls.load(Ordering::Relaxed),
            last_install_error: (error != 0).then_some(error),
        }
    }

    /// 훅을 떼고 다시 걸지 않는다. 감시 타이머가 되살리는지 확인하는 시험용이다.
    pub fn simulate_hook_loss(&self) {
        self.post(WM_SIMULATE_LOSS, WPARAM(0));
    }

    /// 새 입력을 멈추도록 요청한다. 반복 요청도 안전하다.
    pub fn request_stop(&self) {
        if !self.stopping.swap(true, Ordering::Relaxed) {
            self.post(WM_QUIT, WPARAM(0));
        }
    }

    pub fn join(self) -> std::thread::Result<()> {
        self.join.join()
    }

    /// 스레드를 끝내고 기다린다. 스레드가 패닉했으면 `Err`.
    pub fn stop(self) -> std::thread::Result<()> {
        self.request_stop();
        self.join()
    }

    fn post(&self, message: u32, wparam: WPARAM) {
        // SAFETY: 일반 인자. 스레드가 이미 끝났으면 실패할 뿐이다.
        if let Err(e) = unsafe { PostThreadMessageW(self.thread_id, message, wparam, LPARAM(0)) } {
            log::warn!("훅 스레드에 메시지를 보내지 못했다: {e}");
        }
    }
}

fn run(
    target: GameTarget,
    dispatcher: Dispatcher,
    tx: async_channel::Sender<HookEvent>,
    stats: Arc<HookStats>,
    ready: std::sync::mpsc::Sender<std::io::Result<u32>>,
) {
    // SAFETY: 현재 스레드의 의사 핸들이다.
    if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } {
        log::warn!("훅 스레드 우선순위를 올리지 못했다: {e}");
    }
    // 메시지 큐를 먼저 만들어 `start`가 돌아온 직후의 `PostThreadMessageW`가 사라지지 않게 한다.
    let mut msg = MSG::default();
    // SAFETY: `msg`는 쓸 수 있는 자리다.
    let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };

    let foreground = crate::game::foreground_pid() == Some(target.pid);
    stats.last_event_ms.store(tick_ms(), Ordering::Relaxed);
    let mut state = State {
        dispatcher,
        tx,
        stats,
        target_pid: target.pid,
        game_foreground: foreground,
        debug: false,
        hook: None,
        retry_install: false,
        last_reinstall_ms: tick_ms(),
        win_event: HWINEVENTHOOK::default(),
        watchdog_timer: 0,
        deadline_timer: 0,
    };
    match install_hook() {
        Ok(hook) => state.hook = Some(hook),
        Err(e) => {
            let _ = ready.send(Err(std::io::Error::other(e)));
            return;
        }
    }
    // SAFETY: 콜백은 이 스레드의 메시지 루프에서만 불리고, 스레드 지역 상태만 만진다.
    state.win_event = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if state.win_event.is_invalid() {
        log::warn!("전경 창 이벤트 훅을 걸지 못했다");
    }
    // SAFETY: 창 없는 스레드 타이머. 만료는 `WM_TIMER` 메시지로 온다.
    state.watchdog_timer = unsafe { SetTimer(None, 0, WATCHDOG_PERIOD_MS, None) };
    STATE.with(|s| *s.borrow_mut() = Some(state));
    // SAFETY: 인자가 없다.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));

    loop {
        // SAFETY: `msg`는 쓸 수 있는 자리다. 훅과 이벤트 콜백이 이 호출 안에서 불린다.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            break;
        }
        match msg.message {
            WM_TIMER => on_timer(msg.wParam.0),
            WM_SET_DEBUG => with_state(|s| s.debug = msg.wParam.0 != 0),
            WM_SIMULATE_LOSS => with_state(|s| {
                if let Some(hook) = s.hook.take() {
                    // SAFETY: 우리가 건 훅이다.
                    let _ = unsafe { UnhookWindowsHookEx(hook) };
                }
                s.retry_install = false;
            }),
            WM_QUIT => break,
            _ => {
                // SAFETY: `GetMessageW`가 채운 메시지다.
                unsafe { DispatchMessageW(&msg) };
            }
        }
    }

    // 상태를 걷어 정리한다. 송신자도 여기서 닫혀 수신 쪽이 끝을 안다.
    if let Some(mut s) = STATE.with(|s| s.borrow_mut().take()) {
        // SAFETY: 모두 우리가 만든 핸들이고 한 번만 해제한다.
        unsafe {
            if let Some(hook) = s.hook.take() {
                let _ = UnhookWindowsHookEx(hook);
            }
            if !s.win_event.is_invalid() {
                let _ = UnhookWinEvent(s.win_event);
            }
            let _ = KillTimer(None, s.watchdog_timer);
            if s.deadline_timer != 0 {
                let _ = KillTimer(None, s.deadline_timer);
            }
        }
    }
}

fn install_hook() -> windows::core::Result<HHOOK> {
    // SAFETY: 일반 인자.
    let module = unsafe { GetModuleHandleW(None) }?;
    // SAFETY: `keyboard_proc`는 이 스레드의 메시지 루프에서 불리는 `extern "system"` 함수다.
    unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(keyboard_proc),
            Some(HINSTANCE(module.0)),
            0,
        )
    }
}

/// 상태가 있고 빌려 쓸 수 있을 때만 `f`를 부른다.
fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut guard) = s.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            f(state);
        }
    });
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let consumed = code == HC_ACTION as i32
        && catch_unwind(AssertUnwindSafe(|| handle_key(wparam, lparam))).unwrap_or(false);
    if consumed {
        return LRESULT(1);
    }
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// 키 하나를 판정한다. 막아야 하면 `true`.
fn handle_key(wparam: WPARAM, lparam: LPARAM) -> bool {
    // SAFETY: `WH_KEYBOARD_LL`의 `HC_ACTION`에서 `lparam`은 유효한 `KBDLLHOOKSTRUCT`를 가리킨다.
    let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let message = wparam.0 as u32;
    let extended = kb.flags.0 & LLKHF_EXTENDED.0 != 0;
    let event = KeyEvent {
        index: kb.scanCode as u16 | if extended { 0x100 } else { 0 },
        pressed: message == WM_KEYDOWN || message == WM_SYSKEYDOWN,
        time: kb.time,
        injected: kb.flags.0 & LLKHF_INJECTED.0 != 0,
        ours: kb.dwExtraInfo == INPUT_MARK,
    };
    STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        state
            .stats
            .last_event_ms
            .store(tick_ms(), Ordering::Relaxed);
        let Some(verdict) = state.dispatcher.on_key(event, state.game_foreground) else {
            return false;
        };
        if let Some(action) = verdict.action {
            emit(&state.tx, HookEvent::Action(action), &state.stats);
        }
        if state.debug {
            emit(&state.tx, HookEvent::Record(verdict.record), &state.stats);
        }
        rearm_deadline(state);
        verdict.consume
    })
}

/// 가장 이른 기한에 맞춰 스레드 타이머를 다시 건다. 이미 지났으면 바로 `on_deadline`을 부른다.
fn rearm_deadline(state: &mut State) {
    let mut now = tick_ms();
    if let Some(deadline) = state.dispatcher.next_deadline(now)
        && deadline.wrapping_sub(now) as i32 <= 0
    {
        let State {
            dispatcher,
            tx,
            stats,
            ..
        } = state;
        dispatcher.on_deadline(now, |a| emit(tx, HookEvent::Action(a), stats));
        now = tick_ms();
    }
    match state.dispatcher.next_deadline(now) {
        Some(deadline) => {
            let delay = (deadline.wrapping_sub(now) as i32).max(1) as u32;
            // SAFETY: 같은 id를 넘기면 기존 타이머를 바꾼다. 처음엔 0이라 새로 만든다.
            let id = unsafe { SetTimer(None, state.deadline_timer, delay, None) };
            if id != 0 {
                state.deadline_timer = id;
            }
        }
        None => {
            if state.deadline_timer != 0 {
                // SAFETY: 우리가 만든 타이머다.
                let _ = unsafe { KillTimer(None, state.deadline_timer) };
                state.deadline_timer = 0;
            }
        }
    }
}

fn on_timer(id: usize) {
    with_state(|s| {
        if id == s.deadline_timer {
            let now = tick_ms();
            let State {
                dispatcher,
                tx,
                stats,
                ..
            } = s;
            dispatcher.on_deadline(now, |a| emit(tx, HookEvent::Action(a), stats));
            rearm_deadline(s);
        } else if id == s.watchdog_timer {
            watchdog(s);
        }
    });
}

/// 마지막 입력 후 10초라는 원래 규칙만 쓰면 재설치 직후에도 곧바로 또 걸리므로, 마지막 재설치 시각도 함께 봐서 둘 중 더 최근 것으로부터 10초가 지났을 때만 다시 건다.
fn watchdog(s: &mut State) {
    if !s.game_foreground {
        return;
    }
    let now = tick_ms();
    let last = s.stats.last_event_ms.load(Ordering::Relaxed);
    let quiet = now
        .wrapping_sub(last)
        .min(now.wrapping_sub(s.last_reinstall_ms));
    if s.retry_install || quiet >= SILENCE_LIMIT_MS {
        reinstall(s);
    }
}

/// 훅을 떼고 다시 건다. 성공하면 판정 상태를 비우고 `reinstalls`를 올린다. 실패하면 오류를 남기고
/// 다음 감시 주기에 다시 시도한다.
fn reinstall(s: &mut State) {
    if let Some(hook) = s.hook.take() {
        // SAFETY: 우리가 건 훅이다.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }
    s.last_reinstall_ms = tick_ms();
    match install_hook() {
        Ok(hook) => {
            s.hook = Some(hook);
            s.retry_install = false;
            s.dispatcher.reset();
            s.stats.reinstalls.fetch_add(1, Ordering::Relaxed);
        }
        Err(e) => {
            // Win32 오류는 `HRESULT_FROM_WIN32`로 감싸여 있어 아래 16비트가 `GetLastError` 값이다.
            let code = e.code().0 as u32 & 0xFFFF;
            s.stats.last_install_error.store(code, Ordering::Relaxed);
            s.retry_install = true;
            log::warn!("키 훅 설치 실패: {e}");
        }
    }
}

unsafe extern "system" fn foreground_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let _ = catch_unwind(|| {
        let mut pid = 0u32;
        if !hwnd.is_invalid() {
            // SAFETY: 잘못된 창이어도 안전하다. `pid`는 쓸 수 있는 자리다.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        }
        with_state(|s| {
            let game = pid != 0 && pid == s.target_pid;
            if game == s.game_foreground {
                // 같은 프로세스의 다른 창이나 포커스 복귀: 판정 중인 상태를 건드리지 않는다.
                return;
            }
            s.game_foreground = game;
            s.dispatcher.reset();
            rearm_deadline(s);
            emit(&s.tx, HookEvent::Foreground(game), &s.stats);
            if game {
                reinstall(s);
            }
        });
    });
}
