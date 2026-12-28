use std::{cell::RefCell, collections::BTreeMap, future, path::PathBuf, rc::Rc, sync::Arc};

use exile_app::app::ImportOrigin;
use exile_app::{
    app::{
        PanelVisibility, PanelVisibilityInput, SlotOverlay, panel_visibility, read_slot_clipboard,
    },
    omni::{MenuRequest, MenuState, PasteState},
    session::Session,
    slots::{ImportTarget, ImportedPob, SlotBank},
    ui::{
        DebugState, SessionModel,
        guide_select::{GuideSelect, GuideSelectEvent},
    },
};
use exile_core::{
    datapack::DataPack,
    guide::{guide_files_in, read_guide_files},
    pob,
    search_strings::{Entry, EntryBody, List, SearchStrings},
    settings::Settings,
    state::{Loaded, PobRaw, SlotState, initial_skill_selection},
};
use futures::{FutureExt as _, StreamExt as _, channel::oneshot};
use gpui::{
    AppContext as _, Modifiers, MouseButton, TestAppContext, VisualTestContext, WindowVisibility,
    point, px, size,
};

const XML: &str = r#"<PathOfBuilding>
  <Build className="Witch"/>
  <Skills activeSkillSet="7">
    <SkillSet id="40" title="First in document"/>
    <SkillSet id="7" title="Second in document"/>
  </Skills>
</PathOfBuilding>"#;

fn fixture(loaded: BTreeMap<u8, Loaded<SlotState>>) -> (Session, Arc<DataPack>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(
        DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap(),
    );
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(loaded, 1, &pack, &guide).unwrap();
    (
        Session::new(pack.clone(), guide, bank, &Settings::default()).unwrap(),
        pack,
    )
}

fn imported(raw: &str, pack: &DataPack) -> ImportedPob {
    ImportedPob::parse(raw.into(), pack).unwrap()
}

fn named_slot(name: &str, writable: bool) -> Loaded<SlotState> {
    Loaded {
        value: SlotState {
            character_name: name.into(),
            ..SlotState::default()
        },
        writable,
        notices: Vec::new(),
    }
}

#[test]
fn slot_rows_are_one_to_nine_in_order() {
    let (session, _) = fixture(BTreeMap::from([
        (1, named_slot("Synthetic Slot One", true)),
        (8, named_slot("Synthetic Slot Eight", true)),
    ]));
    let rows = session.slot_summaries();
    assert_eq!(rows[0].label, "Synthetic Slot One");
    assert_eq!(rows[7].label, "Synthetic Slot Eight");
    let guide = session.guide_slot_summaries();
    assert_eq!(guide[0].label, "— | 1막");
    assert_eq!(guide[7].label, "— | 1막");
    assert_eq!(guide[0].title, "Synthetic Slot One");
    assert_eq!(
        rows.iter().map(|row| row.number).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.occupied)
            .map(|row| row.number)
            .collect::<Vec<_>>(),
        [1, 8]
    );
}

#[test]
fn empty_or_reserved_slot_cannot_be_selected() {
    let (mut session, pack) = fixture(BTreeMap::new());
    let token = session.begin_import(ImportTarget::New).unwrap();
    assert_eq!(token.slot, 2);
    for row in &session.slot_summaries()[1..3] {
        assert!(!row.occupied);
        assert_eq!(row.delete_action, None);
        assert!(session.select_slot(row.number).is_err());
    }
    assert_eq!(session.active_slot(), 1);
    assert!(session.finish_import(token, Ok(imported(XML, &pack)), "synthetic"));
    assert!(session.slot_summaries()[1].occupied);
}

fn picker_model(app: &mut TestAppContext, session: Session) -> gpui::Entity<SessionModel> {
    app.update(|cx| {
        cx.set_global(exile_app::ui::theme::Theme::new(
            "Malgun Gothic".into(),
            &Default::default(),
        ))
    });
    app.new(|_| SessionModel {
        session,
        debug: DebugState {
            game_foreground: true,
            ..Default::default()
        },
        force_redraw: false,
    })
}

