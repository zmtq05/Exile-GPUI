use std::{path::Path, sync::Arc};

use exile_app::ui::{
    gem_links::GemLinksView,
    theme::{self, Theme},
};
use exile_core::{
    datapack::DataPack,
    game::Game,
    gem_links::{LinkGem, LinkGroup, LinkSet, LinkTarget, links_for},
    ids::GemId,
    pob::xml::parse_xml,
};
use gpui::{
    Bounds, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point,
    px, size,
};

const ORB_OF_STORMS: &str = "Metadata/Items/Gems/SkillGemOrbOfStorms";
const POWER_CHARGE: &str = "Metadata/Items/Gems/SupportGemPowerChargeOnCrit";
const ARCANE_SURGE: &str = "Metadata/Items/Gems/SupportGemArcaneSurge";
const FLAME_DASH: &str = "Metadata/Items/Gems/SkillGemFlameDash";

fn pack() -> DataPack {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap()
}

fn ko(pack: &DataPack, id: &str) -> String {
    pack.names.gems[&GemId::from(id)].ko.clone()
}

fn open(app: &mut TestAppContext, view: GemLinksView, height: f32) -> &mut VisualTestContext {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
        })
    });
    let (_, cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(400.), px(height)));
    cx.run_until_parked();
    cx
}

fn gem_row(cx: &mut VisualTestContext, name: &str) -> Bounds<Pixels> {
    cx.debug_bounds(format!("gem-links-gem-{name}").leak())
        .unwrap_or_else(|| panic!("{name} 젬 줄"))
}

fn shows(cx: &mut VisualTestContext, pack: &DataPack, id: &str) -> bool {
    cx.debug_bounds(format!("gem-links-gem-{}", ko(pack, id)).leak())
        .is_some()
}

fn group(slot: Option<&str>, label: &str, gems: &[&str]) -> LinkGroup {
    LinkGroup {
        slot: slot.map(Into::into),
        label: label.into(),
        gems: gems
            .iter()
            .map(|id| LinkGem {
                gem: Some(GemId::from(*id)),
                name_spec: (*id).into(),
                target: *id == ARCANE_SURGE,
            })
            .collect(),
    }
}

fn set(set_index: usize, title: &str, groups: Vec<LinkGroup>) -> LinkSet {
    LinkSet {
        set_index,
        set_title: Arc::from(title),
        groups,
    }
}

/// 세트마다 첫 젬이 다른 세 세트. 보이는 세트를 첫 젬으로 가린다.
fn three_sets() -> Vec<LinkSet> {
    [(2, ORB_OF_STORMS), (5, FLAME_DASH), (7, POWER_CHARGE)]
        .into_iter()
        .map(|(index, first)| {
            set(
                index,
                &format!("세트 {index}"),
                vec![group(Some("Helmet"), "", &[first, ARCANE_SURGE])],
            )
        })
        .collect()
}

fn visible(cx: &mut VisualTestContext, pack: &DataPack) -> [bool; 3] {
    [ORB_OF_STORMS, FLAME_DASH, POWER_CHARGE].map(|id| shows(cx, pack, id))
}

fn wheel(cx: &mut VisualTestContext, selector: &'static str, delta: ScrollDelta) {
    let position = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_event(ScrollEvent {
        position,
        delta,
        ..Default::default()
    });
    cx.run_until_parked();
}

fn lines(y: f32) -> ScrollDelta {
    ScrollDelta::Lines(point(0., y))
}

#[test]
fn boots_tree_keeps_pob_order_and_indents_only_supports() {
    let pack = pack();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let xml = std::fs::read(fixtures.join("pob/fixed_build.xml")).unwrap();
    let pob = parse_xml(&xml, &pack).unwrap();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut sets = links_for(&pob, &target, &pack);
    sets.retain(|set| set.set_index == 5);
    sets[0]
        .groups
        .retain(|group| group.slot.as_deref() == Some("Boots"));
    assert_eq!(sets[0].groups.len(), 1);

    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );
    assert!(cx.debug_bounds("gem-links-group-신발").is_some());
    assert!(cx.debug_bounds("gem-links-sets").is_none());
    assert!(cx.debug_bounds("gem-links-scrollbar").is_none());

    let rows = [ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH]
        .map(|id| gem_row(cx, &ko(&pack, id)));
    assert!(rows.windows(2).all(|pair| pair[0].top() < pair[1].top()));
    let [orb, power, surge, dash] = rows;
    assert_eq!(orb.left(), dash.left());
    assert_eq!(power.left(), surge.left());
    assert!(power.left() > orb.left());
    for row in rows {
        assert!(row.size.height < px(30.), "{row:?}");
    }
}

