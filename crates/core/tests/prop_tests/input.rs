use super::harness::{Rng, check, check_sequence};
use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use exile_core::input::scene::{
    DigitRow, DigitTarget, Digits, Escape, Scene, Surface, SurfaceId, SurfaceKind, TextTarget,
    Wheel, WheelTo,
};
use exile_core::input::{
    Action, ActionKey, ActionPhase, BindingError, Bindings, KEYS, KeyMachine, MODIFIER_SETS,
    RawKey, ResolvedKey, build_tables, elapsed_ticks,
};
use exile_core::settings::Settings;

#[derive(Clone, Copy, Debug)]
pub(super) enum Step {
    Down,
    Up,
    Deadline,
    Cancel,
    Reset,
}

pub(super) fn apply(machine: &mut KeyMachine, hold: bool, step: Step, tick: u32) -> Option<Action> {
    match step {
        Step::Down | Step::Up => {
            let key = if matches!(step, Step::Down) {
                RawKey::Down
            } else {
                RawKey::Up
            };
            if hold {
                machine.on_hold_event(key, tick)
            } else {
                machine.on_event(key, tick)
            }
        }
        Step::Deadline => machine.on_deadline(tick),
        Step::Cancel => machine.cancel_hold(),
        Step::Reset => {
            machine.reset();
            None
        }
    }
}

fn assert_idle(machine: &mut KeyMachine, hold: bool, tick: u32, delay: u32) {
    let mut fresh = KeyMachine::new(machine.key(), delay);
    for step in [
        Step::Up,
        Step::Deadline,
        Step::Cancel,
        Step::Down,
        Step::Down,
        Step::Up,
    ] {
        assert_eq!(machine.is_hold_open(), fresh.is_hold_open());
        assert_eq!(machine.deadline(), fresh.deadline());
        assert_eq!(
            apply(machine, hold, step, tick),
            apply(&mut fresh, hold, step, tick)
        );
    }
}

#[test]
fn key_sequences_match_a_wide_clock_across_tick_wraps() {
    use ActionPhase::{Long, Release, Short};
    use Step::*;
    const DELAY: u32 = 60;
    check_sequence(
        0x7a01,
        |rng| {
            rng.timeline(
                32,
                DELAY,
                &[Down, Down, Up, Up, Deadline, Deadline, Cancel, Reset],
            )
        },
        |steps| {
            for hold in [false, true] {
                let key = if hold {
                    ActionKey::GuideHint
                } else {
                    ActionKey::Omni
                };
                let mut machine = KeyMachine::new(key, DELAY);
                let mut due = None;
                let mut opened = false;
                let mut now = u64::from(u32::MAX) - 100;
                for &(delta, step) in steps {
                    now += u64::from(delta);
                    let expected = match step {
                        Down => {
                            due.get_or_insert(now + u64::from(DELAY));
                            None
                        }
                        Deadline if !opened && due.is_some_and(|t| t <= now) => {
                            opened = true;
                            Some(Long)
                        }
                        Deadline => None,
                        Up => {
                            let result = due.take().and_then(|t| {
                                if opened {
                                    hold.then_some(Release)
                                } else if now < t {
                                    Some(Short)
                                } else {
                                    Some(Long)
                                }
                            });
                            opened = false;
                            result
                        }
                        Cancel | Reset => {
                            let release = matches!(step, Cancel) && opened;
                            due = None;
                            opened = false;
                            release.then_some(Release)
                        }
                    };
                    assert_eq!(
                        apply(&mut machine, hold, step, now as u32),
                        expected.map(|phase| Action { key, phase })
                    );
                    assert_eq!(machine.is_hold_open(), opened);
                    assert_eq!(
                        machine.deadline(),
                        due.filter(|_| !opened).map(|t| t as u32)
                    );
                }
                machine.reset();
                assert_idle(&mut machine, hold, now as u32, DELAY);
            }
        },
    );
}

#[test]
fn delayed_release_uses_its_own_timestamp_even_after_a_long_deadline() {
    check(0x7a02, |rng| {
        let delay = 1 + rng.below(60_000) as u32;
        let random = rng.next() as u32;
        let start = rng.pick(&[0, u32::MAX, u32::MAX - delay / 2, random]);
        let end = start.wrapping_add(delay);
        let mut machine = KeyMachine::new(ActionKey::ZoneLayout, delay);
        let phase = |phase| {
            Some(Action {
                key: ActionKey::ZoneLayout,
                phase,
            })
        };
        for distance in [delay - 1, delay, delay + 1] {
            let released = start.wrapping_add(distance);
            assert_eq!(elapsed_ticks(start, released), distance);
            assert_eq!(machine.on_hold_event(RawKey::Down, start), None);
            assert_eq!(machine.deadline(), Some(end));
            assert_eq!(machine.on_deadline(end.wrapping_sub(1)), None);
            assert_eq!(machine.on_deadline(end), phase(ActionPhase::Long));
            assert_eq!(machine.on_deadline(end.wrapping_add(1)), None);
            let result = if distance < delay {
                ActionPhase::Short
            } else {
                ActionPhase::Release
            };
            assert_eq!(machine.on_hold_event(RawKey::Up, released), phase(result));
            assert_idle(&mut machine, true, released, delay);
        }
        assert_eq!(elapsed_ticks(start, start.wrapping_sub(1)), 0);
        assert_eq!(elapsed_ticks(start, start.wrapping_add(1 << 31)), 0);
    });
}