#[test]
fn guide_select_explains_the_pause_until_a_slot_is_chosen() {
    let (session, _) = fixture(
        [
            (1, named_slot("견본하나", true)),
            (2, named_slot("견본둘", true)),
        ]
        .into(),
    );
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (view, ref mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let mut events = cx.events(&view);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-select-paused").is_none());
    model.update(cx, |model, cx| {
        model.session.apply_log(
            &exile_core::log::LogEvent::AreaGenerated {
                area: "1_1_1".into(),
                level: 1,
                seed: None,
            },
            0,
        );
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let banner = cx
        .debug_bounds("guide-select-paused")
        .expect("가이드 일시정지 안내");
    assert!(banner.bottom() <= cx.debug_bounds("guide-slot-1").unwrap().top());
    let hint = cx.debug_bounds("overlay-message-text").unwrap();
    assert!(hint.top() >= cx.debug_bounds("guide-slot-2").unwrap().bottom());
    assert!(hint.bottom() <= cx.debug_bounds("guide-add").unwrap().top());
    assert!(cx.debug_bounds("guide-slot-1-active").is_some());
    assert!(cx.debug_bounds("guide-slot-2-active").is_none());

    let next = cx.debug_bounds("guide-slot-2").unwrap().center();
    cx.simulate_click(next, Modifiers::default());
    assert_eq!(
        events.next().now_or_never().flatten(),
        Some(GuideSelectEvent::Select(2))
    );
    model.update(cx, |model, cx| {
        model.session.select_slot(2).unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-select-paused").is_none());
    assert!(cx.debug_bounds("overlay-message-text").is_none());
    assert!(cx.debug_bounds("guide-slot-1-active").is_none());
    assert!(cx.debug_bounds("guide-slot-2-active").is_some());
}

#[test]
fn guide_select_lists_occupied_slots_and_targets_the_first_vacancy() {
    let (session, _) = fixture([(1, named_slot("", true)), (8, named_slot("", true))].into());
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &GuideSelectEvent, _| {
            received.borrow_mut().push(*event)
        })
    });
    assert!(cx.debug_bounds("guide-slot-2").is_none());
    for (clicks_before, selector) in ["guide-slot-8", "guide-add", "guide-import", "guide-close"]
        .into_iter()
        .enumerate()
    {
        let pos = cx.debug_bounds(selector).unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(pos, MouseButton::Left, modifiers);
        cx.simulate_mouse_down(pos, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(pos, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(pos, MouseButton::Left, modifiers);
        assert_eq!(events.borrow().len(), clicks_before, "{selector}");
        cx.simulate_click(pos, modifiers);
    }
    assert_eq!(
        *events.borrow(),
        [
            GuideSelectEvent::Select(8),
            GuideSelectEvent::Add,
            GuideSelectEvent::Import,
            GuideSelectEvent::Close
        ]
    );
    model.update(&mut cx, |m, _| {
        assert_eq!(m.session.begin_import(ImportTarget::New).unwrap().slot, 2)
    });
}

const BUILD_XML: &str = r#"<PathOfBuilding>
  <Build className="Witch" ascendClassName="Elementalist" mainSocketGroup="1"/>
  <Skills activeSkillSet="1">
    <SkillSet id="1"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet>
  </Skills>
</PathOfBuilding>"#;

fn build_slot(
    guide_name: &str,
    character: &str,
    level: Option<u32>,
    league: Option<&str>,
) -> Loaded<SlotState> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap();
    let parsed = pob::parse(BUILD_XML, &pack).unwrap();
    let mut slot = named_slot(character, true);
    slot.value.guide_name = guide_name.into();
    slot.value.last_level = level;
    slot.value.last_league = league.map(Into::into);
    slot.value.pob = Some(PobRaw {
        raw: BUILD_XML.into(),
        imported_at: "synthetic".into(),
    });
    slot.value.skill_set_selection = initial_skill_selection(&parsed);
    slot
}

#[test]
fn guide_select_marks_read_only_slots_without_claiming_missing_data() {
    let mut populated = build_slot("Synthetic Guide", "Synthetic Runner", Some(12), None);
    populated.writable = false;
    let (session, _) = fixture(
        [
            (1, named_slot("", true)),
            (2, named_slot("", false)),
            (3, populated),
        ]
        .into(),
    );
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = events.clone();
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &GuideSelectEvent, _| {
            received.borrow_mut().push(*event)
        })
    });
    cx.run_until_parked_with_frame();
    for id in [
        "guide-slot-1-no-pob",
        "guide-slot-1-no-character",
        "guide-slot-2-read-only",
        "guide-slot-3-read-only",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    for id in [
        "guide-slot-1-read-only",
        "guide-slot-2-no-pob",
        "guide-slot-2-no-character",
        "guide-slot-3-no-pob",
        "guide-slot-1-collision",
        "guide-slot-2-collision",
    ] {
        assert!(cx.debug_bounds(id).is_none(), "{id}");
    }
    assert!(cx.debug_bounds("guide-slot-3-character").is_some());
    let pos = cx.debug_bounds("guide-slot-2").unwrap().center();
    cx.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(pos, MouseButton::Left, Modifiers::default());
    assert_eq!(*events.borrow(), [GuideSelectEvent::Select(2)]);
}

#[test]
fn guide_select_distinguishes_invalid_saved_pob_from_absence() {
    let mut invalid = named_slot("", true);
    invalid.value.pob = Some(PobRaw {
        raw: "synthetic invalid export".into(),
        imported_at: "synthetic".into(),
    });
    let (session, _) = fixture(
        [
            (1, named_slot("", true)),
            (2, invalid),
            (3, build_slot("", "", None, None)),
        ]
        .into(),
    );
    assert_eq!(session.raw_pob(2), Some("synthetic invalid export"));
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (_view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-slot-2-pob-error").is_some());
    assert!(cx.debug_bounds("guide-slot-1-no-pob").is_some());
    for id in [
        "guide-slot-1-pob-error",
        "guide-slot-2-no-pob",
        "guide-slot-3-no-pob",
        "guide-slot-3-pob-error",
    ] {
        assert!(cx.debug_bounds(id).is_none(), "{id}");
    }
}

#[test]
fn guide_select_rows_name_the_build_then_the_character() {
    let mut tracked = named_slot("Synthetic Tracked", true);
    tracked.value.last_level = Some(12);
    let (session, _) = fixture(
        [
            (
                1,
                build_slot("", "Synthetic Runner", Some(31), Some("3.27")),
            ),
            (2, build_slot("Synthetic Guide", "", None, None)),
            (3, tracked),
            (4, named_slot("", true)),
        ]
        .into(),
    );
    let guide = session.guide_slot_summaries();
    assert_eq!(
        guide[..4]
            .iter()
            .map(|row| (
                row.title.as_str(),
                row.character.as_deref(),
                row.level,
                row.has_pob,
                row.league.as_deref(),
            ))
            .collect::<Vec<_>>(),
        [
            (
                "화염구 엘리멘탈리스트",
                Some("Synthetic Runner"),
                Some(31),
                true,
                Some("3.27")
            ),
            ("Synthetic Guide", None, None, true, None),
            (
                "Synthetic Tracked",
                Some("Synthetic Tracked"),
                Some(12),
                false,
                None
            ),
            ("이름 없음", None, None, false, None),
        ]
    );
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(exile_app::ui::theme::Theme::new(
            "Malgun Gothic".into(),
            &Default::default(),
        ))
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (_view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    cx.run_until_parked_with_frame();
    // A slot without a PoB is titled by its character, so line two shows only the level.
    for shown in [
        "guide-slot-1-title",
        "guide-slot-1-character",
        "guide-slot-1-level",
        "guide-slot-1-league",
        "guide-slot-2-no-character",
        "guide-slot-3-no-pob",
        "guide-slot-3-level",
        "guide-slot-4-no-pob",
        "guide-slot-4-no-character",
    ] {
        assert!(cx.debug_bounds(shown).is_some(), "{shown}");
    }
    for hidden in [
        "guide-slot-1-no-pob",
        "guide-slot-1-no-character",
        "guide-slot-2-no-pob",
        "guide-slot-2-level",
        "guide-slot-2-league",
        "guide-slot-3-character",
        "guide-slot-3-no-character",
        "guide-slot-4-level",
    ] {
        assert!(cx.debug_bounds(hidden).is_none(), "{hidden}");
    }
}

#[test]
fn guide_select_marks_only_indistinguishable_builds_and_keeps_their_click_targets() {
    const TITLE: &str = "시즌 시작용 원소 과부하 화염구 엘리멘탈리스트 빌드";
    let mut no_pob = named_slot("", true);
    no_pob.value.guide_name = TITLE.into();
    let bound = |name, level, league| build_slot(TITLE, name, Some(level), Some(league));
    let (mut session, _) = fixture(
        [
            (1, build_slot("Unique", "", None, None)),
            (4, build_slot(TITLE, "", None, None)),
            (5, no_pob),
            (6, bound("Other Runner", 31, "One")),
            (7, bound("Synthetic Runner", 31, "One")),
            (8, bound("Synthetic Runner", 64, "One")),
            (9, bound("Synthetic Runner", 31, "Two")),
        ]
        .into(),
    );
    assert_eq!(session.duplicate_slot(4).unwrap(), 2);

    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let mut events = cx.events(&view);
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("guide-slot-4-hint:구분 A").is_some(),
        "missing 구분 A for the first matching row"
    );
    assert!(cx.debug_bounds("guide-slot-2-hint:구분 B").is_some());
    for plain in [
        "guide-slot-1-collision",
        "guide-slot-5-collision",
        "guide-slot-6-collision",
        "guide-slot-7-collision",
        "guide-slot-8-collision",
        "guide-slot-9-collision",
    ] {
        assert!(cx.debug_bounds(plain).is_none(), "{plain}");
    }

    model.update(&mut cx, |model, cx| {
        assert_eq!(model.session.duplicate_slot(4).unwrap(), 3);
        cx.notify();
    });
    for (font_size, scale) in [(14, 1.), (48, 2.)] {
        cx.update(|window, app| {
            app.global_mut::<exile_app::ui::theme::Theme>().font_size = font_size;
            window.refresh();
        });
        let (w, h) = exile_app::ui::guide_select::physical_size(font_size, 9, false);
        cx.simulate_scale_factor_change(scale);
        cx.simulate_resize(size(px(w as f32 / scale), px(h as f32 / scale)));
        cx.run_until_parked_with_frame();
        for (slot, row, selector) in [
            (4, "guide-slot-4", "guide-slot-4-hint:구분 A"),
            (2, "guide-slot-2", "guide-slot-2-hint:구분 B"),
            (3, "guide-slot-3", "guide-slot-3-hint:구분 C"),
        ] {
            let hint = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            let bounds = cx.debug_bounds(row).unwrap();
            assert!(
                hint.size.width > px(0.)
                    && hint.left() >= bounds.left()
                    && hint.right() <= bounds.right()
            );
            cx.simulate_click(hint.center(), Modifiers::default());
            assert_eq!(
                events.next().now_or_never().flatten(),
                Some(GuideSelectEvent::Select(slot))
            );
        }
    }
}

#[test]
fn guide_select_labels_the_progress_basis_when_it_distinguishes_the_rows() {
    let mut advanced = build_slot("Shared", "", None, None);
    advanced.value.progress = exile_core::progress::Progress {
        max: exile_core::progress::StepPos {
            act: 2,
            step: "a2-001".into(),
        },
        display: exile_core::progress::StepPos {
            act: 1,
            step: "a1-001".into(),
        },
        last_area: None,
        last_manual_at: None,
    };
    let (session, _) = fixture([(1, build_slot("Shared", "", None, None)), (5, advanced)].into());
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (_, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model, cx));
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("guide-slot-1-hint:진행 기준 1막").is_some(),
        "missing progress-basis act for same-title builds"
    );
    assert!(cx.debug_bounds("guide-slot-5-hint:진행 기준 2막").is_some());
}

