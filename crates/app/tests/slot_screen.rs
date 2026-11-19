//! Slot screen and app lifecycle contracts without Win32 input, clipboard, or HTTP.

use std::{
    cell::RefCell, collections::BTreeMap, future, path::PathBuf, rc::Rc, sync::Arc, time::Duration,
};

use exile_app::{
    app::{SlotOverlay, panel_visibility, read_slot_clipboard},
    omni::{CaptureKind, MenuRequest, MenuState, PasteState},
    session::Session,
    slots::{ImportTarget, ImportedPob, SlotBank},
    tray::TrayCommand,
    ui::{
        DebugState, SessionModel,
        slot_screen::{
            SlotScreen, SlotScreenEvent, SlotScreenState, availability_label, skill_rows,
        },
    },
};
use exile_core::{
    acquire::Availability,
    datapack::DataPack,
    guide::{Conditions, guide_files_in, read_guide_files},
    input::{Action, ActionKey, ActionPhase},
    pob,
    search_strings::{Entry, EntryBody, List, SearchStrings},
    settings::Settings,
    state::{Loaded, SlotState},
};
use futures::{FutureExt as _, channel::oneshot};
use gpui::{
    App, AppContext as _, BackgroundExecutor, Entity, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, TestDispatcher, VisualTestContext, point, px,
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
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini")).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(loaded, 1, &pack, &guide).unwrap();
    (
        Session::new(pack.clone(), guide, bank, &Settings::default()).unwrap(),
        pack,
    )
}

fn imported(raw: &str, pack: &DataPack) -> ImportedPob {
    ImportedPob {
        raw: raw.into(),
        pob: pob::parse(raw, pack).unwrap(),
    }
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
    assert!(rows[7].label.contains("Synthetic Slot Eight"));
}

#[test]
fn empty_or_reserved_slot_cannot_be_selected() {
    let (mut session, pack) = fixture(BTreeMap::new());
    let token = session.begin_import(ImportTarget::New).unwrap();
    assert_eq!(token.slot, 2);
    for row in &session.slot_summaries()[1..3] {
        assert!(!row.occupied);
        assert!(row.select_event().is_none());
        assert!(!row.can_delete());
        assert!(session.select_slot(row.number).is_err());
    }
    assert_eq!(session.active_slot(), 1);
    assert!(session.finish_import(token, Ok(imported(XML, &pack)), "synthetic"));
    assert!(matches!(
        session.slot_summaries()[1].select_event(),
        Some(SlotScreenEvent::Select(2))
    ));
}

#[test]
fn delete_requires_right_button_500ms_and_same_target() {
    let (session, _) = fixture(BTreeMap::from([
        (1, named_slot("", true)),
        (2, named_slot("", true)),
    ]));
    let rows = session.slot_summaries();
    let mut screen = SlotScreenState::default();
    screen.pointer_down(&rows[0], MouseButton::Left, 100);
    assert!(screen.pointer_up(1, MouseButton::Left, 800).is_none());
    assert!(screen.pointer_up(1, MouseButton::Right, 800).is_none());

    screen.pointer_down(&rows[0], MouseButton::Right, 100);
    assert!(screen.pointer_up(1, MouseButton::Right, 599).is_none());
    assert!(screen.pointer_up(1, MouseButton::Right, 600).is_none());

    screen.pointer_down(&rows[0], MouseButton::Right, 100);
    assert!(screen.pointer_up(2, MouseButton::Right, 600).is_none());
    assert!(screen.pointer_up(1, MouseButton::Right, 800).is_none());

    screen.pointer_down(&rows[0], MouseButton::Right, u32::MAX - 249);
    assert!(matches!(
        screen.pointer_up(1, MouseButton::Right, 250),
        Some(SlotScreenEvent::Delete(1))
    ));
    assert!(screen.pointer_up(1, MouseButton::Right, 600).is_none());
}

#[test]
fn delete_cancelled_on_leave_or_foreground_loss() {
    let (session, _) = fixture(BTreeMap::new());
    let rows = session.slot_summaries();
    let mut screen = SlotScreenState::default();
    screen.pointer_down(&rows[0], MouseButton::Right, 10);
    screen.pointer_left(1);
    assert!(screen.pointer_up(1, MouseButton::Right, 800).is_none());

    screen.pointer_down(&rows[0], MouseButton::Right, 10);
    screen.reset_interaction(); // the transition used on foreground loss or slot change
    assert!(screen.pointer_up(1, MouseButton::Right, 800).is_none());
}

