use super::harness::{Rng, check, check_sequence};
use super::input::{Step, apply, surface};
use exile_core::game::Game;
use exile_core::geometry::PhysicalPoint;
use exile_core::input::scene::{DigitTarget, Scene, Surface, SurfaceId, SurfaceKind, WheelTo};
use exile_core::input::{
    Action, ActionKey, BindingError, Bindings, KeyMachine, MODIFIER_SETS, ResolvedKey, build_tables,
};
use exile_core::search_strings::{Entry, EntryBody, TooLong};
use exile_core::settings::{Hotkey, KeyName, Modifiers, Settings};

#[derive(Debug, Clone, Copy)]
enum Gesture {
    Key(usize, Step),
    Show(SurfaceKind),
    Move(i32, i32),
    Wheel(bool),
    Digit(u8, bool),
    Escape,
    Reset,
}

#[derive(Debug, PartialEq, Eq)]
enum Effect {
    Key(Option<Action>),
    Wheel(WheelTo),
    Page(Result<String, TooLong>),
    Digit(Option<DigitTarget>),
    Dismiss(Option<SurfaceId>),
    None,
}

const DELAY: u32 = 80;
type Trace = Vec<(u32, Gesture)>;

fn generate(rng: &mut Rng) -> Trace {
    use Gesture::*;
    use Step::{Cancel, Deadline, Down, Up};
    use SurfaceKind::*;
    rng.timeline(
        46,
        DELAY,
        &[
            Key(0, Down),
            Key(0, Deadline),
            Key(0, Up),
            Key(0, Cancel),
            Key(1, Down),
            Key(1, Deadline),
            Key(1, Up),
            Key(1, Cancel),
            Show(Anoints),
            Show(Acquire),
            Show(StickyNote),
            Show(GemLinks),
            Show(CheatSheet),
            Show(MapInfo),
            Show(Layout),
            Show(MenuWidget),
            Wheel(true),
            Wheel(false),
            Wheel(true),
            Wheel(false),
            Move(0, 0),
            Move(-1, -1),
            Move(8, 8),
            Digit(2, true),
            Digit(1, false),
            Digit(10, true),
            Escape,
            Escape,
            Reset,
        ],
    )
}

fn replay(steps: &[(u32, Gesture)], start: u32, reverse: bool) -> Vec<Effect> {
    let mut keys = [ActionKey::Omni, ActionKey::ZoneLayout].map(|key| KeyMachine::new(key, DELAY));
    let entry = Entry {
        name: "지도".into(),
        body: EntryBody::Strings(vec![
            "첫째".into(),
            "　".into(),
            "한".repeat(251),
            "끝".into(),
        ]),
        when: Vec::new(),
    };
    let mut page = entry.first();
    let mut tick = start;
    let mut windows = Vec::<Surface>::new();
    let mut generation = 0;
    let mut scene = Scene::default();
    let mut cursor = PhysicalPoint { x: 0, y: 0 };
    let mut effects = Vec::with_capacity(steps.len());
    for &(delta, gesture) in steps {
        tick = tick.wrapping_add(delta);
        let effect =
            match gesture {
                Gesture::Key(i, step) => Effect::Key(apply(&mut keys[i], true, step, tick)),
                Gesture::Move(x, y) => {
                    cursor = PhysicalPoint { x, y };
                    Effect::None
                }
                Gesture::Wheel(up)
                    if keys[0].is_hold_open() && !scene.passes_during_paste(cursor, false) =>
                {
                    if let Some(next) = entry.wheel(page, up) {
                        assert_eq!(entry.wheel(next, !up), Some(page));
                        page = next;
                    }
                    Effect::Page(entry.render(page))
                }
                Gesture::Wheel(_) => Effect::Wheel(scene.wheel(cursor)),
                Gesture::Digit(row, modified) => {
                    let target = scene.digit(row, modified, || Some(cursor));
                    Effect::Digit(target.filter(|t| {
                        !matches!(t, DigitTarget::Layout(..)) || keys[1].is_hold_open()
                    }))
                }
                Gesture::Show(kind) => {
                    generation += 1;
                    windows.retain(|s| s.id.kind != kind);
                    let panel = surface(&mut Rng::new(generation), kind, generation);
                    windows.push(panel);
                    Effect::None
                }
                Gesture::Escape => {
                    let id = scene.escape(scene.has_item_menu());
                    if let Some(id) = id {
                        assert!(scene.contains(id));
                        windows.retain(|s| s.id != id);
                    }
                    Effect::Dismiss(id)
                }
                Gesture::Reset => {
                    for key in &mut keys {
                        key.reset();
                    }
                    windows.clear();
                    generation = 0;
                    cursor = PhysicalPoint { x: 0, y: 0 };
                    page = entry.first();
                    Effect::None
                }
            };
        if matches!(gesture, Gesture::Show(_) | Gesture::Escape | Gesture::Reset) {
            let mut published = windows.clone();
            if reverse {
                published.reverse();
            }
            scene = Scene::new(published);
        }
        if let Effect::Dismiss(Some(id)) = effect {
            assert!(!scene.contains(id));
        }
        effects.push(effect);
    }
    for key in &mut keys {
        let opened = key.is_hold_open();
        assert_eq!(key.cancel_hold().is_some(), opened);
        assert!(!key.is_hold_open());
        assert_eq!(key.deadline(), None);
        assert_eq!(key.cancel_hold(), None);
    }
    effects
}

