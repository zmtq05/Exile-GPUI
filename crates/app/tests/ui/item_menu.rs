use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    item_menu::{ItemMenuEvent, ItemMenuWindow, ModRow, StatRow, mod_rows},
    theme::Theme,
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

#[test]
fn item_menu_width_scales_up_to_the_client_width() {
    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let layout = app.update(|cx| ItemMenuWindow::new(vec!["fixture".into()]).layout(cx, 1000));
    assert_eq!(layout.physical_size(14, 1000).0, 240);
    assert_eq!(layout.physical_size(15, 1000).0, 258);
    assert_eq!(layout.physical_size(28, 1000).0, 480);
    assert_eq!(layout.physical_size(28, 400).0, 400);
}

#[test]
fn item_menu_window_follows_its_own_font_size() {
    use exile_core::settings::OverlayKind;

    let mut app = TestAppContext::single();
    set_theme(&mut app);
    // 글꼴 폭으로 줄을 나누는 긴 설명까지 같은 글자 크기를 써야 한다.
    let long = "영향을 받은 속성이 2개 이상 부여된 아이템에서 속성을 1개 제거합니다. ".repeat(4);
    let size = |global, own| {
        app.update(|cx| {
            let theme = cx.global_mut::<Theme>();
            theme.font_size = global;
            theme.overlay_font_sizes.set(OverlayKind::ItemMenu, own);
            ItemMenuWindow::new(vec!["fixture".into()])
                .with_notes(vec![long.clone().into()])
                .physical_size(cx, 400)
        })
    };
    let large = size(28, None);
    assert_eq!(size(14, Some(28)), large);
    assert_ne!(size(14, None), large);
}

fn set_theme(app: &mut TestAppContext) {
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
}

fn open(app: &mut TestAppContext) -> (Entity<ItemMenuWindow>, VisualTestContext) {
    set_theme(app);
    let (view, cx) = app.add_window_view(|_, _| {
        ItemMenuWindow::new(vec![
            "위키(영문): 장비".into(),
            "PoEDB: 속성 부여".into(),
            "Craft of Exile".into(),
        ])
        .with_notes(vec!["에센스 타락 안내".into()])
    });
    cx.run_until_parked_with_frame();
    (view, cx)
}

#[test]
fn renders_entries_in_order() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app);
    let note = cx.debug_bounds("item-note-0").unwrap();
    let wiki = cx.debug_bounds("위키(영문): 장비").unwrap();
    let mods = cx.debug_bounds("PoEDB: 속성 부여").unwrap();
    let craft = cx.debug_bounds("Craft of Exile").unwrap();
    assert!(note.bottom() <= wiki.top());
    assert!(wiki.bottom() <= mods.top() && mods.bottom() <= craft.top());
}

#[test]
fn long_note_wraps_and_grows_the_window() {
    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let long = "영향을 받은 속성이 2개 이상 부여된 아이템에서 영향을 받은 속성을 1개 제거하고, \
                다른 1개의 속성은 업그레이드합니다.";
    let mut menu = ItemMenuWindow::new(vec!["wiki".into()]).with_notes(vec![long.into()]);
    let mut short = ItemMenuWindow::new(vec!["wiki".into()]).with_notes(vec!["짧은 설명".into()]);
    let (width, height) = app.update(|cx| menu.physical_size(cx, 1920));
    let (short_width, short_height) = app.update(|cx| short.physical_size(cx, 1920));
    assert_eq!(width, short_width);
    assert!(height > short_height);
    let (_, mut cx) = app.add_window_view(|_, _| menu);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(width as f32), px(height as f32)));
    cx.run_until_parked_with_frame();
    let first = cx.debug_bounds("item-note-0-line-0").unwrap();
    let second = cx.debug_bounds("item-note-0-line-1").unwrap();
    assert!(first.bottom() <= second.top());
    let note = cx.debug_bounds("item-note-0").unwrap();
    let link = cx.debug_bounds("wiki").unwrap();
    assert!(note.bottom() <= link.top());
    assert!(link.bottom() <= px(height as f32));
}

#[test]
fn header_close_emits_close_without_picking() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let _sub = cx.update(|_, app| {
        app.subscribe(&view, move |_, event, _| {
            received
                .borrow_mut()
                .push(matches!(event, ItemMenuEvent::Close));
        })
    });
    let header = cx.debug_bounds("item-menu-header").unwrap();
    let close = cx.debug_bounds("item-menu-close").unwrap();
    let row = cx.debug_bounds("위키(영문): 장비").unwrap();
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(header.size.height, px(32. / scale));
    assert_eq!(row.size.height, px(34. / scale));
    assert!(header.contains(&close.center()));
    cx.simulate_click(close.center(), Modifiers::default());
    assert_eq!(*events.borrow(), [true]);
}

