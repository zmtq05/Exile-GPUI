#[cfg(windows)]
mod controls;
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "후크 스레드는 Windows에만 있다")
)]
pub mod dispatch;
#[cfg(windows)]
mod foreground;
#[cfg(windows)]
mod keyboard;
#[cfg(windows)]
mod mode;
#[cfg(windows)]
mod mouse;
#[cfg(windows)]
mod state;
#[cfg(all(test, windows))]
mod tests;
#[cfg(windows)]
mod thread;
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "후크 스레드는 Windows에만 있다")
)]
pub mod wheel;

#[cfg(not(windows))]
pub use crate::unsupported::hook::{HookHandle, StatsSnapshot, tick_ms};
pub use dispatch::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ScrollRegion {
    pub rect: crate::PhysicalRect,
    pub scrollable: bool,
}

#[cfg(windows)]
pub use mode::wheel_epoch;
#[cfg(windows)]
pub use thread::{GameTarget, HookHandle, HookInbox, HookThread, StatsSnapshot, tick_ms};
pub use wheel::{MouseButton, MouseEvent, TreeWheel, WheelGate};
