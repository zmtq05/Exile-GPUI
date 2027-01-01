use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gpui::{
    App, Bounds, Div, ElementId, FocusHandle, Global, Pixels, Role, Stateful, Window, canvas,
    prelude::*, transparent_black,
};

use super::super::theme::{self, Theme};

/// 설정 창에서 Tab으로 닿는 단추. 가려진 단추까지 스크롤하려고 그린 자리도 기억한다.
pub(crate) struct TabStops {
    /// 마우스로 누른 단추 대신 포커스를 받는 창. ESC 한 번으로 이전 화면에 가게 한다.
    window_focus: FocusHandle,
    /// 꺼진 본문을 그리는 동안 참이다.
    in_disabled: Cell<bool>,
    stops: RefCell<HashMap<ElementId, TabStop>>,
}

struct TabStop {
    handle: FocusHandle,
    drawn: Rc<Cell<Drawn>>,
}

#[derive(Clone, Copy, Default)]
struct Drawn {
    bounds: Bounds<Pixels>,
    disabled: bool,
}

impl Global for TabStops {}

/// Tab으로 포커스를 옮긴 곳.
pub(crate) enum FocusedStop {
    /// 꺼진 화면의 단추라 건너뛴다.
    Disabled,
    At(Bounds<Pixels>),
}

impl TabStops {
    pub(crate) fn new(window_focus: FocusHandle) -> Self {
        Self {
            window_focus,
            in_disabled: Cell::new(false),
            stops: RefCell::default(),
        }
    }

    pub(crate) fn in_disabled(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|stops| stops.in_disabled.get())
    }

    /// 꺼진 본문을 그린다. 그 안의 단추와 입력 칸은 Tab이 건너뛴다.
    pub(crate) fn draw_disabled<R>(cx: &mut App, draw: impl FnOnce(&mut App) -> R) -> R {
        let set = |cx: &App, value| {
            cx.try_global::<Self>()
                .map(|stops| stops.in_disabled.replace(value))
        };
        let before = set(cx, true);
        let result = draw(cx);
        if let Some(before) = before {
            set(cx, before);
        }
        result
    }

    pub(crate) fn focused(&self, window: &Window) -> Option<FocusedStop> {
        let stops = self.stops.borrow();
        let stop = stops.values().find(|stop| stop.handle.is_focused(window))?;
        let drawn = stop.drawn.get();
        Some(if drawn.disabled {
            FocusedStop::Disabled
        } else {
            FocusedStop::At(drawn.bounds)
        })
    }
}

/// Tab으로 닿고 Space와 Enter로 누르는 단추. 초점은 단추가 가진 테두리의 색으로 보인다.
pub(crate) fn tab_stop(button: Stateful<Div>, enabled: bool, cx: &App) -> Stateful<Div> {
    let Some(stops) = cx.try_global::<TabStops>().filter(|_| enabled) else {
        return button;
    };
    let color = cx.global::<Theme>().colors.focus_border;
    let id = gpui::Element::id(&button).expect("설정 단추의 ID");
    let mut map = stops.stops.borrow_mut();
    let stop = map.entry(id).or_insert_with(|| TabStop {
        handle: cx.focus_handle().tab_stop(true),
        drawn: Rc::default(),
    });
    let drawn = stop.drawn.clone();
    let window_focus = stops.window_focus.clone();
    button
        .track_focus(&stop.handle)
        .focus_visible(move |style| style.border_color(color))
        .on_any_mouse_down(move |_, window, cx| {
            if !window.default_prevented() {
                window.prevent_default();
                window.focus(&window_focus, cx);
            }
        })
        .child(
            canvas(
                move |bounds, _, cx| {
                    drawn.set(Drawn {
                        bounds,
                        disabled: TabStops::in_disabled(cx),
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
}

/// 테두리가 없는 단추에 초점 테두리의 자리를 더한다.
pub(crate) fn framed_tab_stop(
    button: Stateful<Div>,
    enabled: bool,
    scale: f32,
    cx: &App,
) -> Stateful<Div> {
    let button = button
        .border(theme::border_width(scale))
        .border_color(transparent_black());
    tab_stop(button, enabled, cx)
}

/// 스위치와 그 둘레의 초점 테두리. 스위치의 자리는 그대로다.
pub(crate) fn switch_stop(
    button: Stateful<Div>,
    label: &'static str,
    checked: bool,
    enabled: bool,
    scale: f32,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.global::<Theme>();
    let border = theme::border_width(scale);
    let inset = theme.px(4., scale);
    button
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(checked.into())
        .when(enabled, |button| {
            let button = button
                .rounded(theme.radius(theme::Radius::Control, scale))
                .px(inset)
                .mx(-(inset + border));
            framed_tab_stop(button, true, scale, cx)
        })
}
