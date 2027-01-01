use std::{cell::RefCell, rc::Rc};

use exile_app::presets::PresetChip;
use exile_app::ui::{
    map_info::{MapInfoEvent, MapInfoView, MapRollThresholds, map_summary},
    theme::{self, Theme},
};
use exile_core::map_info::{MapReport, MatchedMod, ModCategory, ModDanger};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

fn report() -> MapReport {
    MapReport {
        title: "견본 지도".into(),
        item_rarity: Some(exile_core::item_text::Rarity::Rare),
        tier: Some(16),
        quantity: Some(72),
        rarity: Some(-5),
        pack_size: Some(24),
        waystone: None,
        atlas_loot: Some(15),
        unidentified: false,
        corrupted: true,
        explicit_lines: 0,
        mods: Vec::new(),
        unknown_mods: Vec::new(),
    }
}

fn open(
    app: &mut TestAppContext,
    report: MapReport,
    has_item_links: bool,
) -> (Entity<MapInfoView>, VisualTestContext) {
    open_view(app, MapInfoView::new(report, has_item_links))
}

fn open_view(
    app: &mut TestAppContext,
    view: MapInfoView,
) -> (Entity<MapInfoView>, VisualTestContext) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(400.), px(480.)));
    cx.run_until_parked_with_frame();
    (view, cx)
}

fn modifiers() -> [MatchedMod; 4] {
    [
        (
            "reflect",
            "피해 반사",
            ModCategory::Monsters,
            ModDanger::Critical,
        ),
        ("regen", "재생 불가", ModCategory::Player, ModDanger::Warn),
        ("twinned", "보스 추가", ModCategory::Bosses, ModDanger::Info),
        ("ground", "지대 생성", ModCategory::Area, ModDanger::Safe),
    ]
    .map(|(id, label, category, danger)| MatchedMod {
        id,
        label,
        category,
        danger,
        raw_line: format!("Test map modifier {id}"),
    })
}

#[test]
fn danger_badges_keep_their_color_on_opaque_backings() {
    use exile_core::settings::{DisplaySettings, ThemePreset};
    for preset in ThemePreset::ALL {
        let mut app = TestAppContext::single();
        let theme = Theme::new(
            theme::FONT_FAMILY.into(),
            &DisplaySettings {
                theme_preset: preset,
                overlay_opacity: 60,
                ..Default::default()
            },
        );
        let colors = theme.colors;
        app.update(|cx| cx.set_global(theme));
        let (_, mut cx) = app.add_window_view(|_, _| {
            MapInfoView::new(
                MapReport {
                    mods: modifiers().to_vec(),
                    ..report()
                },
                false,
            )
        });
        cx.simulate_resize(size(px(400.), px(600.)));
        cx.run_until_parked_with_frame();
        for (label, expected) in [
            ("타락", colors.danger_text),
            ("치명", colors.danger_text),
            ("주의", colors.warning_text),
        ] {
            let bounds = cx.debug_bounds(label).unwrap();
            cx.update(|window, _| {
                let bounds = bounds.scale(window.scale_factor());
                let quads = window.painted_quads();
                assert!(
                    quads.iter().any(|q| q.bounds == bounds
                        && q.background.as_solid() == Some(colors.background.into())),
                    "{preset:?} {label}"
                );
                assert!(
                    quads
                        .iter()
                        .any(|q| q.bounds == bounds && q.border_color == expected.into()),
                    "{preset:?} {label}"
                );
            });
        }
    }
}

#[test]
fn map_roll_thresholds_paint_met_blue_and_below_yellow() {
    use exile_core::settings::{DisplaySettings, ThemePreset};
    use gpui::{AppContext, ParentElement, Styled, div, rgb};

    for preset in ThemePreset::ALL {
        let mut app = TestAppContext::single();
        let theme = Theme::new(
            theme::FONT_FAMILY.into(),
            &DisplaySettings {
                theme_preset: preset,
                overlay_opacity: 100,
                ..Default::default()
            },
        );
        app.update(|cx| cx.set_global(theme));
        let mut cx = app.add_empty_window();
        let view = MapInfoView::new(report(), false).with_thresholds(MapRollThresholds {
            min_quantity: 72,
            min_rarity: 1,
            min_pack_size: 20,
        });
        // GPUI는 밑줄 색을 따로 지정하지 않으면 해당 글자의 색으로 그린다.
        cx.draw(Default::default(), size(px(400.), px(480.)), |_, cx| {
            div().size_full().underline().child(cx.new(|_| view))
        });
        let (scale, lines) =
            cx.update(|window, _| (window.scale_factor(), window.painted_underlines()));
        for (selector, expected) in [
            ("map-info-threshold-희귀도-below", rgb(0xD6BC88)),
            ("map-info-threshold-수량-met", rgb(0x86BEF4)),
            ("map-info-threshold-무리 규모-met", rgb(0x86BEF4)),
        ] {
            let bounds = cx.debug_bounds(selector).unwrap().scale(scale);
            // 기준값 앞에 표시되는 실제 수치의 색을 검사한다.
            let number = lines
                .iter()
                .filter(|line| bounds.contains(&line.bounds.center()))
                .min_by_key(|line| line.bounds.left())
                .expect("맵 수치의 밑줄");
            assert_eq!(number.color, expected.into(), "{preset:?} {selector}");
        }
    }
}

