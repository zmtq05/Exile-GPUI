use exile_core::state::{SlotState, load_or_default, slot_path};
use futures::{StreamExt as _, stream::FuturesUnordered};
use gpui::{AsyncApp, TestAppContext, TestBackgroundExecutorExt as _};
use std::{path::Path, time::Duration};

use super::{super::user_window_tests::coordinator, Coordinator, SaveQueue};
use crate::{
    app::{MenuInput, startup::enqueue_slots, tests::app_fixtures},
    save_queue::SaveDone,
    slots::{ImportTarget, ImportedPob},
    ui::leak_check::LeakCheck,
    watch::{self, Debounce, QUIET, Target, WatchResult},
};

const POB: &str = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");

fn enqueue(c: &Coordinator, cx: &mut AsyncApp, home: &Path, queue: &SaveQueue) {
    c.model.update(cx, |m, _| {
        enqueue_slots(
            &mut m.session,
            home,
            queue,
            &mut c.saves.tracker.borrow_mut(),
            false,
        );
    });
}

fn flush(queue: SaveQueue, done: async_channel::Receiver<SaveDone>, path: &Path) -> SaveDone {
    queue.shutdown();
    assert!(done.is_closed());
    std::iter::from_fn(|| done.try_recv().ok())
        .filter(|ack| ack.path == path)
        .reduce(|previous, next| {
            assert!(previous.result.is_ok());
            assert!(previous.generation < next.generation);
            next
        })
        .unwrap()
}

#[gpui::test]
async fn slots_reused_during_import_keep_the_latest_save_across_a_guide_reload(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let home = tempfile::tempdir().unwrap();
    let path = slot_path(home.path(), 2).unwrap();
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    let first_pob = c.model.read_with(&cx, |m, _| {
        m.session.active_state().pob.as_ref().unwrap().raw.clone()
    });
    let (completion, inbox) = async_channel::unbounded();
    c.saves.done_rx = inbox;
    let (tx, done) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    c.model.update(&mut cx, |m, _| {
        m.session.select_slot(2).unwrap();
        m.session.rename_slot(2, "old").unwrap();
    });
    enqueue(&c, &mut cx, home.path(), &queue);
    let original = flush(queue, done, &path);
    assert!(original.result.is_ok());
    assert_eq!(load_or_default::<SlotState>(&path).value.guide_name, "old");
    let old = c.model.update(&mut cx, |m, _| {
        let obsolete = m.session.begin_import(ImportTarget::Current).unwrap();
        m.session.delete_slot(2).unwrap();
        assert_eq!(m.session.add_slot().unwrap(), 2);
        obsolete
    });
    completion
        .try_send(SaveDone {
            result: Err("old lifetime".into()),
            ..original
        })
        .unwrap();
    c.drain_save_and_notices(&mut cx);
    assert!(!c.model.read_with(&cx, |m, _| m.session.slots_unsettled()));

    let new = c.model.update(&mut cx, |m, _| {
        m.session.begin_import(ImportTarget::Current).unwrap()
    });
    assert_eq!(old.slot, new.slot);
    assert_ne!(old.request, new.request);
    let (pack, guide) = app_fixtures();
    let (tx, done) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    let mut watch = Debounce::default();
    let dir = home.path().join("guide");
    let change = dir.join("act-1.toml");
    let target = watch::classify(&change, &[dir], home.path()).unwrap();
    let executor = app.background_executor().clone();
    let now = || executor.now();
    watch.touch(target, now());
    app.advance_clock(QUIET - Duration::from_millis(1));
    watch.touch(target, now());
    app.advance_clock(Duration::from_millis(1));
    assert!(watch.due(now()).is_empty());
    app.advance_clock(QUIET - Duration::from_millis(1));
    assert_eq!(watch.due(now()), [Target::Guide]);
    assert!(watch.due(now()).is_empty());

    enum Change {
        Import(crate::slots::ImportToken),
        Switch,
        Reload,
        Autosave,
    }
    let mut order: FuturesUnordered<_> = [
        Change::Import(old),
        Change::Import(new),
        Change::Switch,
        Change::Reload,
        Change::Autosave,
    ]
    .into_iter()
    .map(|change| {
        app.spawn(async move |cx| {
            cx.background_executor().simulate_random_delay().await;
            change
        })
    })
    .collect();
    while let Some(change) = order.next().await {
        match change {
            Change::Import(token) => c.model.update(&mut cx, |m, _| {
                let stamp = if token == new { "current" } else { "obsolete" };
                let active = m.session.active_slot();
                let parsed = ImportedPob::parse(POB.into(), &pack);
                assert_eq!(m.session.finish_import(token, parsed, stamp), token == new);
                assert_eq!(m.session.active_slot(), active);
            }),
            Change::Switch => c
                .model
                .update(&mut cx, |m, _| m.session.select_slot(1).unwrap()),
            Change::Reload => {
                let before = c.model.read_with(&cx, |m, _| m.session.view_generation());
                c.menu_tx
                    .try_send(MenuInput::Reload(WatchResult::Guide(Ok((
                        guide.clone(),
                        vec![],
                    )))))
                    .unwrap();
                assert!(!c.drain_inputs(&mut cx, None, &mut false, &mut false).await);
                assert!(c.model.read_with(&cx, |m, _| m.session.view_generation()) > before);
            }
            Change::Autosave => enqueue(&c, &mut cx, home.path(), &queue),
        }
    }

    c.model.update(&mut cx, |m, _| {
        assert_eq!(m.session.active_slot(), 1);
        assert_eq!(
            m.session.active_state().pob.as_ref().unwrap().raw,
            first_pob
        );
        m.session.rename_slot(2, "latest").unwrap();
    });
    enqueue(&c, &mut cx, home.path(), &queue);
    let latest = flush(queue, done, &path);
    assert!(latest.result.is_ok());
    assert!(latest.generation >= 3);
    let disk = load_or_default::<SlotState>(&path);
    assert!(disk.writable && disk.notices.is_empty());
    assert_eq!(disk.value.guide_name, "latest");
    let pob = disk.value.pob.unwrap();
    assert_eq!(pob.imported_at, "current");
    assert_eq!(pob.raw, POB);

    let stale = SaveDone {
        generation: latest.generation - 1,
        ..latest.clone()
    };
    let failed = |ack: &SaveDone| SaveDone {
        result: Err("full".into()),
        ..ack.clone()
    };
    for (ack, needs_retry) in [
        (failed(&latest), true),
        (stale.clone(), true),
        (latest, false),
        (failed(&stale), false),
    ] {
        completion.try_send(ack).unwrap();
        c.drain_save_and_notices(&mut cx);
        assert_eq!(
            c.model.read_with(&cx, |m, _| m.session.slots_unsettled()),
            needs_retry
        );
    }
}
