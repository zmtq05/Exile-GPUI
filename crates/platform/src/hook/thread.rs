//! 키보드와 마우스 훅 스레드. 키 판정은 `Dispatcher`가 맡는다.
//!
//! 콜백 상태는 훅 스레드의 `thread_local!`에만 있다. 콜백은 할당하거나 기다리지 않는다.
//! `set_mode`는 다음 키부터 원자적으로 표를 바꾼다. 마우스 훅은 이 스레드에서 관리한다.
//! 트리·휠 모드의 종료는 UI를 기다리지 않으며 막은 입력의 뗌도 막는다.
//! 휠은 설정 간격으로만 보내고, 막힌 휠까지 포함한 마지막 휠 또는 진입 뒤 10초면 종료한다.
//! 모드와 세대 번호를 하나의 원자 값에 저장해 빠른 재진입과 이전 세션의 종료를 구별한다.
//! 휠 진입 세대도 같은 값에 남겨 중간 모드를 관측하지 못해도 이전 omni 판정을 취소한다.
//! 게임이 이미 배경일 때의 마우스 입력과 다른 창 사이의 전경 알림은 전달하며, 실제 게임 전경 손실만 종료한다.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{ActionKey, ActionPhase, Bindings, Mode, OmniProfile};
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
    LLKHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT,
    WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEWHEEL, WM_QUIT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN,
};

use super::dispatch::{Dispatcher, HookEvent, HookStats, KeyEvent, emit};
use super::wheel::{MouseButton, TreeMouse, WheelGate};
use crate::{Hwnd, INPUT_MARK, PhysicalRect};

const WM_SET_DEBUG: u32 = WM_APP + 1;
const WM_SIMULATE_LOSS: u32 = WM_APP + 2;
const WM_SET_MODE: u32 = WM_APP + 3;
const WM_SIMULATE_FOREGROUND: u32 = WM_APP + 4;
const WM_SYNC_ITEM_MENU: u32 = WM_APP + 5;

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
    pub mouse_hook_installed: bool,
    pub wheel_active: bool,
}

/// 설치 결과를 통계에 남긴다. 실패는 오류 코드, 성공은 0(오류 없음)으로 현재 상태를 나타낸다.
fn record_key_install(stats: &HookStats, error: Option<u32>) {
    stats
        .last_install_error
        .store(error.unwrap_or(0), Ordering::Relaxed);
}

fn snapshot(stats: &HookStats) -> StatsSnapshot {
    let error = stats.last_install_error.load(Ordering::Relaxed);
    let mouse_state = stats.mouse_state.load(Ordering::Acquire);
    StatsSnapshot {
        last_event_ms: stats.last_event_ms.load(Ordering::Relaxed),
        overflow: stats.overflow.load(Ordering::Relaxed),
        reinstalls: stats.reinstalls.load(Ordering::Relaxed),
        last_install_error: (error != 0).then_some(error),
        mouse_hook_installed: mouse_state & 1 != 0,
        wheel_active: mouse_state & 2 != 0,
    }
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
    controls: Arc<Controls>,
}

/// UI와 훅 스레드 사이에서 독립적으로 바꿀 수 있는 입력 설정.
struct Controls {
    mode: AtomicU64,
    omni_profile: AtomicU8,
    // Separate publications: moving the mouse hit box never races a digit.
    digits: AtomicU64,
    popup: RwLock<Option<(PhysicalRect, bool)>>,
    item_menu: ItemMenuWatch,
}

impl Controls {
    fn publish_digits(&self, count: u8, generation: u64) {
        assert!(generation <= u64::MAX >> 4);
        self.digits.store(
            (generation << 4) | u64::from(count.min(9)),
            Ordering::Release,
        );
    }

    fn omni_profile(&self) -> OmniProfile {
        if self.omni_profile.load(Ordering::Relaxed) == OmniProfile::ShortLong as u8 {
            OmniProfile::ShortLong
        } else {
            OmniProfile::Immediate
        }
    }
}

/// 앱이 준비 요청과 관찰을 쓰고, 훅 스레드가 그 요청 ID의 설치 결과를 게시한다.
#[derive(Default)]
struct ItemMenuWatch {
    requested: AtomicU64,
    ready: AtomicU64,
    failed: AtomicU64,
    id: AtomicU64,
    origin: AtomicU64,
    size: AtomicU64,
}

impl ItemMenuWatch {
    fn id(&self) -> u64 {
        self.id.load(Ordering::SeqCst)
    }

    fn prepare(&self, id: u64) {
        debug_assert_ne!(id, 0);
        self.requested.store(id, Ordering::Release);
    }

    fn prepared(&self, id: u64) -> Option<bool> {
        if self.ready.load(Ordering::Acquire) == id {
            Some(true)
        } else if self.failed.load(Ordering::Acquire) == id {
            Some(false)
        } else {
            None
        }
    }

    fn activate(&self, id: u64, rect: PhysicalRect) {
        debug_assert_ne!(id, 0);
        debug_assert_eq!(self.id(), 0);
        self.origin.store(
            u64::from(rect.x as u32) << 32 | u64::from(rect.y as u32),
            Ordering::SeqCst,
        );
        self.size.store(
            u64::from(rect.width) << 32 | u64::from(rect.height),
            Ordering::SeqCst,
        );
        self.id.store(id, Ordering::SeqCst);
    }

    fn clear(&self) -> bool {
        self.id.store(0, Ordering::SeqCst);
        self.requested.swap(0, Ordering::AcqRel) != 0
    }

    fn outside(&self, point: PhysicalPoint) -> Option<u64> {
        // 사각형은 ID가 꺼져 있을 때만 쓴다. 서로 다른 창의 값을 섞지 않는다.
        let id = self.id();
        if id == 0 {
            return None;
        }
        let origin = self.origin.load(Ordering::SeqCst);
        let size = self.size.load(Ordering::SeqCst);
        if id != self.id() {
            return None;
        }
        let rect = PhysicalRect {
            x: (origin >> 32) as i32,
            y: origin as i32,
            width: (size >> 32) as u32,
            height: size as u32,
        };
        (!rect.contains(point)).then_some(id)
    }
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
    controls: Arc<Controls>,
    seen_wheel_epoch: u32,
    mouse_hook: Option<HHOOK>,
    unhook_mouse: fn(HHOOK),
    tree_mouse: TreeMouse,
    wheel: Option<WheelGate>,
    wheel_token: u64,
    wheel_throttle_ms: u32,
    // Last coherent hit box; a concurrent placement must not make an
    // unrelated wheel outside the popup suddenly pass through.
    popup: Option<(PhysicalRect, bool)>,
}

