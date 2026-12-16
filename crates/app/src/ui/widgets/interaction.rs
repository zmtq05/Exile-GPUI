use gpui::{ClickEvent, MouseButton};

pub(crate) fn is_left_click(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Mouse(event)
        if event.down.button == MouseButton::Left && event.up.button == MouseButton::Left)
}

pub(crate) fn is_action_click(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Keyboard(_)) || is_left_click(event)
}
