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
fn slot_rows_show_status_and_only_select_on_left_click() {
    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{
            SessionModel,
            character_settings::{CharacterEvent, CharacterSettings},
            icon_set::IconSet,
            theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{Guide, guide_files_in, read_guide_files},
        progress::StepPos,
        settings::Settings,
        state::{Loaded, SlotProgress, SlotState},
    };
    use gpui::{AppContext as _, Modifiers, MouseButton, TestAppContext};
    use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    let pack = Arc::new(pack);
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(
        [
            (
                1,
                Loaded {
                    value: SlotState {
                        progress: Some(SlotProgress {
                            max: StepPos {
                                act: 2,
                                step: "a2-001".into(),
                            },
                            display: StepPos {
                                act: 1,
                                step: "a1-001".into(),
                            },
                            last_area: None,
                        }),
                        ..Default::default()
                    },
                    writable: true,
                    notices: Vec::new(),
                },
            ),
            (
                2,
                Loaded {
                    value: SlotState::default(),
                    writable: false,
                    notices: Vec::new(),
                },
            ),
        ]
        .into(),
        1,
        &pack,
        &guide,
    )
    .unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    assert_eq!(session.displayed().act, 1);

    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|w, cx| CharacterSettings::new(model.clone(), w, cx));
    cx.simulate_resize(size(px(1060.), px(820.)));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let selection_model = model.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, cx| {
            if let CharacterEvent::Select(slot) = *event {
                sink.borrow_mut().push(slot);
                selection_model.update(cx, |model, cx| {
                    model.session.select_slot(slot).unwrap();
                    cx.notify();
                });
            }
        })
    });
    cx.run_until_parked();

    let active = "character-slot-status-1:사용 중 · 2막";
    let read_only = "character-slot-status-2:읽기 전용 · 1막";
    assert!(cx.debug_bounds(active).is_some());
    assert!(cx.debug_bounds(read_only).is_some());
    assert!(cx.debug_bounds("character-slot-name-3:빈 슬롯").is_some());
    assert!(cx.debug_bounds("character-slot-status-3").is_none());

    let empty_row = cx.debug_bounds("character-slot-3").unwrap().center();
    let second_row = cx.debug_bounds("character-slot-2").unwrap().center();
    let modifiers = Modifiers::default();
    cx.simulate_click(empty_row, modifiers);
    assert!(events.borrow().is_empty());
    for (down, up) in [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Middle, MouseButton::Middle),
        (MouseButton::Left, MouseButton::Right),
    ] {
        cx.simulate_mouse_down(second_row, down, modifiers);
        cx.simulate_mouse_up(second_row, up, modifiers);
        assert!(events.borrow().is_empty(), "{down:?} down, {up:?} up");
    }
    cx.simulate_click(second_row, modifiers);
    assert_eq!(&*events.borrow(), &[2]);
    cx.run_until_parked();
    assert!(cx.debug_bounds(active).is_none());
    assert!(cx.debug_bounds(read_only).is_none());
    assert!(cx.debug_bounds("character-slot-status-1:2막").is_some());
    assert!(
        cx.debug_bounds("character-slot-status-2:사용 중 · 읽기 전용 · 1막")
            .is_some()
    );

    model.update(cx, |model, cx| {
        model.session.reload_guide(Guide::new(Vec::new())).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-slot-status-1").is_none());
    assert!(
        cx.debug_bounds("character-slot-status-2:사용 중 · 읽기 전용")
            .is_some()
    );
}

#[test]
fn copy_pob_uses_saved_raw_data_and_rejects_invalid_clicks() {
    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{
            SessionModel,
            character_settings::{CharacterEvent, CharacterSettings},
            icon_set::IconSet,
            theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        settings::Settings,
        state::{Loaded, PobRaw, SlotState},
    };
    use gpui::{AppContext as _, Modifiers, MouseButton, TestAppContext};
    use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let invalid = "  synthetic invalid PoB export\n";
    let valid = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    let loaded = [
        (1, None, true),
        (2, Some(invalid), false),
        (3, Some(valid), true),
    ]
    .into_iter()
    .map(|(slot, raw, writable)| {
        (
            slot,
            Loaded {
                value: SlotState {
                    pob: raw.map(|raw| PobRaw {
                        raw: raw.into(),
                        imported_at: "synthetic".into(),
                    }),
                    ..Default::default()
                },
                writable,
                notices: Vec::new(),
            },
        )
    })
    .collect();
    let bank = SlotBank::new(loaded, 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    assert_eq!(session.selected_raw_pob(), None);

    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|w, cx| CharacterSettings::new(model.clone(), w, cx));
    cx.simulate_resize(size(px(280.), px(820.)));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
    });
    cx.run_until_parked();

    let copy = "character-copy-pob";
    let modifiers = Modifiers::default();
    let position = cx.debug_bounds(copy).unwrap().center();
    cx.simulate_click(position, modifiers);
    assert!(events.borrow().is_empty());

    let generation = model.update(cx, |model, cx| {
        model.session.select_slot(2).unwrap();
        assert!(model.session.active_pob().is_none());
        assert_eq!(model.session.selected_raw_pob(), Some(invalid));
        cx.notify();
        model.session.view_generation()
    });
    cx.run_until_parked();
    let button = cx.debug_bounds(copy).unwrap();
    let row = cx.debug_bounds("character-pob-actions").unwrap();
    assert!(button.origin.y > row.origin.y);
    assert!(button.right() <= row.right());
    let position = button.center();
    for (down, up) in [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ] {
        cx.simulate_mouse_down(position, down, modifiers);
        cx.simulate_mouse_up(position, up, modifiers);
        assert!(events.borrow().is_empty(), "{down:?} down, {up:?} up");
    }
    cx.simulate_click(position, modifiers);
    assert!(matches!(
        events.borrow_mut().pop(),
        Some(CharacterEvent::CopyPob { generation: emitted }) if emitted == generation
    ));
    assert!(events.borrow().is_empty());

    // Switch slots between press and release while the old click handler is still painted.
    cx.simulate_mouse_down(position, MouseButton::Left, modifiers);
    let next_generation = model.update(cx, |model, _| {
        model.session.select_slot(3).unwrap();
        assert!(model.session.active_pob().is_some());
        assert_eq!(model.session.selected_raw_pob(), Some(valid));
        model.session.view_generation()
    });
    cx.simulate_mouse_up(position, MouseButton::Left, modifiers);
    assert!(events.borrow().is_empty());

    model.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let position = cx.debug_bounds(copy).unwrap().center();
    cx.simulate_click(position, modifiers);
    assert!(matches!(
        events.borrow().as_slice(),
        [CharacterEvent::CopyPob { generation }] if *generation == next_generation
    ));
}

