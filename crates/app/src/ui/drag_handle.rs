use std::{cell::Cell, rc::Rc};

use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use exile_platform::hook::PrimaryPress;
use gpui::{App, Bounds, Div, MouseButton, Pixels, prelude::*};

use super::theme::{self, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleEvent {
    /// 잡는 자리를 왼쪽 버튼으로 눌렀다. 화면 물리 좌표다.
    DragStart(PrimaryPress),
    /// 잡는 자리를 오른쪽 버튼으로 눌렀다. 저장한 위치를 지운다.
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

fn inner_physical(bounds: Bounds<Pixels>, scale: f32) -> PhysicalRect {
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

pub(crate) fn drag_area(
    area: Div,
    areas: &Rc<HitAreas>,
    theme: &Theme,
    scale: f32,
    on_event: impl Fn(HandleEvent, &mut App) + Clone + 'static,
) -> Div {
    let state = areas.state.get();
    let fill = match state {
        HandleState::Idle => None,
        HandleState::Hovered => Some(theme.colors.fill_strong),
        HandleState::Dragging => Some(theme.colors.accent_bg),
    };
    let inset = 4.;
    let area = drag_events(area, on_event)
        .px(theme.px(inset, scale))
        .mx(theme.px(-inset, scale))
        .rounded(theme.radius(theme::Radius::Control, scale))
        .when_some(fill, |area, fill| area.bg(fill))
        .map(|area| match state {
            HandleState::Dragging => area.cursor_grabbing(),
            HandleState::Idle | HandleState::Hovered => area.cursor_grab(),
        });
    hit_area(area, areas, |areas| &areas.grip)
}

pub(crate) fn hit_area(
    area: Div,
    areas: &Rc<HitAreas>,
    slot: fn(&HitAreas) -> &Cell<Option<PhysicalRect>>,
) -> Div {
    let areas = Rc::clone(areas);
    area.relative().child(
        gpui::canvas(
            move |bounds, window, _| {
                slot(&areas).set(Some(inner_physical(bounds, window.scale_factor())));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

pub(crate) fn drag_events(
    area: Div,
    on_event: impl Fn(HandleEvent, &mut App) + Clone + 'static,
) -> Div {
    let on_reset = on_event.clone();
    area.on_mouse_down(MouseButton::Left, move |event, window, cx| {
        on_event(HandleEvent::DragStart(primary_press(event, window)), cx);
    })
    .on_mouse_down(MouseButton::Right, move |_, _, cx| {
        on_reset(HandleEvent::ResetPosition, cx);
    })
}