#[test]
fn mixed_key_mouse_and_overlay_traces_ignore_clock_origin_and_publication_order() {
    check_sequence(0x8c01, generate, |steps| {
        let result = replay(steps, 0, false);
        assert_eq!(replay(steps, u32::MAX - DELAY, true), result);
        if let Some(reset) = steps
            .iter()
            .rposition(|(_, step)| matches!(step, Gesture::Reset))
        {
            let start = reset + 1;
            assert_eq!(replay(&steps[start..], 0, false), &result[start..]);
        }
    });
}

fn omni_bindings(
    game: Game,
    scan: u16,
    extended: bool,
    required: u8,
) -> Result<[Bindings; 3], BindingError> {
    let mut settings = Settings {
        game,
        ..Settings::default()
    };
    settings.hotkeys.omni = Hotkey {
        key: KeyName::F(24),
        modifiers: Modifiers(required),
    };
    build_tables(&settings, |hotkey| {
        let vk = hotkey.key.virtual_key().unwrap();
        let omni = hotkey.key == KeyName::F(24);
        Ok(ResolvedKey {
            vk,
            scan: if omni { scan } else { vk },
            extended: omni && extended,
            modifiers: hotkey.modifiers.0,
        })
    })
}

#[test]
fn held_modifiers_apply_only_to_the_bound_scan_and_extension_in_all_modes() {
    check(0x8c02, |rng| {
        let scan = 0xd0 + rng.below(48) as u16;
        let extended = rng.below(2) == 0;
        let game = rng.pick(&Game::ALL);
        let required = rng.below(MODIFIER_SETS) as u8;
        let index = scan + 256 * u16::from(extended);
        for table in omni_bindings(game, scan, extended, required).unwrap() {
            for held in 0..MODIFIER_SETS as u8 {
                let accepted =
                    held == required || held & Modifiers::WIN == 0 && held & required == required;
                assert_eq!(
                    table.get(index, held).map(|b| b.action),
                    accepted.then_some(ActionKey::Omni)
                );
                assert_eq!(table.get(index ^ 0x100, held), None);
            }
        }
    });
}

#[test]
fn an_extra_scan_bit_cannot_impersonate_the_extended_key_flag() {
    for game in Game::ALL {
        for extended in [false, true] {
            for scan in [0x100, 0x1ff, 0x200, u16::MAX] {
                assert!(
                    matches!(
                        omni_bindings(game, scan, extended, 0),
                        Err(BindingError::Resolve {
                            setting: "omni",
                            ..
                        })
                    ),
                    "{game:?} scan={scan} extended={extended}"
                );
            }
        }
    }
}

#[test]
fn only_a_valid_game_key_can_reserve_a_held_modifier_combination() {
    let mut settings = Settings {
        game: Game::Poe2,
        ..Settings::default()
    };
    settings.hotkeys.game_passive_tree.modifiers = Modifiers(Modifiers::CTRL);
    for (scan, extended, expected) in [
        (0x4b, true, None),
        (0x4b, false, Some(ActionKey::Omni)),
        (0x14b, false, Some(ActionKey::Omni)),
    ] {
        let tables = build_tables(&settings, |hotkey| {
            let vk = hotkey.key.virtual_key().unwrap();
            let (scan, extended) = if *hotkey == settings.hotkeys.omni {
                (0x4b, true)
            } else if *hotkey == settings.hotkeys.game_passive_tree {
                (scan, extended)
            } else {
                (vk, false)
            };
            Ok(ResolvedKey {
                vk,
                scan,
                extended,
                modifiers: hotkey.modifiers.0,
            })
        })
        .unwrap();
        for table in tables {
            assert_eq!(
                table.get(0x14b, Modifiers::CTRL).map(|b| b.action),
                expected
            );
        }
    }
}

