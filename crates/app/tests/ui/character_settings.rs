use exile_app::ui::widgets::{HoldConfirm, HoldRelease};
use gpui::{Bounds, point, px, size};
use std::time::{Duration, Instant};

fn settings_store(
    cx: &mut impl gpui::AppContext,
) -> gpui::Entity<exile_app::ui::settings_window::SettingsStore> {
    cx.new(|_| {
        exile_app::ui::settings_window::SettingsStore::new(
            exile_core::settings::Settings::default(),
            "settings.toml".into(),
            "search_strings.toml".into(),
            |_| Ok(()),
        )
    })
}

#[test]
fn hold_release_distinguishes_short_presses_from_cancellations() {
    let bounds = Bounds::new(point(px(20.), px(10.)), size(px(40.), px(25.)));
    let start = Instant::now();
    let inside = bounds.center();
    let outside = point(px(19.), inside.y);
    for target in [3usize, 0] {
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
        state::{Loaded, SlotState},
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
                        progress: exile_core::progress::Progress {
                            max: StepPos {
                                act: 2,
                                step: "a2-001".into(),
                            },
                            display: StepPos {
                                act: 1,
                                step: "a1-001".into(),
                            },
                            last_area: None,
                            area_hides_guide: false,
                            last_manual_at: None,
                        },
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
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) =
        app.add_window_view(|_, cx| CharacterSettings::new(model.clone(), settings_store(cx), cx));
    cx.simulate_resize(size(px(1060.), px(820.)));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let selection_model = model.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, cx| {
            assert!(!matches!(
                event,
                CharacterEvent::ResetProgress(_) | CharacterEvent::Delete(_)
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
    let requests = Rc::new(RefCell::new(Vec::new()));
    let request_sink = requests.clone();
    let _requests = cx.update(|_, cx| {
        cx.subscribe(
            &view,
            move |_, request: &exile_app::ui::character_settings::CharacterMenuRequest, _| {
                request_sink.borrow_mut().push(request.slot);
            },
        )
    });
    cx.run_until_parked();

    let first_status = "character-slot-status-1:캐릭터 없음 | 2막";
    let read_only = "character-slot-status-2:캐릭터 없음 | 읽기 전용 | 1막";
    assert!(cx.debug_bounds("character-slot-rail-1").is_some());
    assert!(cx.debug_bounds("character-slot-rail-2").is_none());
    assert!(cx.debug_bounds(first_status).is_some());
    assert!(cx.debug_bounds(read_only).is_some());
    assert!(cx.debug_bounds("character-slot-3").is_none());
    assert!(
        cx.debug_bounds("character-slot-name-1:1. 이름 없음")
            .is_some()
    );
    let card = cx.debug_bounds("character-active-guide").unwrap();
    for selector in [
        "character-active-guide-name:1. 이름 없음",
        "character-active-guide-status:2막",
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
            && add.top() >= cx.debug_bounds("character-slot-2").unwrap().bottom()
            && add.bottom() <= card.top()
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
    assert_eq!(
        &*requests.borrow(),
        &[2],
        "only the right press asks for a menu"
    );
    cx.simulate_click(second_row, modifiers);
    assert_eq!(&*events.borrow(), &[2]);
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-slot-rail-1").is_none());
    assert!(
        cx.debug_bounds("character-active-guide-name:2. 이름 없음")
            .is_some()
    );
    assert!(
        cx.debug_bounds("character-active-guide-status:읽기 전용 | 1막")
            .is_some()
    );
    assert!(cx.debug_bounds("character-slot-rail-2").is_some());
    assert!(cx.debug_bounds(first_status).is_some());
    assert!(cx.debug_bounds(read_only).is_some());

    let cells = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        [
            "character-slot-1",
            "character-slot-character-1",
            "character-slot-act-1",
        ]
        .map(|selector| cx.debug_bounds(selector).unwrap())
    };
    let [row, _, act] = cells(cx);
    let long = "긴이름".repeat(200);
    model.update(cx, |model, cx| {
        model.session.rename_slot(1, &long).unwrap();
        model.session.track_character(1, &long).unwrap();
        cx.notify();
    });
    let [long_row, character, long_act] = cells(cx);
    assert_eq!(long_row, row, "긴 이름이 줄을 바꾸지 않는다");
    assert_eq!(long_act, act, "긴 이름이 막을 밀지 않는다");
    assert!(character.right() <= act.left() && character.size.width < row.size.width / 2.);
    assert!(
        character.left() > row.left() + row.size.width * 0.4,
        "슬롯 이름의 자리가 남는다"
    );
    model.update(cx, |model, cx| {
        model.session.track_character(1, "").unwrap();
        model.session.reload_guide(Guide::new(Vec::new())).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("character-slot-status-1:캐릭터 없음")
            .is_some()
    );
    assert!(
        cx.debug_bounds("character-slot-status-2:캐릭터 없음 | 읽기 전용")
            .is_some()
    );
    assert!(cx.debug_bounds("character-slot-rail-2").is_some());
}

#[test]
fn game_specific_pob_heading_and_guide_controls() {
    use exile_app::slots::{ImportTarget, ImportedPob};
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
        let raw = match game {
            Game::Poe1 => include_str!("../../../core/tests/fixtures/pob/fixed_build.xml"),
            Game::Poe2 => {
                r#"<PathOfBuilding2><Build className="Witch"/>
                <Skills><SkillSet id="1" title="Level 1"><Skill enabled="true">
                    <Gem nameSpec="Added Cold Damage Support"/>
                </Skill></SkillSet></Skills></PathOfBuilding2>"#
            }
        };
        let imported = ImportedPob {
            raw: raw.into(),
            pob: exile_core::pob::parse(raw, &pack).unwrap(),
        };
        let mut session = Session::new(pack, guide.clone(), bank, &Settings::default()).unwrap();
        let token = session.begin_import(ImportTarget::Current).unwrap();
        assert!(session.finish_import(token, Ok(imported), "synthetic"));
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            });
            cx.set_global(IconSet::load(&root.join("datapack-mini")));
        });
        let model = app.new(|_| SessionModel {
            session,
            debug: Default::default(),
            force_redraw: false,
        });
        let (_view, cx) = app
            .add_window_view(|_, cx| CharacterSettings::new(model.clone(), settings_store(cx), cx));
        cx.simulate_resize(size(px(1060.), px(820.)));
        cx.run_until_parked();
        let section = cx.debug_bounds("character-build-section").unwrap();
        let title = match game {
            Game::Poe1 => "section-title:PoB 스킬 세트 / 트리",
            Game::Poe2 => "section-title:PoB 스킬 세트",
        };
        let heading = cx.debug_bounds(title).expect(title);
        assert!(section.contains(&heading.center()));
        shown.push(
            [
                "character-condition-library",
                "character-condition-모두 처치",
                "character-condition-league-start",
            ]
            .map(|selector| cx.debug_bounds(selector).is_some()),
        );
    }
    assert_eq!(shown, [[true, true, true], [false, false, true]]);
}

