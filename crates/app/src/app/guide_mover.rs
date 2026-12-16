use exile_core::geometry::{PhysicalPoint, PhysicalRect, clamp_into};

use crate::ui::guide_panel::GuideHitAreas;

const NEAR_MARGIN: i64 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
}

impl Drag {
    fn at(self, cursor: PhysicalPoint, client: PhysicalRect) -> PhysicalRect {
        clamp_into(
            PhysicalRect {
                x: self
                    .rect
                    .x
                    .saturating_add(cursor.x.saturating_sub(self.start.x)),
                y: self
                    .rect
                    .y
                    .saturating_add(cursor.y.saturating_sub(self.start.y)),
                ..self.rect
            },
            client,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveStep {
    Idle,
    Moved(PhysicalRect),
    Released(PhysicalRect),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MovePoll {
    pub(crate) step: MoveStep,
    pub(crate) set_interactive: Option<bool>,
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

    pub(crate) fn mode_failed(&mut self, wanted: bool) {
        self.interactive = !wanted;
    }

    pub(crate) fn poll(
        &mut self,
        guide: Option<PhysicalRect>,
        client: PhysicalRect,
        cursor: Option<PhysicalPoint>,
        down: bool,
    ) -> MovePoll {
        let mut step = MoveStep::Idle;
        let Some(guide) = guide else {
            self.drag = None;
            self.near = false;
            return self.want(false, step);
        };
        if let Some(drag) = self.drag {
            match cursor {
                Some(cursor) => {
                    let rect = drag.at(cursor, client);
                    if down {
                        step = MoveStep::Moved(rect);
                    } else {
                        self.drag = None;
                        step = if rect == drag.rect {
                            MoveStep::Idle
                        } else {
                            MoveStep::Released(rect)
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
        self.want(self.drag.is_some() || hovering, step)
    }

    fn want(&mut self, interactive: bool, step: MoveStep) -> MovePoll {
        let set_interactive = (interactive != self.interactive).then_some(interactive);
        self.interactive = interactive;
        MovePoll {
            step,
            set_interactive,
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

    #[test]
    fn only_the_handle_takes_clicks() {
        let mut mover = mover();
        let poll = mover.poll(Some(GUIDE), CLIENT, at(800, 900), false);
        assert_eq!(poll.set_interactive, None);
        assert!(mover.wants_fast_poll());
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        assert_eq!(poll.set_interactive, Some(true));
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(GUIDE), CLIENT, at(100, 100), false);
        assert_eq!(poll.set_interactive, Some(false));
        assert!(!mover.wants_fast_poll());
    }

    #[test]
    fn the_handle_edge_is_exact() {
        let mut mover = mover();
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1139, 1045), false);
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1140, 1040), false);
        assert_eq!(poll.set_interactive, Some(true));
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1152, 1045), false);
        assert_eq!(poll.set_interactive, Some(false));
    }

    #[test]
    fn the_timer_takes_clicks_only_while_shown() {
        let mut mover = mover();
        let poll = mover.poll(Some(GUIDE), CLIENT, at(749, 1045), false);
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(GUIDE), CLIENT, at(750, 1040), false);
        assert_eq!(poll.set_interactive, Some(true));
        let poll = mover.poll(Some(GUIDE), CLIENT, at(766, 1054), false);
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(GUIDE), CLIENT, at(767, 1054), false);
        assert_eq!(poll.set_interactive, Some(false));
        mover.areas.timer.set(None);
        let poll = mover.poll(Some(GUIDE), CLIENT, at(800, 1045), false);
        assert_eq!(poll.set_interactive, None);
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
        mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        assert!(mover.dragging());
        let poll = mover.poll(Some(GUIDE), CLIENT, at(645, 545), true);
        let moved = PhysicalRect {
            x: 240,
            y: 360,
            ..GUIDE
        };
        assert_eq!(poll.step, MoveStep::Moved(moved));
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(moved), CLIENT, at(645, 545), false);
        assert_eq!(poll.step, MoveStep::Released(moved));
        assert!(!mover.dragging());
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(moved), CLIENT, at(100, 100), false);
        assert_eq!(poll.set_interactive, Some(false));
    }

    #[test]
    fn a_drag_stays_inside_the_game_window() {
        let mut mover = mover();
        mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        let poll = mover.poll(Some(GUIDE), CLIENT, at(5000, -5000), true);
        assert_eq!(
            poll.step,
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
        mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        assert_eq!(poll.step, MoveStep::Idle);
    }

    #[test]
    fn hiding_the_guide_ends_the_drag_and_lets_clicks_through() {
        let mut mover = mover();
        mover.poll(Some(GUIDE), CLIENT, at(1145, 1045), false);
        mover.start(PhysicalPoint { x: 1145, y: 1045 }, Some(GUIDE));
        let poll = mover.poll(None, CLIENT, at(1145, 1045), true);
        assert_eq!(poll.step, MoveStep::Idle);
        assert_eq!(poll.set_interactive, Some(false));
        assert!(!mover.dragging());
    }
}
