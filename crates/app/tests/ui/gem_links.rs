use std::{path::Path, sync::Arc};

use exile_app::ui::{
    gem_links::GemLinksView,
    theme::{self, Theme},
};
use exile_core::{
    datapack::{DataPack, GemColor},
    game::Game,
    gem_links::{LinkGem, LinkGroup, LinkSet, LinkTarget, links_for},
    guide::SpanKind,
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

fn open(app: &mut TestAppContext, view: GemLinksView, height: f32) -> VisualTestContext {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (_, cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(400.), px(height)));
    cx.run_until_parked_with_frame();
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

fn group(label: &str, gems: &[&str]) -> LinkGroup {
    LinkGroup {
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

fn three_sets() -> Vec<LinkSet> {
    [(2, ORB_OF_STORMS), (5, FLAME_DASH), (7, POWER_CHARGE)]
        .into_iter()
        .map(|(index, first)| {
            set(
                index,
                &format!("세트 {index}"),
                vec![group("", &[first, ARCANE_SURGE])],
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
    cx.run_until_parked_with_frame();
}

fn lines(y: f32) -> ScrollDelta {
    ScrollDelta::Lines(point(0., y))
}

#[test]
fn transfigured_gem_has_its_own_row_beside_the_base_gem() {
    let pack = pack();
    let base = "Metadata/Items/Gems/SkillGemKineticBolt";
    let ordinary = r#"<Skill><Gem nameSpec="Kinetic Bolt"/><Gem nameSpec="Arcane Surge"/></Skill>"#;
    let variant = format!(
        r#"<Skill><Gem nameSpec="Kinetic Bolt of Fragmentation" gemId="{base}"/><Gem nameSpec="Arcane Surge"/></Skill>"#
    );
    let alias = variant.replace("Arcane Surge", "Arcane Surge Support");
    let target = LinkTarget::Cut(base.into());
    for (groups, base_first) in [
        (format!("{ordinary}{variant}{alias}"), true),
        (format!("{variant}{alias}{ordinary}"), false),
    ] {
        let xml = format!(
            r#"<PathOfBuilding><Build className="Witch"/><Skills>
            <SkillSet id="1">{groups}</SkillSet></Skills></PathOfBuilding>"#
        );
        let pob = parse_xml(xml.as_bytes(), &pack).unwrap();
        let sets = links_for(&pob, &target, &pack);
        assert_eq!(sets[0].groups.len(), 2);
        assert!(sets[0].groups.iter().all(|group| group.gems[0].target));
        let mut app = TestAppContext::single();
        let cx = &mut open(
            &mut app,
            GemLinksView::new(&pack, &target, sets).with_width(400),
            600.,
        );
        let normal = gem_row(cx, "역학 투사체");
        let alt = gem_row(cx, "역학 투사체 (Kinetic Bolt of Fragmentation)");
        assert_eq!(normal.top() < alt.top(), base_first);
    }
}

#[test]
fn boots_tree_keeps_pob_order_and_indents_only_supports() {
    let pack = pack();
    let (target, sets) = boots(&pack);
    assert_eq!(sets[0].groups.len(), 1);

    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );
    assert!(cx.debug_bounds("gem-links-group-신발").is_none());
    assert!(cx.debug_bounds("gem-links-sets").is_none());
    assert!(cx.debug_bounds("gem-links-scrollbar").is_none());

    let rows = [ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH]
        .map(|id| gem_row(&mut cx, &ko(&pack, id)));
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
fn headings_keep_only_the_written_label_and_single_set_omits_tabs() {
    let pack = pack();
    let sets = vec![set(
        0,
        "세트 가",
        vec![
            group("보조", &[ORB_OF_STORMS, ARCANE_SURGE]),
            group("", &[FLAME_DASH, ARCANE_SURGE]),
            group("반지 묶음", &[POWER_CHARGE, ARCANE_SURGE]),
        ],
    )];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );

    assert!(cx.debug_bounds("gem-links-sets").is_none());
    assert!(cx.debug_bounds("gem-links-set-0").is_none());
    assert!(cx.debug_bounds("gem-links-group-보조").is_some());
    assert!(cx.debug_bounds("gem-links-group-투구 | 보조").is_none());
    assert!(cx.debug_bounds("gem-links-group-Ring 9").is_none());
    let ring = cx.debug_bounds("gem-links-group-반지 묶음").unwrap();
    let dash = gem_row(cx, &ko(&pack, FLAME_DASH));
    let orb = gem_row(cx, &ko(&pack, ORB_OF_STORMS));
    assert!(dash.top() > orb.top());
    assert!(dash.top() < ring.top());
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
    let cx = &mut open(&mut app, view, 600.);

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
    cx.run_until_parked_with_frame();
    assert_eq!(visible(cx, &pack), [false, false, true]);
    assert_eq!(seen.get(), 7);

    cx.simulate_click(tabs[0].center(), Modifiers::default());
    cx.run_until_parked_with_frame();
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
    let cx = &mut open(&mut app, view, 600.);
    assert_eq!(visible(cx, &pack), [true, false, false]);

    wheel(cx, "gem-links-sets", lines(1.));
    assert_eq!(visible(cx, &pack), [true, false, false]);
    wheel(cx, "gem-links-sets", lines(-3.));
    assert_eq!(visible(cx, &pack), [false, true, false]);
    wheel(cx, "gem-links-sets", lines(-1.));
    wheel(cx, "gem-links-sets", lines(-1.));
    assert_eq!(visible(cx, &pack), [false, false, true]);
    assert_eq!(seen.get(), 7);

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
                &format!("묶음 {index}"),
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
            )
        })
        .collect();
    let sets = vec![
        set(0, "긴 세트", tall),
        set(1, "짧은 세트", vec![group("", &[FLAME_DASH, ARCANE_SURGE])]),
    ];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let cx = &mut open(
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
    let heading = cx.debug_bounds("gem-links-group-묶음 0").unwrap();

    wheel(cx, "gem-links-scroll", lines(-3.));
    let scrolled = cx.debug_bounds("gem-links-group-묶음 0").unwrap();
    assert!(scrolled.top() < heading.top(), "{scrolled:?}");
    assert_eq!(cx.debug_bounds("gem-links-sets").unwrap(), tabs);
    assert!(cx.debug_bounds("gem-links-group-묶음 11").is_some());

    let short = cx.debug_bounds("gem-links-set-1").unwrap();
    cx.simulate_click(short.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("gem-links-group-묶음 0").is_none());
    let dash = gem_row(cx, &ko(&pack, FLAME_DASH));
    assert!(dash.top() >= tabs.bottom(), "{dash:?}");
    let short_body = cx.debug_bounds("gem-links-scroll").unwrap();
    assert!(short_body.size.height < body.size.height, "{short_body:?}");

    let long = cx.debug_bounds("gem-links-set-0").unwrap();
    cx.simulate_click(long.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("gem-links-group-묶음 0").unwrap(), heading);
}

#[test]
fn without_max_height_the_body_is_not_scrollable() {
    let pack = pack();
    let groups = (0..12)
        .map(|index| {
            group(
                &format!("묶음 {index}"),
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
            )
        })
        .collect();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let mut cx = open(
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
                        &format!("묶음 {group_index}"),
                        &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
                    )
                })
                .collect(),
        )
    };
    let sets = vec![
        tall(2),
        set(5, "세트 5", vec![group("", &[FLAME_DASH])]),
        tall(7),
    ];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let view = GemLinksView::new(&pack, &target, sets)
        .with_width(400)
        .with_max_height(300);
    let seen = view.seen();
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, ref mut cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(400.), px(300.)));
    cx.run_until_parked_with_frame();
    let step = |cx: &mut VisualTestContext, delta: isize| {
        view.update(cx, |view, cx| view.step_set(delta, cx));
        cx.run_until_parked_with_frame();
    };
    let heading = cx.debug_bounds("gem-links-group-묶음 0").unwrap();

    step(cx, -1);
    assert_eq!(seen.get(), 2);
    assert_eq!(cx.debug_bounds("gem-links-group-묶음 0").unwrap(), heading);

    wheel(cx, "gem-links-scroll", lines(-3.));
    let scrolled = cx.debug_bounds("gem-links-group-묶음 0").unwrap();
    assert!(scrolled.top() < heading.top(), "{scrolled:?}");

    step(cx, 1);
    assert_eq!(seen.get(), 5);
    assert!(cx.debug_bounds("gem-links-group-묶음 0").is_none());
    step(cx, 1);
    assert_eq!(seen.get(), 7);
    assert_eq!(cx.debug_bounds("gem-links-group-묶음 0").unwrap(), heading);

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
    let cx = &mut open(&mut app, view, 600.);
    let position = cx.debug_bounds("gem-links-sets").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position,
        delta: lines(-1.),
        modifiers: Modifiers::control(),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    assert_eq!(visible(cx, &pack), [true, false, false]);
    assert_eq!(seen.get(), 2);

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
                &format!("묶음 {index}"),
                &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH],
            )
        })
        .collect::<Vec<_>>();
    groups.push(LinkGroup {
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
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, ref mut cx) = app.add_window_view(|_, _| view);
    let fit = |cx: &mut VisualTestContext, height: f32| {
        view.update(cx, |view, cx| view.set_max_height(Some(height as u32), cx));
        cx.simulate_resize(size(px(400.), px(height)));
        cx.run_until_parked_with_frame();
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
            vec![group("", &[ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE])],
        )]
    };

    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets())
            .with_width(400)
            .with_level(Some(10)),
        600.,
    );
    assert!(cx.debug_bounds("gem-links-required-18").is_some());
    assert!(cx.debug_bounds("gem-links-required-5").is_none());

    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, sets()).with_width(400),
        600.,
    );
    assert!(cx.debug_bounds("gem-links-required-18").is_none());
}

