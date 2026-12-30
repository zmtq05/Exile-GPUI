use std::collections::VecDeque;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use exile_core::input::{Bindings, Mode, OmniProfile};
use exile_core::settings::Timing;
use windows::Win32::Foundation::{
    ERROR_INVALID_HOOK_HANDLE, HANDLE, HINSTANCE, LPARAM, WAIT_FAILED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, GetCurrentThreadId, INFINITE, SetEvent, SetThreadPriority,
    THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND, HHOOK, KillTimer, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
    PostThreadMessageW, QS_ALLINPUT, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_APP, WM_QUIT, WM_TIMER,
};

use super::controls::{Controls, MenuWatch, NewBindings};
use super::dispatch::{
    Dispatcher, EmptyHolds, EscapeHold, EventRetry, HookEvent, HookStats, InputRecord,
    modifier_bits_from_sides,
};
use super::foreground::{foreground_proc, watch_foreground, watchdog};
use super::keyboard::{
    async_key_down, emit_deadlines, keyboard_proc, physical_modifier_sides, rearm_deadline,
};
use super::mode::{
    end_mode, enter_from_default, load_mode, mode_from_token, mouse_watchdog, store_mode,
    sync_mode, sync_tree_alt,
};
use super::mouse::{
    install_mouse_hook, mouse_button_down, publish_mouse_state, uninstall_mouse_hook,
};
use super::state::{KEY_TAP_CAPACITY, PendingTap, STATE, State, with_state};
use super::wheel::TreeMouse;
use crate::send::{
    RELEASE_RETRIES, RELEASE_RETRY_DELAY, SendFailure, TapOutcome, replay_key_tap_once,
    replay_key_up_once,
};
use crate::{Hwnd, PhysicalRect};
use exile_core::input::scene::Scene;

const WM_SET_DEBUG: u32 = WM_APP + 1;
const WM_SIMULATE_LOSS: u32 = WM_APP + 2;
const WM_SET_MODE: u32 = WM_APP + 3;
const WM_SYNC_MENUS: u32 = WM_APP + 5;
pub(super) const WM_REPLAY_KEY_TAPS: u32 = WM_APP + 6;
const WM_SET_BINDINGS: u32 = WM_APP + 7;

const WATCHDOG_PERIOD_MS: u32 = 1000;
const FOREGROUND_POLL_MS: u32 = 250;
pub(super) const SILENCE_LIMIT_MS: u32 = 10_000;
const CHANNEL_CAPACITY: usize = 1024;
const RECORD_CAPACITY: usize = 256;

/// 훅이 지켜볼 게임 프로세스.
#[derive(Clone, Copy, Debug)]
pub struct GameTarget {
    pub pid: u32,
    pub hwnd: Hwnd,
}

pub use crate::types::StatsSnapshot;

pub(super) fn record_key_install(stats: &HookStats, error: Option<u32>) {
    stats
        .last_install_error
        .store(error.unwrap_or(0), Ordering::Relaxed);
}

