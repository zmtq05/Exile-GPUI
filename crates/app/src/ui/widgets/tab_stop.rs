use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gpui::{
    App, Bounds, ClickEvent, Div, ElementId, FocusHandle, Global, Pixels, Role, Stateful, Window,
    canvas, prelude::*, transparent_black,
};

use super::{
    super::theme::{self, Theme},
    Pressable,
};

pub(crate) struct TabStops {
    focus_after_press: FocusHandle,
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

pub(crate) enum FocusedStop {
    Disabled,
    At(Bounds<Pixels>),
}

impl TabStops {
    pub(crate) fn new(focus_after_press: FocusHandle) -> Self {
        Self {
            focus_after_press,
            in_disabled: Cell::new(false),
            stops: RefCell::default(),
        }
    }

    pub(crate) fn in_disabled(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|stops| stops.in_disabled.get())
    }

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

pub(crate) fn tab_stop(button: Stateful<Div>, enabled: bool, cx: &App) -> Stateful<Div> {
    let Some(stops) = cx.try_global::<TabStops>().filter(|_| enabled) else {
        return button;
    };
    let color = cx.global::<Theme>().colors.focus_border;
    let Some(id) = gpui::Element::id(&button) else {
        return button;
    };
    let mut map = stops.stops.borrow_mut();
    let stop = map.entry(id).or_insert_with(|| TabStop {
        handle: cx.focus_handle().tab_stop(true),
        drawn: Rc::default(),
    });
    let drawn = stop.drawn.clone();
    let focus_after_press = stops.focus_after_press.clone();
    button
        .track_focus(&stop.handle)
        .focus_visible(move |style| style.border_color(color))
        .on_any_mouse_down(move |_, window, cx| {
            if !window.default_prevented() {
                window.prevent_default();
                window.focus(&focus_after_press, cx);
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

pub(crate) trait TabPressable {
    fn tab_pressable(
        self,
        id: impl Into<ElementId>,
        enabled: bool,
        cx: &App,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>;
}

impl TabPressable for Div {
    fn tab_pressable(
        self,
        id: impl Into<ElementId>,
        enabled: bool,
        cx: &App,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        tab_stop(self.pressable(id, enabled, action), enabled, cx)
    }
}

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