/// 장화에 낀 젬 네 개짜리 묶음.
fn boots(pack: &DataPack) -> (LinkTarget, Vec<LinkSet>) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let xml = std::fs::read(fixtures.join("pob/fixed_build.xml")).unwrap();
    let pob = parse_xml(&xml, pack).unwrap();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut sets = links_for(&pob, &target, pack);
    sets.retain(|set| set.set_index == 5);
    sets[0].groups.retain(|group| group.gems.len() == 4);
    (target, sets)
}

fn part(cx: &mut VisualTestContext, part: &str, name: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(format!("gem-links-{part}-{name}").leak())
}

fn quads_at(cx: &mut VisualTestContext, at: Bounds<Pixels>) -> Vec<(gpui::Background, gpui::Hsla)> {
    cx.update(|window, _| {
        let at = at.scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .filter(|quad| quad.bounds == at)
            .map(|quad| (quad.background, quad.border_color))
            .collect()
    })
}

fn paints(cx: &mut VisualTestContext, at: Bounds<Pixels>, color: gpui::Rgba) -> bool {
    quads_at(cx, at)
        .iter()
        .any(|&(background, _)| background == gpui::Background::from(color))
}

#[test]
fn each_gem_starts_with_a_dot_in_its_color() {
    // 견본 팩은 젬이 모두 흰색이라, 점 색이 젬을 따르는지 보려면 색을 나눠 둔다.
    let mut pack = pack();
    for (id, color) in [
        (ORB_OF_STORMS, GemColor::Int),
        (POWER_CHARGE, GemColor::Str),
        (ARCANE_SURGE, GemColor::Int),
        (FLAME_DASH, GemColor::Dex),
    ] {
        pack.gems.get_mut(&GemId::from(id)).unwrap().color = color;
    }
    let (target, sets) = boots(&pack);
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );
    for id in [ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH] {
        let name = ko(&pack, id);
        let color = cx
            .read(|cx| cx.global::<Theme>().clone())
            .span_color(SpanKind::Gem(pack.gems[&GemId::from(id)].color));
        let dot = part(cx, "dot", &name).unwrap_or_else(|| panic!("{name} 점"));
        let row = gem_row(cx, &name);
        assert!(
            row.contains(&dot.center()) && dot.left() - row.left() < px(10.),
            "{name}"
        );
        assert!(paints(cx, dot, color), "{name} 점 색");
    }
}