#[test]
fn guide_select_disables_paste_when_all_nine_slots_are_used() {
    let (session, _) = fixture((1..=9).map(|n| (n, named_slot("", true))).collect());
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let mut events = cx.events(&view);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-import-full").is_some());
    assert!(cx.debug_bounds("guide-add-full").is_some());
    let pos = cx.debug_bounds("guide-add").unwrap().center();
    cx.simulate_click(pos, Modifiers::default());
    let pos = cx.debug_bounds("guide-import").unwrap().center();
    cx.simulate_click(pos, Modifiers::default());
    assert_eq!(events.next().now_or_never().flatten(), None);
}

#[test]
fn scrollbar_reaches_the_last_slot_and_reopening_or_replacing_slots_resets_to_top() {
    let (session, _) = fixture((1..=8).map(|slot| (slot, named_slot("", true))).collect());
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(exile_app::ui::theme::Theme::new(
            "Malgun Gothic".into(),
            &Default::default(),
        ))
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (view, ref mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(250.), px(188.)));
    cx.run_until_parked_with_frame();

    let list = cx.debug_bounds("guide-select-rows").unwrap();
    let track = cx.debug_bounds("guide-select-scrollbar").unwrap();
    assert_eq!(track.top(), list.top());
    assert_eq!(track.bottom(), list.bottom());
    let click_track = |cx: &mut VisualTestContext, y| {
        cx.simulate_click(point(track.center().x, y), Modifiers::default());
        cx.run_frame();
    };
    let top = cx.debug_bounds("guide-slot-1").unwrap().top();
    assert!(cx.debug_bounds("guide-slot-8").unwrap().bottom() > list.bottom());
    click_track(cx, track.bottom() - px(1.));
    let last = cx.debug_bounds("guide-slot-8").unwrap();
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom() + px(0.01));
    click_track(cx, track.top() + px(1.));
    assert_eq!(cx.debug_bounds("guide-slot-1").unwrap().top(), top);

    click_track(cx, track.bottom() - px(1.));
    assert!(cx.debug_bounds("guide-slot-1").unwrap().top() < top);
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    view.update(cx, |view, cx| {
        view.reset_scroll();
        cx.notify();
    });
    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("guide-slot-1").unwrap().top(), top);

    click_track(cx, track.bottom() - px(1.));
    assert!(cx.debug_bounds("guide-slot-1").unwrap().top() < top);
    let (replacement, _) = fixture(
        [1, 3, 4, 5, 6, 7, 8, 9]
            .into_iter()
            .map(|slot| (slot, named_slot("", true)))
            .collect(),
    );
    model.update(cx, |model, cx| {
        model.session = replacement;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-slot-2").is_none());
    assert!(cx.debug_bounds("guide-slot-9").is_some());
    assert_eq!(cx.debug_bounds("guide-slot-1").unwrap().top(), top);
}

#[test]
fn slot_visibility_requires_attachment_and_foreground() {
    for (attached, foreground, slots_open, expected) in [
        (false, false, true, PanelVisibility::default()),
        (false, true, true, PanelVisibility::default()),
        (true, false, true, PanelVisibility::default()),
        (
            true,
            true,
            false,
            PanelVisibility {
                guide: true,
                debug: true,
                search: true,
                calibrate: true,
                ..Default::default()
            },
        ),
        (
            true,
            true,
            true,
            PanelVisibility {
                guide: true,
                debug: true,
                guide_select: true,
                ..Default::default()
            },
        ),
    ] {
        assert_eq!(
            panel_visibility(PanelVisibilityInput {
                attached,
                foreground,
                guide_open: true,
                debug: true,
                menu_open: true,
                calibrating: true,
                slots_open,
                ..Default::default()
            }),
            expected
        );
    }
}

fn open_slots(slots: &mut SlotOverlay) {
    slots.open(&mut MenuState::default(), &mut PasteState::default());
}

#[test]
fn opening_slots_cancels_search_work() {
    let search = SearchStrings {
        lists: vec![List {
            enabled: true,
            id: "universal".into(),
            name: "Synthetic".into(),
            entries: vec![Entry {
                when: Vec::new(),
                name: "Synthetic".into(),
                body: EntryBody::Strings(vec!["test".into()]),
            }],
        }],
    };
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let mut slots = SlotOverlay::default();
    menu.open = Some(MenuRequest::All);
    let pending_capture = super::search_menu::pending_detection(&mut menu);
    let pending_paste = paste
        .pick(Default::default(), &search, "universal", 0)
        .unwrap()
        .unwrap();
    assert_eq!(paste.pending_id(), Some(pending_paste.id));
    slots.open(&mut menu, &mut paste);
    assert!(slots.is_open());
    assert!(menu.open.is_none());
    assert!(!menu.complete_capture(
        pending_capture,
        0,
        exile_app::capture_worker::CaptureResult::NoMatch
    ));
    assert!(!menu.omni_copy(pending_capture, 0, None));
    assert!(paste.pending_id().is_none());
}

#[test]
fn guide_import_button_tracks_only_the_live_picker_request() {
    use exile_app::app::SlotImportError;

    let (mut session, pack) = fixture(BTreeMap::new());
    let slots = Rc::new(RefCell::new(SlotOverlay::default()));
    open_slots(&mut slots.borrow_mut());
    let start = |session: &mut Session, origin, target| {
        slots
            .borrow_mut()
            .start_import(session, origin, target, |_| gpui::Task::ready(()))
            .unwrap()
    };
    start(
        &mut session,
        ImportOrigin::Settings(1),
        ImportTarget::Current,
    );
    let old = start(&mut session, ImportOrigin::Guide, ImportTarget::New);
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let picker_slots = Rc::clone(&slots);
    let (view, ref mut cx) = app.add_window_view(|_, cx| {
        GuideSelect::new(model.clone(), cx).with_import_pending(move |session| {
            picker_slots
                .borrow()
                .pending_guide_import(session)
                .is_some()
        })
    });
    let mut events = cx.events(&view);
    let mut click = |cx: &mut VisualTestContext, selector| {
        cx.run_until_parked_with_frame();
        let pos = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(pos, Modifiers::default());
        events.next().now_or_never().flatten()
    };

    assert_eq!(click(cx, "guide-add"), None);
    assert_eq!(click(cx, "guide-import"), None);
    assert_eq!(click(cx, "guide-close"), Some(GuideSelectEvent::Close));
    model.update(cx, |model, cx| {
        slots.borrow_mut().close(&mut model.session);
        open_slots(&mut slots.borrow_mut());
        cx.notify();
    });
    assert_eq!(click(cx, "guide-import"), Some(GuideSelectEvent::Import));

    let current = model.update(cx, |model, cx| {
        let current = start(&mut model.session, ImportOrigin::Guide, ImportTarget::New);
        let late = slots.borrow_mut().finish_import(
            &mut model.session,
            old,
            Ok(imported(XML, &pack)),
            "late",
        );
        assert!(late.unwrap().is_none());
        cx.notify();
        current
    });
    assert_eq!(
        click(cx, "guide-import"),
        None,
        "a stale reply must not enable the button"
    );
    model.update(cx, |model, cx| {
        let error = SlotImportError::Pob(pob::PobError::Empty);
        assert!(
            slots
                .borrow_mut()
                .finish_import(&mut model.session, current, Err(error), "error")
                .is_err()
        );
        cx.notify();
    });
    assert_eq!(click(cx, "guide-import"), Some(GuideSelectEvent::Import));
}

#[test]
fn only_a_successful_picker_import_selects_and_closes() {
    let (mut session, pack) = fixture(BTreeMap::new());
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    for origin in [ImportOrigin::Settings(1), ImportOrigin::Guide] {
        let token = slots
            .start_import(&mut session, origin, ImportTarget::New, |_| {
                gpui::Task::ready(())
            })
            .unwrap();
        assert!(
            slots
                .finish_import(&mut session, token, Ok(imported(XML, &pack)), "fixture")
                .unwrap()
                .is_some()
        );
        let picked = origin == ImportOrigin::Guide;
        assert_eq!(slots.is_open(), !picked);
        assert_eq!(session.active_slot(), if picked { token.slot } else { 1 });
    }
}

#[test]
fn closing_slots_cancels_job_and_reservation() {
    let (mut session, _) = fixture(BTreeMap::new());
    let app = TestAppContext::builder().with_seed(11).build();
    let executor = app.background_executor();
    let (started, did_start) = oneshot::channel();
    let (resume, wait) = oneshot::channel::<()>();
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    let token = slots
        .start_import(&mut session, ImportOrigin::Guide, ImportTarget::New, |_| {
            executor.spawn(async move {
                let _ = started.send(());
                let _ = wait.await;
            })
        })
        .unwrap();
    app.run_until_parked();
    assert_eq!(did_start.now_or_never(), Some(Ok(())));
    assert!(
        !panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: false,
            guide_open: true,
            slots_open: slots.is_open(),
            ..Default::default()
        })
        .guide_select
    );
    assert!(!resume.is_canceled());
    slots.close(&mut session);
    app.run_until_parked();
    assert!(!slots.is_open());
    assert!(resume.is_canceled(), "close must drop the waiting receiver");
    assert_eq!(
        session.begin_import(ImportTarget::New).unwrap().slot,
        token.slot
    );
}

