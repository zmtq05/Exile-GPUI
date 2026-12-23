use exile_core::geometry::{PhysicalPoint, PhysicalRect, drag_into};

use crate::ui::guide_panel::GuideHitAreas;

const NEAR_MARGIN: i64 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveStep {
    Idle,
    /// 드래그 미리보기는 화면 기준이다.
    Moved(PhysicalRect),
    /// 저장할 위치는 게임 클라이언트의 왼쪽 위 기준이다.
    Released(PhysicalRect),
}

#[derive(Default)]
pub(crate) struct GuideMover {
    areas: GuideHitAreas,
    interactive: bool,
    drag: Option<Drag>,
    near: bool,
}

fn contains(rect: PhysicalRect, margin: i64, point: PhysicalPoint) -> bool {
    let (x, y) = (i64::from(point.x), i64::from(point.y));
    x >= i64::from(rect.x) - margin
        && x < i64::from(rect.x) + i64::from(rect.width) + margin
        && y >= i64::from(rect.y) - margin
        && y < i64::from(rect.y) + i64::from(rect.height) + margin
}

impl GuideMover {
    pub(crate) fn new(areas: GuideHitAreas) -> Self {
        Self {
            areas,
            ..Self::default()
        }
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn wants_fast_poll(&self) -> bool {
        self.near || self.drag.is_some()
    }

    pub(crate) fn start(&mut self, cursor: PhysicalPoint, placed: Option<PhysicalRect>) {
        if let Some(rect) = placed.filter(|_| self.interactive) {
            self.drag = Some(Drag {
                start: cursor,
                rect,
            });
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.drag = None;
    }

    pub(crate) fn poll(
        &mut self,
        bounds: Option<(PhysicalRect, PhysicalRect)>,
        cursor: Option<PhysicalPoint>,
        down: bool,
        set_mode: impl FnOnce(bool) -> bool,
    ) -> MoveStep {
        let mut step = MoveStep::Idle;
        let Some((guide, client)) = bounds else {
            self.drag = None;
            self.near = false;
            self.set_interactive(false, set_mode);
            return step;
        };
        if let Some(drag) = self.drag {
            match cursor {
                Some(cursor) => {
                    let rect = drag_into(drag.rect, drag.start, cursor, client);
                    if down {
                        step = MoveStep::Moved(rect);
                    } else {
                        self.drag = None;
                        step = if rect == drag.rect {
                            MoveStep::Idle
                        } else {
                            MoveStep::Released(PhysicalRect {
                                x: rect.x.saturating_sub(client.x),
                                y: rect.y.saturating_sub(client.y),
                                ..rect
                            })
                        };
                    }
                }
                None if !down => self.drag = None,
                None => {}
            }
        }
        self.near = cursor.is_some_and(|cursor| contains(guide, NEAR_MARGIN, cursor));
        let hovering = cursor.is_some_and(|cursor| {
            self.areas.iter().any(|area| {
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
        });
        self.set_interactive(self.drag.is_some() || hovering, set_mode);
        step
    }

    fn set_interactive(&mut self, wanted: bool, set_mode: impl FnOnce(bool) -> bool) {
        if wanted != self.interactive && set_mode(wanted) {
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

    fn mover() -> GuideMover {
        let areas = GuideHitAreas::default();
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
        GuideMover::new(areas)
    }

    fn at(x: i32, y: i32) -> Option<PhysicalPoint> {
        Some(PhysicalPoint { x, y })
    }

    fn observe(
        mover: &mut GuideMover,
        guide: Option<PhysicalRect>,
        cursor: Option<PhysicalPoint>,
        down: bool,
    ) -> (MoveStep, Option<bool>) {
        let mut mode = None;
        let step = mover.poll(guide.map(|g| (g, CLIENT)), cursor, down, |wanted| {
            mode = Some(wanted);
            true
        });
        (step, mode)
    }

    #[test]
    fn failed_mode_changes_retry_without_accepting_a_drag() {
        let mut mover = mover();
        let cursor = at(1145, 1045);
        mover.poll(Some((GUIDE, CLIENT)), cursor, false, |_| false);
        mover.start(cursor.unwrap(), Some(GUIDE));
        assert!(!mover.dragging());
        assert_eq!(
            observe(&mut mover, Some(GUIDE), cursor, false).1,
            Some(true)
        );
        mover.poll(None, None, false, |_| false);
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
    fn a_press_outside_interactive_mode_does_not_start_a_drag() {
        let mut mover = mover();
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        assert!(!mover.dragging());
    }

    #[test]
    fn dragging_follows_the_cursor_and_saves_on_release() {
        let mut mover = mover();
        observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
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
        mover.poll(bounds, Some(start), false, |_| true);
        mover.start(start, Some(GUIDE));
        let cursor = at(1405, 785);
        let moved = PhysicalRect {
            x: 1000,
            y: 600,
            ..GUIDE
        };
        assert_eq!(
            mover.poll(bounds, cursor, true, |_| true),
            MoveStep::Moved(moved)
        );
        assert_eq!(
            mover.poll(Some((moved, client)), cursor, false, |_| true),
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
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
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
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        let poll = observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        assert_eq!(poll.0, MoveStep::Idle);
    }

    #[test]
    fn hiding_the_guide_ends_the_drag_and_lets_clicks_through() {
        let mut mover = mover();
        observe(&mut mover, Some(GUIDE), at(1145, 1045), false);
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        let poll = observe(&mut mover, None, at(1145, 1045), true);
        assert_eq!(poll.0, MoveStep::Idle);
        assert_eq!(poll.1, Some(false));
        assert!(!mover.dragging());
    }
}