#[test]
fn skill_and_tree_lists_are_independent_columns() {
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
    let mut pack =
        DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap();
    pack.dir = root.clone();
    pack.tree_index = Some(
        serde_json::from_str(r#"{"3_29":{"tag":"3.29.1","file":"data-3.29.1.json"}}"#).unwrap(),
    );
    let pack = Arc::new(pack);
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
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    struct Host(gpui::Entity<CharacterSettings>);
    impl gpui::Render for Host {
        #[expect(clippy::disallowed_methods, reason = "바깥 페이지를 흉내 낸다")]
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::prelude::*;
            gpui::div()
                .id("host")
                .size_full()
                .overflow_y_scroll()
                .child(self.0.clone())
        }
    }
    let view = app.new(|cx| CharacterSettings::new(model.clone(), settings_store(cx), cx));
    let (_, cx) = app.add_window_view(|_, _| Host(view.clone()));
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
    assert!(set.right() < tree.left());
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
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        });
        cx.set_global(IconSet::load(&root.join("datapack-mini")));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) =
        app.add_window_view(|_, cx| CharacterSettings::new(model.clone(), settings_store(cx), cx));
    cx.simulate_resize(size(px(1060.), px(820.)));
    let edits = model.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CharacterEvent, cx| {
            edits.update(cx, |model, cx| {
                match event {
                    CharacterEvent::Add => drop(model.session.add_slot().unwrap()),
                    CharacterEvent::Duplicate(source) => {
                        model.session.duplicate_slot(*source).unwrap();
                    }
                    CharacterEvent::Rename { slot, name } => {
                        model.session.rename_slot(*slot, name).unwrap()
                    }
                    CharacterEvent::PermanentBonus(..)
                    | CharacterEvent::Select(_)
                    | CharacterEvent::Delete(_)
                    | CharacterEvent::ResetProgress(_)
                    | CharacterEvent::Import(_)
                    | CharacterEvent::CopyPob { .. }
                    | CharacterEvent::ConfirmConditions(_)
                    | CharacterEvent::SkillSet(..)
                    | CharacterEvent::SkillSetsAll(_)
                    | CharacterEvent::Tree(..)
                    | CharacterEvent::TreesAll(_)
                    | CharacterEvent::Choice(..)
                    | CharacterEvent::Acquired(..) => {}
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

    click(cx, "character-add-guide");
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 이름 없음")
            .is_some()
    );
    assert_eq!(
        model.read_with(cx, |model, _| model.session.active_slot()),
        2
    );

    let start_rename = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.start_rename(2, window, cx)));
        cx.run_until_parked();
    };
    start_rename(cx);
    assert!(cx.debug_bounds("character-rename").is_some());
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 이름 없음")
            .is_none()
    );
    cx.simulate_input("리그 시작");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("character-rename").is_none());
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 리그 시작")
            .is_some()
    );

    start_rename(cx);
    cx.simulate_input(" 바꿈");
    click(cx, "character-rename-done");
    assert!(
        cx.debug_bounds("character-slot-name-2:2. 리그 시작 바꿈")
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
    model.read_with(cx, |model, _| {
        assert_eq!(model.session.active_state().guide_name, "리그 시작 바꿈");
    });
}