#[test]
fn private_or_empty_clipboard_releases_reservation() {
    let (mut session, _) = fixture(BTreeMap::new());
    let app = TestAppContext::builder().with_seed(12).build();
    let executor = app.background_executor();
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);

    use exile_platform::clipboard::ClipboardError;
    for read in [
        Ok(None),
        Ok(Some(String::new())),
        Ok(Some(" \r\n\t".into())),
        Err(ClipboardError::Open),
    ] {
        let locked = read.is_err();
        let (send_result, result) = oneshot::channel();
        let background = executor.clone();
        let token = slots
            .start_import(&mut session, ImportOrigin::Guide, ImportTarget::New, |_| {
                executor.spawn(async move {
                    let output =
                        read_slot_clipboard(&background, move || read.map(|text| (1, text)))
                            .await
                            .map(|_| -> ImportedPob {
                                panic!("unavailable clipboard must not reach the PoB parser");
                            });
                    let _ = send_result.send(output);
                })
            })
            .unwrap();
        app.run_until_parked();
        let output = result.now_or_never().unwrap().unwrap();
        let notice = slots
            .finish_import(&mut session, token, output, "synthetic")
            .unwrap_err();
        assert_eq!(notice.key, "pob-clipboard");
        assert!(!notice.text.is_empty());
        if locked {
            assert!(
                notice.text.contains("열 수 없습니다") && notice.text.contains("다시"),
                "{}",
                notice.text
            );
        } else {
            assert!(notice.text.contains("비어 있거나"));
        }
        assert_eq!(token.slot, 2);
        assert!(session.slot_state(2).is_none());
    }
    assert_eq!(session.begin_import(ImportTarget::New).unwrap().slot, 2);
}