#[test]
fn key_indices_and_modifiers_never_leak_across_table_slots() {
    let bindings = Bindings::empty();
    check(0x7a03, |rng| {
        let scan = rng.below(256) as u16;
        let modifiers = rng.next() as u8;
        let key = ResolvedKey {
            vk: 0,
            scan,
            modifiers,
            extended: false,
        };
        let extended = ResolvedKey {
            extended: true,
            ..key
        };
        assert_eq!(key.index(), scan);
        assert_eq!(extended.index(), 256 + scan);
        assert_eq!(bindings.get(rng.next() as u16, modifiers), None);
        let rows = rng.sequence(15, |rng| rng.below(18) as u8);
        let set: DigitRow = rows.iter().copied().collect();
        let remove = rng.below(16) as u8;
        let remaining = set.without(DigitRow::first(remove));
        for row in 0..=15 {
            let wanted = (1..=12).contains(&row) && rows.contains(&row);
            assert_eq!(set.contains(row), wanted);
            assert_eq!(remaining.contains(row), wanted && row > remove.min(9));
        }
    });
    let settings = Settings::default();
    for (scan, modifiers) in [
        (KEYS as u16, 0),
        (1, MODIFIER_SETS as u8),
        (u16::MAX, u8::MAX),
    ] {
        let result = build_tables(&settings, |_| {
            Ok(ResolvedKey {
                vk: 1,
                scan,
                modifiers,
                extended: false,
            })
        });
        assert!(matches!(result, Err(BindingError::Resolve { .. })));
    }
}

pub(super) fn surface(rng: &mut Rng, kind: SurfaceKind, raised: u64) -> Surface {
    use SurfaceKind::*;
    let opening = rng.next();
    let id = SurfaceId { kind, opening };
    let rect = PhysicalRect {
        x: rng.below(13) as i32 - 6,
        y: rng.below(13) as i32 - 6,
        width: rng.below(16) as u32,
        height: rng.below(16) as u32,
    };
    let mut s = Surface::new(id, rect, raised, rng.below(2) == 0);
    let target = match kind {
        StickyNote => {
            s.wheel = Wheel::Note {
                index: rng.below(12),
            };
            None
        }
        GemLinks => {
            s.wheel = Wheel::Sets {
                takes: rng.below(2) == 0,
            };
            None
        }
        Acquire => {
            if rng.below(2) == 0 {
                s.wheel = Wheel::Takes;
            }
            Some(DigitTarget::Purchase(opening))
        }
        QuickNote => {
            s.text = Some(TextTarget::QuickNote(opening));
            None
        }
        Anoints => {
            s.text = Some(TextTarget::Anoints(opening));
            None
        }
        CheatSheet => {
            s.text = Some(TextTarget::CheatSheet(opening));
            Some(DigitTarget::CheatSheet(opening))
        }
        Layout => Some(DigitTarget::Layout(opening, ActionKey::ZoneLayout)),
        Stash => Some(DigitTarget::Stash(opening)),
        GemCut => Some(DigitTarget::Rank(opening)),
        Guide | Notice | MapTracker | PobNotes | Essence | Search | Calibration | MenuWidget
        | ItemMenu | MapInfo | Alarm | GuideSelect => None,
    };
    s.digits = target.map(|target| {
        let keys = if kind == Layout && rng.below(2) == 0 {
            [DigitRow::Q, DigitRow::E].into_iter().collect()
        } else {
            DigitRow::first(rng.below(10) as u8)
        };
        Digits {
            keys,
            target,
            needs_cursor: kind == CheatSheet,
        }
    });
    s
}

fn stack(rng: &mut Rng) -> Vec<Surface> {
    let mut kinds = SurfaceKind::ALL;
    let mut surfaces = Vec::new();
    for i in 0..rng.below(13) {
        let idx = i + rng.below(kinds.len() - i);
        kinds.swap(i, idx);
        let s = surface(rng, kinds[i], i as u64 + 1);
        surfaces.insert(rng.below(i + 1), s);
    }
    surfaces
}

