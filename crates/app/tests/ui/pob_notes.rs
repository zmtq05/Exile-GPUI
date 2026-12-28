use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

use exile_app::{
    session::Session,
    slots::SlotBank,
    ui::{
        DebugState, SessionModel,
        pob_notes::{PobNotesEvent, PobNotesView},
        theme::{self, Theme},
    },
};
use exile_core::{
    datapack::DataPack,
    guide::{guide_files_in, read_guide_files},
    ids::{AreaId, StepId},
    progress::StepPos,
    settings::Settings,
    state::{Loaded, PobRaw, SlotState},
};
use gpui::{AppContext, Modifiers, TestAppContext, px, size};

fn session(notes: &str) -> Session {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap();
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let pos = StepPos {
        act: 2,
        step: StepId("a2-001".into()),
    };
    let slot = SlotState {
        progress: exile_core::progress::Progress {
            display: pos.clone(),
            max: pos,
            last_area: Some(AreaId::from("1_1_town")),
            last_manual_at: None,
        },
        pob: Some(PobRaw {
            raw: format!(
                "<PathOfBuilding><Build className=\"Ranger\"/><Notes>{notes}</Notes></PathOfBuilding>"
            ),
            imported_at: "synthetic".into(),
        }),
        ..Default::default()
    };
    let loaded = Loaded {
        value: slot,
        writable: true,
        notices: vec![],
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap()
}

type Opened = (
    gpui::Entity<PobNotesView>,
    gpui::VisualTestContext,
    Rc<RefCell<Vec<PobNotesEvent>>>,
    gpui::Entity<SessionModel>,
);

fn open(app: &mut TestAppContext, notes: &str) -> Opened {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let model = app.new(|_| SessionModel {
        session: session(notes),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let (view, cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, &event, _| {
            received.borrow_mut().push(event)
        })
        .detach();
        PobNotesView::new(model.clone(), cx)
    });
    cx.simulate_resize(size(px(600.), px(600.)));
    cx.run_until_parked_with_frame();
    (view, cx, events, model)
}

#[test]
fn unrelated_session_updates_leave_the_notes_view_idle() {
    let mut app = TestAppContext::single();
    let (view, mut cx, _, model) = open(&mut app, "Act 2\n노트");
    let updates = Rc::new(std::cell::Cell::new(0));
    let count = updates.clone();
    let _watch = cx.update(|_, cx| cx.observe(&view, move |_, _| count.set(count.get() + 1)));
    model.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(updates.get(), 0);
}

#[test]
fn tab_opens_notes_at_the_current_act_section() {
    let mut app = TestAppContext::single();
    let filler = "line\n".repeat(40);
    let notes = format!("Intro\nAct 1\n{filler}Act 2 - town\ntwo\nAct 3\n{filler}three");
    let (view, mut cx, events, _) = open(&mut app, &notes);
    assert!(matches!(
        events.borrow().last(),
        Some(PobNotesEvent::Size(Some(_)))
    ));
    assert!(cx.debug_bounds("pob-notes-panel").is_none());
    let collapsed = *events.borrow().last().unwrap();

    let toggle = cx.debug_bounds("pob-notes-toggle").unwrap().center();
    cx.simulate_click(toggle, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(view.read_with(&cx, |view, _| view.expanded()));
    assert!(cx.debug_bounds("pob-notes-panel").is_some());
    assert_ne!(*events.borrow().last().unwrap(), collapsed);
    // 첫 프레임에서 잰 현재 구역의 위치로 스크롤한다.
    cx.run_frame();
    let current = cx.debug_bounds("pob-notes-current").unwrap();
    let act_two = cx.debug_bounds("pob-notes-section-2").unwrap();
    assert!(act_two.contains(&current.center()));
    assert_eq!(current.size.width, act_two.size.width);
    let panel = cx.debug_bounds("pob-notes-panel").unwrap();
    assert!(
        act_two.origin.y - panel.origin.y < px(80.),
        "{act_two:?} in {panel:?}"
    );

    let toggle = cx.debug_bounds("pob-notes-toggle").unwrap().center();
    cx.simulate_click(toggle, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("pob-notes-panel").is_none());
    assert_eq!(*events.borrow().last().unwrap(), collapsed);
}

#[test]
fn the_scrollbar_stays_inside_the_panel() {
    let mut app = TestAppContext::single();
    let (_, mut cx, ..) = open(&mut app, &"line\n".repeat(80));
    let toggle = cx.debug_bounds("pob-notes-toggle").unwrap().center();
    cx.simulate_click(toggle, Modifiers::default());
    cx.run_until_parked_with_frame();
    let panel = cx.debug_bounds("pob-notes-panel").unwrap();
    let track = cx.debug_bounds("pob-notes-scrollbar").unwrap();
    let section = cx.debug_bounds("pob-notes-section-0").unwrap();
    assert!(track.right() <= panel.right(), "{track:?} {panel:?}");
    assert!(section.right() <= track.left(), "{section:?} {track:?}");
}

#[test]
fn an_empty_slot_does_not_count_as_expanded_notes() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx, _, model) = open(&mut app, "Act 2\n노트");
    let toggle = cx.debug_bounds("pob-notes-toggle").unwrap().center();
    cx.simulate_click(toggle, Modifiers::default());
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.expanded()));

    model.update(cx, |model, cx| {
        model.session.add_slot().unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.expanded()));

    model.update(cx, |model, cx| {
        model.session.select_slot(1).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.expanded()));
}

#[test]
fn a_pob_without_notes_reports_no_panel() {
    let mut app = TestAppContext::single();
    let (_, mut cx, events, _) = open(&mut app, "\n  \n");
    assert!(
        events
            .borrow()
            .iter()
            .all(|event| *event == PobNotesEvent::Size(None))
    );
    assert!(cx.debug_bounds("pob-notes-toggle").is_none());
}