#[test]
fn headings_skip_empty_parts_and_single_set_omits_tabs() {
    let pack = pack();
    let sets = vec![set(
        0,
        "세트 가",
        vec![
            group(Some("Helmet"), "보조", &[ORB_OF_STORMS, ARCANE_SURGE]),
            group(None, "", &[FLAME_DASH, ARCANE_SURGE]),
            group(Some("Ring 9"), "", &[POWER_CHARGE, ARCANE_SURGE]),
        ],
    )];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );

    assert!(cx.debug_bounds("gem-links-sets").is_none());
    assert!(cx.debug_bounds("gem-links-set-0").is_none());
    assert!(cx.debug_bounds("gem-links-group-투구 · 보조").is_some());
    // 미등록 슬롯은 원문, 라벨이 비면 꼬리 구분자 없이 슬롯만 둔다.
    let ring = cx.debug_bounds("gem-links-group-Ring 9").unwrap();
    // 슬롯·라벨이 모두 없는 두 번째 묶음은 머리줄 없이 첫 젬이 바로 온다.
    let dash = gem_row(cx, &ko(&pack, FLAME_DASH));
    let orb = gem_row(cx, &ko(&pack, ORB_OF_STORMS));
    assert!(dash.top() > orb.top());
    assert!(dash.top() < ring.top());
    // 모두 보조 젬인 묶음은 들여쓰지 않는다.
    let power = gem_row(cx, &ko(&pack, POWER_CHARGE));
    assert_eq!(power.left(), orb.left());
}

