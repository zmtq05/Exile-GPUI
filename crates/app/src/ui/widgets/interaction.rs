use gpui::{
    App, ClickEvent, CursorStyle, Div, ElementId, MouseButton, Stateful, Window, prelude::*,
};

use super::super::theme::Theme;

/// 누를 수 있는 것은 모두 여기를 거친다. `on_click`은 `clippy.toml`이 막는다.
///
/// id를 여기서 정하는 까닭: GPUI는 id 없는 div의 hover를 다시 그리지 않는다.
pub trait Pressable: Sized {
    /// 왼쪽 클릭과 키보드를 받는다. 꺼져 있으면 아무 일도 없고 커서도 화살표다.
    /// hover 색은 부품(`Look` 등)이 `enabled`를 보고 정한다.
    fn pressable(
        self,
        id: impl Into<ElementId>,
        enabled: bool,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>;

    /// [`Pressable::pressable`]에 켜져 있을 때의 기본 hover 바탕을 더한다. hover가 없는 맨 `div`에 쓴다.
    fn pressable_fill(
        self,
        id: impl Into<ElementId>,
        enabled: bool,
        theme: &Theme,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>;
}

impl Pressable for Div {
    fn pressable(
        self,
        id: impl Into<ElementId>,
        enabled: bool,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let mut element = self.id(id);
        element.style().mouse_cursor = Some(if enabled {
            CursorStyle::PointingHand
        } else {
            CursorStyle::Arrow
        });
        element.when(enabled, |element| {
            #[allow(clippy::disallowed_methods, reason = "Pressable의 구현")]
            element.on_click(move |event, window, cx| {
                if is_press(event) {
                    action(event, window, cx);
                }
            })
        })
    }

    fn pressable_fill(
        self,
        id: impl Into<ElementId>,
        enabled: bool,
        theme: &Theme,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        self.when(enabled, |element| {
            element.hover(|style| style.bg(theme.colors.fill_strong))
        })
        .pressable(id, enabled, action)
    }
}

/// 왼쪽 버튼 클릭과 키보드. 터치는 받지 않는다. 다른 버튼으로 뗀 누름도 `on_click`에 오므로 거른다.
pub(crate) fn is_press(event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(event) => {
            event.down.button == MouseButton::Left && event.up.button == MouseButton::Left
        }
        ClickEvent::Keyboard(_) => true,
        ClickEvent::Touch(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::Pressable;
    use crate::ui::theme::{self, Theme};
    use gpui::{
        Context, CursorStyle, FocusHandle, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
        MouseButton, TestAppContext, Window, div, point, prelude::*, px,
    };
    use std::{cell::Cell, rc::Rc};

    struct Press {
        focus: FocusHandle,
        enabled: bool,
        presses: Rc<Cell<usize>>,
    }

    impl Render for Press {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let presses = self.presses.clone();
            div().child(
                div()
                    .size(px(40.))
                    .track_focus(&self.focus)
                    .debug_selector(|| "press".into())
                    .pressable_fill(
                        "press",
                        self.enabled,
                        cx.global::<Theme>(),
                        move |_, _, _| presses.set(presses.get() + 1),
                    )
                    .on_aux_click(|_, _, _| {}),
            )
        }
    }

    #[gpui::test]
    fn press_takes_left_click_and_keyboard_only_when_enabled(cx: &mut TestAppContext) {
        theme::install_test_theme(cx, theme::FONT_FAMILY, 14);
        let os = cx.read(|cx| cx.platform_info().os);
        let presses = Rc::new(Cell::new(0));
        let shared = presses.clone();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Press {
                focus,
                enabled: true,
                presses: shared,
            }
        });
        let inside = point(px(10.), px(10.));
        for enabled in [true, false] {
            view.update(cx, |view, cx| {
                view.enabled = enabled;
                cx.notify();
            });
            // 첫 프레임의 포인터 자리(0,0)를 벗어난다.
            for position in [inside, point(px(100.), px(100.))] {
                cx.simulate_mouse_move(position, None, Modifiers::default());
                cx.run_until_parked();
            }
            let fill = |cx: &mut gpui::VisualTestContext| {
                cx.update(|window, cx| {
                    let theme = cx.global::<Theme>();
                    window.painted_quads().iter().any(|quad| {
                        quad.background.as_solid() == Some(theme.colors.fill_strong.into())
                    })
                })
            };
            assert!(!fill(cx), "enabled={enabled}: hover without a pointer");
            cx.simulate_mouse_move(inside, None, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(fill(cx), enabled, "enabled={enabled}: hover");

            let before = presses.get();
            cx.simulate_click(inside, Modifiers::default());
            assert_eq!(presses.get() - before, usize::from(enabled), "left click");
            cx.simulate_mouse_down(inside, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(inside, MouseButton::Right, Modifiers::default());
            assert_eq!(presses.get() - before, usize::from(enabled), "right click");
            // 오른쪽 버튼 듣는 곳이 있으면 왼쪽으로 누르고 오른쪽으로 떼도 `on_click`에 온다.
            cx.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(inside, MouseButton::Right, Modifiers::default());
            assert_eq!(
                presses.get() - before,
                usize::from(enabled),
                "mixed buttons"
            );
            let keystroke = Keystroke::parse_with_os("enter", os).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(KeyUpEvent { keystroke });
            assert_eq!(presses.get() - before, 2 * usize::from(enabled), "keyboard");
        }
    }

    #[test]
    fn pointer_cursor_only_when_enabled() {
        for (enabled, expected) in [
            (true, CursorStyle::PointingHand),
            (false, CursorStyle::Arrow),
        ] {
            let mut element = div()
                .cursor_pointer()
                .pressable("press", enabled, |_, _, _| {});
            assert_eq!(element.style().mouse_cursor, Some(expected), "{enabled}");
        }
    }
}