#[test]
fn reset_controls_require_a_matched_left_click() {
    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{
            SessionModel,
            character_settings::{CharacterEvent, CharacterSettings},
            icon_set::IconSet,
            theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        progress::StepPos,
        settings::Settings,
        state::{Loaded, SlotProgress, SlotState},
    };
    use gpui::{AppContext as _, Modifiers, MouseButton};
    use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let progress = SlotProgress {
        max: StepPos {
            act: 2,
            step: "a2-001".into(),
        },
        display: StepPos {
            act: 1,
            step: "a1-001".into(),
        },
        last_area: None,
    };
    let loaded = Loaded {
        value: SlotState {
            progress: Some(progress.clone()),
            ..SlotState::default()
        },
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let mut app = gpui::TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session: Session::new(pack, guide, bank, &Settings::default()).unwrap(),
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) =
        app.add_window_view(|window, cx| CharacterSettings::new(model.clone(), window, cx));
    cx.simulate_resize(size(px(1060.), px(820.)));
    let resets = Rc::new(RefCell::new(Vec::new()));
    let sink = resets.clone();
    let session = model.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, cx| {
            if matches!(event, CharacterEvent::ResetProgress) {
                sink.borrow_mut().push(event.clone());
                session.update(cx, |model, cx| {
                    model.session.reset_progress().unwrap();
                    cx.notify();
                });
            }
        })
    });
    cx.run_until_parked();

    let opener = "character-reset-progress";
    let confirm = "character-reset-confirm";
    let cancel = "character-reset-cancel";
    let modifiers = Modifiers::default();
    for selector in [opener, cancel, confirm] {
        let position = cx.debug_bounds(selector).unwrap().center();
        for (down, up) in [
            (MouseButton::Left, MouseButton::Right),
            (MouseButton::Right, MouseButton::Left),
            (MouseButton::Right, MouseButton::Right),
        ] {
            cx.simulate_mouse_down(position, down, modifiers);
            cx.simulate_mouse_up(position, up, modifiers);
            assert_eq!(cx.debug_bounds(confirm).is_some(), selector != opener);
            assert!(resets.borrow().is_empty());
            model.read_with(cx, |model, _| {
                assert_eq!(
                    model.session.active_state().progress.as_ref(),
                    Some(&progress)
                );
            });
        }
        if selector == opener {
            cx.simulate_click(position, modifiers);
            assert!(cx.debug_bounds(confirm).is_some());
        }
    }
    let position = cx.debug_bounds(confirm).unwrap().center();
    cx.simulate_click(position, modifiers);
    assert!(matches!(
        resets.borrow().as_slice(),
        [CharacterEvent::ResetProgress]
    ));
    model.read_with(cx, |model, _| {
        assert!(model.session.active_state().progress.is_none());
    });
}