#[test]
fn tabs_show_one_set_and_switch_on_click() {
    let pack = pack();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let view = GemLinksView::new(&pack, &target, three_sets())
        .with_width(400)
        .with_selected(1);
    let seen = view.seen();
    assert_eq!(seen.get(), 5);
    let mut app = TestAppContext::single();
    let cx = open(&mut app, view, 600.);

    let tabs = [0, 1, 2].map(|index| {
        cx.debug_bounds(format!("gem-links-set-{index}").leak())
            .unwrap()
    });
    let title_row = cx.debug_bounds("gem-links-sets").unwrap();
    let first_gem = gem_row(cx, &ko(&pack, FLAME_DASH));
    assert!(title_row.bottom() <= first_gem.top());
    assert!(tabs.iter().all(|tab| title_row.contains(&tab.center())));
    assert_eq!(visible(cx, &pack), [false, true, false]);

    cx.simulate_click(tabs[2].center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(visible(cx, &pack), [false, false, true]);
    assert_eq!(seen.get(), 7);

    cx.simulate_click(tabs[0].center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(visible(cx, &pack), [true, false, false]);
    assert_eq!(seen.get(), 2);
}

#[test]
fn wheel_over_tabs_steps_sets_and_clamps_at_the_ends() {
    let pack = pack();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let view = GemLinksView::new(&pack, &target, three_sets()).with_width(400);
    let seen = view.seen();
    let mut app = TestAppContext::single();
    let cx = open(&mut app, view, 600.);
    assert_eq!(visible(cx, &pack), [true, false, false]);

    // 위로 굴리면 첫 세트에서 멈춘다.
    wheel(cx, "gem-links-sets", lines(1.));
    assert_eq!(visible(cx, &pack), [true, false, false]);
    // 아래로 한 칸이면 한 세트씩, 마지막에서 멈춘다.
    wheel(cx, "gem-links-sets", lines(-3.));
    assert_eq!(visible(cx, &pack), [false, true, false]);
    wheel(cx, "gem-links-sets", lines(-1.));
    wheel(cx, "gem-links-sets", lines(-1.));
    assert_eq!(visible(cx, &pack), [false, false, true]);
    assert_eq!(seen.get(), 7);

    // 픽셀 휠은 누적량이 넘을 때만 넘긴다.
    let pixels = |y: f32| ScrollDelta::Pixels(point(px(0.), px(y)));
    wheel(cx, "gem-links-sets", pixels(10.));
    assert_eq!(visible(cx, &pack), [false, false, true]);
    wheel(cx, "gem-links-sets", pixels(20.));
    assert_eq!(visible(cx, &pack), [false, true, false]);
    assert_eq!(seen.get(), 5);
}

#[test]
fn body_wheel_scrolls_only_the_selected_set_and_tab_switch_resets_it() {
    let pack = pack();
    let tall = (0..12)
        .map(|index| {
            group(
                Some("Boots"),
                &format!("묶음 {index}"),
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
            )
        })
        .collect();
    let sets = vec![
        set(0, "긴 세트", tall),
        set(
            1,
            "짧은 세트",
            vec![group(None, "", &[FLAME_DASH, ARCANE_SURGE])],
        ),
    ];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets)
            .with_width(400)
            .with_max_height(300),
        300.,
    );
    let track = cx.debug_bounds("gem-links-scrollbar").unwrap();
    assert!(track.size.height > px(100.), "{track:?}");
    let body = cx.debug_bounds("gem-links-scroll").unwrap();
    assert!(body.size.height < px(300.), "{body:?}");
    let tabs = cx.debug_bounds("gem-links-sets").unwrap();
    let heading = cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap();

    wheel(cx, "gem-links-scroll", lines(-3.));
    let scrolled = cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap();
    assert!(scrolled.top() < heading.top(), "{scrolled:?}");
    assert_eq!(cx.debug_bounds("gem-links-sets").unwrap(), tabs);
    assert!(cx.debug_bounds("gem-links-group-신발 · 묶음 11").is_some());

    let short = cx.debug_bounds("gem-links-set-1").unwrap();
    cx.simulate_click(short.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("gem-links-group-신발 · 묶음 0").is_none());
    let dash = gem_row(cx, &ko(&pack, FLAME_DASH));
    assert!(dash.top() >= tabs.bottom(), "{dash:?}");
    let short_body = cx.debug_bounds("gem-links-scroll").unwrap();
    assert!(short_body.size.height < body.size.height, "{short_body:?}");

    // 긴 세트로 돌아오면 스크롤은 처음부터다.
    let long = cx.debug_bounds("gem-links-set-0").unwrap();
    cx.simulate_click(long.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap(),
        heading
    );
}

#[test]
fn without_max_height_the_body_is_not_scrollable() {
    let pack = pack();
    let groups = (0..12)
        .map(|index| {
            group(
                Some("Boots"),
                &format!("묶음 {index}"),
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
            )
        })
        .collect();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, vec![set(0, "세트", groups)]).with_width(400),
        2400.,
    );
    assert!(cx.debug_bounds("gem-links-scrollbar").is_none());
    let full = cx.debug_bounds("gem-links-scroll").unwrap();
    assert!(full.size.height > px(300.), "{full:?}");
}

#[test]
fn step_set_moves_one_set_clamps_and_resets_body_scroll() {
    let pack = pack();
    let tall = |index: usize| {
        set(
            index,
            &format!("세트 {index}"),
            (0..12)
                .map(|group_index| {
                    group(
                        Some("Boots"),
                        &format!("묶음 {group_index}"),
                        &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
                    )
                })
                .collect(),
        )
    };
    let sets = vec![
        tall(2),
        set(5, "세트 5", vec![group(None, "", &[FLAME_DASH])]),
        tall(7),
    ];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let view = GemLinksView::new(&pack, &target, sets)
        .with_width(400)
        .with_max_height(300);
    let seen = view.seen();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
        })
    });
    let (view, cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(400.), px(300.)));
    cx.run_until_parked();
    let step = |cx: &mut VisualTestContext, delta: isize| {
        view.update(cx, |view, cx| view.step_set(delta, cx));
        cx.run_until_parked();
    };
    let heading = cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap();

    // 위(-1)는 첫 세트에서 멈춘다.
    step(cx, -1);
    assert_eq!(seen.get(), 2);
    assert_eq!(
        cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap(),
        heading
    );

    wheel(cx, "gem-links-scroll", lines(-3.));
    let scrolled = cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap();
    assert!(scrolled.top() < heading.top(), "{scrolled:?}");

    // 아래(+1)는 한 세트씩 넘기고 본문 스크롤을 처음으로 되돌린다.
    step(cx, 1);
    assert_eq!(seen.get(), 5);
    assert!(cx.debug_bounds("gem-links-group-신발 · 묶음 0").is_none());
    step(cx, 1);
    assert_eq!(seen.get(), 7);
    assert_eq!(
        cx.debug_bounds("gem-links-group-신발 · 묶음 0").unwrap(),
        heading
    );

    // 마지막에서 멈추고, 큰 이동도 양 끝으로 자른다.
    step(cx, 1);
    assert_eq!(seen.get(), 7);
    step(cx, -1);
    assert_eq!(seen.get(), 5);
    step(cx, -5);
    assert_eq!(seen.get(), 2);
}