impl State {
    /// 키와 타이머는 현재 모드만 아니라 마지막으로 관측한 뒤의 휠 진입도 반영한다.
    fn observe_mode(&mut self) -> u64 {
        let token = self.controls.mode.load(Ordering::Acquire);
        let epoch = wheel_epoch(token);
        if self.seen_wheel_epoch != epoch {
            self.seen_wheel_epoch = epoch;
            self.dispatcher.cancel_omni();
        }
        token
    }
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
        let controls = Arc::new(Controls {
            mode: AtomicU64::new(Mode::Default as u64),
            omni_profile: AtomicU8::new(OmniProfile::Immediate as u8),
            digits: AtomicU64::default(),
            popup: RwLock::default(),
            item_menu: ItemMenuWatch::default(),
        });
        let thread_controls = Arc::clone(&controls);
        let wheel_throttle_ms = timing.wheel_throttle_ms;
        let join = std::thread::Builder::new()
            .name("exile-key-hook".into())
            .spawn(move || {
                run(
                    target,
                    dispatcher,
                    tx,
                    thread_stats,
                    ready_tx,
                    thread_controls,
                    wheel_throttle_ms,
                )
            })?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok((
                HookHandle {
                    thread_id,
                    stats,
                    join,
                    stopping: AtomicBool::new(false),
                    controls,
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
    pub fn set_acquire_digits(&self, count: u8, generation: u64) {
        self.controls.publish_digits(count, generation);
    }

    pub fn set_acquire_rect(&self, popup: Option<(PhysicalRect, bool)>) {
        if *self.controls.popup.read().expect("popup rect") != popup {
            *self.controls.popup.write().expect("popup rect") = popup;
        }
    }

    /// 숨겨진 메뉴의 ID로 마우스 훅 설치를 요청한다. 아직 입력을 관찰하지 않는다.
    pub fn prepare_item_menu(&self, id: u64) {
        self.controls.item_menu.prepare(id);
        self.post(WM_SYNC_ITEM_MENU, WPARAM(0));
    }

    /// `None`은 대기, `Some(false)`는 해당 창의 설치 실패다.
    pub fn item_menu_mouse_prepared(&self, id: u64) -> Option<bool> {
        self.controls.item_menu.prepared(id)
    }

    /// 설치 확인과 숨겨진 창의 배치를 끝낸 뒤, 표시 직전에 관찰을 켠다.
    pub fn activate_item_menu(&self, id: u64, rect: PhysicalRect) {
        self.controls.item_menu.activate(id, rect);
    }

    /// 숨겨진 창의 준비 취소와 보였던 창의 관찰 종료에 모두 쓴다.
    pub fn clear_item_menu(&self) {
        if self.controls.item_menu.clear() {
            self.post(WM_SYNC_ITEM_MENU, WPARAM(0));
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        let token = store_mode(&self.controls.mode, mode);
        self.post(WM_SET_MODE, WPARAM(token as usize));
    }

    pub fn mode(&self) -> Mode {
        load_mode(&self.controls.mode)
    }

    pub fn mode_ticket(&self) -> u64 {
        self.controls.mode.load(Ordering::Acquire)
    }

    /// 기본 모드에서 감지한 뒤 종료 키나 다른 모드 전환이 없을 때만 진입한다.
    pub fn enter_tree(&self, ticket: u64) -> bool {
        let next = next_token(ticket, Mode::Tree);
        if mode_from_token(ticket) != Mode::Default
            || self
                .controls
                .mode
                .compare_exchange(ticket, next, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return false;
        }
        self.post(WM_SET_MODE, WPARAM(next as usize));
        true
    }

    /// 다음 새 omni 누름부터 적용한다. 이미 눌린 키의 판정은 바꾸지 않는다.
    pub fn set_omni_profile(&self, profile: OmniProfile) {
        self.controls
            .omni_profile
            .store(profile as u8, Ordering::Relaxed);
    }

    pub fn simulate_foreground(&self, on: bool) {
        self.post(WM_SIMULATE_FOREGROUND, WPARAM(on as usize));
    }

    pub fn set_debug(&self, on: bool) {
        self.post(WM_SET_DEBUG, WPARAM(on as usize));
    }

    pub fn stats(&self) -> StatsSnapshot {
        snapshot(&self.stats)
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
    controls: Arc<Controls>,
    wheel_throttle_ms: u32,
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
        controls,
        seen_wheel_epoch: 0,
        mouse_hook: None,
        unhook_mouse,
        tree_mouse: TreeMouse::default(),
        wheel: None,
        wheel_token: 0,
        wheel_throttle_ms,
        popup: None,
    };
    match install_hook() {
        Ok(hook) => {
            state.hook = Some(hook);
            state.dispatcher.sync_modifiers(physical_modifier_sides());
        }
        Err(e) => {
            let _ = ready.send(Err(std::io::Error::from_raw_os_error(e.code().0 & 0xffff)));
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
            WM_SET_MODE => with_state(|s| {
                if s.controls.mode.load(Ordering::Acquire) as usize == msg.wParam.0 {
                    sync_mode(s);
                }
            }),
            WM_SYNC_ITEM_MENU => with_state(sync_mode),
            WM_SIMULATE_FOREGROUND => with_state(|s| set_foreground(s, msg.wParam.0 != 0)),
            WM_SIMULATE_LOSS => with_state(|s| {
                if let Some(hook) = s.hook.take() {
                    // SAFETY: 우리가 건 훅이다.
                    let _ = unsafe { UnhookWindowsHookEx(hook) };
                }
                remove_mouse_hook(s);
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
            if let Some(hook) = s.mouse_hook.take() {
                (s.unhook_mouse)(hook);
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

fn physical_modifier_sides() -> [u8; 4] {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU,
        VK_RSHIFT, VK_RWIN,
    };
    [
        (VK_LCONTROL, VK_RCONTROL),
        (VK_LSHIFT, VK_RSHIFT),
        (VK_LMENU, VK_RMENU),
        (VK_LWIN, VK_RWIN),
    ]
    .map(|(left, right)| unsafe {
        u8::from(GetAsyncKeyState(left.0.into()) < 0)
            | (u8::from(GetAsyncKeyState(right.0.into()) < 0) << 1)
    })
}

fn mode_from_token(token: u64) -> Mode {
    match token as u8 {
        n if n == Mode::Tree as u8 => Mode::Tree,
        n if n == Mode::Wheel as u8 => Mode::Wheel,
        _ => Mode::Default,
    }
}

fn load_mode(mode: &AtomicU64) -> Mode {
    mode_from_token(mode.load(Ordering::Acquire))
}

fn wheel_epoch(token: u64) -> u32 {
    (token >> 32) as u32
}

fn next_token(token: u64, mode: Mode) -> u64 {
    // 하위 32비트는 모드(8비트)와 갱신 번호, 상위 32비트는 휠 진입 세대다.
    let mode_token = ((token as u32).wrapping_add(0x100) & !0xFF) | mode as u32;
    let epoch = wheel_epoch(token).wrapping_add(u32::from(mode == Mode::Wheel));
    (u64::from(epoch) << 32) | u64::from(mode_token)
}

fn store_mode(mode: &AtomicU64, value: Mode) -> u64 {
    let old = mode
        .try_update(Ordering::AcqRel, Ordering::Acquire, |token| {
            Some(next_token(token, value))
        })
        .expect("모드 갱신은 항상 허용한다");
    next_token(old, value)
}

fn publish_mouse_state(s: &State) {
    let bits = u8::from(s.mouse_hook.is_some()) | (u8::from(s.wheel.is_some()) << 1);
    s.stats.mouse_state.store(bits, Ordering::Release);
}

fn unhook_mouse(hook: HHOOK) {
    // SAFETY: 이 스레드가 설치한 훅을 한 번만 해제한다.
    let _ = unsafe { UnhookWindowsHookEx(hook) };
}

fn item_menu_needs_mouse(s: &State) -> bool {
    s.controls.item_menu.requested.load(Ordering::Acquire) != 0
}

fn remove_mouse_hook(s: &mut State) {
    if !s.tree_mouse.needs_hook(Mode::Default)
        && let Some(hook) = s.mouse_hook.take()
    {
        s.controls.item_menu.ready.store(0, Ordering::Release);
        (s.unhook_mouse)(hook);
    }
    publish_mouse_state(s);
}

fn install_mouse_hook() -> windows::core::Result<HHOOK> {
    // SAFETY: 콜백은 훅 스레드의 메시지 루프에서 실행한다.
    unsafe { GetModuleHandleW(None) }.and_then(|module| unsafe {
        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), Some(HINSTANCE(module.0)), 0)
    })
}

fn finish_mouse_install(s: &mut State, token: u64, result: windows::core::Result<HHOOK>) {
    match result {
        Ok(hook) => s.mouse_hook = Some(hook),
        Err(e) => {
            log::warn!("마우스 훅 설치 실패: {e}");
            if mode_from_token(token) == Mode::Tree {
                end_mode(s, token);
                return;
            }
        }
    }
    publish_mouse_state(s);
}

fn sync_mode(s: &mut State) {
    sync_mode_at(s, tick_ms(), install_mouse_hook);
}

fn refresh_wheel(s: &mut State, token: u64, now: u32) {
    if s.wheel.is_none() || s.wheel_token != token {
        s.wheel = Some(WheelGate::new(s.wheel_throttle_ms, now));
        s.wheel_token = token;
        publish_mouse_state(s);
    }
}

fn sync_mode_at(s: &mut State, now: u32, install: impl FnOnce() -> windows::core::Result<HHOOK>) {
    let token = s.observe_mode();
    let mode = mode_from_token(token);
    let menu_id = s.controls.item_menu.requested.load(Ordering::Acquire);
    let prepared = if menu_id != 0 {
        s.controls.item_menu.prepared(menu_id)
    } else {
        None
    };
    let menu_needs_mouse = menu_id != 0 && prepared != Some(false);
    if mode == Mode::Wheel {
        if s.wheel_token != token && !menu_needs_mouse {
            remove_mouse_hook(s);
        }
        refresh_wheel(s, token, now);
    } else {
        s.wheel = None;
    }
    if !s.tree_mouse.needs_hook(mode) && !menu_needs_mouse {
        remove_mouse_hook(s);
    } else if s.mouse_hook.is_none() {
        finish_mouse_install(s, token, install());
    } else {
        publish_mouse_state(s);
    }
    if menu_needs_mouse && prepared.is_none() {
        // 설치 중 다른 요청이 올라와도 시작할 때 관측한 ID에만 응답한다.
        let menu = &s.controls.item_menu;
        let result = if s.mouse_hook.is_some() {
            &menu.ready
        } else {
            &menu.failed
        };
        result.store(menu_id, Ordering::Release);
    }
}

fn end_mode(s: &mut State, token: u64) {
    let mode = mode_from_token(token);
    if mode == Mode::Default
        || s.controls
            .mode
            .compare_exchange(
                token,
                next_token(token, Mode::Default),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
    {
        return;
    }
    s.wheel = None;
    if item_menu_needs_mouse(s) {
        publish_mouse_state(s);
    } else {
        remove_mouse_hook(s);
    }
    emit(&s.tx, HookEvent::ModeEnded(mode), &s.stats);
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let consumed = code == HC_ACTION as i32
        && catch_unwind(AssertUnwindSafe(|| handle_mouse(wparam, lparam))).unwrap_or(false);
    if consumed {
        return LRESULT(1);
    }
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn handle_mouse(wparam: WPARAM, lparam: LPARAM) -> bool {
    // SAFETY: WH_MOUSE_LL의 HC_ACTION은 유효한 구조체를 준다.
    let mouse = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
    if mouse.dwExtraInfo == INPUT_MARK {
        return false;
    }
    let mut consumed = false;
    with_state(|s| {
        let message = wparam.0 as u32;
        if message == WM_LBUTTONDOWN
            && s.game_foreground
            && let Some(id) = s.controls.item_menu.outside(PhysicalPoint {
                x: mouse.pt.x,
                y: mouse.pt.y,
            })
        {
            emit(&s.tx, HookEvent::DismissItemMenu { id }, &s.stats);
        }
        let token = s.observe_mode();
        let mode = mode_from_token(token);
        if let Some((button, down)) = match message {
            WM_RBUTTONDOWN => Some((MouseButton::Right, true)),
            WM_RBUTTONUP => Some((MouseButton::Right, false)),
            WM_MBUTTONDOWN => Some((MouseButton::Middle, true)),
            WM_MBUTTONUP => Some((MouseButton::Middle, false)),
            _ => None,
        } {
            let (blocked, event) = s.tree_mouse.on_button(
                button,
                down,
                mode == Mode::Tree && s.game_foreground,
                PhysicalPoint {
                    x: mouse.pt.x,
                    y: mouse.pt.y,
                },
            );
            if blocked {
                consumed = true;
                s.stats.last_event_ms.store(tick_ms(), Ordering::Relaxed);
                if let Some(event) = event {
                    emit(&s.tx, HookEvent::Mouse(event), &s.stats);
                }
                if !down
                    && !s.tree_mouse.needs_hook(load_mode(&s.controls.mode))
                    && !item_menu_needs_mouse(s)
                {
                    remove_mouse_hook(s);
                }
                return;
            }
        }
        if mode != Mode::Wheel {
            return;
        }
        if !s.game_foreground {
            return;
        }
        s.stats.last_event_ms.store(tick_ms(), Ordering::Relaxed);
        refresh_wheel(s, token, tick_ms());
        if matches!(message, WM_MOUSEWHEEL | WM_LBUTTONDOWN) {
            if let Ok(popup) = s.controls.popup.try_read() {
                s.popup = *popup;
            }
            if let Some((rect, overflow)) = s.popup
                && (overflow || message == WM_LBUTTONDOWN)
                && (0..i64::from(rect.width)).contains(&(i64::from(mouse.pt.x) - i64::from(rect.x)))
                && (0..i64::from(rect.height))
                    .contains(&(i64::from(mouse.pt.y) - i64::from(rect.y)))
            {
                return;
            }
        }
        match message {
            WM_MOUSEWHEEL => {
                consumed = true;
                let up = (mouse.mouseData >> 16) as u16 as i16 > 0;
                if let Some(event) = s
                    .wheel
                    .as_mut()
                    .and_then(|gate| gate.on_wheel(up, tick_ms()))
                {
                    emit(&s.tx, HookEvent::Mouse(event), &s.stats);
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => end_mode(s, token),
            _ => {}
        }
    });
    consumed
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
        && catch_unwind(AssertUnwindSafe(|| {
            handle_key(wparam, lparam, rearm_deadline)
        }))
        .unwrap_or(false);
    if consumed {
        return LRESULT(1);
    }
    // SAFETY: 받은 인자를 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// 키 하나를 판정한다. 막아야 하면 `true`.
fn handle_key(wparam: WPARAM, lparam: LPARAM, rearm: impl FnOnce(&mut State)) -> bool {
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
        let token = state.observe_mode();
        let mode = mode_from_token(token);
        let profile = state.controls.omni_profile();
        if (2..=10).contains(&event.index) && event.pressed {
            // A new down observes the current complete (count, generation)
            // pair, not a queued UI message. Releases keep their original latch.
            let digits = state.controls.digits.load(Ordering::Acquire);
            state
                .dispatcher
                .set_acquire_digits((digits & 15) as u8, digits >> 4);
        }
        // Esc의 첫 누름은 다른 모드의 키 대응표보다 보이는 메뉴가 우선한다.
        let menu_id = if state.game_foreground && event.pressed && event.index == 0x01 {
            state.controls.item_menu.id()
        } else {
            0
        };
        let verdict = if menu_id != 0
            && let Some(verdict) = state.dispatcher.pass_menu_escape(event)
        {
            emit(
                &state.tx,
                HookEvent::DismissItemMenu { id: menu_id },
                &state.stats,
            );
            Some(verdict)
        } else {
            state
                .dispatcher
                .on_key(event, state.game_foreground, mode, profile)
        };
        let Some(verdict) = verdict else {
            return false;
        };
        if mode == Mode::Default
            && state.game_foreground
            && event.pressed
            && !verdict.consume
            && state.dispatcher.tree_close_key(event.index)
        {
            // 게임으로 통과하는 종료 키도 아직 표시되지 않은 트리의 진입 표를 만료시킨다.
            if let Err(newer) = state.controls.mode.compare_exchange(
                token,
                next_token(token, Mode::Default),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) && mode_from_token(newer) == Mode::Tree
            {
                end_mode(state, newer);
            }
        }
        if let Some((row, generation)) = verdict.acquire_digit {
            emit(
                &state.tx,
                HookEvent::AcquireDigit { row, generation },
                &state.stats,
            );
        }
        if let Some(action) = verdict.action {
            let ends_only = match (mode, action.key) {
                (Mode::Wheel, ActionKey::WheelExit | ActionKey::Omni | ActionKey::Universal)
                | (Mode::Tree, ActionKey::Omni) => action.phase == ActionPhase::Press,
                _ => false,
            };
            if ends_only {
                state.dispatcher.cancel_key(event.index);
                end_mode(state, token);
            } else {
                if mode == Mode::Tree
                    && action.key == ActionKey::TreeClose
                    && action.phase == ActionPhase::Press
                {
                    end_mode(state, token);
                }
                emit(
                    &state.tx,
                    HookEvent::Action {
                        action,
                        at: event.time,
                    },
                    &state.stats,
                );
            }
        }
        if state.debug && state.game_foreground {
            emit(&state.tx, HookEvent::Record(verdict.record), &state.stats);
        }
        rearm(state);
        verdict.consume
    })
}

fn emit_deadlines(state: &mut State, now: u32) {
    state.observe_mode();
    let State {
        dispatcher,
        tx,
        stats,
        ..
    } = state;
    dispatcher.on_deadline(now, |action| {
        emit(tx, HookEvent::Action { action, at: now }, stats)
    });
}

/// 가장 이른 기한에 맞춰 스레드 타이머를 다시 건다. 이미 지났으면 바로 `on_deadline`을 부른다.
fn rearm_deadline(state: &mut State) {
    let mut now = tick_ms();
    if let Some(deadline) = state.dispatcher.next_deadline(now)
        && deadline.wrapping_sub(now) as i32 <= 0
    {
        emit_deadlines(state, now);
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
            emit_deadlines(s, tick_ms());
            rearm_deadline(s);
        } else if id == s.watchdog_timer {
            let mode = load_mode(&s.controls.mode);
            if mode == Mode::Default
                || (mode == Mode::Wheel && s.game_foreground && s.mouse_hook.is_none())
            {
                sync_mode(s);
            }
            if s.wheel
                .as_ref()
                .is_some_and(|gate| gate.idle_expired(tick_ms()))
            {
                end_mode(s, s.wheel_token);
            }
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
        reinstall(s, physical_modifier_sides);
    }
}

/// 훅을 떼고 다시 건다. 성공하면 판정 상태를 비우고 `reinstalls`를 올린다. 실패하면 오류를 남기고
/// 다음 감시 주기에 다시 시도한다.
fn reinstall(s: &mut State, modifier_sides: impl FnOnce() -> [u8; 4]) {
    if let Some(hook) = s.hook.take() {
        // SAFETY: 우리가 건 훅이다.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }
    let mode = load_mode(&s.controls.mode);
    if mode != Mode::Tree && !item_menu_needs_mouse(s) {
        remove_mouse_hook(s);
    }
    s.last_reinstall_ms = tick_ms();
    match install_hook() {
        Ok(hook) => {
            s.hook = Some(hook);
            s.retry_install = false;
            s.dispatcher.reset();
            s.dispatcher.sync_modifiers(modifier_sides());
            s.stats.reinstalls.fetch_add(1, Ordering::Relaxed);
            // 지금 걸려 있으니 지난 실패는 현재 상태가 아니다.
            record_key_install(&s.stats, None);
        }
        Err(e) => {
            // Win32 오류는 `HRESULT_FROM_WIN32`로 감싸여 있어 아래 16비트가 `GetLastError` 값이다.
            let code = e.code().0 as u32 & 0xFFFF;
            record_key_install(&s.stats, Some(code));
            s.retry_install = true;
            log::warn!("키 훅 설치 실패: {e}");
        }
    }
    let token = s.controls.mode.load(Ordering::Acquire);
    if s.mouse_hook.is_none() && (mode_from_token(token) == Mode::Wheel || item_menu_needs_mouse(s))
    {
        finish_mouse_install(s, token, install_mouse_hook());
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
        with_state(|s| set_foreground(s, pid != 0 && pid == s.target_pid));
    });
}

fn set_foreground(s: &mut State, game: bool) {
    set_foreground_with(s, game, physical_modifier_sides);
}

fn set_foreground_with(s: &mut State, game: bool, modifier_sides: impl FnOnce() -> [u8; 4]) {
    if game == s.game_foreground {
        return;
    }
    s.game_foreground = game;
    if !game {
        let token = s.controls.mode.load(Ordering::Acquire);
        if mode_from_token(token) != Mode::Default {
            end_mode(s, token);
        } else if !item_menu_needs_mouse(s) {
            remove_mouse_hook(s);
        }
    }
    s.dispatcher.reset();
    rearm_deadline(s);
    emit(&s.tx, HookEvent::Foreground(game), &s.stats);
    if game {
        reinstall(s, modifier_sides);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook::MouseEvent;
    use exile_core::{
        input::{Action, build_tables},
        settings::Settings,
    };
    use windows::Win32::UI::WindowsAndMessaging::WM_KEYUP;

    fn wheel_state() -> (State, async_channel::Receiver<HookEvent>) {
        let settings = Settings::default();
        let (tx, rx) = async_channel::bounded(32);
        let now = tick_ms();
        let stats = Arc::new(HookStats::default());
        stats.last_event_ms.store(now, Ordering::Relaxed);
        (
            State {
                dispatcher: Dispatcher::new(
                    build_tables(&settings, crate::keys::resolve).unwrap(),
                    1000,
                    200,
                ),
                tx,
                stats,
                target_pid: 0,
                game_foreground: false,
                debug: false,
                hook: None,
                retry_install: false,
                last_reinstall_ms: now,
                win_event: HWINEVENTHOOK::default(),
                watchdog_timer: 1,
                deadline_timer: 0,
                controls: Arc::new(Controls {
                    mode: AtomicU64::new(Mode::Wheel as u64),
                    omni_profile: AtomicU8::new(OmniProfile::Immediate as u8),
                    digits: AtomicU64::default(),
                    popup: RwLock::default(),
                    item_menu: ItemMenuWatch::default(),
                }),
                seen_wheel_epoch: 0,
                wheel_token: Mode::Wheel as u64,
                mouse_hook: None,
                unhook_mouse,
                tree_mouse: TreeMouse::default(),
                wheel: Some(WheelGate::new(300, now)),
                wheel_throttle_ms: 300,
                popup: None,
            },
            rx,
        )
    }

    fn mouse_install_error() -> windows::core::Error {
        windows::core::Error::from_hresult(windows::core::HRESULT(0x80070005u32 as i32))
    }

    #[test]
    fn mouse_install_failure_leaves_keyboard_status_alone() {
        let (mut state, rx) = wheel_state();
        let token = state.observe_mode();
        finish_mouse_install(&mut state, token, Err(mouse_install_error()));
        assert_eq!(snapshot(&state.stats).last_install_error, None);
        assert!(!snapshot(&state.stats).mouse_hook_installed);
        assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn tree_mouse_install_failure_ends_mode_before_next_key() {
        let (controls, rx) = tree_keyboard();
        with_state(|s| {
            let token = s.observe_mode();
            finish_mouse_install(s, token, Err(mouse_install_error()));
        });
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Tree)));
        assert!(!key_input(0x10, true, 100));
        assert!(!key_input(0x10, false, 101));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn stale_tree_mouse_install_failure_does_not_end_new_entry() {
        let (controls, rx) = tree_keyboard();
        with_state(|s| {
            let token = s.observe_mode();
            let next = store_mode(&controls.mode, Mode::Tree);
            finish_mouse_install(s, token, Err(mouse_install_error()));
            assert_eq!(controls.mode.load(Ordering::Acquire), next);
        });
        assert!(rx.try_recv().is_err());
    }

    fn key_input(index: u16, pressed: bool, time: u32) -> bool {
        let kb = KBDLLHOOKSTRUCT {
            scanCode: u32::from(index),
            time,
            ..Default::default()
        };
        let message = if pressed { WM_KEYDOWN } else { WM_KEYUP };
        handle_key(
            WPARAM(message as usize),
            LPARAM(&kb as *const _ as isize),
            |_| {}, // 시험 시각은 입력과 emit_deadlines에 직접 전달한다.
        )
    }

    fn short_long_keyboard() -> (Arc<Controls>, async_channel::Receiver<HookEvent>) {
        let (mut state, rx) = wheel_state();
        state.game_foreground = true;
        state.wheel = None;
        store_mode(&state.controls.mode, Mode::Default);
        state
            .controls
            .omni_profile
            .store(OmniProfile::ShortLong as u8, Ordering::Relaxed);
        let controls = Arc::clone(&state.controls);
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        (controls, rx)
    }

    const ITEM_RECT: PhysicalRect = PhysicalRect {
        x: -200,
        y: 50,
        width: 30,
        height: 20,
    };

    #[test]
    fn item_menu_preparation_waits_for_install_and_leaves_input_unchanged_until_armed() {
        let (controls, rx) = short_long_keyboard();
        let menu = &controls.item_menu;
        menu.prepare(41);
        assert_eq!(menu.prepared(41), None);
        assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
        assert!(!key_input(0x01, true, 100));
        assert!(!key_input(0x01, false, 101));
        assert!(rx.try_recv().is_err());

        with_state(|state| {
            state.unhook_mouse = |_| {};
            sync_mode_at(state, 102, || {
                assert_eq!(menu.prepared(41), None);
                Ok(HHOOK(std::ptr::dangling_mut()))
            });
        });
        assert_eq!(menu.prepared(41), Some(true));
        assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
        assert!(rx.try_recv().is_err());

        menu.activate(41, ITEM_RECT);
        assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
        assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
        assert!(!key_input(0x01, true, 103));
        assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));

        menu.clear();
        with_state(|state| {
            sync_mode_at(state, 104, || panic!("닫힌 메뉴에는 설치하지 않는다"));
            assert!(state.mouse_hook.is_none());
        });
        assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn item_menu_preparation_failure_is_acknowledged_for_only_that_window() {
        let (controls, _rx) = short_long_keyboard();
        let menu = &controls.item_menu;
        menu.prepare(41);
        with_state(|state| sync_mode_at(state, 100, || Err(mouse_install_error())));
        assert_eq!(menu.prepared(41), Some(false));
        menu.clear();
        menu.prepare(42);
        assert_eq!(menu.prepared(42), None);
    }

    #[test]
    fn outside_click_notifies_and_passes_to_game() {
        let (controls, rx) = short_long_keyboard();
        controls.item_menu.activate(41, ITEM_RECT);
        for (x, y) in [(-201, 50), (-170, 69), (-171, 70)] {
            assert!(!mouse_input(WM_LBUTTONDOWN, x, y));
            assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
        }
    }

    #[test]
    fn click_inside_menu_does_not_close() {
        use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;

        let (controls, rx) = short_long_keyboard();
        controls.item_menu.activate(41, ITEM_RECT);
        assert!(!mouse_input(WM_LBUTTONDOWN, -200, 50));
        assert!(!mouse_input(WM_LBUTTONDOWN, -171, 69));
        assert!(!mouse_input(WM_LBUTTONUP, 0, 0));
        assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn escape_closes_menu_and_passes_to_game() {
        let (controls, rx) = short_long_keyboard();
        // Wheel mode normally consumes Esc; the visible menu must win.
        store_mode(&controls.mode, Mode::Wheel);
        controls.item_menu.activate(41, ITEM_RECT);
        assert!(!key_input(0x01, true, 100));
        assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
        controls.item_menu.clear();
        controls.item_menu.activate(42, ITEM_RECT);
        assert!(!key_input(0x01, true, 101));
        assert!(!key_input(0x01, false, 102));
        assert!(rx.try_recv().is_err());
        assert!(!key_input(0x01, true, 103));
        controls.item_menu.clear();
        assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 42 }));
        assert!(!key_input(0x01, false, 104));
        assert!(key_input(0x01, true, 105));
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Wheel)));
    }

    #[test]
    fn modified_escape_and_background_input_do_not_dismiss() {
        let (controls, rx) = short_long_keyboard();
        controls.item_menu.activate(41, ITEM_RECT);
        for modifier in [0x1d, 0x2a, 0x38, 0x15b] {
            let _ = key_input(modifier, true, 100);
            assert!(!key_input(0x01, true, 101));
            assert!(!key_input(0x01, false, 102));
            let _ = key_input(modifier, false, 103);
        }
        with_state(|s| s.game_foreground = false);
        assert!(!key_input(0x01, true, 104));
        assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn no_events_when_menu_closed() {
        let (controls, rx) = short_long_keyboard();
        for time in [100, 110] {
            assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
            assert!(!key_input(0x01, true, time));
            assert!(!key_input(0x01, false, time + 1));
            assert!(rx.try_recv().is_err());
            if time == 100 {
                controls.item_menu.activate(41, ITEM_RECT);
                assert!(!mouse_input(WM_LBUTTONDOWN, 0, 0));
                assert_eq!(rx.try_recv(), Ok(HookEvent::DismissItemMenu { id: 41 }));
                controls.item_menu.clear();
            }
        }
    }

    #[track_caller]
    fn expect_action(rx: &async_channel::Receiver<HookEvent>, key: ActionKey, phase: ActionPhase) {
        let Ok(HookEvent::Action { action, .. }) = rx.try_recv() else {
            panic!("훅 동작이 전달되지 않았습니다");
        };
        assert_eq!(action, Action { key, phase });
    }

    fn tree_keyboard() -> (Arc<Controls>, async_channel::Receiver<HookEvent>) {
        let (controls, rx) = short_long_keyboard();
        store_mode(&controls.mode, Mode::Tree);
        (controls, rx)
    }

    #[test]
    fn tree_ascendancy_takes_precedence_over_active_acquire_digits() {
        let (controls, rx) = tree_keyboard();
        controls.publish_digits(5, 73);
        for row in 1..=4 {
            let scan = u16::from(row) + 1;
            assert!(key_input(scan, true, 100));
            expect_action(&rx, ActionKey::TreeAscendancy(row), ActionPhase::Press);
            assert!(key_input(scan, false, 101));
            expect_action(&rx, ActionKey::TreeAscendancy(row), ActionPhase::Release);
        }
        assert!(key_input(6, true, 102));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::AcquireDigit {
                row: 5,
                generation: 73
            })
        );
        assert!(key_input(6, false, 103));
        assert!(rx.try_recv().is_err());

        store_mode(&controls.mode, Mode::Default);
        assert!(key_input(2, true, 104));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::AcquireDigit {
                row: 1,
                generation: 73
            })
        );
        assert!(key_input(2, false, 105));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn shortlong_omni_emits_pending_then_short() {
        let (controls, rx) = short_long_keyboard();
        assert!(key_input(0x3a, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        assert!(key_input(0x3a, true, 101));
        assert!(rx.try_recv().is_err());
        controls
            .omni_profile
            .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
        assert!(key_input(0x3a, false, 299));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Short);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn shortlong_omni_emits_pending_then_long() {
        let (_, rx) = short_long_keyboard();
        assert!(key_input(0x3a, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        with_state(|s| emit_deadlines(s, 299));
        assert!(rx.try_recv().is_err());
        with_state(|s| emit_deadlines(s, 300));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Long);
        assert!(key_input(0x3a, false, 301));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn immediate_omni_emits_press_and_release() {
        let (controls, rx) = short_long_keyboard();
        controls
            .omni_profile
            .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
        assert!(key_input(0x3a, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Press);
        controls
            .omni_profile
            .store(OmniProfile::ShortLong as u8, Ordering::Relaxed);
        with_state(|s| emit_deadlines(s, 300));
        assert!(rx.try_recv().is_err());
        assert!(key_input(0x3a, false, 301));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Release);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn omni_delivers_physical_key_times_with_both_events_queued() {
        let (controls, rx) = short_long_keyboard();
        controls
            .omni_profile
            .store(OmniProfile::Immediate as u8, Ordering::Relaxed);
        assert!(key_input(0x3a, true, 100));
        assert!(key_input(0x3a, false, 350));
        for (phase, at) in [(ActionPhase::Press, 100), (ActionPhase::Release, 350)] {
            assert_eq!(
                rx.try_recv(),
                Ok(HookEvent::Action {
                    action: Action {
                        key: ActionKey::Omni,
                        phase
                    },
                    at
                }),
            );
        }
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn guide_keys_never_emit_pending() {
        let (_, rx) = short_long_keyboard();
        for (index, key) in [(0x3d, ActionKey::GuidePrev), (0x3e, ActionKey::GuideNext)] {
            assert!(key_input(index, true, 100));
            assert!(rx.try_recv().is_err());
            assert!(key_input(index, false, 101));
            expect_action(&rx, key, ActionPhase::Short);
        }
    }

    #[test]
    fn default_tree_close_gestures_expire_the_pending_open_ticket() {
        for key in [0x01, 0x19] {
            let (controls, _) = short_long_keyboard();
            let ticket = controls.mode.load(Ordering::Acquire);
            assert!(!key_input(key, true, 100));
            assert_ne!(controls.mode.load(Ordering::Acquire), ticket);
            assert_eq!(load_mode(&controls.mode), Mode::Default);
            assert!(!key_input(key, false, 101));
        }
    }

    #[test]
    fn tree_mode_ends_on_esc_passed_to_game() {
        for index in [0x01, 0x19] {
            let (controls, rx) = tree_keyboard();
            assert!(!key_input(index, true, 100));
            assert_eq!(load_mode(&controls.mode), Mode::Default);
            assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Tree)));
            expect_action(&rx, ActionKey::TreeClose, ActionPhase::Press);
            assert!(!key_input(index, true, 101));
            assert!(rx.try_recv().is_err());
            assert!(!key_input(index, false, 102));
            expect_action(&rx, ActionKey::TreeClose, ActionPhase::Release);
            assert!(!key_input(0x10, true, 103));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn tree_mode_omni_closes_without_action() {
        for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
            let (controls, rx) = tree_keyboard();
            controls
                .omni_profile
                .store(profile as u8, Ordering::Relaxed);
            assert!(key_input(0x3a, true, 100));
            assert_eq!(load_mode(&controls.mode), Mode::Default);
            assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Tree)));
            assert!(key_input(0x3a, true, 101));
            with_state(|s| emit_deadlines(s, 300));
            assert!(key_input(0x3a, false, 301));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn tree_key_release_stays_blocked_after_mode_end() {
        let (_, rx) = tree_keyboard();
        assert!(key_input(0x10, true, 100));
        expect_action(&rx, ActionKey::TreePrev, ActionPhase::Press);
        assert!(!key_input(0x01, true, 101));
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Tree)));
        expect_action(&rx, ActionKey::TreeClose, ActionPhase::Press);
        assert!(key_input(0x10, true, 102));
        assert!(rx.try_recv().is_err());
        assert!(key_input(0x10, false, 103));
        expect_action(&rx, ActionKey::TreePrev, ActionPhase::Release);
        assert!(!key_input(0x10, true, 104));
    }

    #[test]
    fn observed_alt_updates_modifiers_and_pairs_release_across_modes() {
        let (controls, rx) = tree_keyboard();
        assert!(!key_input(0x38, true, 100));
        expect_action(&rx, ActionKey::TreeHide, ActionPhase::Press);
        assert!(!key_input(0x38, true, 101));
        assert!(rx.try_recv().is_err());
        assert!(!key_input(0x10, true, 102));
        assert!(!key_input(0x10, false, 103));
        store_mode(&controls.mode, Mode::Default);
        assert!(!key_input(0x38, false, 104));
        expect_action(&rx, ActionKey::TreeHide, ActionPhase::Release);
        store_mode(&controls.mode, Mode::Tree);
        assert!(key_input(0x10, true, 105));
        expect_action(&rx, ActionKey::TreePrev, ActionPhase::Press);
    }

    fn mouse_input(message: u32, x: i32, y: i32) -> bool {
        let mouse = MSLLHOOKSTRUCT {
            pt: windows::Win32::Foundation::POINT { x, y },
            ..Default::default()
        };
        handle_mouse(
            WPARAM(message as usize),
            LPARAM(&mouse as *const _ as isize),
        )
    }

    #[test]
    fn right_button_blocked_regardless_of_cursor_and_paired() {
        let (controls, rx) = tree_keyboard();
        use std::cell::Cell;
        thread_local! { static REMOVED: Cell<u32> = const { Cell::new(0) }; }
        with_state(|s| {
            s.mouse_hook = Some(HHOOK(std::ptr::dangling_mut()));
            s.unhook_mouse = |_| REMOVED.with(|count| count.set(count.get() + 1));
        });
        assert!(mouse_input(WM_RBUTTONDOWN, -1000, 2000));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Mouse(MouseEvent::Button {
                button: MouseButton::Right,
                down: true,
                point: PhysicalPoint { x: -1000, y: 2000 }
            }))
        );
        assert!(mouse_input(WM_MBUTTONDOWN, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, true)));
        with_state(|s| set_foreground(s, false));
        assert_eq!(load_mode(&controls.mode), Mode::Default);
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Tree)));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
        with_state(|s| assert!(s.tree_mouse.needs_hook(Mode::Default)));
        assert!(mouse_input(WM_RBUTTONUP, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Right, false)));
        REMOVED.with(|count| assert_eq!(count.get(), 0));
        assert!(mouse_input(WM_MBUTTONUP, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, false)));
        REMOVED.with(|count| assert_eq!(count.get(), 1));
        assert!(!mouse_input(WM_RBUTTONDOWN, 0, 0));
        assert!(!mouse_input(WM_RBUTTONUP, 0, 0));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn left_button_and_wheel_pass_in_tree_mode() {
        use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;

        let (controls, rx) = tree_keyboard();
        for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL] {
            assert!(!mouse_input(message, 0, 0));
        }
        assert_eq!(load_mode(&controls.mode), Mode::Tree);
        assert!(rx.try_recv().is_err());
    }

    fn button_event(button: MouseButton, down: bool) -> HookEvent {
        HookEvent::Mouse(MouseEvent::Button {
            button,
            down,
            point: PhysicalPoint { x: 0, y: 0 },
        })
    }

    #[test]
    fn middle_button_emits_button_event() {
        let (_, rx) = tree_keyboard();
        assert!(!mouse_input(WM_MBUTTONUP, 0, 0));
        assert!(mouse_input(WM_MBUTTONDOWN, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, true)));
        assert!(mouse_input(WM_MBUTTONUP, 0, 0));
        assert_eq!(rx.try_recv(), Ok(button_event(MouseButton::Middle, false)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn tree_mouse_keeps_hook_until_both_blocked_buttons_are_up() {
        let mut mouse = TreeMouse::default();
        let (right, middle) = (MouseButton::Right, MouseButton::Middle);
        let point = PhysicalPoint { x: 1, y: 2 };
        let edge = |button, down| {
            (
                true,
                Some(MouseEvent::Button {
                    button,
                    down,
                    point,
                }),
            )
        };
        assert!(mouse.needs_hook(Mode::Tree));
        assert_eq!(mouse.on_button(right, true, true, point), edge(right, true));
        assert_eq!(
            mouse.on_button(middle, true, true, point),
            edge(middle, true)
        );
        assert!(mouse.needs_hook(Mode::Default));
        assert_eq!(mouse.on_button(right, true, false, point), (true, None));
        assert_eq!(
            mouse.on_button(right, false, false, point),
            edge(right, false)
        );
        assert!(mouse.needs_hook(Mode::Default));
        assert_eq!(mouse.on_button(right, true, false, point), (false, None));
        assert_eq!(
            mouse.on_button(middle, false, false, point),
            edge(middle, false)
        );
        assert!(!mouse.needs_hook(Mode::Default));
    }

    #[test]
    fn missed_control_release_during_hook_gap_does_not_modify_digits() {
        let (controls, rx) = short_long_keyboard();
        controls.publish_digits(1, 73);
        assert!(!key_input(0x1d, true, 10));
        with_state(|s| {
            record_key_install(&s.stats, Some(1428));
            assert_eq!(snapshot(&s.stats).last_install_error, Some(1428));
            reinstall(s, || [0; 4]);
            assert!(s.hook.is_some());
            assert_eq!(snapshot(&s.stats).last_install_error, None);
        });
        assert!(key_input(2, true, 20));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::AcquireDigit {
                row: 1,
                generation: 73
            })
        );
        with_state(|s| {
            if let Some(hook) = s.hook.take() {
                unsafe { UnhookWindowsHookEx(hook) }.unwrap();
            }
        });
    }

    #[test]
    fn debug_records_exclude_other_apps_between_game_keys() {
        let (_, rx) = short_long_keyboard();
        with_state(|s| s.debug = true);
        assert!(!key_input(0x1e, true, 10));
        with_state(|s| set_foreground(s, false));
        assert!(!key_input(0x30, true, 20));
        assert!(!key_input(0x30, false, 30));
        with_state(|s| s.game_foreground = true);
        assert!(!key_input(0x20, true, 40));
        let mut records = Vec::new();
        while let Ok(event) = rx.try_recv() {
            if let HookEvent::Record(record) = event {
                records.push(record.index);
            }
        }
        assert_eq!(records, [0x1e, 0x20]);
    }

    #[test]
    fn unobserved_wheel_round_trip_cancels_omni_before_keyup() {
        let (controls, rx) = short_long_keyboard();
        let index = crate::keys::resolve(&Settings::default().hotkeys.omni)
            .unwrap()
            .index();

        assert!(key_input(index, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        // 두 UI 원자 갱신 사이에는 훅 콜백이나 메시지 처리가 없다.
        store_mode(&controls.mode, Mode::Wheel);
        store_mode(&controls.mode, Mode::Default);
        assert!(key_input(index, false, 299));
        assert!(rx.try_recv().is_err());

        assert!(key_input(index, true, 400));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        assert!(key_input(index, false, 599));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Action {
                action: Action {
                    key: ActionKey::Omni,
                    phase: ActionPhase::Short
                },
                at: 599,
            }),
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn unobserved_wheel_round_trip_cancels_only_omni_at_deadline() {
        let (controls, rx) = short_long_keyboard();
        let settings = Settings::default();
        let index = crate::keys::resolve(&settings.hotkeys.omni)
            .unwrap()
            .index();
        let guide = crate::keys::resolve(&settings.hotkeys.guide_next)
            .unwrap()
            .index();

        assert!(key_input(index, true, 100));
        expect_action(&rx, ActionKey::Omni, ActionPhase::Pending);
        assert!(key_input(guide, true, 100));
        assert!(rx.try_recv().is_err());
        store_mode(&controls.mode, Mode::Wheel);
        store_mode(&controls.mode, Mode::Default);
        with_state(|s| emit_deadlines(s, 300));
        assert!(rx.try_recv().is_err());
        assert!(key_input(index, false, 301));
        assert!(rx.try_recv().is_err());

        with_state(|s| emit_deadlines(s, 1100));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Action {
                action: Action {
                    key: ActionKey::GuideNext,
                    phase: ActionPhase::Long
                },
                at: 1100,
            }),
        );
        assert!(key_input(guide, false, 1101));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn watchdog_tick_preserves_no_event_reinstall_delay() {
        let (state, _rx) = wheel_state();
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        on_timer(1);
        let mut state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        let attempted = state.mouse_hook.is_some() || state.retry_install;
        remove_mouse_hook(&mut state);
        assert!(!attempted);
    }

    #[test]
    fn held_ctrl_survives_focus_loss_and_return_before_popup_digit() {
        let (controls, rx) = short_long_keyboard();
        controls.publish_digits(1, 73);
        assert!(!key_input(0x1d, true, 10));
        with_state(|s| {
            set_foreground(s, false);
            set_foreground_with(s, true, || [1, 0, 0, 0]);
            // The real foreground path reinstalls the hook. Do not leave it installed.
            if let Some(hook) = s.hook.take() {
                unsafe { UnhookWindowsHookEx(hook) }.unwrap();
            }
        });
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(true)));
        assert!(!key_input(2, true, 20), "Ctrl+1 belongs to the game");
        assert!(!key_input(2, false, 30));
        assert!(rx.try_recv().is_err());
        assert!(!key_input(0x1d, false, 40));
        assert!(key_input(2, true, 50));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::AcquireDigit {
                row: 1,
                generation: 73
            })
        );
    }

    #[test]
    fn keyboard_observes_popup_open_and_close_without_a_message_pump_turn() {
        let (controls, rx) = short_long_keyboard();
        assert!(!key_input(3, true, 1)); // This down already belongs to the game.
        controls.publish_digits(2, 73);
        assert!(!key_input(3, false, 2));
        assert!(key_input(2, true, 10));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::AcquireDigit {
                row: 1,
                generation: 73
            })
        );
        controls.publish_digits(0, 0);
        assert!(key_input(2, false, 20));
        assert!(!key_input(2, true, 30));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn wheel_passes_only_over_overflowing_popup() {
        let (mut state, _) = wheel_state();
        state.game_foreground = true;
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        let rect = crate::PhysicalRect {
            x: -200,
            y: 30,
            width: 180,
            height: 100,
        };
        let wheel = |x, y| {
            let mouse = MSLLHOOKSTRUCT {
                pt: windows::Win32::Foundation::POINT { x, y },
                mouseData: 120 << 16,
                ..Default::default()
            };
            handle_mouse(
                WPARAM(WM_MOUSEWHEEL as usize),
                LPARAM(&mouse as *const _ as isize),
            )
        };
        for (visible, overflow, consumed) in [
            (true, false, true),
            (true, true, false),
            (false, true, true),
        ] {
            with_state(|s| {
                *s.controls.popup.write().unwrap() = visible.then_some((rect, overflow))
            });
            assert_eq!(wheel(-200, 30), consumed);
            assert!(wheel(-20, 40));
            assert!(wheel(-150, 130));
        }
        STATE.with(|slot| slot.borrow_mut().take());
    }

    #[test]
    fn mouse_wheel_blocks_and_throttles_but_marked_input_passes() {
        let (mut state, rx) = wheel_state();
        state.game_foreground = true;
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        let mut mouse = MSLLHOOKSTRUCT {
            mouseData: 120 << 16,
            ..Default::default()
        };
        let message = WPARAM(WM_MOUSEWHEEL as usize);
        assert!(handle_mouse(message, LPARAM(&mouse as *const _ as isize)));
        assert!(handle_mouse(message, LPARAM(&mouse as *const _ as isize)));
        assert_eq!(
            rx.try_recv(),
            Ok(HookEvent::Mouse(super::super::MouseEvent::Wheel {
                up: true
            }))
        );
        assert!(rx.try_recv().is_err());
        mouse.dwExtraInfo = INPUT_MARK;
        assert!(!handle_mouse(message, LPARAM(&mouse as *const _ as isize)));
        let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        assert!(state.mouse_hook.is_none());
        assert!(!state.retry_install);
    }

    #[test]
    fn mouse_buttons_pass_and_end_wheel_once() {
        for message in [
            WM_LBUTTONDOWN,
            WM_RBUTTONDOWN,
            WM_MBUTTONDOWN,
            WM_XBUTTONDOWN,
        ] {
            let (mut state, rx) = wheel_state();
            state.game_foreground = true;
            STATE.with(|slot| *slot.borrow_mut() = Some(state));
            let mouse = MSLLHOOKSTRUCT::default();
            assert!(!handle_mouse(
                WPARAM(message as usize),
                LPARAM(&mouse as *const _ as isize)
            ));
            assert!(!handle_mouse(
                WPARAM(message as usize),
                LPARAM(&mouse as *const _ as isize)
            ));
            assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Wheel)));
            assert!(rx.try_recv().is_err());
            let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
            assert_eq!(load_mode(&state.controls.mode), Mode::Default);
            assert!(state.wheel.is_none());
        }
    }

    #[test]
    fn wheel_exit_keys_block_repeat_and_release_without_actions() {
        for hotkey in ["Esc", "F2", "F6"] {
            let (mut state, rx) = wheel_state();
            let mut settings = Settings::default();
            settings.hotkeys.omni = exile_core::settings::Hotkey::parse("F2").unwrap();
            settings.hotkeys.universal = Some(exile_core::settings::Hotkey::parse("F6").unwrap());
            state.dispatcher = Dispatcher::new(
                build_tables(&settings, crate::keys::resolve).unwrap(),
                1000,
                200,
            );
            state.game_foreground = true;
            state
                .controls
                .omni_profile
                .store(OmniProfile::ShortLong as u8, Ordering::Relaxed);
            STATE.with(|slot| *slot.borrow_mut() = Some(state));
            let key = crate::keys::resolve(&exile_core::settings::Hotkey::parse(hotkey).unwrap())
                .unwrap();
            assert!(key_input(key.index(), true, 100));
            assert!(key_input(key.index(), true, 110));
            assert!(key_input(key.index(), false, 400));
            assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Wheel)));
            assert!(rx.try_recv().is_err());
            let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
            assert_eq!(load_mode(&state.controls.mode), Mode::Default);
        }
    }

    #[test]
    fn rapid_ui_reentry_resets_idle_and_throttle() {
        for age in [9_999u32, 1] {
            let (mut state, _rx) = wheel_state();
            let now = tick_ms();
            let mut old = WheelGate::new(300, now.wrapping_sub(age));
            old.on_wheel(true, now.wrapping_sub(age));
            state.wheel = Some(old);
            store_mode(&state.controls.mode, Mode::Default);
            store_mode(&state.controls.mode, Mode::Wheel);
            sync_mode_at(&mut state, now, install_mouse_hook);
            remove_mouse_hook(&mut state);
            let gate = state.wheel.as_mut().unwrap();
            assert!(!gate.idle_expired(now.wrapping_add(1)));
            assert_eq!(
                gate.on_wheel(true, now),
                Some(super::super::MouseEvent::Wheel { up: true })
            );
            assert!(!gate.idle_expired(now.wrapping_add(9_999)));
            assert!(gate.idle_expired(now.wrapping_add(10_000)));
        }
    }

    #[test]
    fn stale_idle_expiry_cannot_end_new_wheel_generation() {
        let (mut state, rx) = wheel_state();
        let now = tick_ms();
        state.wheel = Some(WheelGate::new(300, now.wrapping_sub(10_000)));
        store_mode(&state.controls.mode, Mode::Default);
        store_mode(&state.controls.mode, Mode::Wheel);
        STATE.with(|slot| *slot.borrow_mut() = Some(state));
        on_timer(1);
        let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
        assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn background_mouse_input_passes_without_ending_wheel() {
        use windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE;
        for message in [WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_LBUTTONDOWN] {
            let (state, rx) = wheel_state();
            STATE.with(|slot| *slot.borrow_mut() = Some(state));
            let mouse = MSLLHOOKSTRUCT::default();
            assert!(!handle_mouse(
                WPARAM(message as usize),
                LPARAM(&mouse as *const _ as isize)
            ));
            let state = STATE.with(|slot| slot.borrow_mut().take().unwrap());
            assert_eq!(
                load_mode(&state.controls.mode),
                Mode::Wheel,
                "배경 입력 {message:#x}"
            );
            assert!(state.wheel.is_some());
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn background_foreground_notification_is_not_game_focus_loss() {
        let (mut state, rx) = wheel_state();
        set_foreground(&mut state, false);
        assert_eq!(load_mode(&state.controls.mode), Mode::Wheel);
        assert!(state.wheel.is_some());
        assert!(rx.try_recv().is_err());
        state.game_foreground = true;
        set_foreground(&mut state, false);
        assert_eq!(load_mode(&state.controls.mode), Mode::Default);
        assert_eq!(rx.try_recv(), Ok(HookEvent::ModeEnded(Mode::Wheel)));
        assert_eq!(rx.try_recv(), Ok(HookEvent::Foreground(false)));
    }
}