#[test]
fn selection_does_not_retarget_pending_clipboard_import() {
    let (mut session, pack) = fixture(BTreeMap::from([
        (1, named_slot("", true)),
        (2, named_slot("", true)),
    ]));
    let app = TestAppContext::builder().with_seed(13).build();
    let executor = app.background_executor();
    let (send_result, result) = oneshot::channel();
    let background = executor.clone();
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    let token = slots
        .start_import(
            &mut session,
            ImportOrigin::Settings(1),
            ImportTarget::Current,
            |_| {
                executor.spawn(async move {
                    let output = read_slot_clipboard(&background, || Ok((1, Some(XML.into()))))
                        .await
                        .map(|raw| imported(&raw, &pack));
                    let _ = send_result.send(output);
                })
            },
        )
        .unwrap();
    session.select_slot(2).unwrap();
    app.run_until_parked();
    let output = result.now_or_never().unwrap().unwrap();
    let summary = slots
        .finish_import(&mut session, token, output, "synthetic")
        .unwrap()
        .unwrap();
    assert_eq!(summary.key, "pob-import-summary");
    assert_eq!(session.active_slot(), 2);
    assert!(session.active_pob().is_none());
    assert!(session.active_plan().is_none());
    assert_eq!(
        session.slot_state(1).unwrap().pob.as_ref().unwrap().raw,
        XML
    );
}