pub(super) fn snapshot(stats: &HookStats) -> StatsSnapshot {
    let error = stats.last_install_error.load(Ordering::Relaxed);
    let mouse_state = stats.mouse_state.load(Ordering::Acquire);
    StatsSnapshot {
        last_event_ms: stats.last_event_ms.load(Ordering::Relaxed),
        overflow: stats.overflow.load(Ordering::Relaxed),
        passthrough: stats.passthrough.load(Ordering::Relaxed),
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

pub struct HookInbox {
    pub events: async_channel::Receiver<HookEvent>,
    pub records: async_channel::Receiver<InputRecord>,
}

pub struct HookHandle {
    guide_hint_hold_ms: Arc<AtomicU32>,
    empty_holds: Arc<EmptyHolds>,
    escape_hold: Arc<EscapeHold>,
    thread_id: u32,
    initial_foreground: bool,
    stats: Arc<HookStats>,
    thread: Option<JoinHandle<()>>,
    stop: Arc<StopSignal>,
    controls: Arc<Controls>,
}

struct StopSignal {
    event: OwnedHandle,
    stopping: AtomicBool,
    running: Mutex<bool>,
}

impl StopSignal {
    fn running(&self) -> std::sync::MutexGuard<'_, bool> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn while_running(&self) -> Option<std::sync::MutexGuard<'_, bool>> {
        let running = self.running();
        (*running && !self.stopping.load(Ordering::Acquire)).then_some(running)
    }
}

impl HookThread {
    /// 훅 스레드를 시작한다. 첫 훅 설치가 실패하면 `Err`.
    pub fn start(
        target: GameTarget,
        tables: [Bindings; 3],
        timing: &Timing,
    ) -> std::io::Result<(HookHandle, HookInbox)> {
        let (tx, events) = async_channel::bounded(CHANNEL_CAPACITY);
        let (record_tx, records) = async_channel::bounded(RECORD_CAPACITY);
        let stats = Arc::new(HookStats::default());
        let dispatcher = Dispatcher::new(
            tables,
            timing.long_press_ms,
            timing.omni_long_press_ms,
            timing.guide_hint_hold_ms,
        );
        let guide_hint_hold_ms = Arc::clone(&dispatcher.guide_hint_hold_ms);
        let empty_holds = Arc::clone(&dispatcher.empty_holds);
        let escape_hold = Arc::clone(&dispatcher.escape_hold);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        // SAFETY: 이름과 보안 속성 없이 신호가 꺼진 수동 리셋 이벤트를 만든다.
        let event = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))?;
        let stop = Arc::new(StopSignal {
            // SAFETY: 방금 만든 이벤트의 유일한 소유권을 넘긴다.
            event: unsafe { OwnedHandle::from_raw_handle(event.0) },
            stopping: AtomicBool::new(false),
            running: Mutex::new(true),
        });
        let thread_stop = Arc::clone(&stop);
        let thread_stats = Arc::clone(&stats);
        let controls = Arc::new(Controls {
            mode: AtomicU64::new(Mode::Default as u64),
            omni_profile: AtomicU8::new(OmniProfile::Immediate as u8),
            item_menu: MenuWatch::default(),
            escape_menu: MenuWatch::default(),
            gem_cut: AtomicU64::default(),
            stash_keys: Default::default(),
            stash_tabs: AtomicU64::default(),
            calibration: Default::default(),
            scene_active: Default::default(),
            scene: Default::default(),
            retired_scenes: Default::default(),

            bindings: Default::default(),
        });
        let thread_controls = Arc::clone(&controls);
        let wheel_throttle_ms = timing.wheel_throttle_ms;
        let thread = std::thread::Builder::new()
            .name("exile-key-hook".into())
            .spawn(move || {
                let _cleanup = HookCleanup(&thread_stop);
                let ready = initialize(
                    target,
                    dispatcher,
                    tx,
                    record_tx,
                    thread_stats,
                    thread_controls,
                    wheel_throttle_ms,
                );
                let initialized = ready.is_ok();
                if ready_tx.send(ready).is_ok() && initialized {
                    run(&thread_stop);
                }
            })?;
        match ready_rx.recv() {
            Ok(Ok((thread_id, initial_foreground))) => Ok((
                HookHandle {
                    guide_hint_hold_ms,
                    empty_holds,
                    escape_hold,
                    thread_id,
                    initial_foreground,
                    stats,
                    thread: Some(thread),
                    stop,
                    controls,
                },
                HookInbox { events, records },
            )),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(std::io::Error::other("훅 스레드가 준비 신호 없이 끝났다"))
            }
        }
    }
}

impl HookHandle {
    /// 퀵메뉴용 ESC를 길게 누르는 중이면 최초 누름의 Win32 시각을 돌려준다.
    pub fn escape_pressed_at(&self) -> Option<u32> {
        self.escape_hold.pressed_at()
    }

    /// 전경 알림 훅 설치 직후 훅 스레드가 읽은 값이다.
    pub fn initial_foreground(&self) -> bool {
        self.initial_foreground
    }

    /// 저장한 단축키 표와 시간으로 바꾼다. 훅 스레드가 다음 메시지에서 적용한다.
    pub fn set_bindings(&self, tables: [Bindings; 3], timing: &Timing) {
        *self.controls.bindings.lock().expect("hook bindings") = Some(Box::new(NewBindings {
            tables,
            long_press_ms: timing.long_press_ms,
            omni_long_press_ms: timing.omni_long_press_ms,
            guide_hint_hold_ms: timing.guide_hint_hold_ms,
            wheel_throttle_ms: timing.wheel_throttle_ms,
        }));
        self.post(WM_SET_BINDINGS, WPARAM(0));
    }

    pub fn set_guide_hint_hold_ms(&self, ms: u32) {
        self.guide_hint_hold_ms.store(ms, Ordering::Relaxed);
    }

    /// 길게 눌러도 띄울 것이 없는 키. 다음 누름부터 막지 않고 게임에 넘긴다.
    pub fn set_empty_holds(&self, guide_hint: bool, zone_layout: bool) {
        self.empty_holds
            .guide_hint
            .store(guide_hint, Ordering::Relaxed);
        self.empty_holds
            .zone_layout
            .store(zone_layout, Ordering::Relaxed);
    }

    pub fn set_scene(&self, scene: Arc<Scene>) {
        if self.controls.set_scene(scene) {
            self.post(WM_SYNC_MENUS, WPARAM(0));
        }
    }

    /// 숨겨진 메뉴의 ID로 마우스 훅 설치를 요청한다. 아직 입력을 관찰하지 않는다.
    pub fn prepare_item_menu(&self, id: u64) {
        self.controls.item_menu.prepare(id);
        self.post(WM_SYNC_MENUS, WPARAM(0));
    }

    /// `None`은 대기, `Some(false)`는 설치 실패 또는 훅 종료다.
    pub fn item_menu_mouse_prepared(&self, id: u64) -> Option<bool> {
        self.menu_mouse_prepared(&self.controls.item_menu, id)
    }

    fn menu_mouse_prepared(&self, menu: &MenuWatch, id: u64) -> Option<bool> {
        let Some(_running) = self.stop.while_running() else {
            return Some(false);
        };
        menu.prepared(id)
    }

