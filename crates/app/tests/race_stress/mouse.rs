use gpui::{MouseButton, MouseUpEvent, Pixels, PlatformInput, Point, VisualTestContext};

/// simulate_mouse_up은 예약된 프레임부터 그리므로 화면 갱신 시점은 호출자가 정한다.
pub(crate) fn release_left(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });
}