type Events = Rc<RefCell<Vec<SlotScreenEvent>>>;

fn foreground_loss_and_return(model: &Entity<SessionModel>, cx: &mut VisualTestContext) {
    for foreground in [false, true] {
        model.update(cx, |model, cx| {
            model.debug.game_foreground = foreground;
            cx.notify();
        });
    }
}

fn slot_change(model: &Entity<SessionModel>, cx: &mut VisualTestContext) {
    model.update(cx, |model, cx| {
        model.session.select_slot(2).unwrap();
        cx.notify();
    });
}

/// Finds slot row 1 by hit testing: a left click selects only on that row.
fn locate_first_row(cx: &mut VisualTestContext, events: &Events) -> Point<Pixels> {
    for y in (0..1080).step_by(2) {
        let at = point(px(40.0), px(y as f32));
        cx.simulate_click(at, Modifiers::default());
        let hit = events
            .borrow()
            .iter()
            .any(|event| matches!(event, SlotScreenEvent::Select(1)));
        events.borrow_mut().clear();
        if hit {
            return at;
        }
    }
    panic!("slot row 1 never received a click in the synthetic window");
}

/// Holds the right button on row 1 of a real `SlotScreen` window, lets `interrupt`
/// act on the shared model, then releases after the 500 ms hold. Returns whether
/// the screen emitted `Delete(1)`.
fn held_delete_emits(
    interrupt: impl FnOnce(&Entity<SessionModel>, &mut VisualTestContext),
) -> bool {
    let (session, _) = fixture(BTreeMap::from([
        (1, named_slot("", true)),
        (2, named_slot("", true)),
    ]));
    let mut app = TestAppContext::single();
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState {
            game_foreground: true,
            ..DebugState::default()
        },
        force_redraw: false,
    });
    let (screen, cx) = app.add_window_view(|_, cx| SlotScreen::new(model.clone(), cx));
    let events = Events::default();
    let sink = events.clone();
    let _subscription = cx.update(|_, app: &mut App| {
        app.subscribe(
            &screen,
            move |_: Entity<SlotScreen>, event: &SlotScreenEvent, _: &mut App| {
                sink.borrow_mut().push(event.clone());
            },
        )
    });

    let row = locate_first_row(cx, &events);
    cx.simulate_mouse_move(row, None::<MouseButton>, Modifiers::default());
    cx.simulate_mouse_down(row, MouseButton::Right, Modifiers::default());
    interrupt(&model, cx);
    // `tick_ms` is the real clock the screen uses for the 500 ms hold.
    std::thread::sleep(Duration::from_millis(600));
    cx.simulate_mouse_up(row, MouseButton::Right, Modifiers::default());
    let deleted = events
        .borrow()
        .iter()
        .any(|event| matches!(event, SlotScreenEvent::Delete(1)));
    deleted
}

#[test]
fn held_delete_completes_when_nothing_interrupts_it() {
    assert!(held_delete_emits(|_, _| {}));
}

#[test]
fn foreground_loss_and_return_cancels_held_delete_through_model_observer() {
    assert!(!held_delete_emits(foreground_loss_and_return));
}

#[test]
fn slot_change_cancels_held_delete_through_model_observer() {
    assert!(!held_delete_emits(slot_change));
}

#[test]
fn condition_cancel_keeps_progress() {
    let (mut session, _) = fixture(BTreeMap::new());
    let initial = session.max_and_display();
    session.apply_action(
        Action {
            key: ActionKey::GuideNext,
            phase: ActionPhase::Short,
        },
        100,
    );
    let progress = session.max_and_display();
    assert_ne!(progress, initial);
    let before = session.active_state().conditions;
    let draft = Conditions {
        library: !before.library,
        ..before
    };
    let mut screen = SlotScreenState::default();
    screen.stage_conditions(draft);
    assert_eq!(session.active_state().conditions, before);
    screen.cancel_conditions();
    assert!(screen.confirm_conditions().is_none());
    assert_eq!(session.max_and_display(), progress);
    assert_eq!(session.active_state().conditions, before);

    screen.stage_conditions(draft);
    let Some(SlotScreenEvent::ConfirmConditions(confirmed)) = screen.confirm_conditions() else {
        panic!("approval must emit the staged conditions");
    };
    assert_eq!(confirmed, draft);
    assert!(screen.confirm_conditions().is_none());
    session.set_conditions(confirmed).unwrap();
    assert_eq!(session.active_state().conditions, draft);
    assert_eq!(session.max_and_display(), initial);
}

