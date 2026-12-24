use gpui::{
    App, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, MouseDownEvent, Pixels, Window, prelude::*,
};

pub(crate) trait Disable: Element + Styled + InteractiveElement {
    fn disabled(self, when: bool) -> impl IntoElement {
        if !when {
            return self.into_any();
        }
        Disabled(
            self.capture_key_down(|_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .capture_key_up(|_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            }),
        )
        .into_any()
    }
}

impl<E: Element + Styled + InteractiveElement> Disable for E {}

/// 끈 것의 투명도(R11).
const DISABLED_OPACITY: f32 = 0.55;

/// 꺼 두었지만 고르고 고칠 수 있는 줄. `disabled` 안에서 쓰면 두 번 흐려진다.
pub(crate) fn dimmed(row: Div, when: bool) -> Div {
    row.when(when, |row| row.opacity(DISABLED_OPACITY))
}

struct Disabled<E>(E);

impl<E: Element + Styled> Element for Disabled<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = (E::PrepaintState, Option<Hitbox>);

    fn id(&self) -> Option<ElementId> {
        self.0.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.0.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.0.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // GPUI는 입력 영역을 prepaint에서, 그리기 영역을 paint에서 따로 정한다.
        // 자식의 입력 영역만 비우면 휠은 바깥 스크롤에 닿고 중첩된 자식은 이미 비어 있다.
        let outer = !window.content_mask().bounds.is_empty();
        self.0.style().opacity = outer.then_some(DISABLED_OPACITY);
        let hitbox = outer.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
        let state = window.with_content_mask(
            Some(ContentMask {
                bounds: Bounds::default(),
            }),
            |window| self.0.prepaint(id, inspector, bounds, layout, window, cx),
        );
        (state, hitbox)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (state, hitbox) = state;
        // 캔버스 스크롤바처럼 자식의 입력 영역을 거치지 않는 누름도 막는다.
        if let Some(hitbox) = hitbox.take() {
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase.capture() && hitbox.is_hovered(window) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        }
        self.0
            .paint(id, inspector, bounds, layout, state, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Pressable, Disable};
    use gpui::{
        Context, FocusHandle, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, ScrollDelta,
        ScrollEvent, TestAppContext, Window, div, point, prelude::*, px,
    };

    struct Controls {
        focus: FocusHandle,
        off: bool,
        clicks: usize,
        steps: usize,
    }

    impl Render for Controls {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(
                    div()
                        .size(px(40.))
                        .track_focus(&self.focus)
                        .pressable("step", true, cx.listener(|this, _, _, _| this.clicks += 1))
                        .on_scroll(cx.listener(|this, _, _, _| this.steps += 1)),
                )
                .disabled(self.off)
        }
    }

    #[gpui::test]
    fn disabled_with_focus_blocks_wheel_click_and_enter(cx: &mut TestAppContext) {
        let os = cx.read(|cx| cx.platform_info().os);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Controls {
                focus,
                off: false,
                clicks: 0,
                steps: 0,
            }
        });
        for off in [false, true] {
            view.update(cx, |view, cx| {
                view.off = off;
                cx.notify();
            });
            cx.run_until_parked();
            let keystroke = Keystroke::parse_with_os("enter", os).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(KeyUpEvent { keystroke });
            let position = point(px(10.), px(10.));
            cx.simulate_click(position, Modifiers::default());
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Lines(point(0., 1.)),
                ..Default::default()
            });
            cx.run_until_parked();
            assert_eq!(
                view.read_with(cx, |view, _| (view.clicks, view.steps)),
                (2, 1),
                "off={off}"
            );
        }
    }
}
