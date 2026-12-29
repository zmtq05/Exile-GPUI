use super::*;
use crate::ui::leak_check::LeakCheck;
use gpui::TestBackgroundExecutorExt as _;

fn progress(state: UpdateState) -> PackEvent {
    PackEvent::Progress(UpdateEvent::Pack(state))
}

#[gpui::test]
async fn datapack_retry_and_quit_leave_one_loadable_pack(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    let home = tempfile::tempdir().unwrap();
    let name = datapack_dir_name(Game::Poe1);
    let staged = home.path().join(format!("{name}.staged")).join(name);
    let live = home.path().join(name);
    copy_dir(&fixture(), &live);
    copy_dir(&fixture(), &staged);
    let meta = staged.join("meta.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    let updated = "3.99.0";
    assert_ne!(manifest["patch"], updated);
    manifest["patch"] = updated.into();
    fs::write(meta, serde_json::to_vec(&manifest).unwrap()).unwrap();

    let (startup, attempts) = start(app, home.path());
    let (first, old) = attempts.next(app);
    old.try_send(progress(UpdateState::Checking)).unwrap();
    old.try_send(failure("첫 다운로드 실패")).unwrap();
    assert!(shows(app, "startup-retry"));
    click(app, "startup-retry");
    let (control, events) = attempts.next(app);
    assert!(!Arc::ptr_eq(&first, &control));
    assert!(old.try_send(failure("늦은 실패")).is_err());
    events
        .try_send(progress(UpdateState::Downloading {
            received: 4,
            total: 8,
        }))
        .unwrap();
    assert!(shows(app, "startup-progress"));
    let screen = window(app);
    let close = app.spawn(async move |cx| {
        cx.background_executor().simulate_random_delay().await;
        assert!(!screen.simulate_close());
    });

    let root = home.path().to_owned();
    let executor = app.background_executor().clone();
    let install = control.clone();
    let updates = events.clone();
    let worker = app.background_executor().spawn(async move {
        executor.simulate_random_delay().await;
        updates.try_send(progress(UpdateState::Installing)).unwrap();
        apply_staged(&root, Game::Poe1)(&install.cancel).unwrap()
    });
    close.await;
    let applied = worker.await;
    app.run_until_parked();
    assert_eq!(control.cancel.is_cancelled(), !applied);
    assert_eq!(control.cancel.is_committing(), applied);
    let active: serde_json::Value =
        serde_json::from_slice(&fs::read(live.join("meta.json")).unwrap()).unwrap();
    assert_eq!(active["patch"] == updated, applied);
    assert_eq!(
        live.with_extension("prev").join("meta.json").is_file(),
        applied
    );
    assert_eq!(staged.join("meta.json").is_file(), !applied);
    assert!(!startup.is_ready());
    assert!(!shows(app, "startup-retry"));

    let reply = if applied {
        Err(anyhow!("종료 뒤 도착한 세션 복원 오류"))
    } else {
        Ok(None)
    };
    events.try_send(PackEvent::Finished(reply)).unwrap();
    assert!(startup.await.unwrap().is_none());
    assert_eq!(attempts.restarts(), 0);
    assert!(attempts.none());
    assert!(events.is_closed());

    let exe = home.path().join("bin");
    let ready = run_prepare(home.path(), &exe, "").unwrap().unwrap();
    assert_eq!(ready.check_for_update, applied);
    assert_eq!(ready.notices.len(), usize::from(!applied));
    assert!(!staged.exists());
    assert_eq!(ready.pack.meta.patch, updated);
    assert!(!live.with_extension("prev").exists());
}