#[test]
fn long_label_fits_its_fixed_height_row() {
    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let long = Box::leak("아주 긴 아이템 링크 메뉴 라벨 ".repeat(40).into_boxed_str()) as &str;
    let (_, mut cx) =
        app.add_window_view(|_, _| ItemMenuWindow::new(vec![long.into(), "위키".into()]));
    cx.simulate_resize(size(px(160.), px(100.)));
    cx.run_until_parked_with_frame();
    let row = cx.debug_bounds(long).unwrap();
    let label = cx.debug_bounds("item-link-label-0").unwrap();
    let short = cx.debug_bounds("item-link-label-1").unwrap();
    assert!(label.top() >= row.top() && label.bottom() <= row.bottom());
    assert!(label.left() >= row.left() && label.right() <= row.right());
    assert_eq!(label.size.height, short.size.height);
}

#[test]
fn only_a_complete_left_click_emits_the_picked_index() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app);
    let picks = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&picks);
    let _sub = cx.update(|_, app| {
        app.subscribe(&view, move |_, event, _| {
            if let ItemMenuEvent::Picked(index) = *event {
                received.borrow_mut().push(index);
            }
        })
    });
    let note = cx.debug_bounds("item-note-0").unwrap().center();
    cx.simulate_click(note, Modifiers::default());
    assert!(picks.borrow().is_empty());
    for (clicks_before, label) in ["Craft of Exile", "위키(영문): 장비", "PoEDB: 속성 부여"]
        .into_iter()
        .enumerate()
    {
        let center = cx.debug_bounds(label).unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.simulate_mouse_down(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
        assert_eq!(picks.borrow().len(), clicks_before, "{label}");
        cx.simulate_click(center, modifiers);
    }
    assert_eq!(*picks.borrow(), [2, 0, 1]);
}

#[test]
fn scrollbar_reaches_the_last_item_and_returns_to_the_top() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(240.), px(100.)));
    cx.run_until_parked_with_frame();

    let list = cx.debug_bounds("item-links").unwrap();
    let top = cx.debug_bounds("위키(영문): 장비").unwrap().top();
    assert!(cx.debug_bounds("Craft of Exile").unwrap().bottom() > list.bottom());
    let track = cx.debug_bounds("item-menu-scrollbar").unwrap();
    assert_eq!(track.top(), list.top());
    assert_eq!(track.bottom(), list.bottom());
    assert!(track.bottom() <= px(100.));
    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_frame();
    let last = cx.debug_bounds("Craft of Exile").unwrap();
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom());
    cx.simulate_click(
        point(track.center().x, track.top() + px(1.)),
        Modifiers::default(),
    );
    cx.run_frame();
    assert_eq!(cx.debug_bounds("위키(영문): 장비").unwrap().top(), top);
}

#[test]
fn unique_roll_detail_is_a_separate_visible_row_before_links() {
    use exile_core::{datapack::DataPack, game::Game, item_menu, item_text};
    let mut pack = DataPack::load(
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/fixtures/datapack-mini"
        )),
        Game::Poe1,
    )
    .unwrap();
    pack.meta.game = Game::Poe2;
    let clip = "아이템 종류: 반지\n아이템 희귀도: 고유\n견본\n금 반지\n--------\n{ 고유 속성 부여 }\n최대 생명력 +40(20-60)";
    let item = item_text::parse(clip, &pack).unwrap();
    let data = item_menu::build(&item, clip, &pack);
    let rows = mod_rows(&data.mods);
    assert_eq!(
        rows.iter().map(|row| row.text.as_ref()).collect::<Vec<_>>(),
        ["최대 생명력 +40", "+40 (20~60), 범위 내 위치 50%"]
    );
    let mut menu = ItemMenuWindow::new(
        data.entries
            .into_iter()
            .map(|entry| entry.label.into())
            .collect(),
    )
    .with_mods(rows);
    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let (width, height) = app.update(|cx| menu.physical_size(cx, 1920));
    let (_, mut cx) = app.add_window_view(|_, _| menu);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(width as f32), px(height as f32)));
    cx.run_until_parked_with_frame();
    let option = cx.debug_bounds("item-mod-0").unwrap();
    let detail = cx.debug_bounds("item-mod-1").unwrap();
    let link = cx.debug_bounds("PoE2DB: 반지").unwrap();
    assert!(option.bottom() <= detail.top() && detail.bottom() <= link.top());
    assert!(detail.size.height > px(0.) && link.bottom() <= px(height as f32));
}