#[test]
fn pob_card_shows_title_gems_and_actions_or_full_width_paste() {
    use exile_app::{
        session::Session,
        slots::{ImportTarget, ImportedPob, SlotBank},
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
    let render_case = |game: Game,
                       raw: Option<&str>,
                       acquired_gem: Option<&str>,
                       check: &dyn Fn(&mut gpui::VisualTestContext)| {
        let mut pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
        pack.meta.game = game;
        let pack = Arc::new(pack);
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut session =
            Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap();
        if let Some(raw) = raw {
            let imported = ImportedPob {
                raw: raw.into(),
                pob: exile_core::pob::parse(raw, &pack).unwrap(),
            };
            let token = session.begin_import(ImportTarget::Current).unwrap();
            assert!(session.finish_import(token, Ok(imported), "synthetic"));
            if let Some(gem) = acquired_gem {
                session.set_acquired(&gem.into(), true).unwrap();
            }
        }
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            });
            cx.set_global(IconSet::load(&root.join("datapack-mini")));
        });
        let model = app.new(|_| SessionModel {
            session,
            debug: Default::default(),
            force_redraw: false,
        });
        let (_view, cx) = app
            .add_window_view(|_, cx| CharacterSettings::new(model.clone(), settings_store(cx), cx));
        cx.simulate_resize(size(px(780.), px(820.)));
        cx.run_until_parked();
        check(cx);
    };

    // 1) PoB가 없으면 전체 폭 `+ PoB 붙여넣기` 단추 하나만 보인다.
    render_case(Game::Poe1, None, None, &|cx| {
        assert!(cx.debug_bounds("character-pob-card").is_none());
        assert!(cx.debug_bounds("character-open-gems").is_none());
        let active = cx.debug_bounds("character-active-guide").unwrap();
        let import = cx.debug_bounds("character-import-pob").unwrap();
        assert!(
            import.size.width >= active.size.width - px(24.),
            "import={import:?} active={active:?}"
        );
    });

    // 2) PoE1 PoB가 있으면 주 스킬 / 전직, 젬 획득 수, `젬 계획`, `PoB 교체`가 한 카드에 들어간다.
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    render_case(
        Game::Poe1,
        Some(raw),
        Some("Metadata/Items/Gems/SupportGemAddedLightningDamage"),
        &|cx| {
            let pob_card = cx.debug_bounds("character-pob-card").expect("PoB 카드");
            for selector in [
                "character-pob-title:겨울 보주 / 엘리멘탈리스트",
                "character-gems-summary:1/40",
                "character-open-gems",
                "character-import-pob",
            ] {
                let bounds = cx.debug_bounds(selector).expect(selector);
                assert!(
                    pob_card.contains(&bounds.center()),
                    "{selector} should sit inside pob_card: bounds={bounds:?} card={pob_card:?}"
                );
            }
        },
    );

    // 3) 주 스킬이 없는 PoB는 클래스 이름만 제목으로 보인다.
    let raw = r#"<PathOfBuilding><Build className="Ranger"/>
            <Skills><SkillSet id="1" title="Level 1"><Skill enabled="true">
                <Gem nameSpec="Added Lightning Damage"/>
            </Skill></SkillSet></Skills></PathOfBuilding>"#;
    render_case(Game::Poe1, Some(raw), None, &|cx| {
        let pob_card = cx.debug_bounds("character-pob-card").expect("PoB 카드");
        let title = cx
            .debug_bounds("character-pob-title:레인저")
            .expect("클래스만 보이는 제목");
        assert!(pob_card.contains(&title.center()));
    });

    // 4) PoE2는 젬 계획이 없으므로 제목과 `PoB 교체`만 카드에 두고 영구 보너스는 따로 둔다.
    let raw = r#"<PathOfBuilding2><Build className="Witch"/>
            <Skills><SkillSet id="1" title="Level 1"><Skill enabled="true">
                <Gem nameSpec="Added Cold Damage Support"/>
            </Skill></SkillSet></Skills></PathOfBuilding2>"#;
    render_case(Game::Poe2, Some(raw), None, &|cx| {
        let pob_card = cx
            .debug_bounds("character-pob-card")
            .expect("PoE2 PoB 카드");
        assert!(cx.debug_bounds("character-open-gems").is_none());
        let title = cx
            .debug_bounds("character-pob-title:위치")
            .expect("PoE2 PoB 제목");
        let import = cx.debug_bounds("character-import-pob").expect("PoB 교체");
        let bonuses = cx
            .debug_bounds("character-open-bonuses")
            .expect("캠페인 영구 보너스");
        assert!(pob_card.contains(&title.center()));
        assert!(pob_card.contains(&import.center()));
        assert!(!pob_card.contains(&bonuses.center()));
    });
}
