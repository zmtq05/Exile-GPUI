#[cfg(windows)]
mod controls;
#[cfg_attr(not(windows), allow(dead_code))]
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
#[cfg_attr(not(windows), allow(dead_code))]
pub mod wheel;

#[cfg(not(windows))]
pub use crate::unsupported::hook::{HookHandle, StatsSnapshot, right_button_held, tick_ms};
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

/// Read the physical right button while the target game owns the foreground.
#[cfg(windows)]
pub fn right_button_held(target_pid: u32) -> Option<bool> {
    (crate::game::foreground_pid() == Some(target_pid))
        .then(|| mouse::mouse_button_down(MouseButton::Right))
}
