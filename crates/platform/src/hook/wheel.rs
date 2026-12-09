//! 모드별 마우스 입력 판정. 콜백에서 할당하거나 기다리지 않는다.

use exile_core::geometry::PhysicalPoint;
use exile_core::input::Mode;
use exile_core::settings::Modifiers;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Right,
    Middle,
}

impl MouseButton {
    fn bit(self) -> u8 {
        match self {
            Self::Right => 1,
            Self::Middle => 2,
        }
    }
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
    /// 다중 세트 젬 링크가 보이는 동안 수정키 없는 휠로 세트를 넘긴다.
    LinksWheel {
        up: bool,
    },
    Button {
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
    },
}

#[derive(Default)]
pub(super) struct TreeMouse {
    blocked: u8,
    passed: u8,
}

impl TreeMouse {
    pub fn needs_hook(&self, mode: Mode) -> bool {
        mode != Mode::Default || self.blocked != 0 || self.passed != 0
    }

    pub fn reconcile_held_buttons(&mut self, mut is_down: impl FnMut(MouseButton) -> bool) {
        for button in [MouseButton::Right, MouseButton::Middle] {
            let bit = button.bit();
            if (self.blocked | self.passed) & bit != 0 && !is_down(button) {
                self.blocked &= !bit;
                self.passed &= !bit;
            }
        }
    }

    pub fn on_button(
        &mut self,
        button: MouseButton,
        down: bool,
        tree_foreground: bool,
        point: PhysicalPoint,
        accepts_input: impl FnOnce() -> bool,
    ) -> (bool, Option<MouseEvent>) {
        let bit = button.bit();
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
        let mut event = None;
        let _ = self.try_wheel(up, now, epoch, |candidate| {
            event = Some(candidate);
            true
        });
        event
    }

    /// Returns `None` when throttled, otherwise whether the event was admitted.
    pub fn try_wheel(
        &mut self,
        up: bool,
        now: u32,
        epoch: u32,
        admit: impl FnOnce(MouseEvent) -> bool,
    ) -> Option<bool> {
        self.last_input = now;
        if self
            .last_sent
            .is_some_and(|last| now.wrapping_sub(last) < self.throttle_ms)
        {
            return None;
        }
        let admitted = admit(MouseEvent::Wheel { up, epoch });
        if admitted {
            self.last_sent = Some(now);
        }
        Some(admitted)
    }

    pub fn idle_expired(&self, now: u32) -> bool {
        now.wrapping_sub(self.last_input) >= 10_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_return_clears_released_right_button_and_keeps_held_middle_button() {
        let point = PhysicalPoint { x: 0, y: 0 };
        let mut mouse = TreeMouse::default();
        let right = MouseButton::Right;
        let middle = MouseButton::Middle;
        for button in [right, middle] {
            assert!(mouse.on_button(button, true, true, point, || true).0);
        }

        mouse.reconcile_held_buttons(|button| button == middle);
        assert_eq!(
            mouse.on_button(right, true, false, point, || true),
            (false, None)
        );
        assert!(mouse.on_button(middle, false, false, point, || true).0);
        assert!(!mouse.needs_hook(Mode::Default));
    }
}
