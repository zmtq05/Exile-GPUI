use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    map_info::{MapInfoEvent, MapInfoView},
    theme::{self, Theme},
};
use exile_core::map_info::{MapReport, MatchedMod, ModCategory, ModDanger};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};

fn report() -> MapReport {
    MapReport {
        title: "견본 지도".into(),
        tier: Some(16),
        quantity: Some(72),
        rarity: Some(-5),
        pack_size: Some(24),
        atlas_loot: Some(15),
        unidentified: false,
        corrupted: true,
        mods: Vec::new(),
        unknown_mod_count: 0,
    }
}

fn open(
    app: &mut TestAppContext,
    report: MapReport,
    has_item_links: bool,
) -> (Entity<MapInfoView>, &mut VisualTestContext) {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
        })
    });
    let (view, cx) = app.add_window_view(|_, _| MapInfoView::new(report, has_item_links));
    cx.simulate_resize(size(px(400.), px(480.)));
    cx.run_until_parked();
    (view, cx)
}

#[test]
fn renders_map_properties_and_all_danger_levels() {
    let mut app = TestAppContext::single();
    let mut report = report();
    report.unidentified = true;
    report.unknown_mod_count = 2;
    report.mods = [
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
    .into_iter()
    .map(|(id, label, category, danger)| MatchedMod {
        id,
        label,
        category,
        danger,
        raw_line: format!("Test map modifier {id}"),
    })
    .collect();
    let (_, cx) = open(&mut app, report, false);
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
        "치명적 1",
        "주의 1",
        "위험도 미확인",
        "몬스터",
        "플레이어",
        "보스",
        "지역",
        "map-info-unknown",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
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
    assert!(cx.debug_bounds("map-info-panel").unwrap().size.height < px(480.));
    assert!(cx.debug_bounds("위험 모드 없음").is_none());
}

#[test]
fn shows_uncertain_risk_when_a_map_is_unidentified_or_has_unknown_modifiers() {
    for (unidentified, unknown_mod_count) in [(true, 0), (false, 1)] {
        let mut app = TestAppContext::single();
        let (_, cx) = open(
            &mut app,
            MapReport {
                unidentified,
                unknown_mod_count,
                atlas_loot: None,
                ..report()
            },
            false,
        );
        assert!(cx.debug_bounds("위험도 미확인").is_some());
        assert!(cx.debug_bounds("위험 모드 없음").is_none());
        assert!(cx.debug_bounds("아틀라스 획득물 +15%").is_none());
        assert!(cx.debug_bounds("수량 +72%").is_some());
    }
}

#[test]
fn page_buttons_scroll_a_long_modifier_list_with_the_footer_visible() {
    let mut app = TestAppContext::single();
    let mut report = report();
    report.mods = vec![
        MatchedMod {
            id: "extra",
            label: "몬스터 추가",
            category: ModCategory::Monsters,
            danger: ModDanger::Info,
            raw_line: "Test map modifier".into(),
        };
        30
    ];
    report.mods[0].id = "first";
    let (_, cx) = open(&mut app, report, true);
    let list = cx.debug_bounds("map-info-mods").unwrap();
    let footer = cx.debug_bounds("map-info-item-links").unwrap();
    assert!(list.size.height > px(0.));
    assert!(list.bottom() <= footer.top() && footer.bottom() <= px(480.));

    let first = "map-info-mod-Info-first";
    let top = cx.debug_bounds(first).unwrap().origin.y;
    let down = cx.debug_bounds("map-info-page-down").unwrap().center();
    let up = cx.debug_bounds("map-info-page-up").unwrap().center();
    let modifiers = Modifiers::default();

    cx.simulate_mouse_down(down, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(down, MouseButton::Right, modifiers);
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds(first).unwrap().origin.y, top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked();
    assert!(cx.debug_bounds(first).unwrap().origin.y < top);
    assert_eq!(cx.debug_bounds("map-info-item-links").unwrap(), footer);

    cx.simulate_click(up, modifiers);
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds(first).unwrap().origin.y, top);
}

#[test]
fn item_link_button_is_conditional_and_buttons_emit_events() {
    for has_item_links in [false, true] {
        let mut app = TestAppContext::single();
        let (view, cx) = open(&mut app, report(), has_item_links);
        assert!(cx.debug_bounds("위험 모드 없음").is_some());
        assert!(cx.debug_bounds("위험도 미확인").is_none());
        assert!(cx.debug_bounds("map-info-unknown").is_none());

        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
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