#[test]
fn map_roll_thresholds_cover_equal_negative_and_missing_values() {
    let report = MapReport {
        pack_size: None,
        waystone: None,
        ..report()
    };
    for enabled in [false, true] {
        let mut app = TestAppContext::single();
        let thresholds = if enabled {
            MapRollThresholds {
                min_quantity: 72,
                min_rarity: 1,
                min_pack_size: 25,
            }
        } else {
            MapRollThresholds::default()
        };
        let (_, mut cx) = open_view(
            &mut app,
            MapInfoView::new(report.clone(), false).with_thresholds(thresholds),
        );
        for selector in [
            "수량 +72%",
            "희귀도 -5%",
            "무리 규모 —",
            "아틀라스 획득물 +15%",
        ] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        for (selector, expected) in [
            ("map-info-threshold-수량-met", true),
            ("map-info-threshold-수량-below", false),
            ("map-info-threshold-희귀도-met", false),
            ("map-info-threshold-희귀도-below", true),
            ("map-info-threshold-무리 규모-met", false),
            ("map-info-threshold-무리 규모-below", true),
            ("map-info-threshold-아틀라스 획득물-met", false),
            ("map-info-threshold-아틀라스 획득물-below", false),
        ] {
            assert_eq!(
                cx.debug_bounds(selector).is_some(),
                enabled && expected,
                "{selector}"
            );
        }
    }
}

#[test]
fn raw_modifier_line_is_shown_even_when_the_words_match() {
    let mut mods = modifiers().to_vec();
    mods[0].raw_line = "  피해\t 반사\r\n".into();
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, MapReport { mods, ..report() }, false);
    assert!(cx.debug_bounds("map-info-mod-Critical-reflect").is_some());
    assert!(cx.debug_bounds("map-info-mod-raw-reflect").is_some());
    assert!(cx.debug_bounds("map-info-mod-raw-regen").is_some());
}

