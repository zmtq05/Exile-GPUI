use super::ActionKey;
use crate::geometry::{PhysicalPoint, PhysicalRect};

macro_rules! surface_kinds {
    (Never: [$($never:ident),+ $(,)?], $($priority:ident: [$($kind:ident),+ $(,)?]),+ $(,)?) => {
        surface_kinds!(@all $($never,)+ $($($kind,)+)+);

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum CloseTarget { $($($kind,)+)+ }

        impl SurfaceKind {
            pub const fn close_target(self) -> Option<CloseTarget> {
                match self {
                    $(Self::$never => None,)+
                    $($(Self::$kind => Some(CloseTarget::$kind),)+)+
                }
            }

            pub const fn escape(self) -> Escape {
                match self {
                    $(Self::$never => Escape::Never,)+
                    $($(Self::$kind => Escape::$priority,)+)+
                }
            }
        }
    };
    (@all $($kind:ident,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum SurfaceKind { $($kind),* }

        impl SurfaceKind {
            pub const ALL: [Self; [$(stringify!($kind)),*].len()] = [$(Self::$kind),*];
        }
    };
}

surface_kinds![
    Never: [
        Guide, StickyNote, Notice, MapTracker, PobNotes, Acquire, Essence, Layout, QuickNote,
        Calibration, Alarm,
    ],
    AfterMenus: [GemLinks, GuideSelect, CheatSheet],
    First: [MenuWidget, ItemMenu, Search, GemCut, MapInfo, Stash, Anoints],
];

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
pub enum Escape {
    Never,
    AfterMenus,
    First,
}

/// 창 안에서 목록이나 등급 칸을 바꿔도 이전 키가 새 항목에 닿지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigitTarget {
    Purchase(u64),
    Layout(u64, ActionKey),
    Stash(u64),
    CheatSheet(u64),
    Rank(u64),
}