#[test]
fn new_replace_request_drops_only_the_superseded_job() {
    let (mut session, _) = fixture(BTreeMap::new());
    let app = TestAppContext::builder().with_seed(14).build();
    let executor = app.background_executor();
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    let (old_tx, old_rx) = oneshot::channel::<()>();
    let old = slots
        .start_import(
            &mut session,
            ImportOrigin::Settings(1),
            ImportTarget::Current,
            |_| {
                executor.spawn(async move {
                    let _ = old_rx.await;
                })
            },
        )
        .unwrap();
    let (new_tx, new_rx) = oneshot::channel::<()>();
    let added = slots
        .start_import(&mut session, ImportOrigin::Guide, ImportTarget::New, |_| {
            executor.spawn(async move {
                let _ = new_rx.await;
            })
        })
        .unwrap();
    app.run_until_parked();
    let latest = slots
        .start_import(
            &mut session,
            ImportOrigin::Settings(1),
            ImportTarget::Current,
            |_| executor.spawn(future::pending::<()>()),
        )
        .unwrap();
    app.run_until_parked();
    assert_eq!(old.slot, latest.slot);
    assert_ne!(old.request, latest.request);
    assert_eq!(added.slot, 2);
    assert!(old_tx.is_canceled());
    assert!(!new_tx.is_canceled());
    assert_eq!(session.begin_import(ImportTarget::New).unwrap().slot, 3);
}