fn mod_menu(text: &str) -> ItemMenuWindow {
    ItemMenuWindow::new(vec!["위키".into()]).with_mods(vec![
        ModRow {
            badge: "접두 T1".into(),
            tier: Some(1),
            text: text.to_owned().into(),
        },
        ModRow {
            badge: "접미 T2".into(),
            tier: Some(2),
            text: "최대 생명력 +80".into(),
        },
    ])
}

#[test]
fn long_mod_wraps_and_the_window_grows_by_its_extra_lines() {
    let long = "유탄 스킬의 재사용 대기시간 회복 속도 25% 증가 ".repeat(3);
    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let mut menu = mod_menu(&long);
    let mut short = mod_menu("물리 피해 43% 증가");
    let (width, height) = app.update(|cx| menu.physical_size(cx, 1920));
    let short = app.update(|cx| short.physical_size(cx, 1920));
    assert_eq!(width, short.0);
    assert!(height > short.1);
    let (_, mut cx) = app.add_window_view(|_, _| menu);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(width as f32), px(height as f32)));
    cx.run_until_parked_with_frame();
    let wrapped = cx.debug_bounds("item-mod-0").unwrap();
    let single = cx.debug_bounds("item-mod-1").unwrap();
    assert_eq!(single.size.height, px(24.));
    assert!(wrapped.size.height > single.size.height);
    assert_eq!(
        wrapped.size.height - single.size.height,
        px((height - short.1) as f32)
    );
    let link = cx.debug_bounds("위키").unwrap();
    assert!(wrapped.bottom() <= single.top() && link.bottom() <= px(height as f32));
}

#[test]
fn wrapped_mods_fit_without_scrolling_at_a_fractional_scale() {
    // 글자 17px, 배율 125%에서는 줄 높이와 여백이 모두 소수 px가 된다.
    let long = "유탄 스킬의 재사용 대기시간 회복 속도 25% 증가 ".repeat(3);
    let mut menu = ItemMenuWindow::new(vec!["위키".into()]).with_mods(
        (0..4)
            .map(|_| ModRow {
                badge: "접미 T3".into(),
                tier: Some(3),
                text: long.clone().into(),
            })
            .collect(),
    );
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme::new(
            "Malgun Gothic".into(),
            &exile_core::settings::DisplaySettings {
                font_size: 17,
                ..Default::default()
            },
        ))
    });
    let scale = 1.25;
    let (width, height) = app.update(|cx| menu.physical_size(cx, 1920));
    let (_, mut cx) = app.add_window_view(|_, _| menu);
    cx.simulate_scale_factor_change(scale);
    cx.simulate_resize(size(px(width as f32 / scale), px(height as f32 / scale)));
    cx.run_until_parked_with_frame();
    let first = cx.debug_bounds("item-mod-0").unwrap();
    assert!(first.size.height > px(2. * 16.));
    let list = cx.debug_bounds("item-links").unwrap();
    let link = cx.debug_bounds("위키").unwrap();
    let device_px = px(1. / scale);
    assert!(
        link.bottom() <= list.bottom() + device_px,
        "{link:?} {list:?}"
    );
    // 남는 공간은 높이 올림과 배치 반올림만큼이다.
    assert!(
        list.bottom() - link.bottom() < device_px * 4.,
        "{link:?} {list:?}"
    );
}

#[test]
fn external_links_including_craft_of_exile_render_drawn_browser_icon() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app);
    for (index, label) in ["위키(영문): 장비", "PoEDB: 속성 부여", "Craft of Exile"]
        .into_iter()
        .enumerate()
    {
        let row = cx.debug_bounds(label).unwrap();
        let selector: &'static str = format!("item-link-browser-icon-{index}").leak();
        let icon = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{label} 줄에 브라우저 아이콘이 없습니다"));
        assert!(icon.size.width > px(0.) && icon.size.height > px(0.));
        assert!(row.contains(&icon.center()));
    }

    let mut cmd_app = TestAppContext::single();
    set_theme(&mut cmd_app);
    let (_, mut cmd_cx) = cmd_app.add_window_view(|_, _| {
        ItemMenuWindow::new(vec!["/hideout".into()]).without_browser_icons()
    });
    cmd_cx.run_until_parked_with_frame();
    assert!(cmd_cx.debug_bounds("item-link-browser-icon-0").is_none());
}

