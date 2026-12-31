use super::{
    super::user_window_tests::{coordinator, drain},
    *,
};
use crate::{
    app::{lab_import::tests::watch_copied_image, tests::app_fixtures},
    ui::leak_check::LeakCheck,
    watch::WatchResult,
};
use gpui::{TestAppContext, TestBackgroundExecutorExt as _};
use std::time::Duration;

fn preview(c: &mut Coordinator, app: &TestAppContext) -> (u64, async_channel::Receiver<MenuInput>) {
    let token = c.lab.next_token();
    c.lab.files.set_import_token(token);
    let (tx, updates) = async_channel::unbounded();
    let job = ImportJob {
        token,
        pid: 1,
        launch_sequence: 10,
        files: c.lab.files.clone(),
        tx,
    };
    let executor = app.background_executor().clone();
    let task = app.background_executor().spawn(async move {
        watch_copied_image(&job, &executor).await;
    });
    c.lab.import = Some((token, task));
    app.run_until_parked();
    assert!(matches!(updates.try_recv(), Ok(MenuInput::LabImport {
        token: received, update: ImportUpdate::ImageCopied
    }) if received == token));
    c.lab_import_update(token, ImportUpdate::ImageCopied);
    let MenuInput::LabImport {
        token: received,
        update,
    } = updates.try_recv().unwrap()
    else {
        panic!("미리보기 누락");
    };
    assert_eq!(received, token);
    c.lab_import_update(token, update);
    assert!(c.lab.pending.is_some());
    (token, updates)
}

#[gpui::test]
async fn lab_import_and_guide_reload_replace_only_the_expired_notice(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    let home = tempfile::tempdir().unwrap();
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    let (_, guide) = app_fixtures();
    let now = || app.background_executor().now();
    c.lab = LabState::new(home.path());
    c.lab.set_enabled(true);
    let (old, declined) = preview(&mut c, app);
    c.lab.decide_image(old, false);
    app.run_until_parked();
    assert!(declined.is_closed() && declined.is_empty());
    let (current, confirmed) = preview(&mut c, app);
    c.lab.decide_image(old, true);
    let image = c.lab.pending.as_ref().unwrap().image.clone();
    assert!(c.lab.files.load().image.is_none());
    let queue = c.windows.notices.queue_mut();
    let pending = queue.find("lab-import").unwrap();
    queue.first_shown(pending, now());
    let deadline = c.windows.notices.deadline().unwrap();
    c.lab.decide_image(current, true);
    app.run_until_parked();
    let saved = confirmed.try_recv().unwrap();
    assert!(confirmed.is_closed() && confirmed.is_empty());
    assert!(c.lab.files.load().image.is_some());

    let callbacks = [
        Some(MenuInput::LabImport {
            token: old,
            update: ImportUpdate::SaveFailed,
        }),
        Some(saved),
        Some(MenuInput::Reload(WatchResult::Guide(Ok((guide, vec![]))))),
        None,
    ];
    let (tx, due) = async_channel::unbounded();
    let deliveries = callbacks.map(|message| {
        let alarm = app.background_executor().timer(deadline - now());
        let tx = tx.clone();
        app.spawn(async move |cx| {
            alarm.await;
            cx.background_executor().simulate_random_delay().await;
            tx.try_send(message).unwrap();
        })
    });
    drop(tx);
    app.advance_clock(deadline - now() - Duration::from_millis(1));
    assert!(due.is_empty());
    app.advance_clock(Duration::from_millis(1));
    futures::future::join_all(deliveries).await;
    assert_eq!(due.len(), 4);
    assert!(due.is_closed());
    while let Ok(message) = due.try_recv() {
        let Some(input) = message else {
            c.windows.notices.queue_mut().expire(now());
            continue;
        };
        c.menu_tx.try_send(input).unwrap();
        drain(&mut c, &mut cx).await;
        while let Ok(notice) = c.notices.rx.try_recv() {
            c.windows.notices.publish(notice);
        }
        let queue = c.windows.notices.queue_mut();
        for key in ["lab-import", "guide-reload"] {
            if let Some(id) = queue.find(key) {
                queue.first_shown(id, now());
            }
        }
    }
    c.lab_import_update(current, ImportUpdate::Finished);
    assert!(!c.lab.is_importing());
    assert!(Arc::ptr_eq(c.lab.assets.image.as_ref().unwrap(), &image));
    let queue = c.windows.notices.queue_mut();
    let reloaded = queue.find("guide-reload").unwrap();
    let success = queue.find("lab-import").unwrap();
    assert_ne!(pending, success);
    assert!(queue.get(pending).is_none());
    assert_eq!(queue.get(success).unwrap().level, NoticeLevel::Success);
    assert_eq!(queue.get(reloaded).unwrap().level, NoticeLevel::Info);
    let end = c.windows.notices.deadline().unwrap();
    assert_eq!(end - deadline, Duration::from_secs(2));
    app.advance_clock(end - now() - Duration::from_millis(1));
    let queue = c.windows.notices.queue_mut();
    queue.expire(now());
    assert!(queue.get(success).is_some());
    assert!(queue.get(reloaded).is_some());
    queue.first_shown(success, now());
    queue.first_shown(reloaded, now());
    app.advance_clock(Duration::from_millis(1));
    queue.expire(now());
    assert!(queue.get(success).is_none());
    assert!(queue.get(reloaded).is_none());
    assert!(c.windows.notices.deadline().is_none());
}