#[test]
fn skill_toggle_uses_document_index() {
    let (mut session, pack) = fixture(BTreeMap::new());
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(token, Ok(imported(XML, &pack)), "synthetic"));
    assert_eq!(session.active_state().skill_set_selection, [false, true]);
    let mut rows = skill_rows(
        session.active_pob().unwrap(),
        &session.active_state().skill_set_selection,
    );
    let first = rows.next().unwrap();
    let second = rows.next().unwrap();
    assert_eq!(first.title, "First in document");
    assert_eq!(second.title, "Second in document");
    assert!(rows.next().is_none());
    let SlotScreenEvent::SkillSet { index, selected } = first.toggle() else {
        panic!("skill row must emit a skill toggle");
    };
    assert_eq!((index, selected), (0, true));
    drop(rows);
    session.set_skill_selected(index, selected).unwrap();
    assert_eq!(session.active_state().skill_set_selection, [true, true]);
}

#[test]
fn unknown_and_no_availability_are_distinct_rows() {
    assert_eq!(
        availability_label(Availability::Unknown),
        Some("획득처 미상")
    );
    assert_eq!(
        availability_label(Availability::No),
        Some("해당 직업 획득 불가")
    );
    assert_eq!(availability_label(Availability::Yes), None);
}

#[test]
fn readonly_slot_disables_replace_and_delete() {
    let (session, _) = fixture(BTreeMap::from([(1, named_slot("", false))]));
    let rows = session.slot_summaries();
    assert!(matches!(
        rows[0].select_event(),
        Some(SlotScreenEvent::Select(1))
    ));
    assert!(!rows[0].writable);
    assert!(rows[0].replace_event().is_none());
    assert!(!rows[0].can_delete());
    let mut screen = SlotScreenState::default();
    screen.pointer_down(&rows[0], MouseButton::Right, 0);
    assert!(screen.pointer_up(1, MouseButton::Right, 600).is_none());
}

#[test]
fn slot_visibility_requires_attachment_and_foreground() {
    for (attached, foreground, slots_open, expected) in [
        (false, false, true, [false; 7]),
        (false, true, true, [false; 7]),
        (true, false, true, [false; 7]),
        (
            true,
            true,
            false,
            [true, true, true, true, true, false, false],
        ),
        (
            true,
            true,
            true,
            [true, true, true, false, false, true, false],
        ),
    ] {
        assert_eq!(
            panel_visibility(
                attached, foreground, true, true, true, true, slots_open, false
            ),
            expected
        );
    }
}

fn open_slots(slots: &mut SlotOverlay) {
    assert!(slots.handle_tray(
        TrayCommand::OpenSlots,
        &mut MenuState::default(),
        &mut PasteState::default(),
    ));
}

#[test]
fn opening_slots_cancels_search_work() {
    let search = SearchStrings {
        lists: vec![List {
            id: "universal".into(),
            name: "Synthetic".into(),
            entries: vec![Entry {
                name: "Synthetic".into(),
                body: EntryBody::Strings(vec!["test".into()]),
            }],
        }],
    };
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let mut slots = SlotOverlay::default();
    menu.open = Some(MenuRequest::All);
    let pending_capture = menu.capture.begin(CaptureKind::FullClient, 1);
    let pending_paste = paste.pick(&search, "universal", 0).unwrap().unwrap();
    assert_eq!(paste.pending_id(), Some(pending_paste.id));
    assert!(slots.handle_tray(TrayCommand::OpenSlots, &mut menu, &mut paste));
    assert!(slots.is_open());
    assert!(menu.open.is_none());
    assert!(menu.capture.finish(pending_capture, 1).is_none());
    assert!(paste.pending_id().is_none());
}

