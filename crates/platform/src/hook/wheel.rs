//! 모드별 마우스 입력 판정. 콜백에서 할당하거나 기다리지 않는다.

use exile_core::geometry::PhysicalPoint;
use exile_core::input::Mode;
use exile_core::settings::Modifiers;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeWheel {
    Resize,
    Opacity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Wheel {
        up: bool,
        epoch: u32,
    },
    TreeWheel {
        kind: TreeWheel,
        up: bool,
    },
    Button {
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
    },
}

/// 트리 버튼은 큐가 밀려 통과시킨 첫 누름과 이미 막은 첫 누름을 뗌까지 기억한다.
#[derive(Default)]
pub(super) struct TreeMouse {
    blocked: u8,
    passed: u8,
}

impl TreeMouse {
    pub fn needs_hook(&self, mode: Mode) -> bool {
        mode != Mode::Default || self.blocked != 0 || self.passed != 0
    }

    pub fn on_button(
        &mut self,
        button: MouseButton,
        down: bool,
        tree_foreground: bool,
        point: PhysicalPoint,
        accepts_input: impl FnOnce() -> bool,
    ) -> (bool, Option<MouseEvent>) {
        let bit = match button {
            MouseButton::Right => 1,
            MouseButton::Middle => 2,
        };
        let blocked = self.blocked & bit != 0;
        if down {
            if blocked || self.passed & bit != 0 || !tree_foreground {
                return (blocked, None);
            }
            if !accepts_input() {
                self.passed |= bit;
                return (false, None);
            }
            self.blocked |= bit;
        } else {
            self.passed &= !bit;
            if !blocked {
                return (false, None);
            }
            self.blocked &= !bit;
        }
        (
            true,
            Some(MouseEvent::Button {
                button,
                down,
                point,
            }),
        )
    }

    pub fn on_wheel(tree_foreground: bool, modifiers: u8, up: bool) -> (bool, Option<MouseEvent>) {
        if !tree_foreground {
            return (false, None);
        }
        let kind = match modifiers {
            Modifiers::CTRL => TreeWheel::Resize,
            Modifiers::SHIFT => TreeWheel::Opacity,
            _ => return (false, None),
        };
        (true, Some(MouseEvent::TreeWheel { kind, up }))
    }
}

pub struct WheelGate {
    throttle_ms: u32,
    last_sent: Option<u32>,
    last_input: u32,
}

impl WheelGate {
    pub fn new(throttle_ms: u32, now: u32) -> Self {
        Self {
            throttle_ms,
            last_sent: None,
            last_input: now,
        }
    }

    /// 반환값이 없어도 호출자는 휠 입력을 막는다.
    pub fn on_wheel(&mut self, up: bool, now: u32, epoch: u32) -> Option<MouseEvent> {
        self.last_input = now;
        if self
            .last_sent
            .is_some_and(|last| now.wrapping_sub(last) < self.throttle_ms)
        {
            return None;
        }
        self.last_sent = Some(now);
        Some(MouseEvent::Wheel { up, epoch })
    }

    pub fn idle_expired(&self, now: u32) -> bool {
        now.wrapping_sub(self.last_input) >= 10_000
    }
}
