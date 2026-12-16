//! 가이드 창 끌어 옮기기.
//!
//! 가이드 창은 평소 클릭이 게임으로 통과한다(Passive). 커서가 이동 손잡이 위에 있을 때만
//! 창이 클릭을 받게(Interactive) 바꾸고, 손잡이를 누른 뒤에는 버튼을 뗄 때까지 커서를
//! 따라 옮긴다. 창 밖으로 빠르게 끌어도 놓치지 않도록 이동은 창 이벤트가 아니라 커서 위치와
//! 버튼 상태를 매 틱 읽어 정한다.

use exile_core::geometry::{PhysicalPoint, PhysicalRect, clamp_into};

use crate::ui::guide_panel::GuideHitAreas;

/// 커서가 가이드 창에서 이만큼 안쪽이면 손잡이 확인을 자주 한다.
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
    /// 끄는 중. 저장하지 않고 위치만 바꾼다.
    Moved(PhysicalRect),
    /// 버튼을 뗐다. 이 위치를 저장한다.
    Released(PhysicalRect),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MovePoll {
    pub(crate) step: MoveStep,
    /// 창 입력 모드를 바꿔야 하면 새 값(true면 클릭을 받는다).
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

    /// 커서가 가이드 창 가까이 있거나 끄는 중이라 자주 확인해야 하는지.
    pub(crate) fn wants_fast_poll(&self) -> bool {
        self.near || self.drag.is_some()
    }

    /// 손잡이를 눌렀다. 창이 클릭을 받는 동안 온 누름만 받는다.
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

    /// 모드 변경이 실패하면 다음 틱에 다시 시도하도록 되돌린다.
    pub(crate) fn mode_failed(&mut self, wanted: bool) {
        self.interactive = !wanted;
    }

    /// `guide`는 지금 보이는 가이드 창의 화면 위치다. 숨었거나 게임이 전경이 아니면 None.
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
            self.areas.grip.get().is_some_and(|area| {
                contains(
                    PhysicalRect {
                        x: guide.x.saturating_add(area.x),
                        y: guide.y.saturating_add(area.y),
                        ..area
                    },
                    // 클릭을 받는 범위가 GPUI가 누름을 받는 영역과 같아야 한다.
                    // 더 넓으면 그 여백을 누를 때 게임도 가이드도 클릭을 받지 못한다.
                    0,
                    cursor,
                )
            })
        });
        self.want(self.drag.is_some() || hovering, step)
    }

    /// 입력 훅이 왼쪽 클릭을 가로챌 캠페인 타이머의 화면 영역. 커서가 가이드 창
    /// 가까이 있을 때만 돌려줘 그 밖에서는 마우스 훅을 켜 두지 않는다.
    pub(crate) fn timer_target(&self, guide: Option<PhysicalRect>) -> Option<PhysicalRect> {
        let guide = guide.filter(|_| self.near && self.drag.is_none())?;
        let timer = self.areas.timer.get()?;
        Some(PhysicalRect {
            x: guide.x.saturating_add(timer.x),
            y: guide.y.saturating_add(timer.y),
            ..timer
        })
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
        // 손잡이는 창 오른쪽 아래, 창 기준 (400, 180)부터 12×14.
        areas.grip.set(Some(PhysicalRect {
            x: 400,
            y: 180,
            width: 12,
            height: 14,
        }));
        // 타이머는 창 왼쪽 아래, 창 기준 (10, 180)부터 120×15.
        areas.timer.set(Some(PhysicalRect {
            x: 10,
            y: 180,
            width: 120,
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
        // 손잡이는 화면 (1140, 1040)부터 12×14다.
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1139, 1045), false);
        assert_eq!(poll.set_interactive, None);
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1140, 1040), false);
        assert_eq!(poll.set_interactive, Some(true));
        let poll = mover.poll(Some(GUIDE), CLIENT, at(1152, 1045), false);
        assert_eq!(poll.set_interactive, Some(false));
    }

    #[test]
    fn the_timer_is_watched_by_the_hook_without_taking_window_clicks() {
        let mut mover = mover();
        let timer = PhysicalRect {
            x: 750,
            y: 1040,
            width: 120,
            height: 15,
        };
        // 타이머 위에서도 창은 클릭을 통과시킨다. 우클릭·가운데 클릭이 게임에 가야 한다.
        let poll = mover.poll(Some(GUIDE), CLIENT, at(800, 1045), false);
        assert_eq!(poll.set_interactive, None);
        assert_eq!(mover.timer_target(Some(GUIDE)), Some(timer));
        // 가이드에서 멀어지면 훅이 볼 필요가 없다.
        mover.poll(Some(GUIDE), CLIENT, at(100, 100), false);
        assert_eq!(mover.timer_target(Some(GUIDE)), None);
        mover.poll(Some(GUIDE), CLIENT, at(800, 1045), false);
        assert_eq!(mover.timer_target(None), None);
        // 타이머가 꺼졌거나 끝나면 영역이 없다.
        mover.areas.timer.set(None);
        assert_eq!(mover.timer_target(Some(GUIDE)), None);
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
        // 손잡이를 벗어나도 끄는 동안은 클릭을 계속 받는다.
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
        // 놓은 자리에서도 커서가 옮겨진 손잡이 위에 있으므로 클릭을 계속 받는다.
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
