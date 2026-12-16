//! 되돌릴 수 없는 일을 0.5초 길게 눌러 확정하는 버튼.
//!
//! 화면이 [`HoldConfirm`]을 하나 들고, 버튼마다 [`HoldConfirm::button`]을, 화면 맨 위에
//! [`hold_tracker`]를 한 번 그린다. 누른 채 버튼 밖으로 나가거나, 창이 뒤로 가거나, 대상 자료가
//! 바뀌면(`generation`) 취소한다.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, DispatchPhase, Div, ElementId, FontWeight, MouseButton, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, canvas, div, prelude::*, relative,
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

    /// 누르던 것을 취소하고, 누르던 중이었는지 돌려준다.
    pub(crate) fn clear(&mut self) -> bool {
        self.0.take().is_some()
    }

    /// 진행 막대가 아직 차는 중이라 다음 프레임이 필요한지.
    pub(crate) fn is_animating(&self, now: Instant) -> bool {
        self.0
            .as_ref()
            .is_some_and(|press| now.saturating_duration_since(press.start) < HOLD_DURATION)
    }

    fn target(&self) -> Option<T> {
        self.0.as_ref().map(|press| press.target)
    }

    fn fill(&self, target: T, now: Instant) -> Option<f32> {
        self.0
            .as_ref()
            .filter(|press| press.target == target)
            .map(|press| {
                now.saturating_duration_since(press.start)
                    .div_duration_f32(HOLD_DURATION)
                    .min(1.)
            })
    }

    /// `base`(크기와 배치를 정한 칸)에 빨간 글자, 진행 막대, 누르기 처리를 붙인다.
    pub(crate) fn button<V: 'static>(
        &self,
        base: Div,
        spec: HoldButton<T>,
        owner: HoldOwner<V, T>,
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
        let theme = cx.global::<Theme>();
        let fill = self
            .fill(target, cx.background_executor().now())
            .filter(|_| enabled);
        // 누름 처리는 같은 프레임에 잰 자리를 읽으므로 화면 상태에 자리를 남기지 않는다.
        let bounds = Rc::new(Cell::new(None));
        let measured = Rc::clone(&bounds);
        let button = base
            .overflow_hidden()
            .font_weight(FontWeight::NORMAL)
            .whitespace_nowrap()
            .when(enabled, |button| {
                button.cursor_pointer().hover(|style| style.bg(FILL_STRONG))
            })
            .children(fill.map(|fill| {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(relative(fill))
                    .rounded(theme.px(SETTINGS_RADIUS, scale))
                    .bg(DANGER_BG)
                    .debug_selector(move || fill_selector)
            }))
            .child(
                div()
                    .relative()
                    .text_color(if enabled { DANGER_TEXT } else { DIM_TEXT })
                    .child(label),
            )
            .id(id)
            .debug_selector(move || selector)
            .when(enabled, |button| {
                button
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            if window.is_window_active()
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
                        MouseButton::Left,
                        cx.listener(move |view, event: &MouseUpEvent, window, cx| {
                            if (owner.hold)(view).target() != Some(target) {
                                return;
                            }
                            let generation = (owner.generation)(view, cx);
                            let release = (owner.hold)(view).release(
                                event.position,
                                window.is_window_active(),
                                generation,
                                cx.background_executor().now(),
                            );
                            match release {
                                HoldRelease::Confirmed(target) => {
                                    (owner.confirmed)(view, target, cx);
                                }
                                HoldRelease::TooShort | HoldRelease::Canceled => {}
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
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
}

/// 길게 누르는 버튼 하나의 모양과 이름.
pub(crate) struct HoldButton<T> {
    pub(crate) target: T,
    pub(crate) label: SharedString,
    pub(crate) id: ElementId,
    pub(crate) selector: String,
    /// 진행 막대의 테스트 선택자.
    pub(crate) fill_selector: String,
    /// 이 버튼을 그린 때의 자료 세대. 다시 그리기 전에 자료가 바뀌었으면 누름을 받지 않는다.
    pub(crate) generation: u64,
    pub(crate) enabled: bool,
}

/// 버튼과 추적기가 화면 `V`에서 상태를 찾고 확정을 알리는 길.
pub(crate) struct HoldOwner<V, T: 'static> {
    pub(crate) hold: fn(&mut V) -> &mut HoldConfirm<T>,
    pub(crate) generation: fn(&V, &App) -> u64,
    pub(crate) confirmed: fn(&mut V, T, &mut Context<V>),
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
                if phase == DispatchPhase::Capture && event.button != MouseButton::Left {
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
                    let generation = (owner.generation)(view, cx);
                    let hold = (owner.hold)(view);
                    if hold.target().is_none() {
                        return;
                    }
                    if event.pressed_button == Some(MouseButton::Left) {
                        hold.track(event.position, window.is_window_active(), generation);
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