#[test]
fn selector_size_fits_its_rows_at_each_font_size() {
    for font_size in [14u8, 28] {
        let (session, _) = fixture([(1, named_slot("", true)), (8, named_slot("", true))].into());
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(exile_app::ui::theme::Theme::new(
                "Malgun Gothic".into(),
                &exile_core::settings::DisplaySettings {
                    font_size,
                    ..Default::default()
                },
            ))
        });
        let model = app.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let (width, height) = exile_app::ui::guide_select::physical_size(font_size, 2, false);
        let (_, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(width as f32), gpui::px(height as f32)));
        cx.run_until_parked_with_frame();
        let first = cx.debug_bounds("guide-slot-1").unwrap();
        let close = cx.debug_bounds("guide-close").unwrap();
        let add = cx.debug_bounds("guide-add").unwrap();
        let import = cx.debug_bounds("guide-import").unwrap();
        let track = cx.debug_bounds("guide-select-scrollbar").unwrap();
        let ratio = f32::from(font_size) / 14.;
        const SINGLE_FOOTER_TWO_ROW_HEIGHT: f32 = 170.5;
        const FOOTER_GAP: f32 = 2.;
        let borders = 2. * exile_app::ui::theme::BORDER_WIDTH;
        let expected_height = (borders
            + (SINGLE_FOOTER_TWO_ROW_HEIGHT + exile_app::ui::theme::BUTTON_HEIGHT + FOOTER_GAP)
                * ratio)
            .ceil() as u32;
        assert!(add.bottom() < import.top());
        assert_eq!(height, expected_height);
        let slack = f32::from(gpui::px(height as f32) - import.bottom());
        assert!((slack - (8. * ratio + 1.)).abs() <= 2., "slack {slack}");
        assert!(import.left() >= first.left() && import.right() <= gpui::px(width as f32));
        assert!(close.bottom() < first.top() && close.right() <= track.right());
        assert!(first.right() <= track.left() && track.bottom() <= import.top());
    }
}