#[test]
fn mixed_report_keeps_properties_and_risk_visible_when_compact() {
    let mut app = TestAppContext::single();
    let report = MapReport {
        unidentified: true,
        unknown_mods: vec!["Unknown modifier A".into(), "Unknown modifier B".into()],
        mods: modifiers().to_vec(),
        ..report()
    };
    let (_, mut cx) = open(&mut app, report, true);
    for selector in [
        "map-info-title",
        "T16",
        "수량 +72%",
        "희귀도 -5%",
        "무리 규모 +24%",
        "아틀라스 획득물 +15%",
        "미확인",
        "타락",
        "map-info-risk",
        "치명 1",
        "주의 1",
        "map-info-lead-Critical-피해 반사",
        "몬스터",
        "플레이어",
        "map-info-uncertain",
        "map-info-unknown-mod-0",
        "map-info-unknown-mod-1",
        "map-info-item-links",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    assert!(cx.debug_bounds("map-info-mod-Critical-reflect").is_some());
    assert!(cx.debug_bounds("map-info-mod-Warn-regen").is_some());
    assert!(cx.debug_bounds("map-info-mod-Info-twinned").is_none());
    assert!(cx.debug_bounds("map-info-mod-Safe-ground").is_none());
    let toggle = cx
        .debug_bounds("map-info-toggle-mods:모든 모드 (4)")
        .unwrap();
    let risk = cx.debug_bounds("map-info-risk").unwrap();
    assert!(risk.contains(&toggle.center()));
    let compact_panel = cx.debug_bounds("map-info-panel").unwrap();

    let buttons = [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ];
    for (down, up) in buttons {
        cx.simulate_mouse_down(toggle.center(), down, Modifiers::default());
        cx.simulate_mouse_up(toggle.center(), up, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds("map-info-toggle-mods:모든 모드 (4)")
                .is_some()
        );
        assert!(cx.debug_bounds("map-info-mod-Info-twinned").is_none());
    }

    cx.simulate_click(toggle.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("map-info-toggle-mods:위험 모드만")
            .is_some()
    );
    assert!(
        cx.debug_bounds("map-info-toggle-mods:모든 모드 (4)")
            .is_none()
    );
    assert!(cx.debug_bounds("보스").is_some());
    assert!(cx.debug_bounds("지역").is_some());
    let list = cx.debug_bounds("map-info-mods").unwrap();
    let mut bottom = list.top();
    for selector in [
        "map-info-mod-Critical-reflect",
        "map-info-mod-Warn-regen",
        "map-info-mod-Info-twinned",
        "map-info-mod-Safe-ground",
    ] {
        let row = cx.debug_bounds(selector).unwrap();
        assert!(row.top() >= bottom);
        bottom = row.bottom();
    }
    assert!(bottom <= list.bottom());
    let expanded_panel = cx.debug_bounds("map-info-panel").unwrap();
    assert!(expanded_panel.size.height > compact_panel.size.height);
    assert!(expanded_panel.size.height < px(480.));
    assert!(cx.debug_bounds("위험 모드 없음").is_none());
}

#[test]
fn layout_shift_map_filter_keeps_its_click_target_and_summary_fixed() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapReport {
            mods: modifiers().to_vec(),
            ..report()
        },
        true,
    );
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    let toggle = cx
        .debug_bounds("map-info-toggle-mods:모든 모드 (4)")
        .unwrap();
    let qty = cx.debug_bounds("수량 +72%").unwrap();
    let position = point(toggle.left() + px(2.), toggle.center().y);
    cx.simulate_click(position, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(
        cx.debug_bounds("map-info-toggle-mods:위험 모드만").unwrap(),
        toggle
    );
    assert_eq!(cx.debug_bounds("수량 +72%").unwrap(), qty);
    cx.simulate_click(position, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(
        cx.debug_bounds("map-info-toggle-mods:모든 모드 (4)")
            .unwrap(),
        toggle
    );
}

#[test]
fn collapsing_a_scrolled_mixed_report_returns_to_the_top() {
    let mut app = TestAppContext::single();
    let [first, risky, info, safe] = modifiers();
    let mut mods = vec![first];
    mods.extend(vec![risky; 30]);
    mods.extend([info, safe]);
    let (_, mut cx) = open(&mut app, MapReport { mods, ..report() }, false);
    let first = "map-info-mod-Critical-reflect";
    let compact_toggle = cx
        .debug_bounds("map-info-toggle-mods:모든 모드 (33)")
        .unwrap();
    cx.simulate_click(compact_toggle.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    let top = cx.debug_bounds(first).unwrap().top();
    let track = cx.debug_bounds("map-info-scrollbar").unwrap();
    let down = point(track.center().x, track.bottom() - px(1.));
    cx.simulate_click(down, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(first).unwrap().top() < top);

    let expanded_toggle = cx.debug_bounds("map-info-toggle-mods:위험 모드만").unwrap();
    cx.simulate_click(expanded_toggle.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    let list = cx.debug_bounds("map-info-mods").unwrap();
    assert_eq!(cx.debug_bounds(first).unwrap().top(), list.top());
    assert!(cx.debug_bounds("map-info-mod-Info-twinned").is_none());
    assert!(cx.debug_bounds("map-info-mod-Safe-ground").is_none());
    assert!(
        cx.debug_bounds("map-info-toggle-mods:모든 모드 (33)")
            .is_some()
    );
}

#[test]
fn single_danger_group_shows_every_row_without_a_toggle() {
    let mods = modifiers();
    for (rows, selectors) in [
        (
            &mods[..2],
            ["map-info-mod-Critical-reflect", "map-info-mod-Warn-regen"],
        ),
        (
            &mods[2..],
            ["map-info-mod-Info-twinned", "map-info-mod-Safe-ground"],
        ),
    ] {
        let mut app = TestAppContext::single();
        let report = MapReport {
            mods: rows.to_vec(),
            ..report()
        };
        let (_, mut cx) = open(&mut app, report, false);
        for selector in selectors {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        assert!(
            cx.debug_bounds("map-info-toggle-mods:모든 모드 (2)")
                .is_none()
        );
        assert!(
            cx.debug_bounds("map-info-toggle-mods:위험 모드만")
                .is_none()
        );
    }
}

#[test]
fn map_rank_hint_needs_a_recognized_modifier() {
    for waystone in [None, Some(Default::default())] {
        for unidentified in [true, false] {
            let mut app = TestAppContext::single();
            let (_, mut cx) = open(
                &mut app,
                MapReport {
                    waystone: waystone.clone(),
                    unidentified,
                    unknown_mods: if unidentified {
                        vec![]
                    } else {
                        vec!["미인식 모드".into()]
                    },
                    ..report()
                },
                true,
            );
            assert!(cx.debug_bounds("map-info-uncertain").is_some());
            assert!(cx.debug_bounds("map-info-rank-hint").is_none());
            assert!(cx.debug_bounds("map-info-copy").is_some());
            assert!(cx.debug_bounds("map-info-item-links").is_some());
        }
    }
}

#[test]
fn shows_uncertain_risk_when_a_map_is_unidentified_or_has_unknown_modifiers() {
    for unidentified in [true, false] {
        let mut app = TestAppContext::single();
        let (mods, unknown_mods) = if unidentified {
            (Vec::new(), Vec::new())
        } else {
            (modifiers().to_vec(), vec!["Unknown\r\nmodifier".into()])
        };
        let (_, mut cx) = open(
            &mut app,
            MapReport {
                unidentified,
                mods,
                unknown_mods,
                atlas_loot: None,
                ..report()
            },
            false,
        );
        assert!(cx.debug_bounds("미확인").is_some());
        assert!(cx.debug_bounds("위험도 미확인").is_none());
        assert_eq!(
            cx.debug_bounds("map-info-lead-Critical-피해 반사")
                .is_some(),
            !unidentified
        );
        assert!(cx.debug_bounds("위험 모드 없음").is_none());
        assert!(cx.debug_bounds("아틀라스 획득물 +15%").is_none());
        assert!(cx.debug_bounds("수량 +72%").is_some());
        let risk = cx.debug_bounds("map-info-risk").unwrap();
        let warning = cx.debug_bounds("map-info-uncertain").unwrap();
        assert!(risk.bottom() <= warning.top());
        if unidentified {
            assert!(cx.debug_bounds("map-info-mods").is_none());
            assert!(cx.debug_bounds("map-info-unknown-mod-0").is_none());
        } else {
            let raw_line = cx.debug_bounds("map-info-unknown-mod-0").unwrap();
            let list = cx.debug_bounds("map-info-mods").unwrap();
            assert!(warning.bottom() <= list.top());
            assert_eq!(raw_line.top(), list.top());
            assert!(
                raw_line.bottom()
                    <= cx
                        .debug_bounds("map-info-mod-Critical-reflect")
                        .unwrap()
                        .top()
            );
            assert!(cx.debug_bounds("map-info-mod-Info-twinned").is_none());
            let toggle = cx
                .debug_bounds("map-info-toggle-mods:모든 모드 (4)")
                .unwrap();
            cx.simulate_click(toggle.center(), Modifiers::default());
            cx.run_until_parked_with_frame();
            assert!(cx.debug_bounds("map-info-mod-Info-twinned").is_some());
            assert!(cx.debug_bounds("map-info-unknown-mod-0").is_some());
        }
    }
}

#[test]
fn narrow_panel_scrolls_many_unknown_modifiers_and_keeps_item_links_clickable() {
    let mut app = TestAppContext::single();
    let [risky, _, info, _] = modifiers();
    let report = MapReport {
        mods: vec![risky, info],
        unknown_mods: (0..48)
            .map(|index| format!("Unknown modifier {index}"))
            .collect(),
        ..report()
    };
    let (view, mut cx) = open(&mut app, report, true);
    cx.simulate_resize(size(px(150.), px(400.)));
    cx.run_until_parked_with_frame();

    let list = cx.debug_bounds("map-info-mods").unwrap();
    let warning = cx.debug_bounds("map-info-uncertain").unwrap();
    let footer = cx.debug_bounds("map-info-item-links").unwrap();
    assert!(warning.bottom() <= list.top() && list.size.height > px(0.));
    assert!(list.bottom() <= footer.top() && footer.bottom() <= px(400.));
    assert_eq!(
        cx.debug_bounds("map-info-unknown-mod-0").unwrap().top(),
        list.top()
    );
    assert!(cx.debug_bounds("map-info-mod-Info-twinned").is_none());

    let risky = "map-info-mod-Critical-reflect";
    let track = cx.debug_bounds("map-info-scrollbar").unwrap();
    let down = point(track.center().x, track.bottom() - px(1.));
    assert!(cx.debug_bounds(risky).unwrap().top() >= list.bottom());
    cx.simulate_click(down, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(list.contains(&cx.debug_bounds(risky).unwrap().center()));
    assert_eq!(cx.debug_bounds("map-info-item-links").unwrap(), footer);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &MapInfoEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    cx.simulate_click(footer.center(), Modifiers::default());
    assert_eq!(*events.borrow(), [MapInfoEvent::OpenItemLinks]);
}

#[test]
fn narrow_panel_keeps_close_and_scrollbar_reachable_and_the_footer_visible() {
    let mut app = TestAppContext::single();
    let [first, risky, info, _] = modifiers();
    let mut mods = vec![first];
    mods.extend(vec![risky; 30]);
    mods.push(info);
    let report = MapReport { mods, ..report() };
    let (view, mut cx) = open(&mut app, report, true);
    cx.simulate_resize(size(px(150.), px(400.)));
    cx.run_until_parked_with_frame();
    let list = cx.debug_bounds("map-info-mods").unwrap();
    let footer = cx.debug_bounds("map-info-item-links").unwrap();
    assert!(list.size.height > px(0.));
    assert!(list.bottom() <= footer.top() && footer.bottom() <= px(400.));

    let track = cx.debug_bounds("map-info-scrollbar").unwrap();
    let close = cx.debug_bounds("map-info-close").unwrap();
    assert!(close.left() >= px(0.) && close.right() <= px(150.));
    assert!(close.bottom() <= list.top());
    assert_eq!(track.top(), list.top());
    assert_eq!(track.bottom(), list.bottom());
    assert!(track.right() <= px(150.));

    let first = "map-info-mod-Critical-reflect";
    let top = cx.debug_bounds(first).unwrap().origin.y;
    let down = point(track.center().x, track.bottom() - px(1.));
    let up = point(track.center().x, track.top() + px(1.));
    let modifiers = Modifiers::default();

    cx.simulate_mouse_down(down, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(down, MouseButton::Right, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(first).unwrap().origin.y, top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(first).unwrap().origin.y < top);
    assert_eq!(cx.debug_bounds("map-info-item-links").unwrap(), footer);

    cx.simulate_click(up, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(first).unwrap().origin.y, top);

    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &MapInfoEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    cx.simulate_click(close.center(), modifiers);
    assert_eq!(&*events.borrow(), &[MapInfoEvent::Close]);
}

#[test]
fn item_link_button_is_conditional_and_buttons_emit_events() {
    for has_item_links in [false, true] {
        let mut app = TestAppContext::single();
        let (view, mut cx) = open(&mut app, report(), has_item_links);
        assert!(cx.debug_bounds("무해 0").is_some());
        assert!(cx.debug_bounds("위험도 미확인").is_none());
        assert!(cx.debug_bounds("map-info-uncertain").is_none());

        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, event: &MapInfoEvent, _| {
                received.borrow_mut().push(event.clone())
            })
        });
        let item_links = cx.debug_bounds("map-info-item-links");
        assert_eq!(item_links.is_some(), has_item_links);
        if let Some(button) = item_links {
            let center = button.center();
            let modifiers = Modifiers::default();
            cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
            cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
            assert!(events.borrow().is_empty());
            cx.simulate_click(center, modifiers);
        }
        let close = cx.debug_bounds("map-info-close").unwrap();
        cx.simulate_click(close.center(), Modifiers::default());
        let expected: &[_] = if has_item_links {
            &[MapInfoEvent::OpenItemLinks, MapInfoEvent::Close]
        } else {
            &[MapInfoEvent::Close]
        };
        assert_eq!(&*events.borrow(), expected);
    }
}

#[test]
fn copy_emits_only_for_left_click_with_or_without_item_links() {
    for has_item_links in [false, true] {
        let mut app = TestAppContext::single();
        let (view, mut cx) = open(&mut app, report(), has_item_links);
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, event: &MapInfoEvent, _| {
                received.borrow_mut().push(event.clone())
            })
        });
        let center = cx.debug_bounds("map-info-copy").unwrap().center();
        cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
        assert!(events.borrow().is_empty());
        let before = exile_platform::clipboard::sequence();
        cx.simulate_click(center, Modifiers::default());
        let after = exile_platform::clipboard::sequence();
        assert!(
            matches!(events.borrow().as_slice(), [MapInfoEvent::Copy(seq)] if seq.wrapping_sub(before) <= after.wrapping_sub(before))
        );
    }
}

