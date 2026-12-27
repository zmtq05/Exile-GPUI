use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, DispatchPhase, Div, ElementId, FontWeight, MouseButton, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Rgba, SharedString, Stateful, Window, canvas, div, prelude::*,
    relative,
};

use super::super::theme::*;

const HOLD_DURATION: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRelease<T> {
    Confirmed(T),
    TooShort,
    Canceled,
}

struct Press<T> {
    target: T,
    generation: u64,
    start: Instant,
    bounds: Bounds<Pixels>,
}

pub(super) struct HoldPaint {
    pub(super) fill: Rgba,
    pub(super) label: Rgba,
    pub(super) hint: Rgba,
}

pub(super) fn hold_paint(theme: &Theme, enabled: bool, filling: bool) -> HoldPaint {
    let colors = &theme.colors;
    HoldPaint {
        // 투명한 버튼 뒤에 밝은 게임 화면이 비쳐도 진행 표시 위 글자의 대비를 지킨다.
        fill: colors.background.blend(colors.danger.alpha(0.34)),
        label: match (enabled, filling) {
            (true, true) => colors.text,
            (true, false) => colors.danger_text,
            (false, _) => colors.muted_text,
        },
        // 진행 면이 힌트 아래까지 오면 보조 글자색으로는 대비가 부족하다.
        hint: if filling {
            colors.text
        } else {
            colors.muted_text
        },
    }
}

pub struct HoldConfirm<T>(Option<Press<T>>);

impl<T> Default for HoldConfirm<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Copy + PartialEq> HoldConfirm<T> {
    pub fn begin(&mut self, target: T, generation: u64, start: Instant, bounds: Bounds<Pixels>) {
        self.0 = Some(Press {
            target,
            generation,
            start,
            bounds,
        });
    }

    pub fn track(&mut self, position: Point<Pixels>, active: bool, generation: u64) {
        if self.0.as_ref().is_some_and(|press| {
            !active || press.generation != generation || !press.bounds.contains(&position)
        }) {
            self.0 = None;
        }
    }

    pub fn release(
        &mut self,
        position: Point<Pixels>,
        active: bool,
        generation: u64,
        now: Instant,
    ) -> HoldRelease<T> {
        self.track(position, active, generation);
        match self.0.take() {
            Some(press) if now.saturating_duration_since(press.start) >= HOLD_DURATION => {
                HoldRelease::Confirmed(press.target)
            }
            Some(_) => HoldRelease::TooShort,
            None => HoldRelease::Canceled,
        }
    }

    pub(crate) fn clear(&mut self) -> bool {
        self.0.take().is_some()
    }

    pub(crate) fn is_animating(&self, now: Instant) -> bool {
        self.0
            .as_ref()
            .is_some_and(|press| now.saturating_duration_since(press.start) < HOLD_DURATION)
    }

    pub(crate) fn target(&self) -> Option<T> {
        self.0.as_ref().map(|press| press.target)
    }

    /// 누른 뒤 세대가 바뀌었으면 취소한다. 놓을 때도 걸러지지만 채움을 바로 지운다.
    pub(crate) fn expire(&mut self, generation: u64) {
        if self
            .0
            .as_ref()
            .is_some_and(|press| press.generation != generation)
        {
            self.0 = None;
        }
    }

    pub(crate) fn fill(&self, target: T, now: Instant) -> Option<f32> {
        self.0
            .as_ref()
            .filter(|press| press.target == target)
            .map(|press| {
                now.saturating_duration_since(press.start)
                    .div_duration_f32(HOLD_DURATION)
                    .min(1.)
            })
    }

    /// `base`가 평소와 hover 색을 정한다.
    pub(crate) fn button<V: 'static>(
        &self,
        base: Div,
        spec: HoldButton<T>,
        owner: HoldOwner<V, T>,
        theme: &Theme,
        scale: f32,
        cx: &Context<V>,
    ) -> Div
    where
        T: 'static,
    {
        let HoldButton {
            target,
            label,
            id,
            selector,
            fill_selector,
            generation,
            enabled,
        } = spec;
        let fill = self
            .fill(target, cx.background_executor().now())
            .filter(|_| enabled);
        let paint = hold_paint(theme, enabled, fill.is_some());
        let show_hold_hint = !label.contains("길게");
        let button = base
            .relative()
            .overflow_hidden()
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .children(fill.map(|fill| {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(relative(fill))
                    .rounded(theme.radius(Radius::Control, scale))
                    .bg(paint.fill)
                    .debug_selector(move || fill_selector)
            }))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_between()
                    .gap(theme.px(5., scale))
                    .child(
                        div()
                            .text_color(paint.label)
                            .debug_selector({
                                let selector = selector.clone();
                                let label = label.clone();
                                move || format!("{selector}:{label}")
                            })
                            .child(label),
                    )
                    .when(show_hold_hint, |content| {
                        content.child(
                            div()
                                .text_size(theme.px(TEXT_SUB, scale))
                                .text_color(paint.hint)
                                .child("길게"),
                        )
                    }),
            )
            .id(id)
            .debug_selector(move || selector);
        hold_press(button, enabled.then_some((target, generation)), owner, cx)
    }
}

