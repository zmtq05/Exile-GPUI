use exile_app::ui::character_settings::{DeleteHold, DeleteRelease};
use gpui::{Bounds, point, px, size};

#[test]
fn delete_release_distinguishes_short_presses_from_cancellations() {
    let bounds = Bounds::new(point(px(20.), px(10.)), size(px(40.), px(25.)));
    let inside = bounds.center();
    let outside = point(px(19.), inside.y);
    for (position, active, generation, duration, expected) in [
        (outside, true, 1, 499, DeleteRelease::Canceled),
        (inside, false, 1, 499, DeleteRelease::Canceled),
        (inside, true, 2, 499, DeleteRelease::Canceled),
        (inside, true, 1, 499, DeleteRelease::TooShort),
        (inside, true, 1, 500, DeleteRelease::Confirmed(3)),
    ] {
        let mut held = DeleteHold::default();
        held.begin(3, 1, 10, bounds);
        assert_eq!(
            held.release(position, active, generation, 10 + duration),
            expected
        );
        assert_eq!(held.release(inside, true, 1, 1000), DeleteRelease::Canceled);
    }
}

#[test]
fn skill_and_tree_lists_are_independent_columns_beside_gems() {
    use exile_app::{
        session::Session,
        slots::{ImportTarget, ImportedPob, SlotBank},
        ui::{
            SessionModel,
            character_settings::{CharacterEvent, CharacterSettings},
            icon_set::IconSet,
            theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        guide::{guide_files_in, read_guide_files},
        pob,
        settings::Settings,
    };
    use gpui::{AppContext as _, Modifiers, TestAppContext};
    use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini")).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let raw = include_str!("../../core/tests/fixtures/pob/fixed_build.xml");
    let imported = ImportedPob {
        raw: raw.into(),
        pob: pob::parse(raw, &pack).unwrap(),
    };
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(token, Ok(imported), "synthetic"));
    session
        .set_acquired(
            &"Metadata/Items/Gems/SupportGemAddedLightningDamage".into(),
            true,
        )
        .unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|w, cx| CharacterSettings::new(model.clone(), w, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(1060.), px(820.)));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &CharacterEvent, _| {
            sink.borrow_mut().push(e.clone())
        })
    });
    cx.run_until_parked();
    let set = cx.debug_bounds("character-set-8").unwrap();
    let tree = cx.debug_bounds("character-tree-8").unwrap();
    let gems = cx.debug_bounds("character-gems").unwrap();
    assert!(set.right() < tree.left() && tree.right() <= gems.left());
    assert!(set.bottom() <= px(820.) && tree.bottom() <= px(820.));
    let rule = cx.debug_bounds("character-controls-rule").unwrap();
    let divider = cx.debug_bounds("character-column-rule").unwrap();
    assert!(rule.left() <= set.left() && rule.right() <= divider.left());
    assert!(divider.right() <= gems.left());
    cx.simulate_click(set.center(), Modifiers::default());
    cx.simulate_click(tree.center(), Modifiers::default());
    assert!(matches!(
        &events.borrow()[..],
        [
            CharacterEvent::SkillSet(8, false),
            CharacterEvent::Tree(8, false)
        ]
    ));
    events.borrow_mut().clear();
    for selector in [
        "character-sets-all-false",
        "character-sets-all-true",
        "character-trees-all-false",
        "character-trees-all-true",
    ] {
        let pos = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(pos, Modifiers::default());
    }
    assert!(matches!(
        &events.borrow()[..],
        [
            CharacterEvent::SkillSetsAll(false),
            CharacterEvent::SkillSetsAll(true),
            CharacterEvent::TreesAll(false),
            CharacterEvent::TreesAll(true),
        ]
    ));
    events.borrow_mut().clear();

    let acquired = "character-gem-Metadata/Items/Gems/SupportGemAddedLightningDamage";
    let missing = "character-gem-Metadata/Items/Gems/SkillGemFlameWall";
    assert!(cx.debug_bounds(acquired).is_some());
    assert!(cx.debug_bounds(missing).is_some());
    let pos = cx
        .debug_bounds("character-gem-filter-true")
        .unwrap()
        .center();
    cx.simulate_click(pos, Modifiers::default());
    assert!(cx.debug_bounds(acquired).is_none());
    assert!(cx.debug_bounds(missing).is_some());
    let empty = "character-gems-unacquired-empty";
    assert!(cx.debug_bounds(empty).is_none());
    model.update(cx, |model, cx| {
        let missing: Vec<_> = model
            .session
            .active_plan()
            .unwrap()
            .gems
            .values()
            .filter(|gem| !gem.acquired)
            .map(|gem| gem.gem.clone())
            .collect();
        for gem in missing {
            model.session.set_acquired(&gem, true).unwrap();
        }
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(empty).is_some());
    assert!(cx.debug_bounds(missing).is_none());
    let pos = cx
        .debug_bounds("character-gem-filter-false")
        .unwrap()
        .center();
    cx.simulate_click(pos, Modifiers::default());
    assert!(cx.debug_bounds(acquired).is_some());
    assert!(cx.debug_bounds(missing).is_some());
    assert!(cx.debug_bounds(empty).is_none());
    assert!(
        events.borrow().is_empty(),
        "the filter is local to the view"
    );

    cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        window.refresh();
    });
    cx.simulate_resize(size(px(1000.), px(320.)));
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(120.), px(140.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-20000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    for selector in ["character-set-8", "character-tree-8"] {
        let pos = cx.debug_bounds(selector).unwrap().center();
        assert!((px(0.)..px(320.)).contains(&pos.y), "{selector}: {pos:?}");
        cx.simulate_click(pos, Modifiers::default());
    }
    assert!(matches!(
        &events.borrow()[..],
        [
            CharacterEvent::SkillSet(8, false),
            CharacterEvent::Tree(8, false)
        ]
    ));
}

