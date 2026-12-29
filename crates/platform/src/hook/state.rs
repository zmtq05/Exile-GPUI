use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use exile_core::input::{Action, ActionKey};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::HHOOK;

use super::controls::Controls;
use super::dispatch::{Dispatcher, EventRetry, HookEvent, HookStats, InputRecord, ReplayTap};
use super::mode::wheel_epoch;
use super::thread::SILENCE_LIMIT_MS;
use super::wheel::{TreeMouse, WheelGate};
use exile_core::input::scene::Scene;

pub(super) const KEY_TAP_CAPACITY: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingTap {
    Key(ReplayTap),
    Stash { scan: u16, steps: u16 },
}

pub(super) struct State {
    pub(super) dispatcher: Dispatcher,
    pub(super) tx: async_channel::Sender<HookEvent>,
    pub(super) records: async_channel::Sender<InputRecord>,
    pub(super) stats: Arc<HookStats>,
    pub(super) target_pid: u32,
    pub(super) foreground_pid: fn() -> Option<u32>,
    pub(super) overlay_in_front: fn() -> bool,
    pub(super) watched_foreground_pid: Option<u32>,
    pub(super) game_foreground: bool,
    pub(super) event_retry: EventRetry,
    pub(super) debug: bool,
    pub(super) hook: Option<HHOOK>,
    pub(super) retry_install: bool,
    pub(super) last_reinstall_ms: u32,
    pub(super) win_event: HWINEVENTHOOK,
    pub(super) desktop_event: HWINEVENTHOOK,
    pub(super) watchdog_timer: usize,
    pub(super) deadline_timer: usize,
    pub(super) pending_key_taps: VecDeque<PendingTap>,
    pub(super) controls: Arc<Controls>,
    pub(super) seen_wheel_epoch: u32,
    pub(super) mouse_hook: Option<HHOOK>,
    pub(super) last_mouse_callback_ms: u32,
    pub(super) unhook_mouse: fn(HHOOK) -> windows::core::Result<()>,
    pub(super) tree_mouse: TreeMouse,
    pub(super) wheel: Option<WheelGate>,
    pub(super) wheel_token: u64,
    pub(super) wheel_throttle_ms: u32,
    pub(super) scene: Arc<Scene>,
}

const PICTURES: [ActionKey; 2] = [ActionKey::GuideHint, ActionKey::ZoneLayout];

impl State {
    pub(super) fn keyboard_reinstall_due(&self, now: u32) -> bool {
        self.retry_install
            || (now.wrapping_sub(self.last_reinstall_ms) >= SILENCE_LIMIT_MS
                && now.wrapping_sub(self.stats.last_event_ms.load(Ordering::Relaxed))
                    >= SILENCE_LIMIT_MS)
    }

    pub(super) fn emit(&mut self, event: HookEvent) {
        self.event_retry
            .emit(&self.tx, event, &self.stats, self.game_foreground);
    }

    pub(super) fn sync_gem_cut_alt(&mut self, previous: bool) {
        let held = self.dispatcher.alt_held();
        if self.game_foreground && held != previous {
            let id = self.controls.gem_cut_id();
            if id != 0 {
                self.emit(HookEvent::GemCutAlt { id, held });
            }
        }
    }

    pub(super) fn emit_action(&mut self, action: Action, at: u32) -> bool {
        let event = HookEvent::Action {
            action,
            at,
            alt: self.dispatcher.alt_held(),
            mode_ticket: self.controls.mode.load(Ordering::Acquire),
        };
        if action.key == ActionKey::TreeHide {
            self.event_retry
                .emit_tree_alt(&self.tx, event, &self.stats, self.game_foreground)
        } else {
            self.event_retry
                .emit(&self.tx, event, &self.stats, self.game_foreground)
        }
    }

    pub(super) fn cancel_tap_holds(&mut self, at: u32) {
        self.dispatcher.cancel_escape();
        self.pending_key_taps.clear();
        for key in PICTURES {
            if let Some(action) = self.dispatcher.cancel_picture(key) {
                self.emit_action(action, at);
            }
        }
    }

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

pub(super) fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut guard) = s.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            f(state);
        }
    });
}
