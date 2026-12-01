use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::HHOOK;

use super::controls::Controls;
use super::dispatch::{Dispatcher, ForegroundRetry, HookEvent, HookStats};
use super::mode::wheel_epoch;
use super::wheel::{TreeMouse, WheelGate};
use crate::PhysicalRect;

/// 훅 스레드 안에서만 쓰는 상태.
pub(super) struct State {
    pub(super) dispatcher: Dispatcher,
    pub(super) tx: async_channel::Sender<HookEvent>,
    pub(super) stats: Arc<HookStats>,
    pub(super) target_pid: u32,
    pub(super) foreground_pid: fn() -> Option<u32>,
    pub(super) game_foreground: bool,
    pub(super) foreground_retry: ForegroundRetry,
    pub(super) debug: bool,
    pub(super) hook: Option<HHOOK>,
    /// 설치 실패 뒤 다음 감시 주기에 다시 시도해야 하는지.
    pub(super) retry_install: bool,
    pub(super) last_reinstall_ms: u32,
    pub(super) win_event: HWINEVENTHOOK,
    pub(super) watchdog_timer: usize,
    pub(super) deadline_timer: usize,
    pub(super) pending_escape_taps: u32,
    pub(super) controls: Arc<Controls>,
    pub(super) seen_wheel_epoch: u32,
    pub(super) mouse_hook: Option<HHOOK>,
    pub(super) unhook_mouse: fn(HHOOK),
    pub(super) tree_mouse: TreeMouse,
    pub(super) wheel: Option<WheelGate>,
    pub(super) wheel_token: u64,
    pub(super) wheel_throttle_ms: u32,
    // Last coherent hit box; a concurrent placement must not make an
    // unrelated wheel outside the popup suddenly pass through.
    pub(super) popup: Option<(PhysicalRect, bool)>,
}

impl State {
    pub(super) fn emit(&mut self, event: HookEvent) {
        self.foreground_retry
            .emit(&self.tx, event, &self.stats, self.game_foreground);
    }

    pub(super) fn cancel_escape(&mut self) {
        self.dispatcher.cancel_escape();
        self.pending_escape_taps = 0;
    }

    /// 키와 타이머는 현재 모드만 아니라 마지막으로 관측한 뒤의 휠 진입도 반영한다.
    pub(super) fn observe_mode(&mut self) -> u64 {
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
    pub(super) static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 상태가 있고 빌려 쓸 수 있을 때만 `f`를 부른다.
pub(super) fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut guard) = s.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            f(state);
        }
    });
}