/// `button`에 누르기·놓기를 잇고, 누른 채 벗어났는지 볼 영역을 잰다. 모양이 다른 버튼도 길게
/// 누르기는 모두 이 함수를 쓴다. `press`가 None이면 누를 수 없다.
pub(crate) fn hold_press<V: 'static, T: Copy + PartialEq + 'static>(
    button: Stateful<Div>,
    press: Option<(T, u64)>,
    owner: HoldOwner<V, T>,
    cx: &Context<V>,
) -> Div {
    let bounds = Rc::new(Cell::new(None));
    let measured = Rc::clone(&bounds);
    let button = button.when_some(press, |button, (target, generation)| {
        button
            .on_mouse_down(
                owner.button,
                cx.listener(move |view, _, window, cx| {
                    if (owner.valid)(view, window, cx)
                        && (owner.generation)(view, cx) == generation
                        && let Some(bounds) = bounds.get()
                    {
                        (owner.hold)(view).begin(
                            target,
                            generation,
                            cx.background_executor().now(),
                            bounds,
                        );
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                owner.button,
                cx.listener(move |view, event: &MouseUpEvent, window, cx| {
                    if (owner.hold)(view).target() != Some(target) {
                        return;
                    }
                    let valid = (owner.valid)(view, window, cx);
                    let generation = (owner.generation)(view, cx);
                    let release = (owner.hold)(view).release(
                        event.position,
                        valid,
                        generation,
                        cx.background_executor().now(),
                    );
                    match release {
                        HoldRelease::Confirmed(target) => {
                            (owner.confirmed)(view, target, window, cx);
                        }
                        HoldRelease::TooShort | HoldRelease::Canceled => {}
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                owner.button,
                cx.listener(move |view, _, _, cx| {
                    let hold = (owner.hold)(view);
                    if hold.target() == Some(target) {
                        hold.clear();
                        cx.notify();
                    }
                }),
            )
    });
    div()
        .flex_shrink_0()
        .on_children_prepainted(move |children, _, _| {
            measured.set(children.first().copied());
        })
        .child(button)
}

pub(crate) struct HoldButton<T> {
    pub(crate) target: T,
    pub(crate) label: SharedString,
    pub(crate) id: ElementId,
    pub(crate) selector: String,
    pub(crate) fill_selector: String,
    pub(crate) generation: u64,
    pub(crate) enabled: bool,
}

pub(crate) struct HoldOwner<V, T: 'static> {
    pub(crate) hold: fn(&mut V) -> &mut HoldConfirm<T>,
    pub(crate) generation: fn(&V, &App) -> u64,
    pub(crate) button: MouseButton,
    /// 설정 창은 창 활성 여부, 오버레이는 게임 전경 여부를 확인한다(W0-11).
    pub(crate) valid: fn(&V, &Window, &App) -> bool,
    pub(crate) confirmed: fn(&mut V, T, &mut Window, &mut Context<V>),
}

impl<V, T> Clone for HoldOwner<V, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V, T> Copy for HoldOwner<V, T> {}

/// 누른 채 버튼이나 창 밖으로 나가는 움직임을 본다. Win32는 누르는 동안 마우스를 붙잡으므로
/// hover 대신 capture 단계에서 모든 움직임을 받는다.
pub(crate) fn hold_tracker<V: 'static, T: Copy + PartialEq>(
    owner: HoldOwner<V, T>,
    cx: &Context<V>,
) -> impl IntoElement + use<V, T> {
    let view = cx.weak_entity();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let up_view = view.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button != owner.button {
                    let _ = up_view.update(cx, |view, cx| {
                        if (owner.hold)(view).clear() {
                            cx.notify();
                        }
                    });
                }
            });
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = view.update(cx, |view, cx| {
                    let valid = (owner.valid)(view, window, cx);
                    let generation = (owner.generation)(view, cx);
                    let hold = (owner.hold)(view);
                    if hold.target().is_none() {
                        return;
                    }
                    if event.pressed_button == Some(owner.button) {
                        hold.track(event.position, valid, generation);
                    } else {
                        hold.clear();
                    }
                    if hold.target().is_none() {
                        cx.notify();
                    }
                });
            });
        },
    )
    .absolute()
    .size_0()
}