#[test]
fn cancelling_one_hold_and_resetting_the_other_clears_panels_and_page_state() {
    use Gesture::*;
    use Step::{Cancel, Deadline, Down, Up};
    use exile_core::input::ActionPhase::{Long, Release};

    let info = SurfaceKind::MapInfo;
    let panel = surface(&mut Rng::new(1), info, 1);
    let gestures = [
        (0, Key(0, Down)),
        (6, Key(1, Down)),
        (DELAY - 6, Key(0, Deadline)),
        (6, Key(1, Deadline)),
        (0, Show(info)),
        (0, Move(-100, -100)),
        (0, Wheel(false)),
        (0, Wheel(false)),
        (0, Escape),
        (0, Key(1, Cancel)),
        (0, Reset),
        (0, Key(0, Up)),
        (0, Key(1, Up)),
        (0, Wheel(false)),
        (0, Escape),
        (0, Key(0, Down)),
        (DELAY, Key(0, Deadline)),
        (0, Wheel(true)),
        (0, Key(0, Up)),
    ];
    let action = |key, phase| Effect::Key(Some(Action { key, phase }));
    assert_eq!(
        replay(&gestures, u32::MAX - DELAY, true),
        [
            Effect::Key(None),
            Effect::Key(None),
            action(ActionKey::Omni, Long),
            action(ActionKey::ZoneLayout, Long),
            Effect::None,
            Effect::None,
            Effect::Page(Err(TooLong { chars: 251 })),
            Effect::Page(Ok("끝".into())),
            Effect::Dismiss(Some(panel.id)),
            action(ActionKey::ZoneLayout, Release),
            Effect::None,
            Effect::Key(None),
            Effect::Key(None),
            Effect::Wheel(WheelTo::Pass),
            Effect::Dismiss(None),
            Effect::Key(None),
            action(ActionKey::Omni, Long),
            Effect::Page(Ok("첫째".into())),
            action(ActionKey::Omni, Release),
        ]
    );
}

#[test]
fn calibration_json_and_integer_scaling_preserve_mouse_hit_boundaries() {
    use exile_core::detect::{CalibrationEntry, CaptureContext, CaptureMethod, project_rect};
    use exile_core::geometry::PhysicalRect;
    use exile_core::input::scene::Wheel;

    check(0x8c03, |rng| {
        let units = 1 + rng.below(200) as u32;
        let w = 16 * units;
        let h = 9 * units;
        let x = rng.below(w as usize) as u32;
        let y = rng.below(h as usize) as u32;
        let rect = PhysicalRect {
            x: x as i32,
            y: y as i32,
            width: 1 + rng.below((w - x) as usize) as u32,
            height: 1 + rng.below((h - y) as usize) as u32,
        };
        let context = CaptureContext {
            method: rng.pick(&[CaptureMethod::GraphicsCapture, CaptureMethod::BitBlt]),
            hdr: rng.below(2) == 0,
            client_size: (w, h),
            scale: rng.pick(&[1.0, 1.25, 1.5, 2.0]),
        };
        let entry = CalibrationEntry {
            id: rng.pick(&["vendor", "runeshaping", "지도"]).into(),
            rect: rect.into(),
            context: context.clone(),
            saved_at: "2026-01-01T00:00:00Z".into(),
        };
        let json = serde_json::to_vec(&entry).unwrap();
        let loaded: CalibrationEntry = serde_json::from_slice(&json).unwrap();
        assert_eq!(loaded, entry);
        assert!(loaded.is_valid(&context));
        assert_eq!(loaded.project_for(&context), None);
        let factor = 2 + rng.below(4) as u32;
        let mut next = CaptureContext {
            client_size: (w * factor, h * factor),
            ..context
        };
        let projected = loaded.project_for(&next).unwrap();
        assert_eq!(
            project_rect(rect, (w, h), next.client_size),
            Some(projected)
        );
        assert!(!loaded.is_valid(&next));
        next.hdr = !next.hdr;
        assert_eq!(loaded.project_for(&next), None);
        let id = SurfaceId {
            kind: SurfaceKind::StickyNote,
            opening: rng.next(),
        };
        let scene = |bounds| {
            let mut note = Surface::new(id, bounds, 1, false);
            note.wheel = Wheel::Note { index: 1 };
            Scene::new(vec![note])
        };
        let before = scene(rect);
        let after = scene(projected);
        let right = rect.x + rect.width as i32;
        let bottom = rect.y + rect.height as i32;
        for (px, py) in [
            (rect.x, rect.y),
            (rect.x - 1, rect.y),
            (right - 1, bottom - 1),
            (right, bottom - 1),
            (right - 1, bottom),
        ] {
            let target = before.wheel(PhysicalPoint { x: px, y: py });
            for d in [0, factor as i32 - 1] {
                assert_eq!(
                    after.wheel(PhysicalPoint {
                        x: px * factor as i32 + d,
                        y: py * factor as i32 + d
                    }),
                    target
                );
            }
        }
    });
}