    /// 설치 확인과 숨겨진 창의 배치를 끝낸 뒤, 표시 직전에 관찰을 켠다.
    /// 영역이 없으면 바깥 클릭은 보지 않고 `Esc`만 받는다.
    pub fn activate_item_menu(&self, id: u64, rect: impl Into<Option<PhysicalRect>>) {
        self.controls.item_menu.activate(id, rect);
    }

    pub fn update_item_menu_rect(&self, id: u64, rect: PhysicalRect) {
        self.controls.item_menu.update_rect(id, rect);
    }

    /// 배치를 다시 시도하는 동안 설치 요청을 유지하고 입력 관찰만 멈춘다.
    pub fn deactivate_item_menu(&self, owner: u64) {
        self.controls.item_menu.deactivate_owner(owner);
    }

    /// 숨겨진 창의 준비 취소와 보였던 창의 관찰 종료에 모두 쓴다.
    pub fn clear_item_menu(&self, owner: u64) {
        if self.controls.item_menu.clear_owner(owner) {
            self.post(WM_SYNC_MENUS, WPARAM(0));
        }
    }

    pub fn prepare_escape_menu(&self, id: u64) {
        self.controls.escape_menu.prepare(id);
        self.post(WM_SYNC_MENUS, WPARAM(0));
    }

    pub fn escape_menu_mouse_prepared(&self, id: u64) -> Option<bool> {
        self.menu_mouse_prepared(&self.controls.escape_menu, id)
    }

    pub fn activate_escape_menu(&self, id: u64, rect: PhysicalRect) {
        self.controls.escape_menu.activate(id, rect);
    }

    pub fn clear_escape_menu(&self, owner: u64) {
        if self.controls.escape_menu.clear_owner(owner) {
            self.post(WM_SYNC_MENUS, WPARAM(0));
        }
    }

    /// 젬 세공 패널이 열려 있는 동안 키보드 훅에 패널 ID를 알린다.
    pub fn watch_gem_cut(&self, id: Option<u64>) {
        self.controls.watch_gem_cut(id);
    }

    /// 마지막 호버 대신 키를 누른 위치를 판정하도록 탭 배치를 알린다.
    pub fn watch_stash_keys(&self, keys: Option<super::StashKeys>) {
        self.controls.watch_stash_keys(keys);
    }

    pub fn watch_stash_tabs(&self, id: Option<u64>) {
        let id = id.unwrap_or(0);
        if self.controls.stash_tabs.swap(id, Ordering::AcqRel) != id {
            self.post(WM_SYNC_MENUS, WPARAM(0));
        }
    }

    pub fn watch_calibration(&self, id: Option<u64>) {
        self.controls.watch_calibration(id);
    }

    /// 요청을 게시하고 이 전환에서 기록한 모드 토큰을 반환한다.
    pub fn set_mode(&self, mode: Mode) -> u64 {
        let token = {
            let Some(_running) = self.stop.while_running() else {
                return self.mode_ticket();
            };
            store_mode(&self.controls.mode, mode)
        };
        self.post(WM_SET_MODE, WPARAM(token as usize));
        token
    }

    pub fn mode(&self) -> Mode {
        load_mode(&self.controls.mode)
    }

    pub fn mode_ticket(&self) -> u64 {
        self.controls.mode.load(Ordering::Acquire)
    }

    /// 붙여넣기 작업자에서 키를 누를 때마다 시작한 모드가 유지되는지 확인한다.
    pub fn mode_guard(&self, ticket: u64) -> impl Fn() -> bool + Send + Sync + 'static {
        let controls = Arc::downgrade(&self.controls);
        let stop = Arc::downgrade(&self.stop);
        move || {
            let Some(stop) = stop.upgrade() else {
                return false;
            };
            let Some(_running) = stop.while_running() else {
                return false;
            };
            controls
                .upgrade()
                .is_some_and(|controls| controls.mode.load(Ordering::Acquire) == ticket)
        }
    }

    /// 기본 모드에서 감지한 뒤 종료 키나 다른 모드 전환이 없을 때만 진입한다.
    pub fn enter_tree(&self, ticket: u64) -> bool {
        self.enter_mode(ticket, Mode::Tree).is_some()
    }

    /// 붙여넣기를 보낸 뒤 Esc나 다른 모드 전환이 없을 때만 휠을 시작한다.
    pub fn enter_wheel(&self, ticket: u64) -> Option<u64> {
        self.enter_mode(ticket, Mode::Wheel)
    }

    fn enter_mode(&self, ticket: u64, mode: Mode) -> Option<u64> {
        let next = {
            let _running = self.stop.while_running()?;
            enter_from_default(&self.controls.mode, ticket, mode)?
        };
        self.post(WM_SET_MODE, WPARAM(next as usize));
        Some(next)
    }

    /// 다음 새 omni 누름부터 적용한다. 이미 눌린 키의 판정은 바꾸지 않는다.
    pub fn set_omni_profile(&self, profile: OmniProfile) {
        self.controls
            .omni_profile
            .store(profile as u8, Ordering::Relaxed);
    }

    pub fn set_debug(&self, on: bool) {
        self.post(WM_SET_DEBUG, WPARAM(on as usize));
    }

    pub fn shared_stats(&self) -> Arc<HookStats> {
        Arc::clone(&self.stats)
    }

    pub fn stats(&self) -> StatsSnapshot {
        snapshot(&self.stats)
    }

    /// 훅을 떼고 다시 걸지 않는다. 감시 타이머가 되살리는지 확인하는 시험용이다.
    pub fn simulate_hook_loss(&self) {
        self.post(WM_SIMULATE_LOSS, WPARAM(0));
    }

    pub fn stop_requested(&self) -> bool {
        self.stop.stopping.load(Ordering::Acquire)
    }

    /// 새 입력을 멈추도록 요청한다. 반복 요청도 안전하다.
    pub fn request_stop(&self) {
        self.stop.stopping.store(true, Ordering::Release);
        // SAFETY: OwnedHandle이 SetEvent 호출이 끝날 때까지 이벤트를 소유한다.
        if let Err(error) = unsafe { SetEvent(HANDLE(self.stop.event.as_raw_handle())) } {
            log::error!("훅 종료 신호를 보내지 못했다: {error}");
        }
    }

    /// 종료를 요청하고 합류한다. 스레드가 패닉했으면 `Err`.
    pub fn join(mut self) -> std::thread::Result<()> {
        self.join_thread()
    }

    fn join_thread(&mut self) -> std::thread::Result<()> {
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        self.request_stop();
        // 채널을 닫으며 깨운 작업이 훅 스레드에서 마지막 핸들을 버릴 수 있다.
        if thread.thread().id() == std::thread::current().id() {
            return Ok(());
        }
        thread.join()
    }

    fn post(&self, message: u32, wparam: WPARAM) {
        let result = {
            let Some(_running) = self.stop.while_running() else {
                return;
            };
            // SAFETY: 정수만 보낸다. 게시가 끝날 때까지 HookCleanup이 스레드 ID를 반납할 수 없다.
            unsafe { PostThreadMessageW(self.thread_id, message, wparam, LPARAM(0)) }
        };
        if let Err(e) = result {
            log::warn!("훅 스레드에 메시지를 보내지 못했다: {e}");
        }
    }
}