fn right_click_mod(active: &str, revision: u64) -> MapInfoEvent {
    let mut app = TestAppContext::single();
    let report = MapReport {
        mods: modifiers().to_vec(),
        ..report()
    };
    let view = MapInfoView::new(report, false).with_presets(
        chips(&[("a", active == "a"), ("b", active == "b")]),
        revision,
    );
    let (view, mut cx) = open_view(&mut app, view);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &MapInfoEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    assert!(cx.debug_bounds("map-info-rank-hint").is_some());
    let row = cx.debug_bounds("map-info-mod-Warn-regen").unwrap().center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    cx.simulate_click(row, Modifiers::default());
    cx.simulate_mouse_down(row, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(row, MouseButton::Right, Modifiers::default());
    assert!(matches!(
        events.borrow().as_slice(),
        [MapInfoEvent::DigitKeys(Some(_)), MapInfoEvent::Reset { .. }]
    ));
    events.borrow_mut().pop().unwrap()
}

#[test]
fn right_click_on_a_mod_row_resets_it_and_the_rank_keys_are_shown() {
    assert_eq!(
        right_click_mod("a", 7),
        MapInfoEvent::Reset {
            id: "regen",
            revision: 7
        }
    );
}

#[test]
fn map_reset_distinguishes_a_preset_switch_and_return() {
    let first = right_click_mod("a", 0);
    assert_ne!(first, right_click_mod("b", 1));
    assert_ne!(first, right_click_mod("a", 2));
}

#[test]
fn map_summary_includes_present_stats_and_dangerous_mods() {
    let report = MapReport {
        mods: modifiers().to_vec(),
        atlas_loot: None,
        ..report()
    };
    assert_eq!(
        map_summary(&report),
        "견본 지도 T16\n수량 +72% | 희귀도 -5% | 무리 +24%\n치명: 피해 반사\n주의: 재생 불가"
    );
}

fn chips(names: &[(&str, bool)]) -> Vec<PresetChip> {
    names
        .iter()
        .map(|&(id, active)| PresetChip {
            id: id.into(),
            name: format!("이름 {id}"),
            active,
        })
        .collect()
}

#[test]
fn preset_chips_appear_from_two_presets_and_select_only_inactive_ones_with_left_click() {
    let mut app = TestAppContext::single();
    for (presets, shown) in [
        (chips(&[]), false),
        (chips(&[("default", true)]), false),
        (chips(&[("default", true), ("p1", false)]), true),
    ] {
        let view = MapInfoView::new(report(), false).with_presets(presets, 0);
        let (view, mut cx) = open_view(&mut app, view);
        assert_eq!(cx.debug_bounds("map-info-preset-default").is_some(), shown);
        assert_eq!(cx.debug_bounds("map-info-preset-p1").is_some(), shown);
        if !shown {
            continue;
        }
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, event: &MapInfoEvent, _| {
                received.borrow_mut().push(event.clone())
            })
        });
        let active = cx.debug_bounds("map-info-preset-default").unwrap().center();
        cx.simulate_click(active, Modifiers::default());
        let other = cx.debug_bounds("map-info-preset-p1").unwrap().center();
        cx.simulate_mouse_down(other, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(other, MouseButton::Right, Modifiers::default());
        assert!(events.borrow().is_empty());
        cx.simulate_click(other, Modifiers::default());
        assert_eq!(*events.borrow(), [MapInfoEvent::SelectPreset("p1".into())]);
    }
}

