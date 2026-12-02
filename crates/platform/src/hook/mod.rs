mod controls;
pub mod dispatch;
mod foreground;
mod keyboard;
mod mode;
mod mouse;
mod state;
#[cfg(test)]
mod tests;
mod thread;
pub mod wheel;

pub use dispatch::*;
pub use mode::wheel_epoch;
pub use thread::{GameTarget, HookHandle, HookInbox, HookThread, StatsSnapshot, tick_ms};
pub use wheel::{MouseButton, MouseEvent, TreeWheel, WheelGate};

/// Read the physical right button while the target game owns the foreground.
pub fn right_button_held(target_pid: u32) -> Option<bool> {
    (crate::game::foreground_pid() == Some(target_pid))
        .then(|| mouse::mouse_button_down(MouseButton::Right))
}