impl Drop for HookHandle {
    fn drop(&mut self) {
        if self.join_thread().is_err() {
            log::error!("훅 스레드 패닉");
        }
    }
}

/// 표나 판정 시간이 바뀌면 기존 동작을 끝내고 새 단축키 표로 바꾼다.
pub(super) fn take_bindings(s: &mut State, now: u32) {
    let next = s.controls.bindings.lock().expect("hook bindings").take();
    let Some(next) = next else {
        return;
    };
    s.wheel_throttle_ms = next.wheel_throttle_ms;
    if s.dispatcher.bindings_differ(
        &next.tables,
        next.long_press_ms,
        next.omni_long_press_ms,
        next.guide_hint_hold_ms,
    ) {
        s.pending_key_taps.clear();
        for action in s.dispatcher.replace_bindings(
            next.tables,
            next.long_press_ms,
            next.omni_long_press_ms,
            next.guide_hint_hold_ms,
        ) {
            s.emit_action(action, now);
        }
        rearm_deadline(s);
        sync_mode(s);
    }
}

fn initialize(
    target: GameTarget,
    dispatcher: Dispatcher,
    tx: async_channel::Sender<HookEvent>,
    records: async_channel::Sender<InputRecord>,
    stats: Arc<HookStats>,
    controls: Arc<Controls>,
    wheel_throttle_ms: u32,
) -> std::io::Result<(u32, bool)> {
    // SAFETY: 현재 스레드의 의사 핸들이다.
    if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } {
        log::warn!("훅 스레드 우선순위를 올리지 못했다: {e}");
    }
    // 메시지 큐를 먼저 만들어 `start`가 돌아온 직후의 `PostThreadMessageW`가 사라지지 않게 한다.
    // SAFETY: `msg`는 쓸 수 있는 자리다.
    let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };

    stats.last_event_ms.store(tick_ms(), Ordering::Relaxed);
    // 게시된 화면을 함께 쥐고 시작해야 첫 콜백이 빈 화면을 해제하지 않는다.
    let scene = Arc::clone(&controls.scene.read().expect("scene"));
    let state = State {
        dispatcher,
        tx,
        records,
        stats,
        target_pid: target.pid,
        foreground_pid: crate::game::foreground_pid,
        overlay_in_front: crate::window::overlay_in_front,
        watched_foreground_pid: None,
        game_foreground: false,
        event_retry: EventRetry::default(),
        debug: false,
        hook: None,
        retry_install: false,
        last_reinstall_ms: tick_ms(),
        win_event: HWINEVENTHOOK::default(),
        desktop_event: HWINEVENTHOOK::default(),
        watchdog_timer: 0,
        deadline_timer: 0,
        pending_key_taps: VecDeque::with_capacity(KEY_TAP_CAPACITY),
        controls,
        seen_wheel_epoch: 0,
        mouse_hook: None,
        last_mouse_callback_ms: 0,
        unhook_mouse: unhook,
        tree_mouse: TreeMouse::default(),
        wheel: None,
        wheel_token: 0,
        wheel_throttle_ms,
        scene,
    };
    STATE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.insert(state);
        let hook =
            install_hook().map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))?;
        state.hook = Some(hook);
        state.dispatcher.sync_modifiers(physical_modifier_sides());
        state
            .dispatcher
            .seed_held_keys(|index| async_key_down(index) == Some(true));
        // SAFETY: 콜백은 이 스레드의 메시지 루프에서만 불리고, 스레드 지역 상태만 만진다.
        let watch = |event| unsafe {
            SetWinEventHook(
                event,
                event,
                None,
                Some(foreground_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        state.win_event = watch(EVENT_SYSTEM_FOREGROUND);
        state.desktop_event = watch(EVENT_SYSTEM_DESKTOPSWITCH);
        if state.desktop_event.is_invalid() {
            log::warn!("데스크톱 전환 이벤트 훅을 걸지 못했다");
        }
        if state.win_event.is_invalid() {
            log::warn!("전경 창 이벤트 훅을 걸지 못했다");
        }
        state.watched_foreground_pid = crate::game::foreground_pid();
        let game_foreground = state.watched_foreground_pid == Some(target.pid);
        state.game_foreground = game_foreground;
        state.watchdog_timer = start_watchdog(state.win_event, |period| {
            // SAFETY: 현재 스레드에서 창과 콜백 없이 WM_TIMER를 받는다.
            unsafe { SetTimer(None, 0, period, None) }
        })?;
        // SAFETY: 인자가 없다.
        Ok((unsafe { GetCurrentThreadId() }, game_foreground))
    })
}