#[test]
fn poe2_hides_bandit_library_and_gem_plan_controls() {
    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{
            SessionModel, character_settings::CharacterSettings, icon_set::IconSet, theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        settings::Settings,
    };
    use gpui::{AppContext as _, TestAppContext};
    use std::{path::Path, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let mut app = TestAppContext::single();
    let mut shown = Vec::new();
    for game in [Game::Poe1, Game::Poe2] {
        let mut pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
        pack.meta.game = game;
        let pack = Arc::new(pack);
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let session = Session::new(pack, guide.clone(), bank, &Settings::default()).unwrap();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            });
            cx.set_global(IconSet::load(&root.join("datapack-mini")));
        });
        let model = app.new(|_| SessionModel {
            session,
            debug: Default::default(),
            force_redraw: false,
        });
        let (_view, cx) = app.add_window_view(|w, cx| CharacterSettings::new(model.clone(), w, cx));
        cx.simulate_resize(size(px(1060.), px(820.)));
        cx.run_until_parked();
        shown.push(
            [
                "character-gems",
                "character-condition-library",
                "character-condition-모두 처치",
                "character-condition-league-start",
            ]
            .map(|selector| cx.debug_bounds(selector).is_some()),
        );
    }
    assert_eq!(
        shown,
        [[true, true, true, true], [false, false, false, true]]
    );
}

#[test]
fn skill_and_tree_lists_are_independent_columns_above_gems() {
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
    let pack = Arc::new(
        DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap(),
    );
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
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
            overlay_opacity: 100,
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
    cx.simulate_resize(size(px(1060.), px(1040.)));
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
    assert!(set.right() < tree.left());
    assert!(set.bottom() <= gems.top() && tree.bottom() <= gems.top());
    assert!(gems.left() <= set.left() && gems.right() >= tree.right());
    assert!(gems.top() < px(1040.), "{gems:?}");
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

    assert!(cx.debug_bounds("character-reset-confirm").is_none());
    let reset_pos = cx
        .debug_bounds("character-reset-progress")
        .unwrap()
        .center();
    cx.simulate_click(reset_pos, Modifiers::default());
    assert!(cx.debug_bounds("character-reset-confirm").is_some());
    assert!(events.borrow().is_empty());
    let cancel_pos = cx.debug_bounds("character-reset-cancel").unwrap().center();
    cx.simulate_click(cancel_pos, Modifiers::default());
    assert!(cx.debug_bounds("character-reset-confirm").is_none());
    assert!(events.borrow().is_empty());
    cx.simulate_click(reset_pos, Modifiers::default());
    let confirm_pos = cx.debug_bounds("character-reset-confirm").unwrap().center();
    cx.simulate_click(confirm_pos, Modifiers::default());
    assert!(matches!(
        &events.borrow()[..],
        [CharacterEvent::ResetProgress]
    ));
    events.borrow_mut().clear();
    let cancel_pos = cx.debug_bounds("character-reset-cancel").unwrap().center();
    cx.simulate_click(cancel_pos, Modifiers::default());

    cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        window.refresh();
    });
    cx.simulate_resize(size(px(1000.), px(320.)));
    cx.run_until_parked();
    let set = cx.debug_bounds("character-set-8").unwrap();
    assert!(set.center().y >= px(320.));
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(120.), px(140.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(140.) - set.center().y)),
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

