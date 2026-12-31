use std::{cell::Cell, rc::Rc};

use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use exile_platform::hook::PrimaryPress;
use gpui::{App, Bounds, Div, MouseButton, Pixels, Rgba, div, prelude::*};

use super::theme::{self, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleEvent {
    /// 손잡이를 왼쪽 버튼으로 눌렀다. 화면 물리 좌표다.
    DragStart(PrimaryPress),
    /// 손잡이를 오른쪽 버튼으로 눌렀다. 저장한 위치를 지운다.
    ResetPosition,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HandleState {
    #[default]
    Idle,
    Hovered,
    Dragging,
}

/// 클릭이 게임으로 통과하는 창에서 클릭을 받는 부분들의 창 안 물리 픽셀 영역. 조정자가 커서가
/// 이 영역 중 하나에 올라올 때만 창이 클릭을 받게 바꾼다.
#[derive(Debug, Default)]
pub struct HitAreas {
    /// 본문도 포함하는 시각 효과용 상태. 클릭을 받는 영역은 iter()로만 결정한다.
    pub pointer_over: Cell<bool>,
    pub grip: Cell<Option<PhysicalRect>>,
    /// 가이드 창의 타이머 버튼. 타이머가 꺼져 있거나 다른 창이면 None.
    pub timer: Cell<Option<PhysicalRect>>,
    /// 커서가 타이머 버튼을 벗어난 횟수. 벗어나면 창이 클릭 통과로 바뀌어 GPUI가 움직임을 못 볼 수
    /// 있으므로, 조정자가 세고 창은 누르던 것을 취소한다.
    pub timer_exits: Cell<u64>,
    /// 조정자가 쓰고 창은 그리기만 한다. 클릭이 통과하는 동안에는 GPUI가 커서를 모른다.
    pub state: Cell<HandleState>,
}

impl HitAreas {
    pub fn iter(&self) -> impl Iterator<Item = PhysicalRect> {
        [self.grip.get(), self.timer.get()].into_iter().flatten()
    }
}

pub(crate) fn primary_press(event: &gpui::MouseDownEvent, window: &gpui::Window) -> PrimaryPress {
    let screen = window.bounds().origin + event.position;
    let scale = window.scale_factor();
    PrimaryPress {
        time: exile_platform::mouse_pos::message_time(),
        point: PhysicalPoint {
            x: (f32::from(screen.x) * scale).round() as i32,
            y: (f32::from(screen.y) * scale).round() as i32,
        },
    }
}

pub(crate) fn inner_physical(bounds: Bounds<Pixels>, scale: f32) -> PhysicalRect {
    let left = (f32::from(bounds.left()) * scale).ceil();
    let top = (f32::from(bounds.top()) * scale).ceil();
    let right = (f32::from(bounds.right()) * scale).floor();
    let bottom = (f32::from(bounds.bottom()) * scale).floor();
    PhysicalRect {
        x: left as i32,
        y: top as i32,
        width: (right - left).max(0.) as u32,
        height: (bottom - top).max(0.) as u32,
    }
}

/// 점 여섯 개짜리 이동 손잡이. 잡는 영역은 24×20이지만 음수 여백으로 15×15만 차지해
/// 줄 높이와 창 크기를 바꾸지 않는다. `color`는 평소 점 색이다.
pub(crate) fn drag_handle(
    areas: &Rc<HitAreas>,
    color: Rgba,
    theme: &Theme,
    scale: f32,
    on_event: impl Fn(HandleEvent, &mut App) + Clone + 'static,
) -> Div {
    let state = areas.state.get();
    let (dots, fill) = match state {
        HandleState::Idle => (color, None),
        HandleState::Hovered => (Rgba { a: 1., ..color }, Some(theme.colors.fill_strong)),
        HandleState::Dragging => (theme.colors.accent_text, Some(theme.colors.accent_bg)),
    };
    let dot = theme.px(2., scale);
    let column = || {
        div()
            .flex()
            .flex_col()
            .gap(dot)
            .children((0..3).map(|_| div().size(dot).bg(dots)))
    };
    let on_reset = on_event.clone();
    let areas = Rc::clone(areas);
    div()
        .relative()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(dot)
        .w(theme.px(24., scale))
        .h(theme.px(20., scale))
        .ml(theme.px(-5., scale))
        .mr(theme.px(-4., scale))
        .mt(theme.px(-2., scale))
        .mb(theme.px(-3., scale))
        .rounded(theme.radius(theme::Radius::Control, scale))
        .when_some(fill, |handle, fill| handle.bg(fill))
        .map(|handle| match state {
            HandleState::Dragging => handle.cursor_grabbing(),
            HandleState::Idle | HandleState::Hovered => handle.cursor_grab(),
        })
        .child(column())
        .child(column())
        .child(
            gpui::canvas(
                move |bounds, window, _| {
                    areas
                        .grip
                        .set(Some(inner_physical(bounds, window.scale_factor())));
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            on_event(HandleEvent::DragStart(primary_press(event, window)), cx);
        })
        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
            on_reset(HandleEvent::ResetPosition, cx);
        })
}