mod real_window {
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        path::Path,
        rc::Rc,
        sync::Arc,
    };

    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{
            DebugState, SessionModel,
            character_settings::{CharacterEvent, CharacterSettings, HoldEnv},
            icon_set::IconSet,
            theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        guide::{guide_files_in, read_guide_files},
        settings::Settings,
        state::{Loaded, SlotState},
    };
    use gpui::{
        AppContext as _, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, Window,
        point, px, size,
    };

    thread_local! {
        // GPUI's test window dispatches simulated input synchronously on the calling thread.
        static CLOCK_MS: Cell<u32> = const { Cell::new(0) };
        static ACTIVE: Cell<bool> = const { Cell::new(true) };
    }

    fn clock() -> u32 {
        CLOCK_MS.get()
    }

    fn active(_: &Window) -> bool {
        ACTIVE.get()
    }

    /// The test platform never reports a window as active and exposes no public way to
    /// activate one (`activate_window` is forbidden here), so activity is injected.
    const ACTIVE_WINDOW: HoldEnv = HoldEnv {
        clock_ms: clock,
        window_active: active,
    };
    const REAL_ACTIVITY: HoldEnv = HoldEnv {
        clock_ms: clock,
        window_active: Window::is_window_active,
    };

    struct Opened {
        model: Entity<SessionModel>,
        events: Rc<RefCell<Vec<CharacterEvent>>>,
        cx: &'static mut VisualTestContext,
    }

    fn writable_slot() -> Loaded<SlotState> {
        Loaded {
            value: SlotState::default(),
            writable: true,
            notices: Vec::new(),
        }
    }

    fn open(env: HoldEnv) -> Opened {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini")).unwrap());
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let loaded = BTreeMap::from([(1, writable_slot()), (2, writable_slot())]);
        let bank = SlotBank::new(loaded, 1, &pack, &guide).unwrap();
        let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
            });
            cx.set_global(IconSet::load(&root.join("datapack-mini")));
        });
        let model = app.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let handle = {
            let model = model.clone();
            app.add_window(move |window, cx| CharacterSettings::with_env(model, env, window, cx))
        };
        let view = handle.root(&mut app).unwrap();
        let cx = VisualTestContext::from_window(*handle, &app).into_mut();
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(1060.), px(820.)));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, e: &CharacterEvent, _| {
                sink.borrow_mut().push(e.clone())
            })
            .detach()
        });
        cx.run_until_parked();
        CLOCK_MS.set(0);
        ACTIVE.set(true);
        Opened { model, events, cx }
    }

    impl Opened {
        fn button(&mut self) -> gpui::Point<gpui::Pixels> {
            self.cx
                .debug_bounds("character-delete-1")
                .expect("slot 1 is deletable")
                .center()
        }

        fn shows_hint(&mut self) -> bool {
            self.cx.debug_bounds("character-delete-hint").is_some()
        }

        fn deletes(&self) -> usize {
            self.events
                .borrow()
                .iter()
                .filter(|event| matches!(event, CharacterEvent::Delete(1)))
                .count()
        }

        /// Presses the left button on slot 1's `삭제`, lets `between` act, advances the
        /// clock to `held_ms` and releases at `release`.
        fn press_and_release(
            &mut self,
            held_ms: u32,
            between: impl FnOnce(&mut Self),
            release: Option<gpui::Point<gpui::Pixels>>,
        ) {
            let inside = self.button();
            self.cx
                .simulate_mouse_move(inside, None::<MouseButton>, Modifiers::default());
            CLOCK_MS.set(0);
            self.cx
                .simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
            between(self);
            CLOCK_MS.set(held_ms);
            self.cx.simulate_mouse_up(
                release.unwrap_or(inside),
                MouseButton::Left,
                Modifiers::default(),
            );
        }
    }

    #[test]
    fn a_500ms_hold_released_inside_deletes_exactly_once() {
        let mut opened = open(ACTIVE_WINDOW);
        opened.press_and_release(499, |_| {}, None);
        assert_eq!(opened.deletes(), 0, "released too early");
        assert!(opened.shows_hint());
        opened.press_and_release(500, |_| {}, None);
        assert_eq!(opened.deletes(), 1);
        assert!(!opened.shows_hint());
        // A release with no hold in progress deletes nothing.
        let inside = opened.button();
        opened
            .cx
            .simulate_mouse_up(inside, MouseButton::Left, Modifiers::default());
        assert_eq!(opened.deletes(), 1);
    }

    #[test]
    fn the_delete_hint_clears_on_the_next_action_or_slot_change() {
        let mut opened = open(ACTIVE_WINDOW);
        opened.press_and_release(499, |_| {}, None);
        assert!(opened.shows_hint());

        let filter = opened
            .cx
            .debug_bounds("character-gem-filter-true")
            .unwrap()
            .center();
        opened.cx.simulate_click(filter, Modifiers::default());
        assert!(!opened.shows_hint());

        opened.press_and_release(499, |_| {}, None);
        assert!(opened.shows_hint());
        opened.model.update(opened.cx, |model, cx| {
            model.session.select_slot(2).unwrap();
            cx.notify();
        });
        opened.cx.run_until_parked();
        assert!(!opened.shows_hint());
        assert_eq!(opened.deletes(), 0);
    }

    #[test]
    fn leaving_the_button_and_coming_back_cancels_the_hold() {
        let mut opened = open(ACTIVE_WINDOW);
        let gems = opened.cx.debug_bounds("character-gems").unwrap().center();
        let back = opened.button();
        opened.press_and_release(
            700,
            |opened| {
                opened
                    .cx
                    .simulate_mouse_move(gems, MouseButton::Left, Modifiers::default());
                opened
                    .cx
                    .simulate_mouse_move(back, MouseButton::Left, Modifiers::default());
            },
            None,
        );
        assert_eq!(opened.deletes(), 0);
        assert!(!opened.shows_hint());
        // A release outside the button never deletes either.
        opened.press_and_release(700, |_| {}, Some(point(gems.x, gems.y)));
        assert_eq!(opened.deletes(), 0);
        assert!(!opened.shows_hint());
    }

    #[test]
    fn a_slot_change_cancels_the_hold() {
        for change in [
            (|session: &mut Session| session.select_slot(2).unwrap()) as fn(&mut Session),
            |session| session.delete_slot(2).unwrap(),
        ] {
            let mut opened = open(ACTIVE_WINDOW);
            let model = opened.model.clone();
            opened.press_and_release(
                700,
                |opened| {
                    model.update(opened.cx, |model, cx| {
                        change(&mut model.session);
                        cx.notify();
                    })
                },
                None,
            );
            assert_eq!(opened.deletes(), 0);
            assert!(!opened.shows_hint());
        }
    }

    #[test]
    fn a_window_that_is_not_active_never_starts_or_finishes_a_delete() {
        // The test platform's windows are inactive, so the real activation check refuses the press.
        let mut opened = open(REAL_ACTIVITY);
        opened.press_and_release(700, |_| {}, None);
        assert_eq!(opened.deletes(), 0);

        // A window that loses activity during the hold cannot finish it.
        let mut opened = open(ACTIVE_WINDOW);
        opened.press_and_release(700, |_| ACTIVE.set(false), None);
        assert_eq!(opened.deletes(), 0);
        assert!(!opened.shows_hint());
    }
}
