use super::*;
use crate::ui::leak_check::LeakCheck;
use gpui::TestBackgroundExecutorExt as _;

#[gpui::test]
async fn settings_quit_drains_reapply_after_the_original_window_closes(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    let (path, settings, session) = setup(app, "race-quit", |_| panic!("종료 중 재시작"));
    let lock = settings.read_with(app, |store, _| store.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let original = open_window(app, &settings, &session);
    submit_and_close(original, app);
    let reopened = open_window(app, &settings, &session);
    let resize = |store: &mut SettingsStore, size, cx: &mut gpui::Context<SettingsStore>| {
        let mut live = store.live().clone();
        live.ui.font_size = size;
        store.apply_live(live, cx);
    };
    settings.update(app, |store, cx| resize(store, 15, cx));
    app.run_until_parked();

    let quitting = Rc::new(Cell::new(false));
    let started = quitting.clone();
    let target = settings.clone();
    let edit = app.spawn(async move |mut cx| {
        cx.background_executor().simulate_random_delay().await;
        let expected = if started.get() { 15 } else { 16 };
        target.update(&mut cx, |store, cx| resize(store, 16, cx));
        expected
    });
    let target = settings.clone();
    let mut quit = app.spawn(async move |mut cx| {
        cx.background_executor().simulate_random_delay().await;
        quitting.set(true);
        let drain = target.update(&mut cx, |store, cx| store.begin_quit(cx));
        reopened
            .update(&mut cx, |_, window, _| window.remove_window())
            .unwrap();
        drain.await;
    });
    let expected = edit.await;
    app.run_until_parked();
    assert!(app.windows().is_empty());
    assert!(futures::poll!(&mut quit).is_pending());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
    settings.update(app, |store, cx| resize(store, 17, cx));
    drop(gate);
    quit.await;
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.paths.datapack_dir, RESTART_PACK);
    assert_eq!(saved.timing.copy_wait_ms, 100);
    assert_eq!(saved.ui.font_size, expected);
    assert_eq!(app.read(|cx| cx.global::<Theme>().font_size), expected);
}
