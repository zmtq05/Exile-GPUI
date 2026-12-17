use exile_app::session::SlotDeleteAction;
use exile_app::ui::{
    character_settings::HoldTarget,
    widgets::{HoldConfirm, HoldRelease},
};
use gpui::{Bounds, point, px, size};
use std::time::{Duration, Instant};

#[test]
fn hold_release_distinguishes_short_presses_from_cancellations() {
    let bounds = Bounds::new(point(px(20.), px(10.)), size(px(40.), px(25.)));
    let start = Instant::now();
    let inside = bounds.center();
    let outside = point(px(19.), inside.y);
    for target in [
        HoldTarget::Delete(3, SlotDeleteAction::Delete),
        HoldTarget::Delete(3, SlotDeleteAction::Clear),
        HoldTarget::Reset,
    ] {
        for (position, active, generation, duration, expected) in [
            (outside, true, 1, 499, HoldRelease::Canceled),
            (inside, false, 1, 499, HoldRelease::Canceled),
            (inside, true, 2, 499, HoldRelease::Canceled),
            (inside, true, 1, 499, HoldRelease::TooShort),
            (inside, true, 1, 500, HoldRelease::Confirmed(target)),
        ] {
            let mut held = HoldConfirm::default();
            held.begin(target, 1, start, bounds);
            assert_eq!(
                held.release(
                    position,
                    active,
                    generation,
                    start + Duration::from_millis(duration)
                ),
                expected
            );
            assert_eq!(
                held.release(inside, true, 1, start + Duration::from_secs(1)),
                HoldRelease::Canceled
            );
        }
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
            assert!(!matches!(
                event,
                CharacterEvent::ResetProgress | CharacterEvent::Delete(_)
            ));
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

    let first_status = "character-slot-status-1:2막";
    let read_only = "character-slot-status-2:읽기 전용 | 1막";
    assert!(cx.debug_bounds("character-slot-rail-1").is_some());
    assert!(cx.debug_bounds("character-slot-rail-2").is_none());
    assert!(cx.debug_bounds(first_status).is_some());
    assert!(cx.debug_bounds(read_only).is_some());
    assert!(cx.debug_bounds("character-slot-3").is_none());
    assert!(
        cx.debug_bounds("character-slot-name-1:1. 새 가이드")
            .is_some()
    );
    let card = cx.debug_bounds("character-active-guide").unwrap();
    for selector in [
        "character-active-guide-name:1. 새 가이드",
        "character-active-guide-status:2막",
        "character-rename-start",
    ] {
        assert!(card.contains(&cx.debug_bounds(selector).unwrap().center()));
    }
    let add = cx.debug_bounds("character-add-guide").unwrap();
    assert!(
        cx.debug_bounds("character-slot-2").unwrap().bottom() <= card.top()
            && card.contains(
                &cx.debug_bounds("character-conditions-section")
                    .unwrap()
                    .center()
            )
            && add.bottom() <= cx.debug_bounds("character-slot-1").unwrap().top()
    );
    assert_eq!(
        cx.debug_bounds(first_status).unwrap().right(),
        cx.debug_bounds(read_only).unwrap().right()
    );

    let modifiers = Modifiers::default();
    let slot = cx.debug_bounds("character-slot-1").unwrap();
    cx.simulate_mouse_move(slot.center(), None, modifiers);
    cx.run_until_parked();
    let rail = cx.debug_bounds("character-slot-rail-1").unwrap();
    assert_eq!(rail.left(), slot.left());
    assert!(rail.size.height > px(0.));

    let second_row = cx.debug_bounds("character-slot-2").unwrap().center();
    for (down, up) in [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Middle, MouseButton::Middle),
        (MouseButton::Left, MouseButton::Right),
    ] {
        cx.simulate_mouse_down(second_row, down, modifiers);
        cx.simulate_mouse_up(second_row, up, modifiers);
        assert!(events.borrow().is_empty(), "{down:?} down, {up:?} up");
    }
    let delete = cx.debug_bounds("character-delete-1").unwrap();
    cx.simulate_click(point(delete.center().x, second_row.y), modifiers);
    assert_eq!(&*events.borrow(), &[2]);
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-slot-rail-1").is_none());
    assert!(
        cx.debug_bounds("character-active-guide-name:2. 새 가이드")
            .is_some()
    );
    assert!(
        cx.debug_bounds("character-active-guide-status:읽기 전용 | 1막")
            .is_some()
    );
    assert!(cx.debug_bounds("character-slot-rail-2").is_some());
    assert!(cx.debug_bounds(first_status).is_some());
    assert!(cx.debug_bounds(read_only).is_some());
    #[allow(clippy::disallowed_methods)]
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let reset = cx
        .debug_bounds("character-reset-progress")
        .unwrap()
        .center();
    cx.simulate_mouse_down(reset, MouseButton::Left, modifiers);
    assert!(cx.debug_bounds("character-reset-hold").is_none());
    cx.simulate_mouse_up(reset, MouseButton::Left, modifiers);

    model.update(cx, |model, cx| {
        model.session.reload_guide(Guide::new(Vec::new())).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-slot-status-1").is_none());
    assert!(
        cx.debug_bounds("character-slot-status-2:읽기 전용")
            .is_some()
    );
    assert!(cx.debug_bounds("character-slot-rail-2").is_some());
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

    assert!(
        cx.debug_bounds("character-reset-progress").unwrap().right()
            <= cx.debug_bounds("character-guide-actions").unwrap().right()
    );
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
    for width in [200., 280.] {
        cx.simulate_resize(size(px(width), px(820.)));
        cx.run_until_parked();
        let row = cx.debug_bounds("character-guide-actions").unwrap();
        let reset = cx.debug_bounds("character-reset-progress").unwrap();
        let button = cx.debug_bounds(copy).unwrap();
        let import = cx.debug_bounds("character-import-pob").unwrap();
        if width == 200. {
            assert!(reset.top() >= import.bottom());
        }
        assert!(reset.right() <= row.right());
        assert!(button.right() <= row.right());
    }
    let position = cx.debug_bounds(copy).unwrap().center();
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
fn delete_and_reset_require_a_matched_left_hold() {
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
    let bank = SlotBank::new([(1, loaded.clone()), (2, loaded)].into(), 1, &pack, &guide).unwrap();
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
    let events = Rc::new(RefCell::new(Vec::new()));
    let edits = model.clone();
    let sink = events.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, cx| {
            if matches!(event, CharacterEvent::ResetProgress) {
                edits.update(cx, |model, cx| {
                    model.session.reset_progress().unwrap();
                    cx.notify();
                });
            }
            sink.borrow_mut().push(event.clone());
        })
    });
    cx.run_until_parked();

    #[allow(clippy::disallowed_methods)]
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let position = cx
        .debug_bounds("character-reset-progress")
        .unwrap()
        .center();
    let fill = "character-reset-hold";
    let modifiers = Modifiers::default();
    for (down, up) in [
        (MouseButton::Right, MouseButton::Left),
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Left, MouseButton::Right),
    ] {
        cx.simulate_mouse_down(position, down, modifiers);
        if down != MouseButton::Left {
            assert!(cx.debug_bounds(fill).is_none());
        }
        cx.simulate_mouse_up(position, up, modifiers);
        assert!(cx.debug_bounds(fill).is_none());
    }
    let delete = cx.debug_bounds("character-delete-2").unwrap().center();
    for (from, to, bar) in [
        (position, delete, fill),
        (delete, position, "character-delete-hold-2"),
    ] {
        for move_first in [true, false] {
            cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
            assert!(cx.debug_bounds(bar).is_some());
            if move_first {
                cx.simulate_mouse_move(to, Some(MouseButton::Left), modifiers);
                assert!(cx.debug_bounds(bar).is_none());
            }
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
            assert!(cx.debug_bounds(bar).is_none());
            assert!(events.borrow().is_empty());
        }
    }
    let hold = |cx: &mut gpui::VisualTestContext, button, ms| {
        cx.simulate_mouse_down(button, MouseButton::Left, modifiers);
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.simulate_mouse_up(button, MouseButton::Left, modifiers);
    };
    for button in [position, delete] {
        cx.simulate_click(button, modifiers);
        assert!(events.borrow().is_empty());
        hold(cx, button, 499);
        assert!(events.borrow().is_empty());
    }
    model.read_with(cx, |model, _| {
        assert_eq!(
            model.session.active_state().progress.as_ref(),
            Some(&progress)
        )
    });
    hold(cx, position, 500);
    assert!(matches!(
        events.borrow().as_slice(),
        [CharacterEvent::ResetProgress]
    ));
    model.read_with(cx, |model, _| {
        assert!(model.session.active_state().progress.is_none())
    });
    let delete = cx.debug_bounds("character-delete-2").unwrap().center();
    hold(cx, delete, 500);
    assert!(matches!(
        events.borrow().as_slice(),
        [CharacterEvent::ResetProgress, CharacterEvent::Delete(2)]
    ));
    events.borrow_mut().clear();
    model.update(cx, |model, cx| {
        model.session.delete_slot(2).unwrap();
        model.session.rename_slot("guide").unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    for font_size in [48, 14] {
        cx.update(|window, cx| {
            cx.global_mut::<Theme>().font_size = font_size;
            window.refresh();
        });
        cx.run_until_parked();
        let button = cx.debug_bounds("character-delete-1").unwrap();
        let label = cx.debug_bounds("character-delete-1:비우기").unwrap();
        assert!(
            label.left() >= button.left() && label.right() <= button.right(),
            "{label:?} {button:?}"
        );
    }
    let button = cx.debug_bounds("character-delete-1").unwrap();
    hold(cx, button.center(), 500);
    assert!(matches!(
        events.borrow().as_slice(),
        [CharacterEvent::Delete(1)]
    ));
    model.update(cx, |model, cx| {
        model.session.delete_slot(1).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-delete-1").is_none());
    events.borrow_mut().clear();
    let rename = cx.debug_bounds("character-rename-start").unwrap().center();
    cx.simulate_click(rename, modifiers);
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-rename").is_some());
    let import = cx.debug_bounds("character-import-pob").unwrap().center();
    cx.simulate_click(import, modifiers);
    let reset = cx
        .debug_bounds("character-reset-progress")
        .unwrap()
        .center();
    hold(cx, reset, 500);
    assert!(events.borrow().is_empty());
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
    assert!(cx.debug_bounds("character-gems-summary:1/40").is_some());
    let gems = cx.debug_bounds("character-gems").unwrap();
    assert!(set.right() < tree.left());
    assert!(set.bottom() <= gems.top() && tree.bottom() <= gems.top());
    assert!(gems.left() <= set.left() && gems.right() >= tree.right());
    assert!(gems.top() < px(1040.), "{gems:?}");
    assert!(
        cx.debug_bounds("character-gem-level-Metadata/Items/Gems/SupportGemAddedLightningDamage:8")
            .is_some()
    );
    for selector in ["character-set-level-1", "character-tree-level-3"] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    for selector in ["character-set-level-2", "character-tree-level-4"] {
        assert!(cx.debug_bounds(selector).is_none(), "{selector}");
    }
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

    #[allow(clippy::disallowed_methods)]
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let reset_pos = cx
        .debug_bounds("character-reset-progress")
        .unwrap()
        .center();
    cx.simulate_click(reset_pos, Modifiers::default());
    assert!(events.borrow().is_empty());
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
fn add_guide_and_enter_in_the_rename_input_update_the_saved_guides() {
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
    };
    use gpui::{AppContext as _, Modifiers, TestAppContext};
    use std::{collections::BTreeMap, path::Path, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();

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
    let edits = model.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, cx| {
            edits.update(cx, |model, cx| {
                match event {
                    CharacterEvent::Add => drop(model.session.add_slot().unwrap()),
                    CharacterEvent::Duplicate => drop(model.session.duplicate_slot().unwrap()),
                    CharacterEvent::Rename(name) => model.session.rename_slot(name).unwrap(),
                    _ => {}
                }
                cx.notify();
            });
        })
    });
    cx.run_until_parked();
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    };

    assert!(cx.debug_bounds("character-delete-1").is_none());
    click(cx, "character-add-guide");
    assert!(cx.debug_bounds("character-delete-1:삭제").is_some());
    assert!(cx.debug_bounds("character-delete-2:삭제").is_some());
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 새 가이드")
            .is_some()
    );
    assert_eq!(
        model.read_with(cx, |model, _| model.session.active_slot()),
        2
    );

    click(cx, "character-rename-start");
    assert!(cx.debug_bounds("character-guide-actions").is_some());
    cx.simulate_input("리그 시작");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-rename").is_none());
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 리그 시작")
            .is_some()
    );

    click(cx, "character-rename-start");
    cx.simulate_input(" 바꿈");
    click(cx, "character-rename-cancel");
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 리그 시작")
            .is_some()
    );
    model.update(cx, |model, cx| {
        model.session.apply_log(
            &exile_core::log::LogEvent::LevelUp {
                character: "FixtureMule".into(),
                level: 2,
            },
            0,
        );
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "character-rebind");
    assert!(cx.debug_bounds("character-rebind").is_none());
    model.read_with(cx, |model, _| {
        assert!(model.session.active_state().character_name.is_empty());
    });
    model.read_with(cx, |model, _| {
        assert_eq!(model.session.active_state().guide_name, "리그 시작");
    });

    click(cx, "character-duplicate-guide");
    assert!(
        cx.debug_bounds("character-slot-name-3:3. 리그 시작")
            .is_some()
    );
    assert_eq!(
        model.read_with(cx, |model, _| model.session.active_slot()),
        3
    );
    for _ in 4..=9 {
        click(cx, "character-duplicate-guide");
    }
    assert_eq!(
        model.read_with(cx, |model, _| model.session.active_slot()),
        9
    );
    // Every slot is used, so the button stays inert instead of reporting the full error.
    click(cx, "character-duplicate-guide");
    assert_eq!(
        model.read_with(cx, |model, _| model.session.active_slot()),
        9
    );
}