#[test]
fn many_long_preset_chips_wrap_inside_the_panel() {
    let mut app = TestAppContext::single();
    let ids = ["default", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"];
    let presets = ids
        .iter()
        .enumerate()
        .map(|(index, id)| PresetChip {
            id: (*id).into(),
            name: format!("아주 긴 프리셋 이름 {index}번"),
            active: index == 0,
        })
        .collect();
    let (_, mut cx) = open_view(
        &mut app,
        MapInfoView::new(report(), false).with_presets(presets, 0),
    );
    let panel = cx.debug_bounds("map-info-panel").unwrap();
    let mut rows = std::collections::BTreeSet::new();
    for id in ids {
        let selector: &'static str = Box::leak(format!("map-info-preset-{id}").into_boxed_str());
        let chip = cx.debug_bounds(selector).unwrap();
        assert!(chip.right() <= panel.right(), "{id} {chip:?} {panel:?}");
        rows.insert(chip.top().to_string());
    }
    assert!(rows.len() >= 2, "{rows:?}");
}

#[test]
fn lead_prefers_first_critical_then_first_warning_even_before_sorting() {
    let [critical, warn, info, safe] = modifiers();
    let mut map = MapReport {
        mods: vec![info, safe],
        ..report()
    };
    assert!(map.lead().is_none());
    map.mods.push(warn.clone());
    map.mods.push(MatchedMod {
        id: "later-warning",
        ..warn
    });
    assert_eq!(map.lead().unwrap().id, "regen");
    map.mods.push(critical.clone());
    map.mods.push(MatchedMod {
        id: "later-critical",
        ..critical
    });
    assert_eq!(map.lead().unwrap().id, "reflect");
}

#[test]
fn long_map_title_keeps_tier_and_corruption_visible_at_cursor_width() {
    let mut app = TestAppContext::single();
    let map = MapReport {
        title: "안개에 가려진 오래된 숲의 지하 사원 지도 ".repeat(6),
        ..report()
    };
    let (_, mut cx) = open(&mut app, map, false);
    let title = cx.debug_bounds("map-info-title").unwrap();
    let tier = cx.debug_bounds("T16").unwrap();
    let corrupted = cx.debug_bounds("타락").unwrap();
    assert!(title.left() >= px(0.) && title.size.width > px(0.));
    assert!(title.right() <= tier.left() && tier.right() <= corrupted.left());
    assert!(corrupted.right() <= px(400.));
    for label in [tier, corrupted] {
        assert!(title.top() <= label.center().y && label.center().y <= title.bottom());
    }
}

#[test]
fn long_lead_leaves_room_for_uncertainty_at_cursor_width() {
    let mut app = TestAppContext::single();
    let [_, mut warn, _, _] = modifiers();
    warn.label = "생명력, 마나 및 에너지 보호막을 재생할 수 없는 아주 긴 위험 모드 이름";
    let map = MapReport {
        mods: vec![warn],
        unknown_mods: vec!["Unknown".into()],
        ..report()
    };
    let (_, mut cx) = open(&mut app, map, false);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(400.), px(480.)));
    cx.run_until_parked_with_frame();
    let lead = cx.debug_bounds("map-info-lead-Warn-생명력, 마나 및 에너지 보호막을 재생할 수 없는 아주 긴 위험 모드 이름").unwrap();
    assert!(lead.size.height > px(24.), "{lead:?}");
    let badge = cx.debug_bounds("미확인").unwrap();
    assert!(lead.right() <= badge.left() && badge.right() <= px(400.));
    assert!(lead.top() <= badge.center().y && badge.center().y <= lead.bottom());
}