#[test]
fn mouse_routing_uses_the_front_hit_and_respects_paste_mode() {
    check(0x7a04, |rng| {
        let stack = stack(rng);
        let scene = Scene::new(stack.clone());
        let at = PhysicalPoint {
            x: rng.below(16) as i32 - 6,
            y: rng.below(16) as i32 - 6,
        };
        let hits = stack.iter().filter(|s| s.rect.contains(at));
        let interactive = hits
            .clone()
            .filter(|s| s.interactive)
            .max_by_key(|s| s.raised);
        assert_eq!(scene.stash_uncovered(at), interactive.is_none());
        let click = interactive.is_some_and(|s| s.id.kind == SurfaceKind::Acquire);
        assert_eq!(scene.passes_during_paste(at, true), click);
        let popup = hits
            .clone()
            .any(|s| s.id.kind == SurfaceKind::Acquire && s.wheel == Wheel::Takes);
        let solid = hits
            .clone()
            .filter(|s| !matches!(s.wheel, Wheel::Through | Wheel::Note { .. }))
            .max_by_key(|s| s.raised);
        assert_eq!(
            scene.passes_during_paste(at, false),
            popup || solid.is_some_and(|s| s.id.kind == SurfaceKind::Anoints)
        );
        let quick = stack
            .iter()
            .find(|s| s.id.kind == SurfaceKind::QuickNote)
            .and_then(|s| s.text);
        assert_eq!(
            scene.text(|| Some(at)),
            quick.or_else(|| solid.and_then(|s| s.text))
        );
        assert_eq!(scene.text(|| None), quick);

        let visible = stack
            .iter()
            .filter(|s| s.rect.width != 0 && s.rect.height != 0);
        let sets = visible.clone().find(|s| s.id.kind == SurfaceKind::GemLinks);
        assert_eq!(
            scene.needs_mouse(),
            sets.is_some()
                || visible.clone().any(|s| s.interactive
                    && matches!(
                        s.id.kind,
                        SurfaceKind::Guide | SurfaceKind::Alarm | SurfaceKind::Acquire
                    ))
                || visible.clone().any(|s| matches!(
                    s.id.kind,
                    SurfaceKind::StickyNote | SurfaceKind::CheatSheet
                ))
        );
        let front = hits
            .filter(|s| s.wheel != Wheel::Through)
            .max_by_key(|s| s.raised);
        let mut wheel = sets.map_or(WheelTo::Pass, |s| WheelTo::Sets(s.id));
        if let Some(s) = front {
            if let Wheel::Note { index } = s.wheel {
                wheel = WheelTo::Note { id: s.id, index };
            } else if matches!(s.wheel, Wheel::Takes | Wheel::Sets { takes: true }) {
                wheel = WheelTo::Pass;
            }
        }
        assert_eq!(scene.wheel(at), wheel, "{stack:?} at {at:?}");
    });
}

#[test]
fn keyboard_targets_are_selected_separately_for_each_group_and_modifier() {
    check(0x7a05, |rng| {
        let stack = stack(rng);
        let scene = Scene::new(stack.clone());
        let pt = PhysicalPoint { x: 0, y: 0 };
        let top = stack
            .iter()
            .filter(|s| s.rect.contains(pt) && s.wheel != Wheel::Through)
            .max_by_key(|s| s.raised)
            .map(|s| s.id);
        for modified in [false, true] {
            let row = 1 + rng.below(12) as u8;
            let group = if row <= 9 { 1..=9 } else { 10..=12 };
            let winner = stack
                .iter()
                .filter_map(|s| Some((s, s.digits?)))
                .filter(|(s, d)| {
                    (!modified || matches!(d.target, DigitTarget::Layout(..)))
                        && (!d.needs_cursor || top == Some(s.id))
                        && group.clone().any(|key| d.keys.contains(key))
                })
                .max_by_key(|(s, _)| s.raised)
                .and_then(|(_, d)| d.keys.contains(row).then_some(d.target));
            assert_eq!(scene.digit(row, modified, || Some(pt)), winner);
        }
        for menus in [false, true] {
            let target = stack
                .iter()
                .filter(|s| s.escape == Escape::First || (!menus && s.escape == Escape::AfterMenus))
                .max_by_key(|s| s.raised)
                .map(|s| s.id);
            assert_eq!(scene.escape(menus), target);
        }
        for s in stack {
            assert!(scene.contains(s.id));
            assert!(!scene.contains(SurfaceId {
                opening: s.id.opening.wrapping_add(1),
                ..s.id
            }));
        }
    });
}

#[test]
fn a_collapsed_links_window_has_no_global_wheel_target() {
    let point = PhysicalPoint { x: -1, y: -1 };
    let id = SurfaceId {
        kind: SurfaceKind::GemLinks,
        opening: 1,
    };
    for (width, height) in [(0, 1), (1, 0), (0, 0)] {
        let mut links = Surface::new(
            id,
            PhysicalRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            1,
            true,
        );
        links.wheel = Wheel::Sets { takes: false };
        let scene = Scene::new(vec![links]);
        assert!(!scene.needs_mouse());
        assert_eq!(scene.wheel(point), WheelTo::Pass);
        let mut notes = Surface::new(
            SurfaceId {
                kind: SurfaceKind::StickyNote,
                opening: 2,
            },
            PhysicalRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            2,
            false,
        );
        notes.wheel = Wheel::Note { index: 3 };
        let scene = Scene::new(vec![links, notes]);
        assert!(scene.needs_mouse());
        assert_eq!(scene.wheel(point), WheelTo::Pass);
        assert_eq!(
            scene.wheel(PhysicalPoint { x: 0, y: 0 }),
            WheelTo::Note {
                id: notes.id,
                index: 3
            }
        );
    }
}