impl DigitTarget {
    /// 배치도는 단축키가 아닌 Shift·Ctrl+숫자도 받는다. 나머지는 숫자만 누를 때 받는다.
    pub fn takes_modifiers(self) -> bool {
        match self {
            Self::Layout(..) => true,
            Self::Purchase(_) | Self::Stash(_) | Self::CheatSheet(_) | Self::Rank(_) => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTarget {
    QuickNote(u64),
    CheatSheet(u64),
    Anoints(u64),
}

/// 창이 받는 키. `1`~`9`는 그 번호, `Q`·`E`·`R`은 아래 상수다.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DigitRow(u16);

impl DigitRow {
    pub const Q: u8 = 10;
    pub const E: u8 = 11;
    pub const R: u8 = 12;

    /// 스캔 코드가 가리키는 키.
    pub fn from_scan(scan: u16) -> Option<u8> {
        match scan {
            0x02..=0x0a => Some(scan as u8 - 1),
            0x10 => Some(Self::Q),
            0x12 => Some(Self::E),
            0x13 => Some(Self::R),
            _ => None,
        }
    }

    /// `1`부터 `count`까지. 9를 넘는 번호는 없다.
    pub fn first(count: u8) -> Self {
        (1..=count.min(9)).collect()
    }

    pub fn contains(self, row: u8) -> bool {
        (1..=Self::R).contains(&row) && self.0 & (1 << row) != 0
    }

    /// `row`와 같은 묶음(숫자 또는 글자)의 키를 하나라도 받는지.
    fn takes_group_of(self, row: u8) -> bool {
        const NUMBERS: u16 = 0b11_1111_1110;
        let group = if row <= 9 { NUMBERS } else { !NUMBERS };
        self.0 & group != 0
    }

    pub fn without(self, others: Self) -> Self {
        Self(self.0 & !others.0)
    }
}

impl FromIterator<u8> for DigitRow {
    fn from_iter<I: IntoIterator<Item = u8>>(rows: I) -> Self {
        Self(
            rows.into_iter()
                .filter(|row| (1..=Self::R).contains(row))
                .fold(0, |keys, row| keys | 1 << row),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digits {
    pub keys: DigitRow,
    pub target: DigitTarget,
    pub needs_cursor: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    pub id: SurfaceId,
    pub rect: PhysicalRect,
    pub raised: u64,
    pub wheel: Wheel,
    pub digits: Option<Digits>,
    pub text: Option<TextTarget>,
    pub escape: Escape,
    pub interactive: bool,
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
    pub fn new(id: SurfaceId, rect: PhysicalRect, raised: u64, interactive: bool) -> Self {
        use SurfaceKind::*;
        let wheel = match id.kind {
            Guide | Notice | Layout | QuickNote | Calibration | StickyNote | Stash => {
                Wheel::Through
            }
            Acquire | MenuWidget => Wheel::Covers,
            MapTracker | PobNotes | Essence | Search | ItemMenu | GemCut | MapInfo | Alarm
            | GuideSelect | CheatSheet | Anoints | GemLinks => Wheel::Takes,
        };
        Self {
            id,
            rect,
            raised,
            wheel,
            digits: None,
            text: None,
            escape: id.kind.escape(),
            interactive,
        }
    }

    fn has_area(&self) -> bool {
        self.rect.width > 0 && self.rect.height > 0
    }
}

impl Scene {
    pub fn new(mut surfaces: Vec<Surface>) -> Self {
        surfaces.sort_unstable_by_key(|s| s.raised);
        Self { surfaces }
    }

    pub fn needs_mouse(&self) -> bool {
        self.surfaces.iter().any(|s| {
            s.has_area()
                && (s.id.kind == SurfaceKind::CheatSheet
                    || (s.interactive
                        && matches!(
                            s.id.kind,
                            SurfaceKind::Guide
                                | SurfaceKind::StickyNote
                                | SurfaceKind::Alarm
                                | SurfaceKind::Acquire
                        ))
                    || matches!(s.wheel, Wheel::Note { .. } | Wheel::Sets { .. }))
        })
    }

    fn front_to_back(&self) -> impl Iterator<Item = &Surface> {
        self.surfaces.iter().rev()
    }

    pub fn contains(&self, id: SurfaceId) -> bool {
        self.surfaces.iter().any(|s| s.id == id)
    }

    fn top_at(&self, at: PhysicalPoint) -> Option<&Surface> {
        self.front_to_back()
            .find(|s| s.wheel != Wheel::Through && s.rect.contains(at))
    }

    fn top_below_notes(&self, at: PhysicalPoint) -> Option<&Surface> {
        self.front_to_back().find(|s| {
            !matches!(s.wheel, Wheel::Through | Wheel::Note { .. }) && s.rect.contains(at)
        })
    }

    /// 이 조합을 받을 수 있는 맨 앞 창이 숫자와 글자마다 따로 정한다. 그 창에 없는 번호는 뒤 창이 아니라 게임으로 간다.
    pub fn digit(
        &self,
        row: u8,
        modified: bool,
        cursor: impl FnOnce() -> Option<PhysicalPoint>,
    ) -> Option<DigitTarget> {
        let top = std::cell::LazyCell::new(|| self.top_at(cursor()?).map(|s| s.id));
        self.front_to_back()
            .filter_map(|s| s.digits.map(|d| (s.id, d)))
            .find(|(id, d)| {
                d.keys.takes_group_of(row)
                    && (!modified || d.target.takes_modifiers())
                    && (!d.needs_cursor || *top == Some(*id))
            })
            .filter(|(_, d)| d.keys.contains(row))
            .map(|(_, d)| d.target)
    }

    pub fn text(&self, cursor: impl FnOnce() -> Option<PhysicalPoint>) -> Option<TextTarget> {
        // 퀵메모는 커서 위치와 무관하게 입력을 받는다.
        let mut field = false;
        for target in self.front_to_back().filter_map(|s| s.text) {
            match target {
                TextTarget::QuickNote(_) => return Some(target),
                TextTarget::CheatSheet(_) | TextTarget::Anoints(_) => field = true,
            }
        }
        if field {
            self.top_below_notes(cursor()?)?.text
        } else {
            None
        }
    }

    pub fn has_item_menu(&self) -> bool {
        self.surfaces.iter().any(|s| {
            matches!(
                s.id.kind,
                SurfaceKind::ItemMenu | SurfaceKind::Search | SurfaceKind::MapInfo
            ) && s.escape == Escape::First
        })
    }

    pub fn escape(&self, menus_open: bool) -> Option<SurfaceId> {
        self.front_to_back()
            .find(|s| match s.escape {
                Escape::Never => false,
                Escape::AfterMenus => !menus_open,
                Escape::First => true,
            })
            .map(|s| s.id)
    }

    /// 클릭을 받는 창 아래의 게임 보관함에는 누름이 전달되지 않는다.
    pub fn stash_uncovered(&self, at: PhysicalPoint) -> bool {
        !self
            .surfaces
            .iter()
            .any(|s| s.interactive && s.rect.contains(at))
    }

    pub fn wheel(&self, at: PhysicalPoint) -> WheelTo {
        let front = self.top_at(at);
        match front.map(|s| (s.id, s.wheel)) {
            Some((id, Wheel::Note { index })) => WheelTo::Note { id, index },
            Some((_, Wheel::Takes | Wheel::Sets { takes: true })) => WheelTo::Pass,
            // 스크롤하지 않는 획득함은 메모만 가리고 세트 넘김은 허용한다.
            Some((_, Wheel::Covers | Wheel::Through | Wheel::Sets { takes: false })) | None => self
                .surfaces
                .iter()
                .find(|s| matches!(s.wheel, Wheel::Sets { .. }) && s.has_area())
                .map_or(WheelTo::Pass, |s| WheelTo::Sets(s.id)),
        }
    }

    /// 붙여넣기 모드에서도 획득함의 클릭과 목록 스크롤은 남긴다.
    pub fn acquire_passes(&self, at: PhysicalPoint, click: bool) -> bool {
        if click {
            return self
                .front_to_back()
                .find(|s| s.interactive && s.rect.contains(at))
                .is_some_and(|s| s.id.kind == SurfaceKind::Acquire);
        }
        self.surfaces.iter().any(|s| {
            s.id.kind == SurfaceKind::Acquire && s.wheel == Wheel::Takes && s.rect.contains(at)
        })
    }
    /// 검색어를 넘기는 중에도 조합 창과 재고 줄 위의 휠은 해당 창에 넘긴다.
    pub fn passes_during_paste(&self, at: PhysicalPoint, click: bool) -> bool {
        let acquire = self.acquire_passes(at, click);
        if click || acquire {
            return acquire;
        }
        // 메모 페이지 넘김은 기본 모드에서만 동작하므로 그 아래 창까지 본다.
        self.top_below_notes(at)
            .is_some_and(|s| s.id.kind == SurfaceKind::Anoints)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SurfaceKind::*;

    fn at(kind: SurfaceKind, rect: PhysicalRect, opening: u64) -> Surface {
        Surface::new(SurfaceId { kind, opening }, rect, opening, false)
    }

    #[test]
    fn scrolling_anoint_stock_does_not_advance_the_search() {
        let strip = PhysicalRect {
            x: 0,
            y: 0,
            width: 616,
            height: 62,
        };
        let oil = PhysicalPoint { x: 30, y: 61 };
        let stock = at(Anoints, strip, 1);
        let scene = Scene::new(vec![stock]);
        assert!(scene.passes_during_paste(oil, false));
        assert!(!scene.passes_during_paste(oil, true));
        assert!(!scene.passes_during_paste(PhysicalPoint { y: 62, ..oil }, false));

        let popup = at(Acquire, PhysicalRect { x: 300, ..strip }, 2);
        let note = Surface {
            wheel: Wheel::Note { index: 0 },
            ..at(StickyNote, strip, 3)
        };
        let scene = Scene::new(vec![note, popup, stock]);
        assert!(scene.passes_during_paste(oil, false));
        // 재고 줄 위를 덮은 획득함의 목록이 짧으면 휠로 검색어를 넘긴다.
        assert!(!scene.passes_during_paste(PhysicalPoint { x: 300, ..oil }, false));
    }

    #[test]
    fn a_layout_that_takes_only_letters_leaves_digits_to_the_panel_behind() {
        let rect = PhysicalRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let panel = |kind, raised, keys, target| Surface {
            digits: Some(Digits {
                keys,
                target,
                needs_cursor: false,
            }),
            ..at(kind, rect, raised)
        };
        let letters = DigitRow::from_iter([DigitRow::Q, DigitRow::E]);
        let purchase = DigitTarget::Purchase(1);
        let layout = DigitTarget::Layout(2, ActionKey::ZoneLayout);
        let scene = Scene::new(vec![
            panel(Acquire, 1, DigitRow::first(4), purchase),
            panel(Layout, 2, letters, layout),
        ]);
        assert_eq!(scene.digit(1, false, || None), Some(purchase));
        assert_eq!(scene.digit(DigitRow::Q, false, || None), Some(layout));
        assert_eq!(scene.digit(DigitRow::R, false, || None), None);

        // 숫자만 받는 창이 앞에 있어도 글자는 배치도가 받는다.
        let scene = Scene::new(vec![
            panel(Layout, 1, letters, layout),
            panel(Acquire, 2, DigitRow::first(4), purchase),
        ]);
        assert_eq!(scene.digit(1, false, || None), Some(purchase));
        assert_eq!(scene.digit(DigitRow::E, false, || None), Some(layout));
    }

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
                    let mut surface = Surface::new(id, rect, raised, true);
                    if kind == StickyNote {
                        surface.wheel = Wheel::Note { index: 3 };
                    }
                    if kind == GemLinks {
                        surface.wheel = Wheel::Sets { takes: false };
                    }
                    let claim = match kind {
                        Acquire => Some((4, DigitTarget::Purchase(raised), false)),
                        Layout => {
                            Some((2, DigitTarget::Layout(raised, ActionKey::ZoneLayout), false))
                        }
                        Stash => Some((5, DigitTarget::Stash(raised), false)),
                        CheatSheet => Some((3, DigitTarget::CheatSheet(raised), true)),
                        MapInfo => Some((5, DigitTarget::Rank(raised), true)),
                        Guide | Notice | StickyNote | MapTracker | PobNotes | GemLinks
                        | Essence | Search | QuickNote | Calibration | MenuWidget | ItemMenu
                        | GemCut | Alarm | GuideSelect | Anoints => None,
                    };
                    surface.digits = claim.map(|(count, target, needs_cursor)| Digits {
                        keys: DigitRow::first(count),
                        target,
                        needs_cursor,
                    });
                    if kind == Anoints {
                        surface.text = Some(TextTarget::Anoints(raised));
                    }
                    if kind == CheatSheet {
                        surface.text = Some(TextTarget::CheatSheet(raised));
                    }
                    if kind == QuickNote {
                        surface.text = Some(TextTarget::QuickNote(raised));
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
                    Guide | Notice | Layout | QuickNote | Calibration | Stash => {}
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
            let top = made.iter().rev().find(|s| {
                !matches!(
                    s.id.kind,
                    Guide | Notice | Layout | QuickNote | Calibration | Stash
                )
            });
            let quick = made
                .iter()
                .find(|s| s.id.kind == QuickNote)
                .and_then(|s| s.text);
            let field = made.iter().rev().find(|s| {
                !matches!(
                    s.id.kind,
                    Guide | Notice | Layout | QuickNote | Calibration | Stash | StickyNote
                )
            });
            for at in [Some(rect.center()), Some(outside), None] {
                let hit = top.filter(|_| at == Some(rect.center()));
                decisions += 1;
                assert_eq!(
                    scene.text(|| at),
                    quick.or_else(|| field.filter(|_| at == Some(rect.center()))?.text),
                    "{stack:?} {at:?}"
                );
                for modified in [false, true] {
                    // 뒤에서 앞으로 훑어 마지막으로 남은 창이 주인이다.
                    let mut owner = None;
                    for s in &made {
                        let eligible = match s.id.kind {
                            Layout => true,
                            Acquire | Stash => !modified,
                            CheatSheet | MapInfo => !modified && Some(s) == hit,
                            Guide | Notice | StickyNote | MapTracker | PobNotes | GemLinks
                            | Essence | Search | QuickNote | Calibration | MenuWidget
                            | ItemMenu | GemCut | Alarm | GuideSelect | Anoints => false,
                        };
                        if eligible {
                            owner = s.digits;
                        }
                    }
                    for row in 0..=10 {
                        decisions += 1;
                        assert_eq!(
                            scene.digit(row, modified, || at),
                            owner.filter(|d| d.keys.contains(row)).map(|d| d.target),
                            "{stack:?} {at:?} {row} modified={modified}"
                        );
                    }
                }
            }
            for menus in [false, true] {
                let expected = made
                    .iter()
                    .rev()
                    .find(|s| match s.id.kind {
                        Anoints | Stash | ItemMenu | MenuWidget | Search | GemCut | MapInfo => true,
                        GemLinks | CheatSheet | GuideSelect => !menus,
                        Guide | Notice | StickyNote | MapTracker | PobNotes | Acquire | Essence
                        | Layout | QuickNote | Calibration | Alarm => false,
                    })
                    .map(|s| s.id);
                decisions += 1;
                assert_eq!(scene.escape(menus), expected, "{stack:?} menus={menus}");
                assert!(scene.escape(menus).is_none_or(|id| scene.contains(id)));
            }
        };
        check(&[]);
        for a in SurfaceKind::ALL {
            check(&[a]);
            assert_eq!(a.close_target().is_some(), a.escape() != Escape::Never);
            for b in SurfaceKind::ALL.into_iter().filter(|&b| b != a) {
                check(&[a, b]);
                for c in SurfaceKind::ALL.into_iter().filter(|&c| c != a && c != b) {
                    check(&[a, b, c]);
                }
            }
        }
        println!("decisions checked: {decisions}");
        // 겹침마다 휠 2, 글자 3, 숫자 3 × 2 × 11, ESC 2.
        assert_eq!(decisions, (2 + 3 + 66 + 2) * 8422);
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
