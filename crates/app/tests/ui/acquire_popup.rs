use exile_app::{
    omni::{PasteState, ShownPurchase},
    paste::PasteOutcome,
    session::{NoticeLevel, Session},
    slots::SlotBank,
    ui::{
        DebugState, SessionModel,
        acquire_popup::{AcquireView, Input, popup_rect},
        theme::Theme,
    },
};
use exile_core::{
    datapack::{Classes, DataPack},
    geometry::{PhysicalPoint, PhysicalRect},
    guide::{guide_files_in, read_guide_files},
    ids::{AreaId, StepId},
    log::LogEvent,
    progress::StepPos,
    settings::{Hotkey, Settings},
    state::{Loaded, PobRaw, SlotState},
};
use gpui::{
    AppContext, Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

fn fixture(act: u8) -> Session {
    fixture_with(act, "1_1_town", None)
}

fn fixture_with(act: u8, last_area: &str, target_level: Option<u32>) -> Session {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut pack =
        DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap();
    if target_level.is_some() {
        pack.gems
            .get_mut(&"Metadata/Items/Gems/SkillGemArcanistBrand".into())
            .unwrap()
            .color = exile_core::datapack::GemColor::Int;
    }
    pack.quest_rewards.offers.clear();
    let catalog = &mut *pack;
    let vendor = catalog.vendor.as_mut().unwrap();
    let mut offer = vendor.rewards[0].clone();
    offer.classes = Classes::All;
    vendor.rewards.clear();
    let mut raw = String::from(
        "<PathOfBuilding><Build className=\"Ranger\"/><Skills><SkillSet id=\"1\"><Skill>",
    );
    for (i, (id, _)) in catalog.gems.iter().take(12).enumerate() {
        let name = format!("Synthetic Purchase Pattern Number {i}");
        catalog.names.gems.get_mut(id).unwrap().en.clone_from(&name);
        if let Some(level) =
            target_level.filter(|_| id.as_str() == "Metadata/Items/Gems/SkillGemArcanistBrand")
        {
            raw.push_str(&format!("<Gem nameSpec=\"{name}\" level=\"{level}\"/>"));
        } else {
            raw.push_str(&format!("<Gem nameSpec=\"{name}\"/>"));
        }
        offer.gem = id.clone();
        offer.act = 2;
        vendor.rewards.push(offer.clone());
        if i == 0 {
            offer.act = 1;
            vendor.rewards.push(offer.clone());
        }
    }
    raw.push_str("</Skill></SkillSet></Skills></PathOfBuilding>");
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let pos = StepPos {
        act,
        step: StepId(format!("a{act}-001")),
    };
    let active = SlotState {
        progress: exile_core::progress::Progress {
            display: pos.clone(),
            max: pos,
            last_area: Some(AreaId::from(last_area)),
            last_manual_at: None,
        },
        pob: Some(PobRaw {
            raw,
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..Default::default()
    };
    let load = |value| Loaded {
        value,
        writable: true,
        notices: vec![],
    };
    let bank = SlotBank::new(
        [(1, load(active)), (2, load(SlotState::default()))].into(),
        1,
        &pack,
        &guide,
    )
    .unwrap();
    Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap()
}
fn done(id: u64) -> PasteOutcome {
    PasteOutcome::Done { id, restored: true }
}

fn shown(id: u64) -> ShownPurchase {
    ShownPurchase::present(id, || true, |visible| visible).unwrap()
}

#[test]
fn hidden_preparation_does_not_save_until_first_show() {
    use exile_app::omni::{self, MenuState};
    use exile_platform::hook::HookEvent;
    let mut session = fixture(2);
    let mut paste = PasteState::default();
    let id = paste.purchase(&session).unwrap().id;
    paste.complete(done(id), &session, true);
    let mut menu = MenuState::default();
    omni::on_hook_event(
        &mut menu,
        &mut paste,
        HookEvent::Foreground(false),
        &exile_core::search_strings::SearchStrings { lists: vec![] },
        false,
    );
    assert!(
        paste.popup.is_some(),
        "the prepared window survives focus loss"
    );
    let mut visible = false;
    let not_shown = ShownPurchase::present(
        id,
        || false,
        |value| {
            visible = value;
            true
        },
    );
    assert!(!visible && not_shown.is_none());
    assert!(ShownPurchase::present(id, || true, |_| false).is_none());
    let foreground = std::cell::Cell::new(true);
    let interrupted = ShownPurchase::present(
        id,
        || foreground.get(),
        |value| {
            visible = value;
            foreground.set(false);
            true
        },
    );
    assert!(!visible && interrupted.is_none());
    assert!(session.active_state().acquired.is_empty());
    assert!(session.take_slot_saves().is_empty());
    assert!(
        !paste.toggle(&mut session, id, 0).unwrap(),
        "a hidden row is not interactive"
    );
    foreground.set(true);
    let display = ShownPurchase::present(
        id,
        || foreground.get(),
        |value| {
            visible = value;
            true
        },
    )
    .unwrap();
    assert!(visible);
    assert!(paste.popup_shown(&mut session, display).unwrap());
    assert_eq!(session.active_state().acquired.len(), 12);
    assert_eq!(session.take_slot_saves().len(), 1);
    assert!(paste.toggle(&mut session, id, 0).unwrap());
    assert_eq!(session.take_slot_saves().len(), 1);
    assert!(!paste.popup_shown(&mut session, shown(id)).unwrap());
    assert!(session.take_slot_saves().is_empty());
    assert_eq!(
        session.active_state().acquired.len(),
        11,
        "reshow preserves the correction"
    );
}
#[test]
fn auto_check_keeps_its_wheel_snapshot() {
    let mut session = fixture(2);
    let mut paste = PasteState::default();
    let request = paste.purchase(&session).unwrap();
    assert!(session.active_state().acquired.is_empty() && paste.popup.is_none());
    paste.complete(done(request.id), &session, true);
    paste.popup_shown(&mut session, shown(request.id)).unwrap();
    let popup = paste.popup.as_ref().unwrap();
    assert_eq!(popup.rows.len(), 12);
    assert_eq!(popup.rows[11].original_act, 1);
    let last = popup.rows[11].gem.clone();
    let save = session.take_slot_saves().pop().unwrap();
    assert_eq!(
        save.bytes,
        exile_core::state::to_json_bytes(session.active_state())
    );
    assert_eq!(session.active_state().acquired.len(), 12);
    assert!(paste.toggle(&mut session, request.id, 11).unwrap());
    assert!(!session.active_state().acquired.contains(&last));
    assert!(!paste.toggle(&mut session, request.id + 1, 0).unwrap());
    let next = paste.step(false).unwrap().unwrap();
    assert_ne!(request.text, next.text);
    assert!(paste.popup.is_none());
    paste.complete(done(next.id), &session, true);
    assert!(paste.popup.is_none());
    assert_eq!(session.active_state().acquired.len(), 11);
}
#[test]
fn reopened_hideout_requires_manual_gem_checks_in_act_two() {
    let mut session = fixture_with(2, "HideoutFelled", None);
    let mut paste = PasteState::default();
    let id = paste.purchase(&session).unwrap().id;
    paste.complete(done(id), &session, true);
    paste.popup_shown(&mut session, shown(id)).unwrap();
    assert!(
        session.active_state().acquired.is_empty(),
        "은신처에서 앱을 다시 켠 뒤 릴리 목록을 열기만 했는데 젬 {}개가 획득 처리됨",
        session.active_state().acquired.len()
    );
    assert!(paste.toggle(&mut session, id, 0).unwrap());
    assert_eq!(session.active_state().acquired.len(), 1);
}

#[test]
fn first_act_waits_for_confirmation_and_empty_purchase_only_informs() {
    let mut session = fixture(1);
    let mut paste = PasteState::default();
    let request = paste.purchase(&session).unwrap();
    paste.complete(done(request.id), &session, true);
    paste.popup_shown(&mut session, shown(request.id)).unwrap();
    assert!(session.active_state().acquired.is_empty());
    assert!(paste.toggle(&mut session, request.id, 0).unwrap());
    let notice = paste.purchase(&session).err().flatten().unwrap();
    assert_eq!(notice.level, NoticeLevel::Info);
    assert!(paste.pending_id().is_none());
    assert_eq!(session.active_state().acquired.len(), 1);
}
#[test]
fn stale_completion_does_not_mark_acquired() {
    for case in 0..5 {
        let mut session = fixture(2);
        let mut paste = PasteState::default();
        let id = paste.purchase(&session).unwrap().id;
        match case {
            0 => session.select_slot(2).unwrap(),
            1 => {
                paste.purchase(&session).unwrap();
            }
            2 => session.apply_log(
                &LogEvent::AreaGenerated {
                    area: AreaId::from("1_2_town"),
                    level: 1,
                    seed: None,
                },
                10,
            ),
            _ => {}
        }
        paste.complete(
            if case == 3 {
                PasteOutcome::ModifiersHeld { id }
            } else {
                done(id)
            },
            &session,
            case != 4,
        );
        assert!(paste.popup.is_none() && paste.wheel.is_none());
        assert!(session.slot_state(1).unwrap().acquired.is_empty());
        assert!(session.slot_state(2).unwrap().acquired.is_empty());
    }
}
#[test]
fn popup_fits_or_scrolls_and_restores_position_not_stale_dimensions() {
    let client = PhysicalRect {
        x: -1000,
        y: 100,
        width: 800,
        height: 600,
    };
    let small = popup_rect(client, 200, 80, None);
    assert_eq!(
        (small.x, small.y, small.width, small.height),
        (-700, 190, 200, 80)
    );
    let saved = PhysicalRect {
        x: -50,
        y: 800,
        ..small
    };
    let large = popup_rect(client, 300, 601, Some(saved));
    assert_eq!((large.x, large.height), (-500, 584));
    assert!(large.y >= 100 && large.y + 584 <= 700);
    assert_eq!(popup_rect(client, 200, 600, None).height, 600);
}

fn open_acquire_view(
    app: &mut TestAppContext,
    measured: Rc<Cell<(u32, u32)>>,
    input: impl Fn(u64, Input) + 'static,
) -> (u64, VisualTestContext) {
    let (paste, _, _, cx) = open_purchase(app, fixture(2), 240, measured, input);
    (paste.popup.unwrap().generation, cx)
}

fn open_purchase(
    app: &mut TestAppContext,
    mut session: Session,
    width: u32,
    measured: Rc<Cell<(u32, u32)>>,
    input: impl Fn(u64, Input) + 'static,
) -> (
    PasteState,
    Entity<SessionModel>,
    Entity<AcquireView>,
    VisualTestContext,
) {
    let mut paste = PasteState::default();
    let id = paste.purchase(&session).unwrap().id;
    paste.complete(done(id), &session, true);
    paste.popup_shown(&mut session, shown(id)).unwrap();
    let purchase = paste.popup.clone().unwrap();
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|_, cx| {
        AcquireView::new(model.clone(), purchase, width, measured, Rc::new(input), cx)
    });
    cx.simulate_resize(size(px(width as f32), px(100.)));
    cx.run_until_parked_with_frame();
    (paste, model, view, cx)
}

#[test]
fn reserved_hold_digits_hide_only_their_keycaps_and_keep_row_clicks() {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&events);
    let (_, _, view, ref mut cx) =
        open_purchase(&mut app, fixture(2), 240, Rc::default(), move |_, input| {
            captured.borrow_mut().push(input);
        });
    cx.simulate_resize(size(px(240.), px(600.)));
    let mut settings = Settings::default();
    settings.hotkeys.zone_layout = Some(Hotkey::parse("5").unwrap());
    settings.hotkeys.toggle_settings = Some(Hotkey::parse("6").unwrap());
    settings.hotkeys.guide_hint = Some(Hotkey::parse("7").unwrap());
    view.update(cx, |view, cx| view.set_hold_keys(&settings, cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("purchase-key-4").is_some());
    assert!(cx.debug_bounds("purchase-key-5").is_none());
    assert!(cx.debug_bounds("purchase-key-7").is_none());
    assert!(cx.debug_bounds("purchase-key-9").is_some());
    let fifth = cx.debug_bounds("purchase-row-4").unwrap();
    let sixth = cx.debug_bounds("purchase-row-5").unwrap();
    let six = cx.debug_bounds("purchase-key-6").unwrap();
    assert!(sixth.contains(&six.center()));
    cx.simulate_click(fifth.center(), Modifiers::default());
    assert!(matches!(&events.borrow()[..], [Input::Toggle(4)]));

    settings.hotkeys.zone_layout = Some(Hotkey::parse("Ctrl+5").unwrap());
    view.update(cx, |view, cx| view.set_hold_keys(&settings, cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("purchase-key-5").is_some());
    assert!(cx.debug_bounds("purchase-key-7").is_none());

    settings.guide.enabled = false;
    settings.hotkeys.zone_layout = Some(Hotkey::parse("5").unwrap());
    view.update(cx, |view, cx| view.set_hold_keys(&settings, cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("purchase-key-5").is_some());
    assert!(cx.debug_bounds("purchase-key-7").is_none());

    settings.hold_view.notepad = false;
    settings.hold_view.alarm = false;
    settings.hold_view.map_info = false;
    settings.hold_view.map_tracker = false;
    view.update(cx, |view, cx| view.set_hold_keys(&settings, cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("purchase-key-7").is_some());
}

#[test]
fn first_act_acquire_header_starts_at_zero_and_reflects_a_checked_row() {
    let mut app = TestAppContext::single();
    let (paste, model, view, mut cx) =
        open_purchase(&mut app, fixture(1), 240, Rc::default(), |_, _| {});
    let id = paste.popup.as_ref().unwrap().generation;
    assert!(cx.debug_bounds("acquire-header-count:0/1").is_some());
    cx.update(|_, cx| {
        assert!(model.update(cx, |model, _| {
            paste.toggle(&mut model.session, id, 0).unwrap()
        }));
        view.update(cx, |view, cx| view.toggle_row(0, cx));
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("acquire-header-count:0/1").is_none());
    assert!(cx.debug_bounds("acquire-header-count:1/1").is_some());
}

#[test]
fn scrolling_keeps_row_click_targets_and_fixed_top_controls() {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&events);
    let measured = Rc::new(Cell::new((0, 0)));
    let (id, mut cx) = open_acquire_view(&mut app, Rc::clone(&measured), move |id, input| {
        captured.borrow_mut().push((id, input));
    });
    assert!(measured.get().1 > 100);
    let first = cx.debug_bounds("purchase-row-0").unwrap();
    let close = cx.debug_bounds("purchase-close").unwrap();
    let count = cx.debug_bounds("acquire-header-count:12/12").unwrap();
    assert!(count.right() < close.left());
    assert!(close.bottom() <= first.top());
    assert!((count.center().y - close.center().y).as_f32().abs() <= 1.);
    let first = first.center();
    cx.simulate_click(first, Default::default());
    cx.simulate_event(ScrollEvent {
        position: first,
        delta: ScrollDelta::Pixels(point(px(0.), px(-1000.))),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    let last = cx.debug_bounds("purchase-row-11").unwrap().center();
    assert!(last.y < px(100.) && last.y > px(0.));
    cx.simulate_click(last, Default::default());
    assert_eq!(cx.debug_bounds("purchase-close").unwrap(), close);
    assert_eq!(
        cx.debug_bounds("acquire-header-count:12/12").unwrap(),
        count
    );
    cx.simulate_click(close.center(), Default::default());
    cx.run_until_parked();
    assert!(
        matches!(&events.borrow()[..],[(a,Input::Toggle(0)),(b,Input::Toggle(11)),(c,Input::Close)] if [*a,*b,*c]==[id;3]),
        "events={:?}",
        events.borrow()
    );
}

#[test]
fn narrow_acquire_header_shows_the_full_count_while_scrolling_and_toggling() {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&events);
    let measured = Rc::new(Cell::new((0, 0)));
    let width = 184;
    let (paste, model, view, ref mut cx) = open_purchase(
        &mut app,
        fixture(2),
        width,
        Rc::clone(&measured),
        move |id, input| captured.borrow_mut().push((id, input)),
    );
    let purchase = paste.popup.as_ref().unwrap();
    let id = purchase.generation;
    assert_eq!(purchase.rows[11].original_act, 1);
    let list = cx.debug_bounds("purchase-scroll").unwrap();
    let count = cx.debug_bounds("acquire-header-count:12/12").unwrap();
    let track = cx.debug_bounds("acquire-scrollbar").unwrap();
    assert_eq!(track.top(), list.top());
    assert_eq!(track.bottom(), list.bottom());
    let close = cx.debug_bounds("purchase-close").unwrap();
    let last = "purchase-row-11";
    let is_visible = |cx: &mut VisualTestContext| {
        cx.debug_bounds(last)
            .is_some_and(|row| list.contains(&row.center()))
    };
    assert!(count.left() >= px(0.) && count.right() <= close.left());
    assert!(close.right() <= px(width as f32));
    assert!(count.bottom() <= list.top() && close.bottom() <= list.top());
    assert!(!is_visible(cx));

    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert!(is_visible(cx));
    assert_eq!(
        cx.debug_bounds("acquire-header-count:12/12").unwrap(),
        count
    );
    assert_eq!(cx.debug_bounds("acquire-scrollbar"), Some(track));
    let at_bottom = cx.debug_bounds(last).unwrap();
    let target = at_bottom.center();
    let modifiers = Modifiers::default();
    for (down_button, up_button) in [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ] {
        cx.simulate_mouse_down(target, down_button, modifiers);
        cx.simulate_mouse_up(target, up_button, modifiers);
        cx.run_until_parked_with_frame();
        assert!(events.borrow().is_empty());
        assert_eq!(
            cx.debug_bounds("acquire-header-count:12/12").unwrap(),
            count
        );
    }
    cx.simulate_click(target, modifiers);
    cx.run_until_parked();
    let events = events.borrow();
    let &[(generation, Input::Toggle(row))] = events.as_slice() else {
        panic!("expected one row toggle");
    };
    assert_eq!((generation, row), (id, 11));

    let toggle = |cx: &mut VisualTestContext, generation, row| {
        cx.update(|_, cx| {
            let accepted = model.update(cx, |model, _| {
                paste.toggle(&mut model.session, generation, row).unwrap()
            });
            if accepted {
                view.update(cx, |view, cx| view.toggle_row(row, cx));
            }
            accepted
        })
    };
    assert!(toggle(cx, generation, row));
    assert!(!toggle(cx, id + 1, 0));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("acquire-header-count:11/12").is_some());
    assert!(cx.debug_bounds("acquire-header-count:12/12").is_none());
    assert_eq!(cx.debug_bounds(last).unwrap(), at_bottom);

    let first = cx.debug_bounds("purchase-row-0").unwrap();
    assert!(!list.contains(&first.center()));
    assert!(toggle(cx, id, 0));
    cx.run_until_parked_with_frame();
    let count = cx.debug_bounds("acquire-header-count:10/12").unwrap();
    assert_eq!(cx.debug_bounds(last).unwrap(), at_bottom);
    cx.simulate_click(point(track.center().x, track.top() + px(1.)), modifiers);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(last).unwrap().top() > at_bottom.top());
    assert_eq!(
        cx.debug_bounds("acquire-header-count:10/12").unwrap(),
        count
    );

    let (width, height) = measured.get();
    cx.simulate_resize(size(px(width as f32), px(height as f32)));
    cx.run_until_parked_with_frame();
    let list = cx.debug_bounds("purchase-scroll").unwrap();
    assert_eq!(cx.debug_bounds("purchase-row-0").unwrap().top(), list.top());
    assert!(cx.debug_bounds(last).unwrap().bottom() <= list.bottom());
}

#[test]
fn purchase_row_and_close_require_left_down_and_left_up() {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&events);
    let (id, mut cx) = open_acquire_view(&mut app, Rc::default(), move |id, input| {
        captured.borrow_mut().push((id, input));
    });
    let modifiers = Modifiers::default();
    for selector in ["purchase-row-0", "purchase-close"] {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        assert!(events.borrow().is_empty());
        cx.simulate_click(center, modifiers);
        let received = events.borrow_mut().pop();
        match selector {
            "purchase-row-0" => {
                assert!(
                    matches!(received, Some((generation, Input::Toggle(0))) if generation == id)
                );
            }
            _ => assert!(matches!(received, Some((generation, Input::Close)) if generation == id)),
        }
        assert!(events.borrow().is_empty());
    }
}

#[test]
fn foreground_loss_hides_without_losing_the_list_and_region_entry_closes_it() {
    use exile_app::omni::{self, MenuState};
    use exile_platform::hook::HookEvent;
    let mut session = fixture(1);
    let mut paste = PasteState::default();
    let request = paste.purchase(&session).unwrap();
    paste.complete(done(request.id), &session, true);
    paste.popup_shown(&mut session, shown(request.id)).unwrap();
    let mut menu = MenuState::default();
    let search = exile_core::search_strings::SearchStrings { lists: vec![] };
    for foreground in [false, true] {
        omni::on_hook_event(
            &mut menu,
            &mut paste,
            HookEvent::Foreground(foreground),
            &search,
            false,
        );
        let shown = exile_app::app::panel_visibility(exile_app::app::PanelVisibilityInput {
            attached: true,
            foreground,
            guide_open: true,
            acquire_open: paste.popup.is_some(),
            ..Default::default()
        });
        assert_eq!(shown.acquire, foreground);
    }
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: AreaId::from("1_1_2"),
            level: 1,
            seed: None,
        },
        40,
    );
    paste.sync_popup(&session);
    assert!(paste.popup.is_none());
    assert!(!paste.toggle(&mut session, request.id, 0).unwrap());
    assert!(session.active_state().acquired.is_empty());
}

#[test]
fn switching_away_and_back_invalidates_the_request_even_in_the_same_act() {
    let mut session = fixture(2);
    let mut paste = PasteState::default();
    let request = paste.purchase(&session).unwrap();
    session.select_slot(2).unwrap();
    session.select_slot(1).unwrap();
    paste.complete(done(request.id), &session, true);
    assert!(
        session.active_state().acquired.is_empty()
            && paste.popup.is_none()
            && paste.wheel.is_none()
    );
}

#[test]
fn acquire_view_distinguishes_the_same_gems_base_and_pob_target_levels() {
    for (level, selector) in [
        (7, "gem-attributes-Lv. 요구/젬 목표: 지 38/7"),
        (19, "gem-attributes-Lv. 요구/젬 목표: 지 38/19"),
    ] {
        let mut app = TestAppContext::single();
        let (_, _, _, mut cx) = open_purchase(
            &mut app,
            fixture_with(2, "1_1_town", Some(level)),
            240,
            Rc::default(),
            |_, _| {},
        );
        assert!(cx.debug_bounds(selector).is_some());
    }
}

#[test]
fn the_popup_shows_a_grip_and_pressing_it_starts_one_drag() {
    let mut app = TestAppContext::single();
    let drags = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&drags);
    let (_, ref mut cx) = open_acquire_view(&mut app, Rc::default(), move |_, input| {
        if let Input::Drag(press) = input {
            captured.borrow_mut().push(press.point);
        }
    });
    let grip = cx.debug_bounds("purchase-grip").expect("끌기 손잡이");
    let fills = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let scaled = grip.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.bounds == scaled)
                .filter_map(|quad| quad.background.as_solid())
                .collect::<Vec<_>>()
        })
    };
    let rest = fills(cx);
    cx.simulate_mouse_move(grip.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_ne!(fills(cx), rest, "커서를 올리면 손잡이 바탕이 보인다");
    cx.simulate_mouse_down(grip.center(), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let expected = cx.update(|window, _| {
        let p = window.bounds().origin + grip.center();
        let scale = window.scale_factor();
        PhysicalPoint {
            x: (f32::from(p.x) * scale).round() as i32,
            y: (f32::from(p.y) * scale).round() as i32,
        }
    });
    assert_eq!(&*drags.borrow(), &[expected]);
}
