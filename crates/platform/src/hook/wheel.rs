//! 모드별 마우스 입력 판정. 콜백에서 할당하거나 기다리지 않는다.

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Mode, scene::SurfaceId};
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
        id: SurfaceId,
        up: bool,
    },
    /// 페이지가 여럿인 고정 메모 위에서 수정키 없는 휠로 페이지를 넘긴다.
    /// `id`는 메모 창이고, `index`는 그 창에서 페이지가 여럿인 메모만 위에서부터 0부터 센 순번이다.
    NotepadWheel {
        id: SurfaceId,
        index: usize,
        up: bool,
    },
    StashPress {
        id: u64,
        point: PhysicalPoint,
    },
    Button {
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
    },
    /// 마우스 훅 복구 중 뗌 좌표를 잃은 드래그는 저장하지 않는다.
    CancelDrag,
}

#[derive(Default, PartialEq, Eq)]
enum DragRecovery {
    #[default]
    None,
    AwaitingRelease,
    Cancelled,
}

#[derive(Default)]
pub(super) struct TreeMouse {
    blocked: u8,
    passed: u8,
    drag_recovery: DragRecovery,
}

impl TreeMouse {
    pub fn needs_hook(&self, mode: Mode) -> bool {
        mode != Mode::Default || self.blocked != 0 || self.passed != 0
    }

    pub fn hook_installed(&mut self) {
        if self.blocked & MouseButton::Right.bit() != 0 && self.drag_recovery == DragRecovery::None
        {
            self.drag_recovery = DragRecovery::AwaitingRelease;
        }
    }

    pub fn reconcile_held_buttons(
        &mut self,
        keep_drag: bool,
        mut is_down: impl FnMut(MouseButton) -> bool,
    ) -> Option<MouseEvent> {
        let blocked = self.blocked;
        for button in [MouseButton::Right, MouseButton::Middle] {
            let bit = button.bit();
            if keep_drag && button == MouseButton::Right && blocked & bit != 0 {
                continue;
            }
            if (self.blocked | self.passed) & bit != 0 && !is_down(button) {
                self.blocked &= !bit;
                self.passed &= !bit;
            }
        }
        let cleared = blocked & !self.blocked;
        (cleared & MouseButton::Right.bit() != 0
            && std::mem::take(&mut self.drag_recovery) != DragRecovery::Cancelled)
            .then_some(MouseEvent::CancelDrag)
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
            // 복구 뒤 다시 눌렀다면 이전에 버튼을 뗀 위치를 알 수 없다.
            if tree_foreground
                && button == MouseButton::Right
                && self.drag_recovery == DragRecovery::AwaitingRelease
            {
                self.drag_recovery = DragRecovery::Cancelled;
                return (true, Some(MouseEvent::CancelDrag));
            }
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
            if button == MouseButton::Right
                && std::mem::take(&mut self.drag_recovery) == DragRecovery::Cancelled
            {
                return (true, None);
            }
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

        assert_eq!(mouse.reconcile_held_buttons(false, |_| true), None);
        assert_eq!(
            mouse.reconcile_held_buttons(false, |button| button == middle),
            Some(MouseEvent::CancelDrag)
        );
        assert_eq!(
            mouse.on_button(right, true, false, point, || true),
            (false, None)
        );
        assert!(mouse.on_button(middle, false, false, point, || true).0);
        assert!(!mouse.needs_hook(Mode::Default));
    }

    #[test]
    fn recovery_ignores_passed_right_and_blocked_middle_presses() {
        let point = PhysicalPoint { x: 0, y: 0 };
        let mut mouse = TreeMouse::default();
        for (button, accepted) in [(MouseButton::Right, false), (MouseButton::Middle, true)] {
            let (blocked, _) = mouse.on_button(button, true, true, point, || accepted);
            assert_eq!(blocked, accepted);
        }

        assert_eq!(mouse.reconcile_held_buttons(true, |_| false), None);
        assert!(!mouse.needs_hook(Mode::Default));
    }
}
