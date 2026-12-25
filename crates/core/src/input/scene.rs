use crate::geometry::{PhysicalPoint, PhysicalRect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    Guide,
    StickyNote,
    MapTracker,
    PobNotes,
    Acquire,
    GemLinks,
    Essence,
    Layout,
    Search,
    QuickNote,
    Calibration,
    MenuWidget,
    ItemMenu,
    GemCut,
    MapInfo,
    Alarm,
    Stash,
    GuideSelect,
    CheatSheet,
    Anoints,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceId {
    pub kind: SurfaceKind,
    pub opening: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    Through,
    Covers,
    Takes,
    Note { index: usize },
    Sets { takes: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    pub id: SurfaceId,
    pub rect: PhysicalRect,
    pub raised: u64,
    pub wheel: Wheel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelTo {
    Pass,
    Note { id: SurfaceId, index: usize },
    Sets(SurfaceId),
}

#[derive(Default, PartialEq, Eq)]
pub struct Scene {
    surfaces: Vec<Surface>,
}

impl Surface {
    pub fn new(id: SurfaceId, rect: PhysicalRect, raised: u64) -> Self {
        use SurfaceKind::*;
        let wheel = match id.kind {
            Guide | Layout | QuickNote | Calibration | StickyNote | Stash => Wheel::Through,
            Acquire | MenuWidget => Wheel::Covers,
            MapTracker | PobNotes | Essence | Search | ItemMenu | GemCut | MapInfo | Alarm
            | GuideSelect | CheatSheet | Anoints | GemLinks => Wheel::Takes,
        };
        Self {
            id,
            rect,
            raised,
            wheel,
        }
    }
}

impl Scene {
    pub fn new(mut surfaces: Vec<Surface>) -> Self {
        surfaces.sort_unstable_by_key(|s| s.raised);
        Self { surfaces }
    }

    pub fn needs_mouse(&self) -> bool {
        self.surfaces.iter().any(|s| {
            matches!(s.wheel, Wheel::Note { .. } | Wheel::Sets { .. })
                && s.rect.width > 0
                && s.rect.height > 0
        })
    }

    pub fn wheel(&self, at: PhysicalPoint) -> WheelTo {
        let front = self
            .surfaces
            .iter()
            .rev()
            .find(|s| s.wheel != Wheel::Through && s.rect.contains(at));
        match front.map(|s| (s.id, s.wheel)) {
            Some((id, Wheel::Note { index })) => WheelTo::Note { id, index },
            Some((_, Wheel::Takes | Wheel::Sets { takes: true })) => WheelTo::Pass,
            // 스크롤하지 않는 획득함은 메모만 가리고 세트 넘김은 허용한다.
            Some((_, Wheel::Covers | Wheel::Through | Wheel::Sets { takes: false })) | None => self
                .surfaces
                .iter()
                .find(|s| matches!(s.wheel, Wheel::Sets { .. }))
                .map_or(WheelTo::Pass, |s| WheelTo::Sets(s.id)),
        }
    }

    /// 붙여넣기 모드에서도 획득함의 클릭과 목록 스크롤은 남긴다.
    pub fn acquire_passes(&self, at: PhysicalPoint, click: bool) -> bool {
        self.surfaces.iter().any(|s| {
            s.id.kind == SurfaceKind::Acquire
                && (click || s.wheel == Wheel::Takes)
                && s.rect.contains(at)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SurfaceKind::*;

    const ALL: [SurfaceKind; 20] = [
        Guide,
        StickyNote,
        MapTracker,
        PobNotes,
        Acquire,
        GemLinks,
        Essence,
        Layout,
        Search,
        QuickNote,
        Calibration,
        MenuWidget,
        ItemMenu,
        GemCut,
        MapInfo,
        Alarm,
        Stash,
        GuideSelect,
        CheatSheet,
        Anoints,
    ];

    #[test]
    fn every_ordered_stack_of_three() {
        let rect = PhysicalRect {
            x: -110,
            y: 10,
            width: 100,
            height: 100,
        };
        let outside = PhysicalPoint { x: -10, y: 10 };
        let mut decisions = 0;
        let mut check = |stack: &[SurfaceKind]| {
            let made: Vec<_> = stack
                .iter()
                .enumerate()
                .map(|(i, &kind)| {
                    let raised = i as u64 + 1;
                    let id = SurfaceId {
                        kind,
                        opening: raised,
                    };
                    let mut surface = Surface::new(id, rect, raised);
                    if kind == StickyNote {
                        surface.wheel = Wheel::Note { index: 3 };
                    }
                    if kind == GemLinks {
                        surface.wheel = Wheel::Sets { takes: false };
                    }
                    surface
                })
                .collect();
            let scene = Scene::new(made.iter().rev().copied().collect());
            let sets = made
                .iter()
                .find(|s| s.id.kind == GemLinks)
                .map_or(WheelTo::Pass, |s| WheelTo::Sets(s.id));
            let mut inside = sets;
            for s in &made {
                match s.id.kind {
                    Guide | Layout | QuickNote | Calibration | Stash => {}
                    StickyNote => inside = WheelTo::Note { id: s.id, index: 3 },
                    Acquire | MenuWidget | GemLinks => inside = sets,
                    MapTracker | PobNotes | Essence | Search | ItemMenu | GemCut | MapInfo
                    | Alarm | GuideSelect | CheatSheet | Anoints => inside = WheelTo::Pass,
                }
            }
            for (at, want) in [(rect.center(), inside), (outside, sets)] {
                decisions += 1;
                assert_eq!(scene.wheel(at), want, "{stack:?} {at:?}");
            }
        };
        check(&[]);
        for a in ALL {
            check(&[a]);
            for b in ALL.into_iter().filter(|&b| b != a) {
                check(&[a, b]);
                for c in ALL.into_iter().filter(|&c| c != a && c != b) {
                    check(&[a, b, c]);
                }
            }
        }
        println!("decisions checked: {decisions}");
        assert_eq!(decisions, 2 * 7241);
        assert!(decisions >= 10_000);
    }

    /// 창고 시세 창은 게임 창 전체를 덮지만 마우스를 받지 않는다.
    #[test]
    fn stash_prices_over_the_whole_client_leave_the_wheel_to_the_note_behind() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let page = PhysicalRect {
            x: 20,
            y: 30,
            width: 300,
            height: 200,
        };
        let at = |kind, rect, raised| {
            Surface::new(
                SurfaceId {
                    kind,
                    opening: raised,
                },
                rect,
                raised,
            )
        };
        let note = Surface {
            wheel: Wheel::Note { index: 0 },
            ..at(StickyNote, page, 1)
        };
        let scene = Scene::new(vec![note, at(Stash, client, 2)]);
        assert_eq!(
            scene.wheel(page.center()),
            WheelTo::Note {
                id: note.id,
                index: 0
            }
        );
    }
}
