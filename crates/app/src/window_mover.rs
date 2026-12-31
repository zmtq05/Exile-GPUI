use std::{collections::VecDeque, rc::Rc};

use exile_core::geometry::{PhysicalPoint, PhysicalRect, drag_into};
use exile_platform::{
    hook::{HookHandle, PrimaryButtons, PrimaryPress},
    mouse_pos::{cursor_physical, primary_button_down},
};

use crate::ui::drag_handle::{HandleState, HitAreas};

const NEAR_MARGIN: i64 = 48;

#[derive(Default)]
pub(crate) struct Drag {
    presses: VecDeque<(PrimaryPress, PhysicalRect)>,
}

impl Drag {
    pub(crate) fn start(&mut self, press: PrimaryPress, rect: PhysicalRect) {
        self.presses.push_back((press, rect));
    }

    pub(crate) fn active(&self) -> bool {
        !self.presses.is_empty()
    }

    pub(crate) fn cancel(&mut self) {
        self.presses.clear();
    }

    pub(crate) fn input(hook: Option<&HookHandle>) -> (Option<PhysicalPoint>, PrimaryButtons) {
        let cursor = cursor_physical();
        let Some(hook) = hook else {
            return (cursor, PrimaryButtons::default());
        };
        let down = primary_button_down();
        let mut buttons = hook.shared_stats().primary_buttons();
        if !down {
            buttons.held = None;
        }
        (cursor, buttons)
    }

    pub(crate) fn poll_in_client(
        &mut self,
        client: PhysicalRect,
        cursor: Option<PhysicalPoint>,
        buttons: PrimaryButtons,
    ) -> MoveStep {
        match self.sample(client, cursor, buttons) {
            Some((rect, false)) => MoveStep::Moved(rect),
            Some((rect, true)) => MoveStep::Released(PhysicalRect {
                x: rect.x.saturating_sub(client.x),
                y: rect.y.saturating_sub(client.y),
                ..rect
            }),
            None => MoveStep::Idle,
        }
    }