#[test]
fn info_mods_are_counted_apart_from_safe_mods() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapReport {
            mods: modifiers().to_vec(),
            ..report()
        },
        false,
    );
    let warn = cx.debug_bounds("주의 1").unwrap();
    let info = cx.debug_bounds("참고 1").expect("참고 개수를 따로 센다");
    let safe = cx
        .debug_bounds("무해 1")
        .expect("무해에 참고를 더하지 않는다");
    assert!(warn.right() <= info.left() && info.right() <= safe.left());

    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapReport {
            mods: modifiers()
                .into_iter()
                .filter(|modifier| modifier.danger != ModDanger::Info)
                .collect(),
            ..report()
        },
        false,
    );
    assert!(cx.debug_bounds("참고 0").is_none());
    assert!(cx.debug_bounds("무해 1").is_some());
}

#[test]
fn rank_keys_follow_screen_order_and_five_does_nothing() {
    use exile_app::ui::map_info::RANK_KEYS;
    assert_eq!(
        RANK_KEYS,
        [
            ModDanger::Critical,
            ModDanger::Warn,
            ModDanger::Info,
            ModDanger::Safe,
        ]
    );
    assert_eq!(RANK_KEYS.get(4), None);
}

#[test]
fn align_map_info_keeps_all_rank_controls_on_one_line_and_hidden_count_by_filter() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapReport {
            mods: modifiers().to_vec(),
            ..report()
        },
        true,
    );
    let title = cx.debug_bounds("map-info-title").unwrap();
    let risk = cx.debug_bounds("map-info-risk").unwrap();
    let lead = cx.debug_bounds("map-info-lead-Critical-피해 반사").unwrap();
    let mods = cx.debug_bounds("map-info-mods").unwrap();
    let hint = cx.debug_bounds("map-info-rank-hint").unwrap();
    let hidden = cx
        .debug_bounds("map-info-hidden-mods:2")
        .expect("모드 필터 옆에 숨긴 모드 수가 있어야 합니다");
    let toggle = cx
        .debug_bounds("map-info-toggle-mods:모든 모드 (4)")
        .unwrap();
    let qty = cx.debug_bounds("수량 +72%").unwrap();
    let copy = cx.debug_bounds("map-info-copy").unwrap();

    assert!(title.bottom() <= lead.top());
    assert!(lead.bottom() <= risk.top());
    assert!(risk.bottom() <= qty.top());
    assert!(qty.bottom() <= mods.top());
    assert!(mods.bottom() <= hint.top());
    assert!(risk.contains(&hidden.center()));
    assert!(hidden.right() <= toggle.left());
    for icon in ["hint-mouse-Left", "hint-mouse-Wheel"] {
        assert!(cx.debug_bounds(icon).is_none(), "{icon}");
    }
    let mouse = cx.debug_bounds("hint-mouse-Right").unwrap();
    let reset = cx.debug_bounds("hint:기본값").unwrap();
    assert!(reset.left() <= mouse.left() && mouse.right() < reset.right());
    assert!(mouse.right() <= hint.right());
    let mut left = hint.left();
    for pair in [
        "hint:치명",
        "hint:주의",
        "hint:참고",
        "hint:무해",
        "hint:기본값",
    ] {
        let bounds = cx.debug_bounds(pair).unwrap();
        assert!(bounds.top() <= hint.center().y && hint.center().y <= bounds.bottom());
        assert!(bounds.left() > left, "{pair}");
        assert!(
            bounds.right() <= hint.right(),
            "{pair}: 잘리지 않아야 합니다"
        );
        left = bounds.right();
    }
    assert!(hint.right() <= px(400.));
    assert!(hint.right() <= copy.left() || hint.bottom() <= copy.top());
}

