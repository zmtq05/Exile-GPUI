//! 클릭을 동작으로 받을지 가르는 조건.

use gpui::{ClickEvent, MouseButton};

/// 왼쪽 단추로 누르고 뗀 마우스 클릭.
pub(crate) fn is_left_click(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Mouse(event)
        if event.down.button == MouseButton::Left && event.up.button == MouseButton::Left)
}

/// 왼쪽 클릭이나 키보드로 누른 버튼.
pub(crate) fn is_action_click(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Keyboard(_)) || is_left_click(event)
}