#[test]
fn notes_are_divided_from_the_links_and_the_window_fits_the_line() {
    use exile_app::ui::theme;

    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let mut menu = ItemMenuWindow::new(vec!["wiki".into(), "trade".into()])
        .with_notes(vec!["에센스 타락 안내".into()]);
    let (width, height) = app.update(|cx| menu.physical_size(cx, 1920));
    let (_, mut cx) = app.add_window_view(|_, _| menu);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(width as f32), px(height as f32)));
    cx.run_until_parked_with_frame();

    let notes = cx.debug_bounds("item-notes").expect("설명 칸");
    let lined = cx.update(|window, _| {
        let bounds = notes.scale(window.scale_factor());
        window.painted_quads().iter().any(|quad| {
            quad.bounds == bounds
                && quad.border_color
                    == gpui::Hsla::from(theme::Palette::of(Default::default()).line)
        })
    });
    assert!(lined, "설명 아래 구분선");
    assert!(notes.bottom() < cx.debug_bounds("wiki").unwrap().top());
    let list = cx.debug_bounds("item-links").unwrap();
    assert!(cx.debug_bounds("trade").unwrap().bottom() <= list.bottom());
}

#[test]
fn item_menu_window_shows_the_last_row_without_scrolling() {
    let long = "영향을 받은 속성이 2개 이상 부여된 아이템에서 속성을 1개 제거합니다. ".repeat(3);
    let labels = || vec!["위키".into(), "PoEDB".into(), "Craft of Exile".into()];
    let mut failures = Vec::new();
    for (font_size, scale) in crate::font_scale_sweep() {
        let stat = |label: &'static str| StatRow {
            label: label.into(),
            value: "1.0".into(),
            q20: None,
            emphasis: false,
        };
        let row = |text: &str| ModRow {
            badge: "접미 T3".into(),
            tier: Some(3),
            text: text.to_owned().into(),
        };
        let full = ItemMenuWindow::new(labels())
            .with_stats(vec![stat("DPS"), stat("품질"), stat("레벨")])
            .with_notes(vec!["안내".into(), long.clone().into()])
            .with_mods(vec![row("생명력 +10"), row(&long), row("저항 +5%")]);
        let comparison = ItemMenuWindow::new(labels()).with_stats(vec![
            StatRow {
                value: "180.8".into(),
                q20: Some("216.9".into()),
                ..stat("물리 DPS")
            },
            stat("레벨"),
        ]);
        let icons = ItemMenuWindow::new(labels()).with_icon_row();
        for (name, mut menu) in [
            ("links", ItemMenuWindow::new(labels())),
            ("full", full),
            ("comparison", comparison),
            ("icons", icons),
        ] {
            let mut app = TestAppContext::single();
            set_theme(&mut app);
            app.update(|cx| cx.global_mut::<Theme>().font_size = font_size);
            let (width, height) = app.update(|cx| menu.physical_size(cx, 1920));
            let (_, mut cx) = app.add_window_view(move |_, _| menu);
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(size(px(width as f32 / scale), px(height as f32 / scale)));
            cx.run_until_parked_with_frame();
            assert_eq!(
                cx.debug_bounds("item-q20-header").is_some(),
                name == "comparison"
            );
            let last = cx.debug_bounds("Craft of Exile").unwrap();
            // 그림 줄은 창 아래 테두리 안쪽, 글자 목록은 스크롤 영역 안쪽에 들어가야 한다.
            let bottom = match cx.debug_bounds("item-menu-scrollbar") {
                Some(view) => f32::from(view.bottom()) * scale,
                None => height as f32 - 1.,
            };
            let over = f32::from(last.bottom()) * scale - bottom;
            if over > 0.01 || (name != "icons" && over < -0.01) {
                failures.push(format!(
                    "font {font_size} scale {scale} {name}: {over}px over"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}: {failures:#?}", failures.len());
}

#[test]
fn travel_captions_identify_the_destination_before_a_click() {
    let mut app = TestAppContext::single();
    set_theme(&mut app);
    let mut menu = ItemMenuWindow::new(vec!["/kingsmarch".into(), "/guild".into()]).with_icon_row();
    let (w, h) = app.update(|cx| menu.physical_size(cx, 640));
    let (_, mut cx) = app.add_window_view(move |_, _| menu);
    cx.simulate_resize(size(px(w as f32), px(h as f32)));
    cx.run_until_parked_with_frame();
    for (cmd, caption) in [("/kingsmarch", "킹스마치"), ("/guild", "길드 은신처")] {
        let cell = cx.debug_bounds(cmd).unwrap();
        let text = cx.debug_bounds(caption).expect(caption);
        assert!(cell.contains(&text.center()) && text.bottom() <= cell.bottom());
    }
}

#[test]
fn travel_list_keeps_captions_without_changing_custom_macros() {
    for (other, travel) in [("/kingsmarch", true), ("/whois Player", false)] {
        let mut app = TestAppContext::single();
        set_theme(&mut app);
        let menu = ItemMenuWindow::new(vec!["/guild".into(), other.into()]).without_browser_icons();
        let (_, mut cx) = app.add_window_view(move |_, _| menu);
        cx.simulate_resize(size(px(280.), px(140.)));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("/guild").is_some());
        assert_eq!(cx.debug_bounds("길드 은신처").is_some(), travel);
    }
}

fn gear_menu(saved: &[(&str, usize)], looked_at: &str) -> ItemMenuWindow {
    use exile_core::{datapack::DataPack, game::Game, gear, item_text};
    let pack = DataPack::load(
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/fixtures/datapack-mini"
        )),
        Game::Poe1,
    )
    .unwrap();
    let ring = |mods: &str| {
        format!(
            "아이템 종류: 반지\n아이템 희귀도: 희귀\n견본 고리\n금 반지\n--------\n\
아이템 레벨: 80\n--------\n{mods}"
        )
    };
    let view = |mods: &str, gear: &gear::SavedGear| {
        let clip = ring(mods);
        let item = item_text::parse(&clip, &pack).unwrap();
        gear::view(&item, &clip, &pack, gear)
    };
    let mut gear = gear::SavedGear::new();
    for &(mods, edit) in saved {
        let view = view(mods, &gear).unwrap();
        assert!(view.edits()[edit].clone().apply(&mut gear));
    }
    ItemMenuWindow::new(vec!["위키".into(), "PoEDB".into()]).with_gear(view(looked_at, &gear))
}

#[test]
fn gear_comparison_fits_above_the_save_row_and_links() {
    const LEFT: (&str, usize) = ("생명력 최대치 +40\n화염 저항 +28%", 0);
    const RIGHT: (&str, usize) = ("생명력 최대치 +70\n힘 +30", 1);
    for (saved, looked_at, rows, width) in [
        (&[][..], "생명력 최대치 +62", 0, 240),
        (&[LEFT], "생명력 최대치 +62", 2, 380),
        (&[LEFT, RIGHT], "생명력 최대치 +62", 3, 380),
        (&[LEFT], "화염 저항 +28%\n생명력 최대치 +40", 0, 380),
        (&[LEFT], LEFT.0, 0, 380),
    ] {
        let mut app = TestAppContext::single();
        set_theme(&mut app);
        let mut menu = gear_menu(saved, looked_at);
        let size_px = app.update(|cx| menu.physical_size(cx, 1920));
        assert_eq!(size_px.0, width);
        let (_, mut cx) = app.add_window_view(|_, _| menu);
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(size_px.0 as f32), px(size_px.1 as f32)));
        cx.run_until_parked_with_frame();
        let shown = ["item-gear-row-0", "item-gear-row-1", "item-gear-row-2"]
            .into_iter()
            .filter(|row| cx.debug_bounds(row).is_some())
            .count();
        assert_eq!(shown, rows, "{saved:?}");
        let save = cx.debug_bounds("item-gear-edit").unwrap();
        assert_eq!(cx.debug_bounds("item-gear").is_some(), !saved.is_empty());
        if let Some(gear) = cx.debug_bounds("item-gear") {
            assert!(gear.bottom() <= save.top());
        }
        let last = cx.debug_bounds("PoEDB").unwrap();
        assert!(save.bottom() <= cx.debug_bounds("위키").unwrap().top());
        assert!(last.bottom() <= px(size_px.1 as f32));
    }
}

#[test]
fn gear_edits_are_picked_after_the_links() {
    const SAVED: (&str, usize) = ("생명력 최대치 +40", 1);
    for (saved, looked_at, clicks) in [
        (
            &[][..],
            "생명력 최대치 +62",
            &[("item-gear-오른쪽", 3), ("item-gear-왼쪽", 2), ("위키", 0)][..],
        ),
        (&[SAVED], SAVED.0, &[("item-gear-edit", 2)]),
    ] {
        let mut app = TestAppContext::single();
        set_theme(&mut app);
        let (view, mut cx) = app.add_window_view(|_, _| gear_menu(saved, looked_at));
        cx.run_until_parked_with_frame();
        let picks = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&picks);
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if let ItemMenuEvent::Picked(index) = *event {
                    received.borrow_mut().push(index);
                }
            })
        });
        for &(target, index) in clicks {
            let center = cx.debug_bounds(target).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            assert_eq!(picks.borrow_mut().pop(), Some(index), "{target}");
        }
    }
}