#[test]
fn align_map_info_groups_title_badges_and_centers_compact_rows() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapReport {
            mods: modifiers().to_vec(),
            ..report()
        },
        true,
    );
    cx.simulate_scale_factor_change(1.);
    for width in [400., 520.] {
        cx.simulate_resize(size(px(width), px(480.)));
        cx.run_until_parked_with_frame();
        let title = cx.debug_bounds("map-info-title").unwrap();
        let tier = cx.debug_bounds("T16").unwrap();
        let corrupted = cx.debug_bounds("타락").unwrap();
        let subtitle = cx.debug_bounds("map-info-subtitle").unwrap();
        assert!(tier.left() >= title.right() && tier.right() <= corrupted.left());
        assert!(corrupted.right() <= subtitle.left() && subtitle.right() <= px(width));
        assert!(subtitle.top() <= title.center().y && title.center().y <= subtitle.bottom());
        let qty = cx.debug_bounds("수량 +72%").unwrap();
        let row = cx.debug_bounds("map-info-mod-Critical-reflect").unwrap();
        let badge = cx.debug_bounds("치명").unwrap();
        let category = cx.debug_bounds("몬스터").unwrap();
        assert_eq!(title.left(), qty.left());
        assert_eq!(qty.left(), badge.left());
        assert_eq!(row.size.height, px(46.));
        assert_eq!(
            row.bottom(),
            cx.debug_bounds("map-info-mod-Warn-regen").unwrap().top()
        );
        for item in [badge, category] {
            assert!((item.center().y - row.center().y).abs() <= px(1.));
        }
        let hint = cx.debug_bounds("map-info-rank-hint").unwrap();
        assert_eq!(hint.left(), title.left());
        assert_eq!(hint.size.height, px(28.));
        let copy = cx.debug_bounds("map-info-copy").unwrap();
        let links = cx.debug_bounds("map-info-item-links").unwrap();
        assert!(copy.right() < links.left() && links.right() <= px(width));
    }
}

