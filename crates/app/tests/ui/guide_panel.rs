use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Duration};

use exile_app::{
    overlay::guide_rect,
    session::Session,
    slots::SlotBank,
    ui::{
        DebugState, GuidePanel, SessionModel, guide_panel::GuidePanelEvent, icon_set::IconSet,
        theme::Theme,
    },
};
use exile_core::{
    datapack::DataPack,
    geometry::{PhysicalRect, PhysicalSize},
    guide::{Conditions, Guide, parse_file},
    log::LogEvent,
    settings::Settings,
};
use gpui::{AppContext, MouseButton, TestAppContext, px, size};

fn content(width: u32, height: u32) -> PhysicalSize {
    PhysicalSize { width, height }
}

const UHD: PhysicalRect = PhysicalRect {
    x: 0,
    y: 0,
    width: 3840,
    height: 2160,
};

#[test]
fn unsaved_guide_is_as_wide_as_its_content_and_centered() {
    let client = UHD;
    assert_eq!(
        guide_rect(client, None, content(0, 174), 14),
        PhysicalRect {
            x: 1700,
            y: 1943,
            width: 440,
            height: 174
        }
    );
    assert_eq!(guide_rect(client, None, content(300, 174), 14).x, 1770);
    assert_eq!(
        guide_rect(client, None, content(0, 174), 21),
        PhysicalRect {
            x: 1590,
            y: 1943,
            width: 660,
            height: 174
        }
    );
}

#[test]
fn saved_guide_keeps_its_outer_edge_and_grows_up_to_client_top() {
    let client = PhysicalRect {
        x: -3840,
        y: 100,
        ..UHD
    };
    let saved = PhysicalRect {
        x: -745,
        y: 400,
        width: 700,
        height: 100,
    };
    assert_eq!(
        guide_rect(client, Some(saved), content(700, 200), 14),
        PhysicalRect {
            y: 300,
            height: 200,
            ..saved
        }
    );
    assert_eq!(
        guide_rect(client, Some(saved), content(300, 200), 14),
        PhysicalRect {
            x: -345,
            y: 300,
            width: 300,
            height: 200,
        }
    );
    assert_eq!(
        guide_rect(client, Some(saved), content(700, 900), 14),
        PhysicalRect {
            y: 100,
            height: 900,
            ..saved
        }
    );
}

#[test]
fn a_short_guide_saved_at_the_top_shows_a_longer_page_in_full() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let short = guide_rect(client, None, content(440, 120), 14);
    let saved = PhysicalRect {
        y: client.y,
        ..short
    };
    let long = guide_rect(client, Some(saved), content(440, 400), 14);
    assert_eq!(long.height, 400);
    assert_eq!(long.y, client.y);
    assert_eq!(long.x, saved.x);
    let huge = guide_rect(client, Some(saved), content(440, 5000), 14);
    assert_eq!((huge.y, huge.height), (client.y, client.height));
}

#[test]
fn saved_bottom_at_or_above_client_uses_the_default_guide_anchor() {
    let client = PhysicalRect {
        x: 0,
        y: 1080,
        width: 1920,
        height: 1080,
    };
    for bottom in [900, 1080] {
        let saved = PhysicalRect {
            x: 200,
            y: bottom - 100,
            width: 700,
            height: 100,
        };
        let placed = guide_rect(client, Some(saved), content(700, 200), 14);
        assert_eq!(
            guide_rect(client, Some(saved), content(300, 200), 14).x,
            saved.x
        );
        assert_eq!(placed.y, guide_rect(client, None, content(700, 200), 14).y);
        assert_eq!(placed.height, 200);
        assert_eq!(placed.x, saved.x);
        assert_eq!(placed.width, saved.width);
        assert!(placed.y >= client.y);
        assert!(placed.y + placed.height as i32 <= client.y + client.height as i32);
    }
}

fn guide(text: &str) -> Guide {
    let source = format!(
        "[meta]\nformat_version=3\nact=1\ndatapack_min=\"3.29\"\n[[section]]\nid=\"test\"\n[[section.page]]\narea=\"1_1_1\"\n[[section.page.step]]\nid=\"s1\"\ntext=\"{text}\"\n"
    );
    Guide::new(vec![parse_file(Path::new("act-1.toml"), &source).unwrap()])
}