#[test]
fn ctrl_wheel_over_tabs_keeps_the_selected_set() {
    let pack = pack();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let view = GemLinksView::new(&pack, &target, three_sets()).with_width(400);
    let seen = view.seen();
    let mut app = TestAppContext::single();
    let cx = open(&mut app, view, 600.);
    let position = cx.debug_bounds("gem-links-sets").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position,
        delta: lines(-1.),
        modifiers: Modifiers::control(),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(visible(cx, &pack), [true, false, false]);
    assert_eq!(seen.get(), 2);

    // 수정키가 없으면 같은 휠이 세트를 넘긴다.
    wheel(cx, "gem-links-sets", lines(-1.));
    assert_eq!(visible(cx, &pack), [false, true, false]);
}

#[test]
fn max_height_shrinks_and_grows_at_a_fixed_width_and_keeps_the_last_row_reachable() {
    const LAST: &str = "마지막 줄 젬";
    let pack = pack();
    let mut groups = (0..12)
        .map(|index| {
            group(
                Some("Boots"),
                &format!("묶음 {index}"),
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
            )
        })
        .collect::<Vec<_>>();
    groups.push(LinkGroup {
        slot: None,
        label: "끝".into(),
        gems: vec![LinkGem {
            gem: None,
            name_spec: LAST.into(),
            target: false,
        }],
    });
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let view = GemLinksView::new(&pack, &target, vec![set(0, "세트", groups)])
        .with_width(400)
        .with_max_height(600);
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
        })
    });
    let (view, cx) = app.add_window_view(|_, _| view);
    let fit = |cx: &mut VisualTestContext, height: f32| {
        view.update(cx, |view, cx| view.set_max_height(Some(height as u32), cx));
        cx.simulate_resize(size(px(400.), px(height)));
        cx.run_until_parked();
        for _ in 0..20 {
            wheel(cx, "gem-links-scroll", lines(-10.));
        }
        let body = cx.debug_bounds("gem-links-scroll").unwrap();
        let last = gem_row(cx, LAST);
        assert!(body.bottom() <= px(height), "{height}: {body:?}");
        assert!(last.top() >= body.top(), "{height}: {last:?} {body:?}");
        assert!(
            last.bottom() <= body.bottom(),
            "{height}: {last:?} {body:?}"
        );
        assert!(cx.debug_bounds("gem-links-scrollbar").is_some());
        body
    };
    let tall = fit(cx, 600.);
    let short = fit(cx, 360.);
    assert!(short.size.height < tall.size.height, "{short:?} {tall:?}");
    let regrown = fit(cx, 600.);
    assert_eq!(regrown.size.height, tall.size.height);
}

#[test]
fn gems_above_the_character_level_show_their_required_level() {
    let pack = pack();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let sets = || {
        vec![set(
            0,
            "세트",
            vec![group(
                None,
                "",
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE],
            )],
        )]
    };

    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets())
            .with_width(400)
            .with_level(Some(10)),
        600.,
    );
    assert!(cx.debug_bounds("gem-links-required-18").is_some());
    assert!(cx.debug_bounds("gem-links-required-5").is_none());

    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets()).with_width(400),
        600.,
    );
    assert!(cx.debug_bounds("gem-links-required-18").is_none());
}