#[test]
fn gear_buttons_register_remove_and_prune_active_slot_items() {
    exercise_gear_buttons(true);
}

#[test]
fn disabled_guide_gear_buttons_ignore_clicks_on_a_writable_slot() {
    exercise_gear_buttons(false);
}

fn exercise_gear_buttons(guide_enabled: bool) {
    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{
            SessionModel,
            character_settings::{CharacterEvent, CharacterSettings},
            icon_set::IconSet,
            theme::Theme,
        },
    };
    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        log::LogEvent,
        settings::Settings,
    };
    use gpui::{AppContext as _, Modifiers, TestAppContext, px, size};
    use std::{cell::Cell, path::Path, rc::Rc, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack_dir = root.join("datapack-mini");
    let pack = Arc::new(DataPack::load(&pack_dir, Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = guide_enabled;
    let mut session = Session::new(pack, guide, bank, &settings).unwrap();
    session.apply_log(
        &LogEvent::LevelUp {
            character: "FixtureCharacter".into(),
            level: 10,
        },
        0,
    );
    assert!(session.register_gear("invalid clipboard").is_err());
    assert!(
        session
            .register_gear("아이템 종류: 반지\n아이템 희귀도: 일반\n견본 반지")
            .is_err()
    );

    if !guide_enabled {
        session
            .register_gear(
                "아이템 종류: 반지\n아이템 희귀도: 일반\n견본 반지\n--------\n요구사항:\n레벨: 10",
            )
            .unwrap();
    }
    let before = session.active_state().gear_tracker.clone();

    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&pack_dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|w, cx| CharacterSettings::new(model.clone(), w, cx));
    let level = Rc::new(Cell::new(10));
    let next = level.clone();
    let _sub = cx.update(|_, app| {
        let model = model.clone();
        app.subscribe(&view, move |_, event, cx| {
            model.update(cx, |model, cx| {
                assert!(guide_enabled, "disabled button emitted {event:?}");
                match event {
                    CharacterEvent::RegisterGear => {
                        let level = next.get();
                        model.session.register_gear(&format!(
                            "아이템 종류: 반지\n아이템 희귀도: 일반\n견본 반지\n--------\n요구사항:\n레벨: {level}"
                        )).unwrap();
                    }
                    CharacterEvent::RemoveGear(_, gear) => model.session.remove_gear(gear).unwrap(),
                    CharacterEvent::PruneReadyGear => model.session.prune_ready_gear().unwrap(),
                    event => panic!("unexpected character event {event:?}"),
                }
                cx.notify();
            });
        })
    });
    cx.simulate_resize(size(px(1060.), px(1250.)));
    cx.run_until_parked();
    if !guide_enabled {
        assert!(cx.debug_bounds("character-gear-0-ready-true").is_some());
        for selector in [
            "character-register-gear",
            "character-remove-gear-0",
            "character-prune-gear",
        ] {
            let point = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(point, Modifiers::default());
            cx.run_until_parked();
        }
        cx.update(|_, app| assert_eq!(model.read(app).session.active_state().gear_tracker, before));
        return;
    }
    for selector in ["character-register-gear", "character-register-gear"] {
        let point = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(point, Modifiers::default());
        cx.run_until_parked();
        level.set(20);
    }
    assert!(cx.debug_bounds("character-gear-0-ready-true").is_some());
    assert!(cx.debug_bounds("character-gear-1-ready-false").is_some());
    let prune = cx.debug_bounds("character-prune-gear").unwrap().center();
    cx.simulate_click(prune, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-gear-0-ready-false").is_some());
    let remove = cx.debug_bounds("character-remove-gear-0").unwrap().center();
    cx.simulate_click(remove, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-gear-0-ready-false").is_none());
}