fn run(stop: &StopSignal) {
    let handles = [HANDLE(stop.event.as_raw_handle())];
    let mut msg = MSG::default();
    let mut releases = Vec::with_capacity(KEY_TAP_CAPACITY);
    'pump: while !stop.stopping.load(Ordering::Acquire) {
        let timeout = key_release_timeout(&releases, Instant::now());
        // SAFETY: stop이 대기 구간 동안 이벤트 핸들을 소유한다.
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&handles), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if result == WAIT_OBJECT_0 {
            break;
        }
        if result == WAIT_FAILED {
            log::error!("훅 메시지 대기 실패: {}", std::io::Error::last_os_error());
            break;
        }
        loop {
            // SAFETY: `msg`는 쓸 수 있는 자리다. 훅 콜백은 대기/이 호출 안에서 실행된다.
            let have_message = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool();
            if (have_message && msg.message == WM_QUIT) || stop.stopping.load(Ordering::Acquire) {
                break 'pump;
            }
            retry_key_releases(&mut releases, Instant::now(), replay_key_up_once);
            replay_key_taps(
                &mut releases,
                &stop.stopping,
                queued_key_tap,
                replay_key_tap_once,
            );
            if !have_message {
                break;
            }
            if stop.stopping.load(Ordering::Acquire) {
                break 'pump;
            }
            match msg.message {
                WM_TIMER => on_timer(msg.wParam.0),
                WM_SET_DEBUG => with_state(|s| s.debug = msg.wParam.0 != 0),
                WM_SET_MODE => with_state(|s| {
                    let token = s.controls.mode.load(Ordering::Acquire);
                    if token as usize == msg.wParam.0 {
                        sync_mode(s);
                        if mode_from_token(token) == Mode::Tree
                            && s.controls.mode.load(Ordering::Acquire) == token
                            && (s.foreground_pid)() == Some(s.target_pid)
                        {
                            s.dispatcher.sync_modifiers(physical_modifier_sides());
                            sync_tree_alt(s, tick_ms());
                        }
                    }
                }),
                WM_SYNC_MENUS => with_state(sync_mode),
                WM_SET_BINDINGS => with_state(|s| take_bindings(s, tick_ms())),
                WM_SIMULATE_LOSS => with_state(|s| {
                    s.cancel_tap_holds(tick_ms());
                    let _ = release_hook(&mut s.hook, unhook);
                    uninstall_mouse_hook(s);
                    publish_mouse_state(s);
                    s.retry_install = false;
                }),
                _ => {
                    // SAFETY: `PeekMessageW`가 채운 메시지다.
                    unsafe { DispatchMessageW(&msg) };
                }
            }
        }
    }
    finish_key_releases(&mut releases, replay_key_up_once);
}

fn finish_key_releases(
    releases: &mut Vec<PendingKeyRelease>,
    send_up: impl FnMut(u16) -> Result<(), SendFailure>,
) {
    let now = Instant::now();
    for release in releases.iter_mut() {
        release.due = now;
        release.attempts_left = 1;
    }
    retry_key_releases(releases, now, send_up);
}

struct HookCleanup<'a>(&'a StopSignal);

impl Drop for HookCleanup<'_> {
    fn drop(&mut self) {
        *self.0.running() = false;
        if let Some(mut s) = STATE.with(|s| s.borrow_mut().take()) {
            store_mode(&s.controls.mode, Mode::Default);
            s.dispatcher.cancel_escape();
            s.controls.clear_menu_ready();
            s.stats.mouse_state.store(0, Ordering::Release);
            let _ = release_hook(&mut s.hook, unhook);
            uninstall_mouse_hook(&mut s);
            // SAFETY: 이 스레드에서 등록한 이벤트와 타이머만 정리한다.
            unsafe {
                if !s.win_event.is_invalid() {
                    let _ = UnhookWinEvent(s.win_event);
                }
                if !s.desktop_event.is_invalid() {
                    let _ = UnhookWinEvent(s.desktop_event);
                }
                if s.watchdog_timer != 0 {
                    let _ = KillTimer(None, s.watchdog_timer);
                }
                if s.deadline_timer != 0 {
                    let _ = KillTimer(None, s.deadline_timer);
                }
            }
        }
    }
}

