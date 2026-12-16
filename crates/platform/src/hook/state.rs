use std::cell::RefCell;
use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use exile_core::input::{Action, ActionKey, ActionPhase};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::HHOOK;

use super::controls::Controls;
use super::dispatch::{Dispatcher, EventRetry, HookEvent, HookStats, InputRecord, ReplayTap};
use super::mode::wheel_epoch;
use super::thread::SILENCE_LIMIT_MS;
use super::wheel::{TreeMouse, WheelGate};
use crate::ScrollRegion;

pub(super) const KEY_TAP_CAPACITY: usize = 16;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum CalibrationPress {
    #[default]
    Up,
    Passed,
    Owned(NonZeroU64),
}

pub(super) struct State {
    pub(super) dispatcher: Dispatcher,
    pub(super) tx: async_channel::Sender<HookEvent>,
    pub(super) records: async_channel::Sender<InputRecord>,
    pub(super) stats: Arc<HookStats>,
    pub(super) target_pid: u32,
    pub(super) foreground_pid: fn() -> Option<u32>,
    pub(super) watched_foreground_pid: Option<u32>,
    pub(super) game_foreground: bool,
    pub(super) calibration_pressed: [CalibrationPress; 7],
    pub(super) event_retry: EventRetry,
    pub(super) debug: bool,
    pub(super) hook: Option<HHOOK>,
    pub(super) retry_install: bool,
    pub(super) last_reinstall_ms: u32,
    pub(super) win_event: HWINEVENTHOOK,
    pub(super) watchdog_timer: usize,
    pub(super) deadline_timer: usize,
    pub(super) pending_key_taps: VecDeque<ReplayTap>,
    pub(super) pending_hint_release: [Option<u32>; 2],
    pub(super) controls: Arc<Controls>,
    pub(super) seen_wheel_epoch: u32,
    pub(super) mouse_hook: Option<HHOOK>,
    pub(super) last_mouse_callback_ms: u32,
    pub(super) unhook_mouse: fn(HHOOK),
    pub(super) tree_mouse: TreeMouse,
    pub(super) wheel: Option<WheelGate>,
    pub(super) wheel_token: u64,
    pub(super) wheel_throttle_ms: u32,
    pub(super) popup: Option<ScrollRegion>,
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

    pub(super) fn emit_action(&mut self, action: Action, at: u32) -> bool {
        if action.key == ActionKey::TreeHide {
            return self.event_retry.emit_tree_alt(
                &self.tx,
                HookEvent::Action { action, at },
                &self.stats,
                self.game_foreground,
            );
        }
        let hint = PICTURES.iter().position(|&key| key == action.key);
        if hint.is_some() && action.phase == ActionPhase::Long && !self.flush_hint_release() {
            self.stats.overflow.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let sent = self.event_retry.emit(
            &self.tx,
            HookEvent::Action { action, at },
            &self.stats,
            self.game_foreground,
        );
        if let Some(i) = hint
            && action.phase == ActionPhase::Release
        {
            self.pending_hint_release[i] = if sent {
                None
            } else {
                self.pending_hint_release[i].or(Some(at))
            };
        }
        sent
    }

    pub(super) fn flush_hint_release(&mut self) -> bool {
        for (key, pending) in PICTURES.into_iter().zip(&mut self.pending_hint_release) {
            let Some(at) = *pending else {
                continue;
            };
            if !self.event_retry.flush(&self.tx, self.game_foreground)
                || self
                    .tx
                    .try_send(HookEvent::Action {
                        action: Action {
                            key,
                            phase: ActionPhase::Release,
                        },
                        at,
                    })
                    .is_err()
            {
                return false;
            }
            *pending = None;
        }
        true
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