#[test]
fn one_line_joins_every_gem_of_a_group() {
    let pack = pack();
    let (target, sets) = boots(&pack);
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );
    let names = [ORB_OF_STORMS, POWER_CHARGE, ARCANE_SURGE, FLAME_DASH].map(|id| ko(&pack, id));
    let dots = names.each_ref().map(|name| part(cx, "dot", name).unwrap());
    let mut segments = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let up = part(cx, "trunk-up", name);
        let down = part(cx, "trunk-down", name);
        assert_eq!(up.is_some(), index > 0, "{name}");
        assert_eq!(down.is_some(), index + 1 < names.len(), "{name}");
        segments.extend(up.into_iter().chain(down));
    }
    let x = segments[0].left();
    assert!(dots[0].left() <= x && x < dots[0].right());
    assert_eq!(segments.first().unwrap().top(), dots[0].center().y);
    assert_eq!(segments.last().unwrap().bottom(), dots[3].center().y);
    for segment in &segments {
        assert_eq!(segment.left(), x);
        assert!(
            paints(cx, *segment, theme::Palette::of(Default::default()).line),
            "{segment:?}"
        );
    }
    for pair in segments.windows(2) {
        assert!(pair[0].bottom() >= pair[1].top(), "{pair:?}");
    }
    // 들여쓴 보조 젬은 가지로 선에 닿고, 들여쓰지 않은 두 번째 스킬 젬은 선 위에 있다.
    for index in [1, 2] {
        let branch = part(cx, "branch", &names[index]).expect("가지");
        assert_eq!(branch.left(), x);
        assert_eq!(branch.right(), dots[index].left());
        assert!(paints(
            cx,
            branch,
            theme::Palette::of(Default::default()).line
        ));
    }
    assert!(part(cx, "branch", &names[3]).is_none());
    assert_eq!(dots[3].left(), dots[0].left());
}

