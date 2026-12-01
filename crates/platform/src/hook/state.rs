use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use exile_core::input::{Action, ActionKey, ActionPhase};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::HHOOK;

use super::controls::Controls;
use super::dispatch::{Dispatcher, EventRetry, HookEvent, HookStats, InputRecord, ReplayTap};
use super::mode::wheel_epoch;
use super::wheel::{TreeMouse, WheelGate};
use crate::PhysicalRect;

pub(super) const KEY_TAP_CAPACITY: usize = 16;

/// 훅 스레드 안에서만 쓰는 상태.
pub(super) struct State {
    pub(super) dispatcher: Dispatcher,
    pub(super) tx: async_channel::Sender<HookEvent>,
    pub(super) records: async_channel::Sender<InputRecord>,
    pub(super) stats: Arc<HookStats>,
    pub(super) target_pid: u32,
    pub(super) foreground_pid: fn() -> Option<u32>,
    pub(super) game_foreground: bool,
    pub(super) event_retry: EventRetry,
    pub(super) debug: bool,
    pub(super) hook: Option<HHOOK>,
    /// 설치 실패 뒤 다음 감시 주기에 다시 시도해야 하는지.
    pub(super) retry_install: bool,
    pub(super) last_reinstall_ms: u32,
    pub(super) win_event: HWINEVENTHOOK,
    pub(super) watchdog_timer: usize,
    pub(super) deadline_timer: usize,
    /// 시작할 때 공간을 확보하고 훅 콜백에서는 늘리지 않는다.
    pub(super) pending_key_taps: VecDeque<ReplayTap>,
    pub(super) pending_hint_release: Option<u32>,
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
        self.event_retry
            .emit(&self.tx, event, &self.stats, self.game_foreground);
    }

    pub(super) fn emit_action(&mut self, action: Action, at: u32) -> bool {
        let hint = action.key == ActionKey::GuideHint;
        if hint && action.phase == ActionPhase::Long && !self.flush_hint_release() {
            self.stats.overflow.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let sent = self.event_retry.emit(
            &self.tx,
            HookEvent::Action { action, at },
            &self.stats,
            self.game_foreground,
        );
        if hint && action.phase == ActionPhase::Release {
            self.pending_hint_release = if sent {
                None
            } else {
                self.pending_hint_release.or(Some(at))
            };
        }
        sent
    }

    /// 가득 찬 이벤트 큐 때문에 닫기가 유실되지 않도록 다음 열기보다 먼저 전달한다.
    pub(super) fn flush_hint_release(&mut self) -> bool {
        let Some(at) = self.pending_hint_release else {
            return true;
        };
        if !self.event_retry.flush(&self.tx, self.game_foreground)
            || self
                .tx
                .try_send(HookEvent::Action {
                    action: Action {
                        key: ActionKey::GuideHint,
                        phase: ActionPhase::Release,
                    },
                    at,
                })
                .is_err()
        {
            return false;
        }
        self.pending_hint_release = None;
        true
    }

    pub(super) fn cancel_tap_holds(&mut self, at: u32) {
        self.dispatcher.cancel_escape();
        self.pending_key_taps.clear();
        if let Some(action) = self.dispatcher.cancel_guide_hint() {
            self.emit_action(action, at);
        }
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