#[test]
fn new_import_cancels_clear_hold_when_it_becomes_delete() {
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
        game::Game,
        guide::{guide_files_in, read_guide_files},
        pob,
        settings::Settings,
    };
    use gpui::{AppContext as _, Modifiers, MouseButton};
    use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    let imported = ImportedPob {
        raw: raw.into(),
        pob: pob::parse(raw, &pack).unwrap(),
    };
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
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
    });
    #[allow(clippy::disallowed_methods)]
    cx.update(|window, _| window.activate_window());
    model.update(cx, |model, cx| {
        model.session.rename_slot("guide").unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-delete-1:비우기").is_some());
    let (token, generation) = model.update(cx, |model, cx| {
        let token = model.session.begin_import(ImportTarget::New).unwrap();
        cx.notify();
        (token, model.session.view_generation())
    });
    cx.run_until_parked();
    let button = cx.debug_bounds("character-delete-1").unwrap().center();
    cx.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    assert!(cx.debug_bounds("character-delete-hold-1").is_some());
    model.update(cx, |model, cx| {
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        assert_eq!(model.session.view_generation(), generation);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-delete-hold-1").is_none());
    assert!(cx.debug_bounds("character-delete-1:삭제").is_some());
    cx.executor().advance_clock(Duration::from_millis(500));
    let button = cx.debug_bounds("character-delete-1").unwrap().center();
    cx.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    assert!(events.borrow().is_empty());
}