#[test]
fn closing_slots_cancels_job_and_reservation() {
    let (mut session, _) = fixture(BTreeMap::new());
    let dispatcher = Arc::new(TestDispatcher::new(11));
    let executor = BackgroundExecutor::new(dispatcher.clone());
    let (started, did_start) = oneshot::channel();
    let (resume, wait) = oneshot::channel::<()>();
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    let token = slots
        .start_import(&mut session, ImportTarget::New, |_| {
            executor.spawn(async move {
                let _ = started.send(());
                let _ = wait.await;
            })
        })
        .unwrap();
    dispatcher.run_until_parked();
    assert_eq!(did_start.now_or_never(), Some(Ok(())));
    // Alt+Tab changes visibility, not ownership of the pending import.
    assert!(
        !panel_visibility(
            true,
            false,
            false,
            false,
            false,
            false,
            slots.is_open(),
            false
        )[5]
    );
    assert!(!resume.is_canceled());
    slots.close(&mut session);
    dispatcher.run_until_parked();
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
    let dispatcher = Arc::new(TestDispatcher::new(12));
    let executor = BackgroundExecutor::new(dispatcher.clone());
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);

    // read_text returns None for privacy-marked or otherwise unreadable content.
    for text in [None, Some(String::new()), Some(" \r\n\t".into())] {
        let (send_result, result) = oneshot::channel();
        let background = executor.clone();
        let token = slots
            .start_import(&mut session, ImportTarget::New, |_| {
                executor.spawn(async move {
                    let output = read_slot_clipboard(&background, move || text).await.map(
                        |_| -> ImportedPob {
                            panic!("unavailable clipboard must not reach the PoB parser");
                        },
                    );
                    let _ = send_result.send(output);
                })
            })
            .unwrap();
        dispatcher.run_until_parked();
        let output = result.now_or_never().unwrap().unwrap();
        let notice = slots
            .finish_import(&mut session, token, output, "synthetic")
            .unwrap_err();
        assert_eq!(notice.key, "pob-clipboard");
        assert!(!notice.text.is_empty());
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
    let dispatcher = Arc::new(TestDispatcher::new(13));
    let executor = BackgroundExecutor::new(dispatcher.clone());
    let (send_result, result) = oneshot::channel();
    let background = executor.clone();
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    let token = slots
        .start_import(&mut session, ImportTarget::Current, |_| {
            executor.spawn(async move {
                let output = read_slot_clipboard(&background, || Some(XML.into()))
                    .await
                    .map(|raw| imported(&raw, &pack));
                let _ = send_result.send(output);
            })
        })
        .unwrap();
    // No task has been polled yet, so the selection changes before clipboard I/O.
    session.select_slot(2).unwrap();
    dispatcher.run_until_parked();
    let output = result.now_or_never().unwrap().unwrap();
    assert!(
        slots
            .finish_import(&mut session, token, output, "synthetic")
            .unwrap()
    );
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
    let dispatcher = Arc::new(TestDispatcher::new(14));
    let executor = BackgroundExecutor::new(dispatcher.clone());
    let mut slots = SlotOverlay::default();
    open_slots(&mut slots);
    let (old_tx, old_rx) = oneshot::channel::<()>();
    let old = slots
        .start_import(&mut session, ImportTarget::Current, |_| {
            executor.spawn(async move {
                let _ = old_rx.await;
            })
        })
        .unwrap();
    let (new_tx, new_rx) = oneshot::channel::<()>();
    let added = slots
        .start_import(&mut session, ImportTarget::New, |_| {
            executor.spawn(async move {
                let _ = new_rx.await;
            })
        })
        .unwrap();
    dispatcher.run_until_parked();
    let latest = slots
        .start_import(&mut session, ImportTarget::Current, |_| {
            executor.spawn(future::pending::<()>())
        })
        .unwrap();
    dispatcher.run_until_parked();
    assert_eq!(old.slot, latest.slot);
    assert_ne!(old.request, latest.request);
    assert_eq!(added.slot, 2);
    assert!(old_tx.is_canceled());
    assert!(!new_tx.is_canceled());
    assert_eq!(session.begin_import(ImportTarget::New).unwrap().slot, 3);
}

#[test]
fn tray_opens_slots() {
    let mut slots = SlotOverlay::default();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    assert!(!slots.handle_tray(TrayCommand::ToggleDebug, &mut menu, &mut paste));
    assert!(!slots.is_open());
    assert!(slots.handle_tray(TrayCommand::OpenSlots, &mut menu, &mut paste));
    assert!(slots.is_open());
    assert_eq!(
        panel_visibility(
            true,
            true,
            false,
            false,
            false,
            false,
            slots.is_open(),
            false
        ),
        [true, false, false, false, false, true, false]
    );
}