#[test]
fn guide_select_shows_that_pasting_is_still_running() {
    let (session, _) = fixture([(1, named_slot("Synthetic", true))].into());
    let mut app = TestAppContext::single();
    let model = picker_model(&mut app, session);
    let (_, mut cx) =
        app.add_window_view(|_, cx| GuideSelect::new(model, cx).with_import_pending(|_| true));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("guide-import-label:붙여넣는 중…").is_some());
}

#[test]
fn guide_select_window_shows_the_last_row_without_scrolling() {
    let mut failures = Vec::new();
    for (font_size, scale) in crate::font_scale_sweep() {
        for (count, paused) in [(1u8, false), (3, false), (9, false), (3, true)] {
            let (mut session, _) = fixture(
                (1..=count)
                    .map(|number| (number, named_slot("Synthetic", true)))
                    .collect(),
            );
            if paused {
                session.apply_log(
                    &exile_core::log::LogEvent::AreaGenerated {
                        area: "1_1_1".into(),
                        level: 1,
                        seed: None,
                    },
                    0,
                );
            }
            let mut app = TestAppContext::single();
            let model = picker_model(&mut app, session);
            app.update(|cx| cx.global_mut::<exile_app::ui::theme::Theme>().font_size = font_size);
            let (width, height) =
                exile_app::ui::guide_select::physical_size(font_size, usize::from(count), paused);
            let (_, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(size(px(width as f32 / scale), px(height as f32 / scale)));
            cx.run_until_parked_with_frame();
            let last = match count {
                1 => "guide-slot-1",
                3 => "guide-slot-3",
                _ => "guide-slot-9",
            };
            let last = cx.debug_bounds(last).unwrap();
            let view = cx.debug_bounds("guide-select-scrollbar").unwrap();
            let over = f32::from(last.bottom() - view.bottom()) * scale;
            if over.abs() > 0.01 {
                failures.push(format!(
                    "font {font_size} scale {scale} rows {count} paused {paused}: {over}px over"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}: {failures:#?}", failures.len());
}
