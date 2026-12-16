use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

use exile_app::{
    overlay::guide_rect,
    session::Session,
    slots::SlotBank,
    ui::{
        DebugState, GuidePanel, SessionModel,
        guide_panel::{GuidePanelEvent, RESET_CONFIRM},
        icon_set::IconSet,
        theme::Theme,
    },
};
use exile_core::{
    datapack::DataPack,
    geometry::{PhysicalRect, PhysicalSize},
    guide::{Guide, parse_file},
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
    // 위쪽 공간보다 긴 내용은 자르지 않고 창 맨 위에 붙여 아래로 늘린다.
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
    // 짧은 페이지를 게임 창 맨 위로 끌어다 놓은 위치.
    let short = guide_rect(client, None, content(440, 120), 14);
    let saved = PhysicalRect {
        y: client.y,
        ..short
    };
    let long = guide_rect(client, Some(saved), content(440, 400), 14);
    assert_eq!(long.height, 400);
    assert_eq!(long.y, client.y);
    assert_eq!(long.x, saved.x);
    // 게임 창보다 긴 내용만 게임 창 높이로 자른다.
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

    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_, cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.run_until_parked();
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
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-xp-badge").is_none());
    model.update(cx, |model, cx| {
        model.session.apply_log(&area(25), 0);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-xp-badge").is_some());

    model.update(cx, |model, cx| {
        model.session.reload_guide(self::guide("가")).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-xp-badge").is_some());
}

#[test]
fn guide_width_follows_its_widest_line_up_to_a_cap() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let short = guide("가");
    let bank = SlotBank::new(Default::default(), 1, &pack, &short).unwrap();
    let session = Session::new(pack, short, bank, &Settings::default()).unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let sink = sizes.clone();
    let (_, cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if let GuidePanelEvent::ContentSize(size) = *event {
                sink.borrow_mut().push(size.width);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.simulate_resize(size(px(50.), px(50.)));
    cx.run_until_parked();
    let width = |cx: &mut gpui::VisualTestContext, text: &str| {
        model.update(cx, |m, cx| {
            m.session.reload_guide(guide(text)).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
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

    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_, cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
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
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-xp-badge-next-higher").is_some());
    assert!(cx.debug_bounds("guide-xp-badge").is_none());

    model.update(cx, |model, cx| {
        model.session.apply_log(&area(13), 0);
        cx.notify();
    });
    cx.run_until_parked();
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
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let heights = Rc::new(RefCell::new(Vec::new()));
    let sink = heights.clone();
    let (_, cx) = app.add_window_view(|_, cx| {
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
    cx.run_until_parked();
    let short = *heights.borrow().last().unwrap();
    assert!(short >= 40, "single-row physical height: {short}");
    assert!(cx.debug_bounds("guide-line-current").is_some());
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
        cx.run_until_parked();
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
    cx.run_until_parked();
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
    cx.run_until_parked();
    let large = *heights.borrow().last().unwrap();
    assert!(large > wrapped, "wrapped={wrapped}, large={large}");
    let count = heights.borrow().len();
    model.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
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
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_, cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.simulate_resize(size(px(440.), px(250.)));
    cx.run_until_parked();
    let line = cx.debug_bounds("guide-line-current").unwrap();
    assert!(line.origin.y < px(16.), "{line:?}");
    assert!(cx.debug_bounds("guide-line-1").is_none());
    model.update(cx, |model, cx| {
        model.session.apply_action(
            Action {
                key: ActionKey::GuideNext,
                phase: ActionPhase::Short,
            },
            100,
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-line-current").is_some());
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
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        })
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_, cx) = app.add_window_view(|_, cx| GuideSelect::new(model, cx));
    cx.simulate_scale_factor_change(1.0);
    cx.run_until_parked();
    let first = cx.debug_bounds("guide-slot-1").unwrap().size.height;
    cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 28;
        window.refresh();
    });
    cx.run_until_parked();
    let large = cx.debug_bounds("guide-slot-1").unwrap().size.height;
    assert!(
        large > first + px(12.),
        "row height: {first:?} -> {large:?}"
    );
}

#[test]
fn footer_shows_the_next_pob_milestone_level() {
    use exile_core::state::{Loaded, PobRaw, SlotState};

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir, exile_core::game::Game::Poe1).unwrap());
    let guide = guide("가");
    let state = SlotState {
        pob: Some(PobRaw {
            raw: r#"<PathOfBuilding><Build className="Ranger"/><Skills><SkillSet id="1" title="Lvl 1"/></Skills><Tree><Spec title="Level 30" classId="2" ascendClassId="0"/></Tree></PathOfBuilding>"#.into(),
            imported_at: "synthetic".into(),
        }),
        ..Default::default()
    };
    let loaded = Loaded {
        value: state,
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();

    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_, cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-next-pob").is_none());

    let level_up = |level| LogEvent::LevelUp {
        character: "FixtureCharacter".into(),
        level,
    };
    model.update(cx, |model, cx| {
        model.session.apply_log(&level_up(10), 0);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-next-pob").is_some());
    model.update(cx, |model, cx| {
        model.session.apply_log(&level_up(30), 0);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-next-pob").is_none());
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
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        });
        cx.set_global(IconSet::load(&dir));
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    (app, model)
}

/// 클릭을 받는 영역은 그려진 영역을 넘지 않는다.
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
    let (panel, cx) = app.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    cx.run_until_parked();
    let drawn = cx.debug_bounds("guide-drag-handle").unwrap();
    let areas = panel.read_with(cx, |panel, _| panel.hit_areas());
    let scale = cx.update(|window, _| window.scale_factor());
    assert_inside(areas.grip.get().unwrap(), drawn, scale);
    // 타이머가 꺼져 있으면 버튼이 없다.
    assert!(cx.debug_bounds("guide-timer-button:false").is_none());
    assert_eq!(areas.timer.get(), None);
}

#[test]
fn clicking_the_timer_button_asks_to_toggle_it() {
    let (mut app, model) = clickable_app(clickable_session(true));
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (panel, cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &GuidePanelEvent, _| {
            if !matches!(event, GuidePanelEvent::ContentSize(_)) {
                seen.borrow_mut().push(*event);
            }
        })
        .detach();
        GuidePanel::new(model.clone(), cx)
    });
    cx.run_until_parked();
    let drawn = cx.debug_bounds("guide-timer-button:false").unwrap();
    let text = cx.debug_bounds("guide-campaign-timer").unwrap();
    let areas = panel.read_with(cx, |panel, _| panel.hit_areas());
    let scale = cx.update(|window, _| window.scale_factor());
    assert_inside(areas.timer.get().unwrap(), drawn, scale);
    // 버튼은 타이머 글자 왼쪽에 따로 있고 글자를 덮지 않는다.
    assert!(drawn.right() <= text.left());
    cx.simulate_click(text.center(), Default::default());
    assert!(events.borrow().is_empty());
    cx.simulate_click(drawn.center(), Default::default());
    assert_eq!(*events.borrow(), [GuidePanelEvent::ToggleTimer]);
    events.borrow_mut().clear();

    // 우클릭 한 번은 버튼만 붉게 바꾸고, 시간이 지나면 돌아온다.
    let right_click = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_mouse_down(drawn.center(), MouseButton::Right, Default::default());
        cx.simulate_mouse_up(drawn.center(), MouseButton::Right, Default::default());
        cx.run_until_parked();
    };
    right_click(cx);
    assert!(events.borrow().is_empty());
    assert!(cx.debug_bounds("guide-timer-button:true").is_some());
    cx.executor().advance_clock(RESET_CONFIRM);
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-timer-button:true").is_none());
    right_click(cx);
    assert!(events.borrow().is_empty());

    // 붉은 동안 평소처럼 왼쪽 클릭하면 확인을 거두고 시작·정지만 한다.
    cx.simulate_click(drawn.center(), Default::default());
    cx.run_until_parked();
    assert_eq!(*events.borrow(), [GuidePanelEvent::ToggleTimer]);
    assert!(cx.debug_bounds("guide-timer-button:true").is_none());
    events.borrow_mut().clear();

    // 붉은 동안 같은 우클릭을 한 번 더 하면 초기화한다.
    right_click(cx);
    right_click(cx);
    assert_eq!(*events.borrow(), [GuidePanelEvent::ResetTimer]);
    assert!(cx.debug_bounds("guide-timer-button:true").is_none());
    events.borrow_mut().clear();

    // 다른 슬롯으로 바꾸면 앞 슬롯의 확인은 쓰지 않는다.
    let first = model.read_with(cx, |model, _| model.session.active_slot());
    right_click(cx);
    model.update(cx, |model, cx| {
        let slot = model.session.add_slot().unwrap();
        model.session.select_slot(slot).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("guide-timer-button:true").is_none());
    right_click(cx);
    assert!(events.borrow().is_empty());
    assert!(cx.debug_bounds("guide-timer-button:true").is_some());

    // 앞 슬롯으로 돌아와도 그 슬롯의 이전 확인은 되살아나지 않는다.
    let back = |cx: &mut gpui::VisualTestContext, slot| {
        model.update(cx, |model, cx| {
            model.session.select_slot(slot).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
    };
    let second = model.read_with(cx, |model, _| model.session.active_slot());
    back(cx, first);
    back(cx, second);
    assert!(cx.debug_bounds("guide-timer-button:true").is_none());
    right_click(cx);
    assert!(events.borrow().is_empty());

    // 설정에서 타이머를 끄면 클릭 영역도 사라진다.
    model.update(cx, |model, cx| {
        model.session = clickable_session(false);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(areas.timer.get(), None);
}