struct PendingKeyRelease {
    index: u16,
    blocked: bool,
    due: Instant,
    attempts_left: usize,
}

impl PendingKeyRelease {
    fn new(index: u16, blocked: bool, now: Instant) -> Self {
        Self {
            index,
            blocked,
            due: now + RELEASE_RETRY_DELAY,
            attempts_left: RELEASE_RETRIES,
        }
    }
}

fn key_release_timeout(releases: &[PendingKeyRelease], now: Instant) -> u32 {
    releases
        .iter()
        .map(|release| release.due)
        .min()
        .map_or(INFINITE, |due| {
            due.saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000) as u32
        })
}

fn retry_key_releases(
    releases: &mut Vec<PendingKeyRelease>,
    now: Instant,
    mut send_up: impl FnMut(u16) -> Result<(), SendFailure>,
) {
    releases.retain_mut(|release| {
        if release.due > now {
            return true;
        }
        let Err(failure) = send_up(release.index) else {
            return false;
        };
        release.blocked |= failure.blocked;
        release.attempts_left -= 1;
        if release.attempts_left == 0 {
            log::warn!(
                "키 {:#05x} 재생에서 재시도 후에도 키 뗌을 확인하지 못했습니다 (blocked={})",
                release.index,
                release.blocked
            );
            return false;
        }
        release.due = now + RELEASE_RETRY_DELAY;
        true
    });
}

pub(super) fn next_key_tap(
    s: &mut State,
    physical: u8,
    key_down: impl Fn(u16) -> Option<bool>,
    releasing: impl Fn(u16) -> bool,
) -> Option<u16> {
    let tracked = s.dispatcher.modifier_bits();
    while let Some(&tap) = s.pending_key_taps.front() {
        let scan = match tap {
            PendingTap::Key(key) if tracked == key.modifiers && physical == key.modifiers => {
                key.scan
            }
            // 휠 뒤 Ctrl을 놓아도 방향키만 보낼 수 있다. 다른 조합이나 실제 키 누름은 건드리지 않는다.
            PendingTap::Stash { scan, .. }
                if (tracked | physical) & !exile_core::settings::Modifiers::CTRL == 0
                    && s.dispatcher.is_fresh(scan) =>
            {
                scan
            }
            PendingTap::Key(_) | PendingTap::Stash { .. } => {
                s.pending_key_taps.pop_front();
                continue;
            }
        };
        if releasing(scan) {
            return None;
        }
        s.pending_key_taps.pop_front();
        if let PendingTap::Stash { steps, .. } = tap {
            if key_down(scan) != Some(false) {
                continue;
            }
            if steps > 1 {
                s.pending_key_taps.push_front(PendingTap::Stash {
                    scan,
                    steps: steps - 1,
                });
            }
        }
        return Some(scan);
    }
    None
}

fn queued_key_tap(releases: &[PendingKeyRelease]) -> Option<u16> {
    let mut index = None;
    with_state(|s| {
        if s.pending_key_taps.is_empty() {
            return;
        }
        if !s.game_foreground || (s.foreground_pid)() != Some(s.target_pid) {
            s.pending_key_taps.clear();
            return;
        }
        let physical = modifier_bits_from_sides(physical_modifier_sides().reported);
        index = next_key_tap(s, physical, async_key_down, |scan| {
            releases.iter().any(|release| release.index == scan)
        });
    });
    index
}

fn replay_key_taps(
    releases: &mut Vec<PendingKeyRelease>,
    stopping: &AtomicBool,
    mut next: impl FnMut(&[PendingKeyRelease]) -> Option<u16>,
    mut send: impl FnMut(u16) -> TapOutcome,
) {
    while releases.len() < KEY_TAP_CAPACITY && !stopping.load(Ordering::Acquire) {
        let Some(index) = next(releases) else { break };
        if stopping.load(Ordering::Acquire) {
            break;
        }
        match send(index) {
            TapOutcome::Complete => {}
            TapOutcome::NotSent { blocked } => {
                log::warn!("키 {index:#05x} 재생 입력을 보내지 못했습니다 (blocked={blocked})");
            }
            TapOutcome::ReleaseUnconfirmed { blocked } => {
                releases.push(PendingKeyRelease::new(index, blocked, Instant::now()));
            }
        }
    }
}

pub(super) fn unhook(hook: HHOOK) -> windows::core::Result<()> {
    // SAFETY: 이 스레드가 설치한 훅이다. Windows가 먼저 제거했으면 오류를 반환한다.
    unsafe { UnhookWindowsHookEx(hook) }
}

pub(super) fn release_hook(
    slot: &mut Option<HHOOK>,
    remove: fn(HHOOK) -> windows::core::Result<()>,
) -> windows::core::Result<bool> {
    let Some(hook) = *slot else {
        return Ok(false);
    };
    let was_installed = match remove(hook) {
        Ok(()) => true,
        Err(e) if e.code() == ERROR_INVALID_HOOK_HANDLE.to_hresult() => false,
        Err(e) => return Err(e),
    };
    *slot = None;
    Ok(was_installed)
}