#[test]
fn xp_badge_renders_and_updates_without_a_recommended_level() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let guide = guide("견본 목표 지역을 지나 다음 웨이포인트까지 이동합니다");
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    assert!(session.displayed().recommended_level.is_none());

    let (mut app, model) = clickable_app(session);
    let (_, ref mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-xp-badge").is_none());

    let area = |level| LogEvent::AreaGenerated {
        area: "SyntheticCombatArea".into(),
        level,
        seed: None,
    };
    model.update(cx, |model, cx| {
        model.session.apply_log(
            &LogEvent::LevelUp {
                character: "FixtureCharacter".into(),
                level: 10,
            },
            0,
        );
        model.session.apply_log(&area(10), 0);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-xp-badge").is_none());
    model.update(cx, |model, cx| {
        model.session.apply_log(&area(25), 0);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-xp-badge").is_some());
    assert!(
        (-99..100).any(|diff: i32| {
            let text: &'static str = format!("guide-xp-text:{diff:+}레벨").leak();
            cx.debug_bounds(text).is_some()
        }),
        "레벨 차이에 단위가 없습니다"
    );

    model.update(cx, |model, cx| {
        model.session.reload_guide(self::guide("가")).unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-xp-badge").is_some());
}

#[test]
fn guide_width_follows_its_widest_line_up_to_a_cap() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let short = guide("가");
    let bank = SlotBank::new(Default::default(), 1, &pack, &short).unwrap();
    let session = Session::new(pack, short, bank, &Settings::default()).unwrap();
    let (mut app, model) = clickable_app(session);
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let sink = sizes.clone();
    let (_, ref mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if let GuidePanelEvent::ContentSize(size) = *event {
                sink.borrow_mut().push(size.width);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.simulate_resize(size(px(50.), px(50.)));
    cx.run_until_parked_with_frame();
    let width = |cx: &mut gpui::VisualTestContext, text: &str| {
        model.update(cx, |m, cx| {
            m.session.reload_guide(guide(text)).unwrap();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        *sizes.borrow().last().unwrap()
    };
    let short = width(cx, "가");
    let medium = width(cx, "가나다라마바사아자차카타파하 가나다라마바사");
    let long = width(cx, &"아주 긴 가이드 문장을 계속 이어 씁니다. ".repeat(20));
    assert!(
        short > 20 && short < medium,
        "short={short}, medium={medium}"
    );
    assert!(medium < long, "medium={medium}, long={long}");
    assert!(long <= 642, "long={long}");
}

#[test]
fn xp_badge_turns_purple_while_the_next_area_is_higher() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap();
    pack.names
        .areas
        .get_mut(&exile_core::ids::AreaId::from("1_1_town"))
        .unwrap()
        .level = Some(13);
    let pack = Arc::new(pack);
    let source = "[meta]
format_version=3
act=1
datapack_min=\"3.29\"
[[section]]
id=\"test\"
[[section.page]]
area=\"1_1_1\"
[[section.page.step]]
id=\"s1\"
text=\"{area} 지역을 지나 다음 웨이포인트까지 이동합니다\"
refs={area=\"area:1_1_town\"}
";
    let guide = Guide::new(vec![parse_file(Path::new("act-1.toml"), source).unwrap()]);
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();

    let (mut app, model) = clickable_app(session);
    let (_, ref mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    let area = |level| LogEvent::AreaGenerated {
        area: "SyntheticCombatArea".into(),
        level,
        seed: None,
    };
    model.update(cx, |model, cx| {
        model.session.apply_log(
            &LogEvent::LevelUp {
                character: "FixtureCharacter".into(),
                level: 1,
            },
            0,
        );
        model.session.apply_log(&area(10), 0);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-xp-badge-next-higher").is_some());
    assert!(cx.debug_bounds("guide-xp-badge").is_none());

    model.update(cx, |model, cx| {
        model.session.apply_log(&area(13), 0);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-xp-badge").is_some());
    assert!(cx.debug_bounds("guide-xp-badge-next-higher").is_none());
}

#[test]
fn wrapping_and_font_changes_remeasure_unclipped_content_at_150_percent() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let short = guide("짧은 문장");
    let bank = SlotBank::new(Default::default(), 1, &pack, &short).unwrap();
    let session = Session::new(pack, short, bank, &Settings::default()).unwrap();
    let (mut app, model) = clickable_app(session);
    let heights = Rc::new(RefCell::new(Vec::new()));
    let sink = heights.clone();
    let (_, ref mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if let GuidePanelEvent::ContentSize(PhysicalSize { height, .. }) = *event {
                sink.borrow_mut().push(height);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.simulate_scale_factor_change(1.5);
    cx.simulate_resize(size(px(320.), px(20.)));
    cx.run_until_parked_with_frame();
    let short = *heights.borrow().last().unwrap();
    assert!(short >= 40, "single-row physical height: {short}");
    assert!(cx.debug_bounds("guide-line-0").is_some());
    assert!(cx.debug_bounds("guide-line-1").is_none());

    let mut with_sub = guide("짧은 문장");
    with_sub.files[0].sections[0].pages[0].steps[0].sub = vec!["같은 길이".into()];
    let mut with_body = guide("짧은 문장");
    let mut second = with_body.files[0].sections[0].pages[0].steps[0].clone();
    second.id.0 = "s2".into();
    second.text = "같은 길이".into();
    with_body.files[0].sections[0].pages[0].steps.push(second);
    let mut measure = |guide, next_visible| {
        model.update(cx, |m, cx| {
            m.session.reload_guide(guide).unwrap();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("guide-line-1").is_some(), next_visible);
        *heights.borrow().last().unwrap()
    };
    let sub_height = measure(with_sub, false);
    let body_height = measure(with_body, true);
    assert!(
        short < sub_height && sub_height < body_height,
        "본문 둘: {body_height}, 본문과 작은 힌트: {sub_height}"
    );
    model.update(cx, |m, cx| {
        m.session
            .reload_guide(guide(&"긴 가이드 문장을 다음 줄로 넘깁니다. ".repeat(16)))
            .unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let wrapped = *heights.borrow().last().unwrap();
    assert!(
        wrapped > short && wrapped > 30,
        "short={short}, wrapped={wrapped}"
    );
    cx.update(|window, _| {
        let quads = window.painted_quads();
        let bottom_edge = quads
            .iter()
            .find(|q| {
                q.border_widths.bottom.as_f32() == 1.0
                    && q.corner_radii.bottom_right.as_f32() > 0.0
                    && q.content_mask.bounds.bottom() >= q.bounds.bottom()
            })
            .expect("the rounded bottom border must be painted, not clipped away");
        assert_eq!(bottom_edge.bounds.bottom().as_f32(), 30.0);
    });
    cx.update(|_, cx| cx.global_mut::<Theme>().font_size = 28);
    cx.run_until_parked_with_frame();
    let large = *heights.borrow().last().unwrap();
    assert!(large > wrapped, "wrapped={wrapped}, large={large}");
    let count = heights.borrow().len();
    model.update(cx, |_, cx| cx.notify());
    cx.run_until_parked_with_frame();
    assert_eq!(
        heights.borrow().len(),
        count,
        "unchanged height must not re-place"
    );
}

#[test]
fn guide_shows_only_the_current_page_without_header_or_page_counter() {
    use exile_core::input::{Action, ActionKey, ActionPhase};

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let mut guide = guide("첫 번째 목표");
    let mut second = guide.files[0].sections[0].pages[0].clone();
    second.steps[0].id.0 = "s2".into();
    second.steps[0].text = "두 번째 목표".into();
    guide.files[0].sections[0].pages.push(second);
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let (mut app, model) = clickable_app(session);
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_resize(size(px(440.), px(250.)));
    cx.run_until_parked_with_frame();
    let line = cx.debug_bounds("guide-line-0").unwrap();
    assert!(line.origin.y < px(16.), "{line:?}");
    assert!(cx.debug_bounds("guide-line-1").is_none());
    model.update(&mut cx, |model, cx| {
        model.session.apply_action(
            Action {
                key: ActionKey::GuideNext,
                phase: ActionPhase::Short,
            },
            100,
        );
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-line-0").is_some());
    assert!(cx.debug_bounds("guide-line-1").is_none());
}

#[test]
fn guide_selection_rows_inherit_the_configured_panel_font_size() {
    use exile_app::ui::guide_select::GuideSelect;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let guide = guide("짧은 문장");
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model, cx));
    cx.simulate_scale_factor_change(1.0);
    cx.run_until_parked_with_frame();
    let first = cx.debug_bounds("guide-slot-1").unwrap().size.height;
    cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 28;
        window.refresh();
    });
    cx.run_until_parked_with_frame();
    let large = cx.debug_bounds("guide-slot-1").unwrap().size.height;
    assert!(
        large > first + px(12.),
        "row height: {first:?} -> {large:?}"
    );
}

fn pob_session(elapsed: Option<u64>) -> Session {
    use exile_core::state::{Loaded, PobRaw, SlotState};

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap();
    pack.dir = dir.parent().unwrap().to_owned();
    pack.tree_index = Some(
        serde_json::from_str(r#"{"3_29":{"tag":"3.29.1","file":"data-3.29.1.json"}}"#).unwrap(),
    );
    let pack = Arc::new(pack);
    let guide = guide("가");
    // 34점은 30레벨에 다 찍는다.
    let trees: String = [34, 50]
        .map(|count| {
            let nodes: Vec<_> = (1..=count).map(|id: u32| id.to_string()).collect();
            let nodes = nodes.join(",");
            format!(r#"<Spec treeVersion="3_29" nodes="{nodes}" classId="2" ascendClassId="0"/>"#)
        })
        .concat();
    let mut state = SlotState {
        pob: Some(PobRaw {
            raw: format!(
                r#"<PathOfBuilding><Build className="Ranger"/><Skills><SkillSet id="1"/></Skills><Tree>{trees}</Tree></PathOfBuilding>"#
            ),
            imported_at: "synthetic".into(),
        }),
        ..Default::default()
    };
    let mut settings = Settings::default();
    if let Some(seconds) = elapsed {
        settings.guide.campaign_timer = true;
        state.campaign_timer.start(|| "synthetic".into());
        state.campaign_timer.elapse(Duration::from_secs(seconds));
    }
    let loaded = Loaded {
        value: state,
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    Session::new(pack, guide, bank, &settings).unwrap()
}

#[test]
fn footer_shows_the_next_pob_milestone_level() {
    let (mut app, model) = clickable_app(pob_session(None));
    let (_, ref mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-next-pob").is_none());

    let level_up = |level| LogEvent::LevelUp {
        character: "FixtureCharacter".into(),
        level,
    };
    model.update(cx, |model, cx| {
        model.session.apply_log(&level_up(10), 0);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-next-pob").is_some());
    model.update(cx, |model, cx| {
        model.session.apply_log(&level_up(30), 0);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-next-pob").is_none());
}

#[test]
fn layout_shift_guide_xp_changes_keep_pob_and_panel_in_place() {
    let (mut app, model) = clickable_app(pob_session(None));
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = sizes.clone();
    let (_, ref mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if let GuidePanelEvent::ContentSize(size) = event {
                seen.borrow_mut().push(*size);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    model.update(cx, |model, cx| {
        model.session.apply_log(
            &LogEvent::LevelUp {
                character: "FixtureCharacter".into(),
                level: 10,
            },
            0,
        );
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let pob = cx.debug_bounds("guide-next-pob").unwrap();
    assert!(!sizes.take().is_empty());
    for level in [10, 15, 25, 57, 10] {
        model.update(cx, |model, cx| {
            model.session.apply_log(
                &LogEvent::AreaGenerated {
                    area: "SyntheticCombatArea".into(),
                    level,
                    seed: None,
                },
                0,
            );
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("guide-xp-badge").is_some(), level != 10);
        if level == 57 {
            let label = cx.debug_bounds("guide-xp-text:+44레벨").unwrap();
            let amount = cx
                .debug_bounds("guide-xp-amount")
                .expect("숫자 폭을 단위와 분리");
            let unit = cx.debug_bounds("guide-xp-unit").unwrap();
            assert_eq!(amount.left(), label.left());
            assert_eq!(amount.right(), unit.left());
            let scale = cx.update(|window, _| window.scale_factor());
            let trailing = f32::from(label.right() - unit.right()) * scale;
            assert!((0.0..=1.0).contains(&trailing), "{trailing} device px");
            assert!(label.right() <= pob.left());
        }
        assert_eq!(cx.debug_bounds("guide-next-pob").unwrap(), pob, "{level}");
        assert!(sizes.borrow().is_empty(), "{level}: {:?}", sizes.borrow());
    }
}

#[test]
fn layout_shift_guide_act_ten_keeps_xp_and_pob_in_place_without_timer() {
    let mut session = pob_session(None);
    session.apply_log(
        &LogEvent::LevelUp {
            character: "FixtureCharacter".into(),
            level: 10,
        },
        0,
    );
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "SyntheticCombatArea".into(),
            level: 25,
            seed: None,
        },
        0,
    );
    let (mut app, model) = clickable_app(session);
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    let mut positions_at = |act| {
        model.update(&mut cx, |model, cx| {
            let mut page = guide("가");
            page.files[0].meta.act = act;
            model.session.reload_guide(page).unwrap();
            assert_eq!(model.session.displayed().act, act);
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("guide-campaign-timer").is_none());
        [
            cx.debug_bounds("guide-xp-badge").unwrap(),
            cx.debug_bounds("guide-next-pob").unwrap(),
        ]
    };
    assert_eq!(positions_at(9), positions_at(10));
}

#[test]
fn layout_shift_guide_timer_rollovers_keep_pob_in_place() {
    let session_at = |seconds| {
        let mut session = pob_session(Some(seconds));
        session.apply_log(
            &LogEvent::LevelUp {
                character: "FixtureCharacter".into(),
                level: 10,
            },
            0,
        );
        session
    };
    let (mut app, model) = clickable_app(session_at(599));
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.run_until_parked_with_frame();
    let pob = cx.debug_bounds("guide-next-pob").unwrap();
    assert!(cx.debug_bounds("guide-campaign-timer").is_some());
    for seconds in [600, 3599, 3600] {
        model.update(&mut cx, |model, cx| {
            model.session = session_at(seconds);
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("guide-next-pob").unwrap(), pob, "{seconds}");
    }
}

fn clickable_session(campaign_timer: bool) -> Session {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let guide = guide("가");
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.campaign_timer = campaign_timer;
    Session::new(pack, guide, bank, &settings).unwrap()
}

fn clickable_app(session: Session) -> (TestAppContext, gpui::Entity<SessionModel>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default()));
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    (app, model)
}

fn assert_inside(area: PhysicalRect, drawn: gpui::Bounds<gpui::Pixels>, scale: f32) {
    assert_eq!(area.x, (f32::from(drawn.left()) * scale).ceil() as i32);
    assert_eq!(area.y, (f32::from(drawn.top()) * scale).ceil() as i32);
    assert!(area.x as f32 + area.width as f32 <= f32::from(drawn.right()) * scale);
    assert!(area.y as f32 + area.height as f32 <= f32::from(drawn.bottom()) * scale);
    assert!(area.width > 0 && area.height > 0);
}

#[test]
fn drag_handle_reports_where_it_was_drawn() {
    let (mut app, model) = clickable_app(clickable_session(false));
    let presses = Rc::new(RefCell::new(Vec::new()));
    let seen = presses.clone();
    let (panel, mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if let GuidePanelEvent::Handle(exile_app::ui::drag_handle::HandleEvent::DragStart(
                press,
            )) = event
            {
                seen.borrow_mut().push(*press);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.run_until_parked_with_frame();
    let drawn = cx.debug_bounds("guide-drag-handle").unwrap();
    cx.simulate_click(drawn.center(), gpui::Modifiers::default());
    assert_eq!(presses.borrow().len(), 1);
    let areas = panel.read_with(&cx, |panel, _| panel.hit_areas());
    let scale = cx.update(|window, _| window.scale_factor());
    assert_inside(areas.grip.get().unwrap(), drawn, scale);
    assert!(cx.debug_bounds("guide-timer-button").is_none());
    assert_eq!(areas.timer.get(), None);
}

#[test]
fn clicking_the_timer_button_asks_to_toggle_it() {
    let mut session = clickable_session(true);
    session.add_slot().unwrap();
    let view = session.view_generation();
    let (mut app, model) = clickable_app(session);
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (panel, ref mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if !matches!(event, GuidePanelEvent::ContentSize(_)) {
                seen.borrow_mut().push(*event);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.run_until_parked_with_frame();
    let drawn = cx.debug_bounds("guide-timer-button").unwrap();
    let text = cx.debug_bounds("guide-campaign-timer").unwrap();
    let areas = panel.read_with(cx, |panel, _| panel.hit_areas());
    let scale = cx.update(|window, _| window.scale_factor());
    assert_inside(areas.timer.get().unwrap(), drawn, scale);
    assert!(drawn.right() <= text.left());
    cx.simulate_click(text.center(), Default::default());
    assert!(events.borrow().is_empty());
    // 다시 그리기 전까지는 2번 슬롯의 버튼이 보인다.
    model.update(cx, |model, _| model.session.select_slot(1).unwrap());
    cx.simulate_click(drawn.center(), Default::default());
    assert_eq!(*events.borrow(), [GuidePanelEvent::ToggleTimer { view }]);
    events.borrow_mut().clear();

    model.update(cx, |model, cx| {
        model.session = clickable_session(false);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert_eq!(areas.timer.get(), None);
}

#[test]
fn align_guide_footer_follows_steps_without_a_divider() {
    let (mut app, model) = clickable_app(clickable_session(false));
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(440.), px(232.)));
    cx.run_until_parked_with_frame();

    let border = exile_app::ui::theme::BORDER_WIDTH;
    let line = gpui::Background::from(exile_app::ui::theme::Palette::of(Default::default()).line);
    let dividers: Vec<_> = cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background == line
                    && (quad.bounds.size.height.as_f32() - border).abs() < 0.01
                    && quad.bounds.size.width.as_f32() > 20.
            })
            .map(|quad| (quad.bounds.origin.x.as_f32(), quad.bounds.right().as_f32()))
            .collect()
    });
    assert!(dividers.is_empty(), "{dividers:?}");
}

#[test]
fn align_guide_timeline_padding_and_footer_controls() {
    let (mut app, model) = clickable_app(clickable_session(true));
    model.update(&mut app, |model, _| {
        model.session.reload_guide(two_line_guide(false)).unwrap();
    });
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(440.), px(232.)));
    cx.run_until_parked_with_frame();
    let first = cx.debug_bounds("guide-line-0").unwrap();
    let second = cx.debug_bounds("guide-line-1").unwrap();
    let dot = cx.debug_bounds("guide-dot-0").unwrap();
    let handle = cx.debug_bounds("guide-drag-handle").unwrap();
    let button = cx.debug_bounds("guide-timer-button").unwrap();
    let timer = cx.debug_bounds("guide-campaign-timer").unwrap();
    assert_eq!(first.left(), px(15.));
    assert_eq!(first.top(), px(13.));
    assert_eq!(dot.left() - first.left(), px(4.));
    assert_eq!(second.top() - first.bottom(), px(8.));
    assert_eq!(button.top() - second.bottom(), px(8.));
    assert_eq!(button.size, size(px(20.), px(20.)));
    assert_eq!(button.center().x - handle.center().x, px(28.));
    assert_eq!(timer.left() - button.right(), px(8.));
}

fn two_line_guide(optional: bool) -> Guide {
    let mut lines = guide("첫 줄");
    let mut second = lines.files[0].sections[0].pages[0].steps[0].clone();
    second.id.0 = "s2".into();
    second.text = "둘째 줄".into();
    second.when.optionals = optional.then_some(true);
    lines.files[0].sections[0].pages[0].steps.push(second);
    lines
}

#[test]
fn guide_connector_leaves_the_same_clearance_at_both_dots() {
    let (mut app, model) = clickable_app(clickable_session(false));
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    for sub in [vec![], vec!["첫 번째 설명".into(), "두 번째 설명".into()]] {
        let mut guide = two_line_guide(false);
        guide.files[0].sections[0].pages[0].steps[0].sub = sub;
        model.update(&mut cx, |model, cx| {
            model.session.reload_guide(guide).unwrap();
            cx.notify();
        });
        for scale in [1., 1.25, 1.5] {
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(size(px(440. / scale), px(232. / scale)));
            cx.run_until_parked_with_frame();
            let first = cx.debug_bounds("guide-dot-0").unwrap();
            let next = cx.debug_bounds("guide-dot-1").unwrap();
            let link = cx.debug_bounds("guide-link-0").unwrap();
            let inset = px(2. / scale);
            let tolerance = px(0.01);
            assert!(
                (link.top() - first.bottom() - inset).abs() < tolerance,
                "{scale} {first:?} {link:?}"
            );
            assert!(
                (next.top() - link.bottom() - inset).abs() < tolerance,
                "{scale} {link:?} {next:?}"
            );
        }
    }
}

#[test]
fn guide_connector_keeps_both_sides_of_a_plus_clear() {
    let (mut app, model) = clickable_app(clickable_session(false));
    let mut guide = two_line_guide(true);
    let steps = &mut guide.files[0].sections[0].pages[0].steps;
    let mut last = steps[0].clone();
    last.id.0 = "s3".into();
    steps.push(last);
    model.update(&mut app, |model, _| {
        model
            .session
            .set_conditions(Conditions {
                optionals: true,
                ..Default::default()
            })
            .unwrap();
        model.session.reload_guide(guide).unwrap();
    });
    let (_, mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    let plus = cx.debug_bounds("guide-plus-1").unwrap();
    let above = cx.debug_bounds("guide-link-0").unwrap();
    let below = cx.debug_bounds("guide-link-1").unwrap();
    // 13px 아이콘 자체에 획 위아래 약 2px씩 여백이 있다.
    assert_eq!(above.bottom(), plus.top());
    assert_eq!(below.top(), plus.bottom());
}

#[test]
fn guide_timeline_connects_steps_and_keeps_a_single_optional_plus() {
    let (mut app, model) = clickable_app(clickable_session(false));
    let (_, ref mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-line-0").is_some());
    assert!(cx.debug_bounds("guide-marker-0").is_none());

    model.update(cx, |model, _| {
        let optionals = Conditions {
            optionals: true,
            ..Conditions::default()
        };
        model.session.set_conditions(optionals).unwrap();
    });
    for optional in [false, true] {
        model.update(cx, |model, cx| {
            model
                .session
                .reload_guide(two_line_guide(optional))
                .unwrap();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("guide-marker-0").is_some(), "{optional}");
        assert!(cx.debug_bounds("guide-marker-1").is_some(), "{optional}");
        let dot = cx.debug_bounds("guide-dot-0").unwrap();
        let link = cx.debug_bounds("guide-link-0").unwrap();
        assert_eq!(link.size.width, px(1.));
        assert!(link.top() >= dot.bottom());
        assert!(link.size.height > px(0.));
        assert!(cx.debug_bounds("guide-link-1").is_none());
        assert_eq!(cx.debug_bounds("guide-plus-1").is_some(), optional);
    }

    let mut only_optional = guide("선택");
    only_optional.files[0].sections[0].pages[0].steps[0]
        .when
        .optionals = Some(true);
    model.update(cx, |model, cx| {
        model.session.reload_guide(only_optional).unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-line-1").is_none());
    assert!(
        cx.debug_bounds("guide-plus-0").is_some(),
        "한 줄뿐이어도 선택 단계의 +는 남는다"
    );
}

#[test]
fn guide_hover_brightens_grip_without_resizing_or_moving_click_targets() {
    let (mut app, model) = clickable_app(clickable_session(true));
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = sizes.clone();
    let (panel, ref mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if let GuidePanelEvent::ContentSize(size) = event {
                seen.borrow_mut().push(*size);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    assert!(!sizes.take().is_empty());
    let areas = panel.read_with(cx, |panel, _| panel.hit_areas());
    let targets = areas.iter().collect::<Vec<_>>();
    assert_eq!(targets.len(), 2);
    let grip = cx.debug_bounds("guide-drag-handle").unwrap();
    let alpha = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.bounds.origin.x.as_f32() >= grip.left().as_f32()
                        && quad.bounds.right().as_f32() <= grip.right().as_f32()
                        && quad.bounds.origin.y.as_f32() >= grip.top().as_f32()
                        && quad.bounds.bottom().as_f32() <= grip.bottom().as_f32()
                })
                .filter_map(|quad| quad.background.as_solid().map(|fill| fill.a))
                .reduce(f32::max)
                .unwrap()
        })
    };
    let rest = alpha(cx);
    for over in [true, false] {
        areas.pointer_over.set(over);
        panel.update(cx, |_, cx| cx.notify());
        cx.run_until_parked_with_frame();
        assert_eq!(areas.iter().collect::<Vec<_>>(), targets);
        assert!(sizes.borrow().is_empty());
        assert_eq!(alpha(cx) > rest, over);
    }
}

/// 그 자리에 겹쳐 그려진 상자들의 바탕과 테두리 굵기. GPUI는 바탕과 테두리를 따로 그린다.
fn boxes_at(
    cx: &mut gpui::VisualTestContext,
    drawn: gpui::Bounds<gpui::Pixels>,
) -> Vec<(gpui::Background, f32)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                (quad.bounds.origin.x.as_f32() - drawn.left().as_f32() * scale).abs() < 1.
                    && (quad.bounds.origin.y.as_f32() - drawn.top().as_f32() * scale).abs() < 1.
                    && (quad.bounds.size.width.as_f32() - drawn.size.width.as_f32() * scale).abs()
                        < 1.
            })
            .map(|quad| (quad.background, quad.border_widths.top.as_f32()))
            .collect()
    })
}

#[test]
fn align_guide_timer_background_appears_only_under_the_pointer() {
    let (mut app, model) = clickable_app(clickable_session(true));
    let (_, ref mut cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    let drawn = cx.debug_bounds("guide-timer-button").unwrap();
    let play = cx.debug_bounds("guide-play").unwrap();
    assert_eq!(play.center(), drawn.center());
    let rest = boxes_at(cx, drawn);
    let painted = |boxes: &[(gpui::Background, f32)]| {
        boxes
            .iter()
            .any(|(background, _)| background.as_solid().is_some_and(|fill| fill.a > 0.))
    };
    assert!(!painted(&rest));
    cx.simulate_mouse_move(drawn.center(), None, Default::default());
    cx.run_until_parked_with_frame();
    assert!(painted(&boxes_at(cx, drawn)));
}

#[test]
fn a_left_click_on_a_completed_timer_does_nothing() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let guide = guide("가");
    let timer = serde_json::from_value(serde_json::json!({
        "started_at": "synthetic",
        "splits": [],
        "act_index": 9,
        "current": { "secs": 5, "nanos": 0 },
        "completed": true,
    }))
    .unwrap();
    let loaded = exile_core::state::Loaded {
        value: exile_core::state::SlotState {
            campaign_timer: timer,
            ..Default::default()
        },
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.campaign_timer = true;
    let session = Session::new(pack, guide, bank, &settings).unwrap();

    let (mut app, model) = clickable_app(session);
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (_, ref mut cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if !matches!(event, GuidePanelEvent::ContentSize(_)) {
                seen.borrow_mut().push(*event);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx).with_game_in_front(|_| true)
    });
    cx.run_until_parked_with_frame();
    let at = cx.debug_bounds("guide-timer-button").unwrap().center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
    assert!(events.borrow().is_empty());

    let press = press(cx);
    wait(cx, 500);
    release(cx, press);
    let view = model.read_with(cx, |model, _| model.session.view_generation());
    assert_eq!(*events.borrow(), [GuidePanelEvent::ResetTimer { view }]);
}

type Events = Rc<RefCell<Vec<GuidePanelEvent>>>;

fn held_panel(
    session: Session,
    game_in_front: bool,
) -> (
    gpui::VisualTestContext,
    gpui::Entity<SessionModel>,
    gpui::Entity<GuidePanel>,
    Events,
) {
    let (mut app, model) = clickable_app(session);
    let events = Events::default();
    let seen = events.clone();
    let (panel, cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if !matches!(event, GuidePanelEvent::ContentSize(_)) {
                seen.borrow_mut().push(*event);
            }
        })
        .detach();
        let panel = GuidePanel::new(model.clone(), cx);
        if game_in_front {
            panel.with_game_in_front(|_| true)
        } else {
            panel
        }
    });
    cx.run_until_parked_with_frame();
    (cx, model, panel, events)
}

fn wait(cx: &mut gpui::VisualTestContext, millis: u64) {
    cx.advance_clock(Duration::from_millis(millis));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
}

fn press(cx: &mut gpui::VisualTestContext) -> gpui::Point<gpui::Pixels> {
    let at = cx.debug_bounds("guide-timer-button").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
    cx.run_until_parked();
    at
}

fn release(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Right, Default::default());
    cx.run_until_parked_with_frame();
}

#[test]
fn the_timer_resets_only_after_a_half_second_right_hold() {
    let (ref mut cx, model, _panel, events) = held_panel(clickable_session(true), true);
    for _ in 0..2 {
        let at = press(cx);
        release(cx, at);
    }
    assert!(
        events.borrow().is_empty(),
        "우클릭 두 번은 초기화가 아닙니다"
    );

    let at = press(cx);
    wait(cx, 100);
    let early = cx
        .debug_bounds("guide-timer-fill")
        .expect("누르는 동안 채움");
    wait(cx, 399);
    let late = cx.debug_bounds("guide-timer-fill").unwrap();
    assert!(early.size.width < late.size.width);
    release(cx, at);
    assert!(events.borrow().is_empty());
    assert!(cx.debug_bounds("guide-timer-fill").is_none());

    let at = press(cx);
    wait(cx, 500);
    release(cx, at);
    let view = model.read_with(cx, |model, _| model.session.view_generation());
    assert_eq!(*events.borrow(), [GuidePanelEvent::ResetTimer { view }]);
    assert!(cx.debug_bounds("guide-timer-fill").is_none());
}

#[test]
fn a_timer_hold_that_leaves_the_button_is_cancelled() {
    let (ref mut cx, model, panel, events) = held_panel(clickable_session(true), true);
    let at = press(cx);
    let outside = at + gpui::point(px(100.), px(0.));
    cx.simulate_mouse_move(outside, Some(MouseButton::Right), Default::default());
    cx.simulate_mouse_move(at, Some(MouseButton::Right), Default::default());
    wait(cx, 500);
    release(cx, at);
    assert!(events.borrow().is_empty(), "버튼 밖으로 나간 누르기");

    // 커서가 버튼을 벗어나면 창이 클릭 통과로 바뀌어 GPUI는 움직임을 받지 못할 수 있다.
    let areas = panel.read_with(cx, |panel, _| panel.hit_areas());
    let at = press(cx);
    areas.timer_exits.set(areas.timer_exits.get() + 1);
    wait(cx, 500);
    assert!(cx.debug_bounds("guide-timer-fill").is_none());
    release(cx, at);
    assert!(events.borrow().is_empty(), "조정자가 본 벗어남");

    let select = |cx: &mut gpui::VisualTestContext, slot| {
        model.update(cx, |model, cx| {
            model.session.select_slot(slot).unwrap();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
    };
    let first = model.read_with(cx, |model, _| model.session.active_slot());
    let second = model.update(cx, |model, _| model.session.add_slot().unwrap());
    select(cx, first);
    let at = press(cx);
    select(cx, second);
    select(cx, first);
    wait(cx, 500);
    release(cx, at);
    assert!(events.borrow().is_empty(), "누르는 동안 바뀐 슬롯");
}

#[test]
fn a_timer_hold_is_refused_unless_the_game_is_in_front() {
    let (ref mut cx, _model, _panel, events) = held_panel(clickable_session(true), false);
    let at = press(cx);
    wait(cx, 500);
    assert!(cx.debug_bounds("guide-timer-fill").is_none());
    release(cx, at);
    assert!(events.borrow().is_empty());
}

#[test]
fn the_timer_button_tooltip_shows_the_reset_gesture() {
    let (mut cx, _, _, _) = held_panel(clickable_session(true), true);
    let at = cx.debug_bounds("guide-timer-button").unwrap().center();
    cx.simulate_mouse_move(at, None, Default::default());
    cx.run_until_parked_with_frame();
    wait(&mut cx, 1000);
    assert!(cx.debug_bounds("guide-timer-hint").is_some());
}

/// 창이 클릭 통과로 바뀌면 GPUI는 커서가 떠난 것을 보지 못한다.
#[test]
fn the_timer_tooltip_goes_away_when_only_the_coordinator_saw_the_cursor_leave() {
    let (ref mut cx, _model, panel, _) = held_panel(clickable_session(true), true);
    let at = cx.debug_bounds("guide-timer-button").unwrap().center();
    cx.simulate_mouse_move(at, None, Default::default());
    cx.run_until_parked_with_frame();
    wait(cx, 1000);
    assert!(cx.debug_bounds("guide-timer-hint").is_some());
    panel.update(cx, |panel, cx| {
        let areas = panel.hit_areas();
        areas.timer_exits.set(areas.timer_exits.get() + 1);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    wait(cx, 1000);
    assert!(cx.debug_bounds("guide-timer-hint").is_none());
}