    pub(crate) fn sample(
        &mut self,
        client: PhysicalRect,
        cursor: Option<PhysicalPoint>,
        buttons: PrimaryButtons,
    ) -> Option<(PhysicalRect, bool)> {
        while let Some(&(press, rect)) = self.presses.front() {
            let up = buttons.released(press);
            if up.is_none() && buttons.held == Some(press) {
                return Some((drag_into(rect, press.point, cursor?, client), false));
            }
            self.presses.pop_front();
            let Some(up) = up else { continue };
            let placed = drag_into(rect, press.point, up, client);
            if let Some((_, next)) = self.presses.front_mut() {
                next.x = placed.x;
                next.y = placed.y;
            }
            if placed != rect {
                return Some((placed, true));
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveStep {
    Idle,
    /// 드래그 미리보기는 화면 기준이다.
    Moved(PhysicalRect),
    /// 저장할 위치는 게임 클라이언트의 왼쪽 위 기준이다.
    Released(PhysicalRect),
}

impl MoveStep {
    /// `preview`를 이 단계에 맞춘다. 창을 다시 놓아야 하는지와 새로 저장할 위치를 돌려준다.
    pub(crate) fn settle(
        self,
        dragging: bool,
        preview: &mut Option<PhysicalRect>,
    ) -> (bool, Option<PhysicalRect>) {
        match self {
            Self::Idle => (!dragging && preview.take().is_some(), None),
            Self::Moved(rect) => {
                *preview = Some(rect);
                (true, None)
            }
            Self::Released(rect) => {
                *preview = None;
                (true, Some(rect))
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct WindowMover {
    areas: Rc<HitAreas>,
    /// 창 전체가 늘 클릭을 받는다. 입력 모드를 바꾸지 않는다.
    always_clickable: bool,
    interactive: bool,
    drag: Drag,
    near: bool,
    over_timer: bool,
}

fn contains(rect: PhysicalRect, margin: i64, point: PhysicalPoint) -> bool {
    let (x, y) = (i64::from(point.x), i64::from(point.y));
    x >= i64::from(rect.x) - margin
        && x < i64::from(rect.x) + i64::from(rect.width) + margin
        && y >= i64::from(rect.y) - margin
        && y < i64::from(rect.y) + i64::from(rect.height) + margin
}

impl WindowMover {
    pub(crate) fn new(areas: Rc<HitAreas>) -> Self {
        Self {
            areas,
            ..Self::default()
        }
    }

    pub(crate) fn always_clickable(areas: Rc<HitAreas>) -> Self {
        Self {
            always_clickable: true,
            interactive: true,
            ..Self::new(areas)
        }
    }

    pub(crate) fn handle_state(&self) -> HandleState {
        self.areas.state.get()
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.active()
    }

    pub(crate) fn wants_fast_poll(&self) -> bool {
        self.near || self.drag.active()
    }

    pub(crate) fn start(&mut self, press: PrimaryPress, placed: Option<PhysicalRect>) {
        if let Some(rect) = placed.filter(|_| self.interactive) {
            self.drag.start(press, rect);
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.drag.cancel();
    }

    pub(crate) fn poll(
        &mut self,
        bounds: Option<(PhysicalRect, PhysicalRect)>,
        cursor: Option<PhysicalPoint>,
        buttons: PrimaryButtons,
        set_mode: impl FnOnce(bool) -> bool,
    ) -> MoveStep {
        self.areas.pointer_over.set(
            bounds
                .zip(cursor)
                .is_some_and(|((rect, _), at)| contains(rect, 0, at)),
        );
        let Some((guide, client)) = bounds else {
            self.drag.cancel();
            self.near = false;
            self.set_over_timer(false);
            self.set_interactive(false, set_mode);
            self.update_handle(false);
            return MoveStep::Idle;
        };
        let step = self.drag.poll_in_client(client, cursor, buttons);
        self.near = cursor.is_some_and(|cursor| contains(guide, NEAR_MARGIN, cursor));
        let over = |area: PhysicalRect| {
            cursor.is_some_and(|cursor| {
                contains(
                    PhysicalRect {
                        x: guide.x.saturating_add(area.x),
                        y: guide.y.saturating_add(area.y),
                        ..area
                    },
                    0,
                    cursor,
                )
            })
        };
        let hovering = self.areas.iter().any(over);
        let over_grip = self.areas.grip.get().is_some_and(over);
        self.set_over_timer(self.areas.timer.get().is_some_and(over));
        self.set_interactive(self.drag.active() || hovering, set_mode);
        self.update_handle(over_grip);
        step
    }

    fn set_over_timer(&mut self, over: bool) {
        if std::mem::replace(&mut self.over_timer, over) && !over {
            let exits = &self.areas.timer_exits;
            exits.set(exits.get().wrapping_add(1));
        }
    }

    pub(crate) fn guide_paint_state(&self) -> (HandleState, bool, u64) {
        (
            self.handle_state(),
            self.areas.pointer_over.get(),
            self.areas.timer_exits.get(),
        )
    }

    /// 손잡이가 실제로 클릭을 받을 때만 강조한다.
    fn update_handle(&self, over_grip: bool) {
        self.areas.state.set(if self.drag.active() {
            HandleState::Dragging
        } else if over_grip && self.interactive {
            HandleState::Hovered
        } else {
            HandleState::Idle
        });
    }

    fn set_interactive(&mut self, wanted: bool, set_mode: impl FnOnce(bool) -> bool) {
        if !self.always_clickable && wanted != self.interactive && set_mode(wanted) {
            self.interactive = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: PhysicalRect = PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    const GUIDE: PhysicalRect = PhysicalRect {
        x: 740,
        y: 860,
        width: 440,
        height: 200,
    };

    fn mover() -> WindowMover {
        let areas = Rc::new(HitAreas::default());
        areas.grip.set(Some(PhysicalRect {
            x: 400,
            y: 180,
            width: 12,
            height: 14,
        }));
        areas.timer.set(Some(PhysicalRect {
            x: 10,
            y: 180,
            width: 17,
            height: 15,
        }));
        WindowMover::new(areas)
    }

    #[test]
    fn guide_hover_excludes_near_margin_and_does_not_intercept_body_clicks() {
        let mut mover = mover();
        for (bounds, x, expected) in [
            (Some(GUIDE), 739, false),
            (Some(GUIDE), 740, true),
            (Some(GUIDE), 1179, true),
            (Some(GUIDE), 1180, false),
            (Some(GUIDE), 900, true),
            (None, 900, false),
        ] {
            let before = mover.guide_paint_state();
            let changed = mover.areas.pointer_over.get() != expected;
            assert_eq!(observe(&mut mover, bounds, at(x, 900), false).1, None);
            assert_eq!(mover.areas.pointer_over.get(), expected, "{bounds:?} {x}");
            assert_eq!(mover.guide_paint_state() != before, changed);
        }
    }

    fn at(x: i32, y: i32) -> Option<PhysicalPoint> {
        Some(PhysicalPoint { x, y })
    }

    fn press(point: PhysicalPoint) -> PrimaryPress {
        PrimaryPress { time: 17, point }
    }

    fn held(press: PrimaryPress) -> PrimaryButtons {
        let mut buttons = PrimaryButtons::default();
        buttons.held = Some(press);
        buttons
    }

    fn released(press: PrimaryPress, point: PhysicalPoint) -> PrimaryButtons {
        let mut buttons = held(press);
        buttons.release(point);
        buttons
    }

    fn observe(
        mover: &mut WindowMover,
        guide: Option<PhysicalRect>,
        cursor: Option<PhysicalPoint>,
        down: bool,
    ) -> (MoveStep, Option<bool>) {
        let mut mode = None;
        let mut buttons = PrimaryButtons::default();
        buttons.held = mover.drag.presses.front().map(|&(press, _)| press);
        if !down && let Some(point) = cursor {
            buttons.release(point);
        }
        let step = mover.poll(guide.map(|g| (g, CLIENT)), cursor, buttons, |wanted| {
            mode = Some(wanted);
            true
        });
        (step, mode)
    }

    #[test]
    fn failed_mode_changes_retry_without_accepting_a_drag() {
        let mut mover = mover();
        let cursor = at(1145, 1045);
        mover.poll(
            Some((GUIDE, CLIENT)),
            cursor,
            PrimaryButtons::default(),
            |_| false,
        );
        mover.start(press(cursor.unwrap()), Some(GUIDE));
        assert!(!mover.dragging());
        assert_eq!(
            observe(&mut mover, Some(GUIDE), cursor, false).1,
            Some(true)
        );
        mover.poll(None, None, PrimaryButtons::default(), |_| false);
        assert_eq!(observe(&mut mover, None, None, false).1, Some(false));
        assert_eq!(observe(&mut mover, None, None, false).1, None);
    }

    #[test]
    fn only_the_handle_takes_clicks() {
        let mut mover = mover();
        let poll = observe(&mut mover, Some(GUIDE), at(800, 900), false);
        assert_eq!(poll.1, None);
        assert!(mover.wants_fast_poll());
        let poll = observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        assert_eq!(poll.1, Some(true));
        let poll = observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        assert_eq!(poll.1, None);
        let poll = observe(&mut mover, Some(GUIDE), at(100, 100), false);
        assert_eq!(poll.1, Some(false));
        assert!(!mover.wants_fast_poll());
    }

    #[test]
    fn the_handle_edge_is_exact() {
        let mut mover = mover();
        let poll = observe(&mut mover, Some(GUIDE), at(1139, 1045), false);
        assert_eq!(poll.1, None);
        let poll = observe(&mut mover, Some(GUIDE), at(1140, 1040), false);
        assert_eq!(poll.1, Some(true));
        let poll = observe(&mut mover, Some(GUIDE), at(1152, 1045), false);
        assert_eq!(poll.1, Some(false));
    }

    #[test]
    fn the_timer_takes_clicks_only_while_shown() {
        let mut mover = mover();
        let poll = observe(&mut mover, Some(GUIDE), at(749, 1045), false);
        assert_eq!(poll.1, None);
        let poll = observe(&mut mover, Some(GUIDE), at(750, 1040), false);
        assert_eq!(poll.1, Some(true));
        let poll = observe(&mut mover, Some(GUIDE), at(766, 1054), false);
        assert_eq!(poll.1, None);
        let poll = observe(&mut mover, Some(GUIDE), at(767, 1054), false);
        assert_eq!(poll.1, Some(false));
        mover.areas.timer.set(None);
        let poll = observe(&mut mover, Some(GUIDE), at(800, 1045), false);
        assert_eq!(poll.1, None);
    }

    #[test]
    fn leaving_the_timer_button_is_counted_once() {
        let mut mover = mover();
        let exits = |mover: &WindowMover| mover.areas.timer_exits.get();
        observe(&mut mover, Some(GUIDE), at(100, 100), false);
        observe(&mut mover, Some(GUIDE), at(750, 1040), false);
        assert_eq!(exits(&mover), 0);
        observe(&mut mover, Some(GUIDE), at(100, 100), false);
        observe(&mut mover, Some(GUIDE), at(100, 100), false);
        assert_eq!(exits(&mover), 1);
        observe(&mut mover, Some(GUIDE), at(750, 1040), false);
        observe(&mut mover, None, at(750, 1040), false);
        assert_eq!(exits(&mover), 2);
    }

    #[test]
    fn a_press_outside_interactive_mode_does_not_start_a_drag() {
        let mut mover = mover();
        mover.start(press(PhysicalPoint { x: 1145, y: 1045 }), Some(GUIDE));
        assert!(!mover.dragging());
    }

    #[test]
    fn drag_release_ignores_later_motion_even_after_a_click() {
        for always in [false, true] {
            for held in [0, 20] {
                let mut m = if always {
                    WindowMover::always_clickable(mover().areas)
                } else {
                    mover()
                };
                let start = at(1145, 1045).unwrap();
                observe(&mut m, Some(GUIDE), Some(start), false);
                m.start(press(start), Some(GUIDE));
                if held != 0 {
                    observe(&mut m, Some(GUIDE), at(start.x + held, start.y), true);
                }
                let up = PhysicalPoint {
                    x: start.x + held,
                    ..start
                };
                let later = PhysicalPoint {
                    x: up.x + 60,
                    ..start
                };
                let buttons = released(press(start), up);
                let step = m.poll(Some((GUIDE, CLIENT)), Some(later), buttons, |_| true);
                let saved = step.settle(m.dragging(), &mut None).1;
                assert_eq!(saved.map(|r| r.x - GUIDE.x), (held != 0).then_some(held));
                assert!(!m.dragging());
            }
        }
    }

    #[test]
    fn drag_ends_at_the_first_release_even_if_another_press_is_held() {
        let first = press(PhysicalPoint { x: 1145, y: 1045 });
        let next = PrimaryPress {
            time: first.time + 1,
            ..first
        };
        let up = PhysicalPoint {
            x: 1165,
            ..first.point
        };
        let later = at(1400, 1000);
        let mut buttons = released(first, up);
        buttons.held = Some(next);
        let placed = PhysicalRect {
            x: GUIDE.x + 20,
            ..GUIDE
        };
        for same_handle in [false, true] {
            let mut drag = Drag::default();
            drag.start(first, GUIDE);
            if same_handle {
                drag.start(next, GUIDE);
            }
            assert_eq!(drag.sample(CLIENT, later, buttons), Some((placed, true)));
            assert_eq!(drag.active(), same_handle);
            if same_handle {
                assert_eq!(
                    drag.sample(CLIENT, Some(next.point), buttons),
                    Some((placed, false))
                );
                assert!(
                    drag.sample(CLIENT, later, PrimaryButtons::default())
                        .is_none()
                );
                assert!(!drag.active());
            }
        }
    }

    #[test]
    fn both_releases_before_the_next_poll_keep_the_first_drop_and_rebase_the_next_drag() {
        let first = press(PhysicalPoint { x: 1145, y: 1045 });
        let second = PrimaryPress {
            time: first.time + 1,
            ..first
        };
        for dx in [0, 5] {
            let mut m = WindowMover::always_clickable(mover().areas);
            m.start(first, Some(GUIDE));
            m.start(second, Some(GUIDE));
            let mut buttons = released(
                first,
                PhysicalPoint {
                    x: 1165,
                    ..first.point
                },
            );
            buttons.held = Some(second);
            buttons.release(PhysicalPoint {
                x: second.point.x + dx,
                ..second.point
            });
            let placed = PhysicalRect {
                x: GUIDE.x + 20,
                ..GUIDE
            };
            assert_eq!(
                m.poll(Some((GUIDE, CLIENT)), None, buttons, |_| true),
                MoveStep::Released(placed)
            );
            assert!(m.dragging());
            let step = m.poll(Some((placed, CLIENT)), None, buttons, |_| true);
            assert_eq!(
                step,
                if dx == 0 {
                    MoveStep::Idle
                } else {
                    MoveStep::Released(PhysicalRect {
                        x: placed.x + dx,
                        ..placed
                    })
                }
            );
            assert!(!m.dragging());
        }
    }

    #[test]
    fn dragging_follows_the_cursor_and_saves_on_release() {
        let mut mover = mover();
        observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        mover.start(press(PhysicalPoint { x: 1145, y: 1045 }), Some(GUIDE));
        assert!(mover.dragging());
        let poll = observe(&mut mover, Some(GUIDE), at(645, 545), true);
        let moved = PhysicalRect {
            x: 240,
            y: 360,
            ..GUIDE
        };
        assert_eq!(poll.0, MoveStep::Moved(moved));
        assert_eq!(poll.1, None);
        let poll = observe(&mut mover, Some(moved), at(645, 545), false);
        assert_eq!(poll.0, MoveStep::Released(moved));
        assert!(!mover.dragging());
        assert_eq!(poll.1, None);
        let poll = observe(&mut mover, Some(moved), at(100, 100), false);
        assert_eq!(poll.1, Some(false));
    }

    #[test]
    fn drag_preview_uses_screen_coordinates_but_release_uses_the_client_origin() {
        let mut mover = mover();
        let client = PhysicalRect {
            x: -400,
            y: 100,
            ..CLIENT
        };
        let start = PhysicalPoint { x: 1145, y: 1045 };
        let bounds = Some((GUIDE, client));
        mover.poll(bounds, Some(start), PrimaryButtons::default(), |_| true);
        mover.start(press(start), Some(GUIDE));
        let cursor = at(1405, 785);
        let moved = PhysicalRect {
            x: 1000,
            y: 600,
            ..GUIDE
        };
        assert_eq!(
            mover.poll(bounds, cursor, held(press(start)), |_| true),
            MoveStep::Moved(moved)
        );
        assert_eq!(
            mover.poll(
                Some((moved, client)),
                cursor,
                released(press(start), cursor.unwrap()),
                |_| true
            ),
            MoveStep::Released(PhysicalRect {
                x: 1400,
                y: 500,
                ..GUIDE
            })
        );
    }

    #[test]
    fn a_drag_stays_inside_the_game_window() {
        let mut mover = mover();
        observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        mover.start(press(PhysicalPoint { x: 1145, y: 1045 }), Some(GUIDE));
        let poll = observe(&mut mover, Some(GUIDE), at(5000, -5000), true);
        assert_eq!(
            poll.0,
            MoveStep::Moved(PhysicalRect {
                x: 1480,
                y: 0,
                ..GUIDE
            })
        );
    }

    #[test]
    fn a_click_without_moving_saves_nothing() {
        let mut mover = mover();
        observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        mover.start(press(PhysicalPoint { x: 1145, y: 1045 }), Some(GUIDE));
        let poll = observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        assert_eq!(poll.0, MoveStep::Idle);
    }

    #[test]
    fn a_window_that_always_takes_clicks_starts_a_drag_before_the_first_poll() {
        let mut mover = WindowMover::always_clickable(mover().areas);
        let grip = at(1145, 1045);
        mover.start(press(grip.unwrap()), Some(GUIDE));
        assert!(mover.dragging());
        let (step, mode) = observe(&mut mover, Some(GUIDE), at(1045, 945), true);
        let moved = PhysicalRect {
            x: 640,
            y: 760,
            ..GUIDE
        };
        assert_eq!((step, mode), (MoveStep::Moved(moved), None));
        assert_eq!(observe(&mut mover, None, grip, false).1, None);
        assert!(!mover.dragging());
        mover.start(press(grip.unwrap()), Some(GUIDE));
        assert!(mover.dragging());
    }

    #[test]
    fn the_preview_lives_until_the_drag_is_saved_or_dropped() {
        let mut preview = None;
        assert_eq!(
            MoveStep::Moved(GUIDE).settle(true, &mut preview),
            (true, None)
        );
        assert_eq!(preview, Some(GUIDE));
        assert_eq!(MoveStep::Idle.settle(true, &mut preview), (false, None));
        assert_eq!(preview, Some(GUIDE));
        assert_eq!(
            MoveStep::Released(CLIENT).settle(false, &mut preview),
            (true, Some(CLIENT))
        );
        assert_eq!(preview, None);
        preview = Some(GUIDE);
        assert_eq!(MoveStep::Idle.settle(false, &mut preview), (true, None));
        assert_eq!(preview, None);
        assert_eq!(MoveStep::Idle.settle(false, &mut preview), (false, None));
    }

    #[test]
    fn hiding_the_guide_ends_the_drag_and_lets_clicks_through() {
        let mut mover = mover();
        observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        mover.start(press(PhysicalPoint { x: 1145, y: 1045 }), Some(GUIDE));
        let poll = observe(&mut mover, None, at(1145, 1045), true);
        assert_eq!(poll.0, MoveStep::Idle);
        assert_eq!(poll.1, Some(false));
        assert!(!mover.dragging());
    }

    #[test]
    fn the_handle_lights_up_only_while_it_can_be_grabbed() {
        let mut mover = mover();
        let grip = at(1145, 1045);
        mover.poll(
            Some((GUIDE, CLIENT)),
            grip,
            PrimaryButtons::default(),
            |_| false,
        );
        assert_eq!(mover.handle_state(), HandleState::Idle);
        observe(&mut mover, Some(GUIDE), grip, false);
        assert_eq!(mover.handle_state(), HandleState::Hovered);
        observe(&mut mover, Some(GUIDE), at(755, 1045), false);
        assert_eq!(mover.handle_state(), HandleState::Idle);

        observe(&mut mover, Some(GUIDE), grip, false);
        mover.start(press(grip.unwrap()), Some(GUIDE));
        observe(&mut mover, Some(GUIDE), at(100, 100), true);
        assert_eq!(mover.handle_state(), HandleState::Dragging);
        observe(&mut mover, Some(GUIDE), at(100, 100), false);
        assert_eq!(mover.handle_state(), HandleState::Idle);

        observe(&mut mover, Some(GUIDE), grip, false);
        observe(&mut mover, None, grip, false);
        assert_eq!(mover.handle_state(), HandleState::Idle);
    }
}