pub(super) fn install_hook() -> windows::core::Result<HHOOK> {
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

pub(super) fn on_timer(id: usize) {
    if id == 0 {
        return;
    }
    with_state(|s| {
        if id == s.deadline_timer {
            emit_deadlines(s, tick_ms());
            rearm_deadline(s);
        } else if id == s.watchdog_timer {
            watch_foreground(s, true);
            let now = tick_ms();
            if s.wheel.as_ref().is_some_and(|gate| gate.idle_expired(now)) {
                end_mode(s, s.wheel_token);
            }
            mouse_watchdog(s, now, install_mouse_hook, mouse_button_down);
            watchdog(s);
            if s.deadline_timer == 0 && s.dispatcher.next_deadline(now).is_some() {
                rearm_deadline(s);
            }
        }
    });
}

fn start_watchdog(
    win_event: HWINEVENTHOOK,
    set_timer: impl FnOnce(u32) -> usize,
) -> std::io::Result<usize> {
    match set_timer(watchdog_period(win_event)) {
        0 => Err(std::io::Error::other("훅 감시 타이머를 만들지 못했습니다")),
        id => Ok(id),
    }
}

fn watchdog_period(win_event: HWINEVENTHOOK) -> u32 {
    if win_event.is_invalid() {
        FOREGROUND_POLL_MS
    } else {
        WATCHDOG_PERIOD_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start_hook() -> (HookHandle, HookInbox) {
        let settings = exile_core::settings::Settings::default();
        HookThread::start(
            GameTarget {
                pid: u32::MAX,
                hwnd: Hwnd(0),
            },
            exile_core::input::build_tables(&settings, crate::keys::resolve).unwrap(),
            &settings.timing,
        )
        .unwrap()
    }

    fn wait_for_hook_exit(handle: &HookHandle, inbox: &HookInbox) {
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        while !handle.thread.as_ref().unwrap().is_finished() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(inbox.events.is_closed() && inbox.records.is_closed());
    }

    #[test]
    #[ignore = "대화형 데스크톱 필요"]
    fn unexpected_quit_revokes_pending_mode_changes_without_masking_the_exit() {
        let (handle, inbox) = start_hook();
        let ticket = handle.mode_ticket();
        let active = handle.mode_guard(ticket);
        assert!(active());
        handle.post(WM_QUIT, WPARAM(0));
        wait_for_hook_exit(&handle, &inbox);
        assert!(!handle.stop_requested());
        assert!(!active());
        assert!(handle.enter_wheel(ticket).is_none());
        assert!(!handle.enter_tree(handle.mode_ticket()));
        handle.set_mode(Mode::Tree);
        assert_eq!(handle.mode(), Mode::Default);
        handle.join().unwrap();
    }

    #[test]
    #[ignore = "대화형 데스크톱 필요"]
    fn stopped_hook_cannot_leave_a_hidden_menu_waiting_for_a_mouse_hook() {
        for unexpected in [false, true] {
            let (handle, inbox) = start_hook();
            assert_eq!(handle.item_menu_mouse_prepared(1), None);
            assert_eq!(handle.escape_menu_mouse_prepared(2), None);
            handle.prepare_item_menu(1);
            handle.prepare_escape_menu(2);
            if unexpected {
                handle.post(WM_QUIT, WPARAM(0));
            } else {
                handle.request_stop();
                assert_eq!(handle.item_menu_mouse_prepared(1), Some(false));
                assert_eq!(handle.escape_menu_mouse_prepared(2), Some(false));
            }
            wait_for_hook_exit(&handle, &inbox);
            assert_eq!(handle.stop_requested(), !unexpected);
            handle.prepare_item_menu(3);
            handle.prepare_escape_menu(4);
            for id in [1, 3] {
                assert_eq!(handle.item_menu_mouse_prepared(id), Some(false));
                assert_eq!(handle.escape_menu_mouse_prepared(id + 1), Some(false));
            }
            handle.join().unwrap();
        }
    }

    #[test]
    #[ignore = "대화형 데스크톱 필요"]
    fn a_paste_guard_does_not_retain_the_terminated_hook_or_its_scene() {
        let (handle, _inbox) = start_hook();
        let controls = Arc::downgrade(&handle.controls);
        let active = handle.mode_guard(handle.mode_ticket());
        handle.join().unwrap();
        assert!(!active());
        assert!(controls.upgrade().is_none());
    }

    #[test]
    #[ignore = "대화형 데스크톱 필요"]
    fn last_handle_can_be_dropped_by_the_channel_waker_on_the_hook_thread() {
        use std::sync::mpsc;
        use std::task::{Context, Wake, Waker};

        struct DropOnWake {
            handle: Mutex<Option<HookHandle>>,
            done: mpsc::Sender<std::thread::ThreadId>,
        }

        impl Wake for DropOnWake {
            fn wake(self: Arc<Self>) {
                let handle = self.handle.lock().unwrap().take();
                if let Some(handle) = handle {
                    drop(handle);
                    let _ = self.done.send(std::thread::current().id());
                }
            }
        }

        let (handle, inbox) = start_hook();
        let worker = handle.thread.as_ref().unwrap().thread().id();
        let (done, completed) = mpsc::channel();
        let on_wake = Arc::new(DropOnWake {
            handle: Mutex::new(Some(handle)),
            done,
        });
        // 깨우기 도중 멈춰도 수신 대기를 취소하다가 시간 제한까지 막히지 않게 한다.
        let (finish, exit) = mpsc::channel::<()>();
        let listener = std::thread::spawn(move || {
            let waker = Waker::from(Arc::clone(&on_wake));
            let mut receive = std::pin::pin!(inbox.records.recv());
            assert!(
                receive
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            );
            on_wake
                .handle
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .request_stop();
            let _ = exit.recv();
        });
        assert_eq!(
            completed
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            worker
        );
        drop(finish);
        listener.join().unwrap();
    }

    #[test]
    fn a_hook_removed_by_windows_needs_no_retry() {
        let mut slot = Some(HHOOK(std::ptr::dangling_mut()));
        let was_live = release_hook(&mut slot, |_| {
            Err(windows::core::Error::from_hresult(
                ERROR_INVALID_HOOK_HANDLE.to_hresult(),
            ))
        });
        assert!(!was_live.unwrap());
        assert!(slot.is_none());
        assert!(!release_hook(&mut slot, |_| panic!("already removed")).unwrap());
    }

    #[test]
    fn a_missing_watchdog_fails_startup() {
        let no_event = HWINEVENTHOOK::default();
        assert!(start_watchdog(no_event, |_| 0).is_err());
        assert_eq!(start_watchdog(no_event, |_| 45).unwrap(), 45);
    }

    #[test]
    fn failed_foreground_hook_uses_shorter_polling_period() {
        assert_eq!(watchdog_period(HWINEVENTHOOK::default()), 250);
        assert_eq!(
            watchdog_period(HWINEVENTHOOK(std::ptr::dangling_mut())),
            1000
        );
    }

    #[test]
    fn stopping_during_replay_allows_only_releases_of_already_sent_keys() {
        for stop_in_selection in [false, true] {
            let stopping = AtomicBool::new(false);
            let mut queued = [0x14b, 0x14d, 0x14b].into_iter();
            let mut presses = Vec::new();
            let mut releases = Vec::new();
            replay_key_taps(
                &mut releases,
                &stopping,
                |_| {
                    if stop_in_selection {
                        stopping.store(true, Ordering::Release);
                    }
                    queued.next()
                },
                |scan| {
                    presses.push(scan);
                    stopping.store(true, Ordering::Release);
                    TapOutcome::ReleaseUnconfirmed { blocked: false }
                },
            );
            let expected = if stop_in_selection {
                &[][..]
            } else {
                &[0x14b][..]
            };
            assert_eq!(presses, expected);
            assert_eq!(queued.len(), 2, "종료 뒤 다음 키까지 꺼냈다");
            let mut retries = Vec::new();
            finish_key_releases(&mut releases, |scan| {
                retries.push(scan);
                Ok(())
            });
            assert_eq!(retries, expected);
            assert!(releases.is_empty());
        }
    }

    #[test]
    fn shutdown_attempts_each_pending_release_once_even_when_the_first_is_blocked() {
        let later = Instant::now() + std::time::Duration::from_secs(60);
        let mut releases = vec![
            PendingKeyRelease::new(0x14b, false, later),
            PendingKeyRelease::new(0x14d, true, later),
        ];
        let mut attempts = Vec::new();
        finish_key_releases(&mut releases, |scan| {
            attempts.push(scan);
            if scan == 0x14b {
                Err(SendFailure::blocked_for_test())
            } else {
                Ok(())
            }
        });
        assert_eq!(attempts, [0x14b, 0x14d]);
        assert!(releases.is_empty());
        finish_key_releases(&mut releases, |_| panic!("double release"));
    }

    #[test]
    fn replay_release_retries_wait_for_deadlines_and_stop_after_two_attempts() {
        let now = Instant::now();
        let delay = RELEASE_RETRY_DELAY;
        let mut releases = vec![
            PendingKeyRelease::new(0x11c, false, now),
            PendingKeyRelease::new(0x01c, false, now),
        ];
        let mut attempts = Vec::new();
        let mut send = |index| {
            attempts.push(index);
            if index == 0x11c {
                Err(SendFailure::blocked_for_test())
            } else {
                Ok(())
            }
        };

        assert_eq!(key_release_timeout(&releases, now), 15);
        retry_key_releases(&mut releases, now, |_| panic!("before deadline"));
        retry_key_releases(&mut releases, now + delay, &mut send);
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].attempts_left, 1);
        assert!(releases[0].blocked);
        assert_eq!(key_release_timeout(&releases, now + delay), 15);
        retry_key_releases(&mut releases, now + delay, |_| {
            panic!("before retry deadline")
        });
        retry_key_releases(&mut releases, now + delay * 2, send);
        assert_eq!(attempts, [0x11c, 0x01c, 0x11c]);
        assert_eq!(key_release_timeout(&releases, now + delay * 2), INFINITE);
    }
}