#[test]
fn scrolling_map_info_mods_keeps_metrics_and_hint_fixed() {
    let mut app = TestAppContext::single();
    let [first, risky, info, safe] = modifiers();
    let mut mods = vec![first];
    mods.extend(vec![risky; 24]);
    mods.extend([info, safe]);
    let (_, mut cx) = open(&mut app, MapReport { mods, ..report() }, true);

    let qty_before = cx.debug_bounds("수량 +72%").unwrap();
    let hint_before = cx.debug_bounds("map-info-rank-hint").unwrap();
    let track = cx.debug_bounds("map-info-scrollbar").unwrap();
    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("수량 +72%").unwrap(), qty_before);
    assert_eq!(cx.debug_bounds("map-info-rank-hint").unwrap(), hint_before);
}

#[test]
fn mod_row_highlights_with_fill_strong_on_hover() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapReport {
            mods: modifiers().to_vec(),
            ..report()
        },
        false,
    );
    let row = cx.debug_bounds("map-info-mod-Critical-reflect").unwrap();
    cx.simulate_mouse_move(row.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();

    let expected = gpui::Hsla::from(theme::Palette::of(Default::default()).fill_strong);
    let has_hover_bg = cx.update(|window, _| {
        let scaled = row.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .any(|quad| quad.bounds == scaled && quad.background.as_solid() == Some(expected))
    });
    assert!(has_hover_bg, "모드 줄 호버에 FILL_STRONG 배경이 필요합니다");
}