#[test]
fn lines_do_not_cross_groups_and_a_lone_gem_has_none() {
    let pack = pack();
    let sets = vec![set(
        0,
        "세트",
        vec![
            group("", &[ORB_OF_STORMS, POWER_CHARGE]),
            group("", &[FLAME_DASH]),
        ],
    )];
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );
    assert!(part(cx, "trunk-down", &ko(&pack, ORB_OF_STORMS)).is_some());
    assert!(part(cx, "trunk-down", &ko(&pack, POWER_CHARGE)).is_none());
    for half in ["trunk-up", "trunk-down", "branch"] {
        assert!(part(cx, half, &ko(&pack, FLAME_DASH)).is_none(), "{half}");
    }
}

#[test]
fn the_searched_gem_is_filled_without_a_green_bar() {
    let pack = pack();
    let (target, sets) = boots(&pack);
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        GemLinksView::new(&pack, &target, sets).with_width(400),
        600.,
    );
    let row = gem_row(cx, &ko(&pack, ARCANE_SURGE));
    let theme = cx.read(|cx| {
        cx.global::<Theme>()
            .for_overlay(exile_core::settings::OverlayKind::ItemMenu)
    });
    assert!(paints(cx, row, theme.tint(theme.colors.text, 0.09)));
    assert!(
        quads_at(cx, row).iter().all(|&(_, border)| border
            != gpui::Hsla::from(theme::Palette::of(Default::default()).accent))
    );
}

#[test]
fn a_line_separates_the_set_tabs_from_the_gems() {
    let pack = pack();
    let target = LinkTarget::Cut(ARCANE_SURGE.into());
    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        GemLinksView::new(&pack, &target, three_sets()).with_width(400),
        600.,
    );
    let tabs = cx.debug_bounds("gem-links-sets").unwrap();
    assert!(quads_at(&mut cx, tabs).iter().any(
        |&(_, border)| border == gpui::Hsla::from(theme::Palette::of(Default::default()).line)
    ));
}
