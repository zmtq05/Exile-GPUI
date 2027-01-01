use std::{cell::Cell, fs, path::PathBuf, rc::Rc, time::Duration};

use exile_app::ui::{
    SessionModel,
    settings_window::{SettingsEvent, SettingsSection, SettingsStore, SettingsWindow},
    theme::Theme,
};
use exile_core::settings::Settings;
use gpui::{
    AppContext as _, Context, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};

use super::{activate, delayed, session};
use crate::leak_check::LeakCheck;

pub(super) fn open_search(
    app: &mut TestAppContext,
    path: PathBuf,
    search: PathBuf,
) -> (
    Entity<SettingsStore>,
    Entity<SettingsWindow>,
    VisualTestContext,
) {
    app.update(|cx| cx.set_global(Theme::new("Gulim".into(), &Default::default())));
    let store = app.new(|_| {
        SettingsStore::new(Settings::default(), path, search, |_| {
            panic!("즉시 저장 중 재시작")
        })
    });
    let model = app.new(|_| SessionModel {
        session: session(),
        debug: Default::default(),
        force_redraw: false,
    });
    let (view, cx) = app.add_window_view(|window, cx| {
        SettingsWindow::new(
            store.clone(),
            model,
            vec![],
            SettingsSection::SearchStrings,
            window,
            cx,
        )
    });
    (store, view, cx)
}

fn opacity(value: u8) -> impl FnOnce(&mut SettingsStore, &mut Context<SettingsStore>) {
    move |store, cx| {
        let mut live = store.live().clone();
        live.ui.overlay_opacity = value;
        store.apply_live(live, cx);
    }
}

#[gpui::test]
async fn settings_live_save_survives_search_discard_and_close(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let search = dir.path().join("search_strings.toml");
    fs::write(&path, "[timing]\ncopy_wait_ms = 100\n").unwrap();
    let source = "# keep\n[[list]]\nid = 'vendor'\nname = 'Original'\n";
    fs::write(&search, source).unwrap();
    let (store, view, mut cx) = open_search(app, path.clone(), search.clone());
    let closes = Rc::new(Cell::new(0));
    let count = closes.clone();
    let _events = app.update(|cx| {
        cx.subscribe(&view, move |_, event: &SettingsEvent, _| {
            if matches!(event, SettingsEvent::Close) {
                count.set(count.get() + 1);
            }
        })
    });
    activate(&mut cx);
    let list = cx.debug_bounds("search-list-0").unwrap().center();
    cx.simulate_click(list, Modifiers::default());
    cx.run_until_parked_with_frame();
    let name = view.read_with(&cx, |view, _| {
        view.search_input("search-list-name").unwrap().clone()
    });
    let field = cx.debug_bounds("search-list-name").unwrap().center();
    cx.simulate_click(field, Modifiers::default());
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("Draft");
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("search-dirty").is_some());
    let external = source.replace("Original", "External");
    fs::write(&search, &external).unwrap();

    let reload = cx.debug_bounds("search-reload").unwrap().center();
    cx.simulate_mouse_down(reload, MouseButton::Left, Modifiers::default());
    cx.advance_clock(Duration::from_millis(499));
    cx.simulate_mouse_up(reload, MouseButton::Left, Modifiers::default());
    assert!(!cx.simulate_close());
    cx.run_until_parked_with_frame();
    assert_eq!(closes.get(), 0);
    assert_eq!(
        name.read_with(&cx, |input, _| input.text().to_owned()),
        "Draft"
    );
    let keep = cx.debug_bounds("settings-close-keep").unwrap().center();
    cx.simulate_click(keep, Modifiers::default());
    cx.run_until_parked_with_frame();

    let reload = cx.debug_bounds("search-reload").unwrap().center();
    cx.simulate_mouse_down(reload, MouseButton::Left, Modifiers::default());
    cx.advance_clock(Duration::from_millis(500));
    store.update(app, opacity(70));
    let pending = store.clone();
    let reapply = delayed(app, move |cx| pending.update(cx, opacity(80)));
    cx.simulate_mouse_up(reload, MouseButton::Left, Modifiers::default());
    reapply.await;
    cx.run_until_parked_with_frame();
    assert_eq!(
        name.read_with(&cx, |input, _| input.text().to_owned()),
        "External"
    );
    assert!(cx.debug_bounds("search-dirty").is_none());

    let saved = || Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved().ui.overlay_opacity, 80);
    store.update(app, opacity(90));
    assert!(!cx.simulate_close());
    assert_eq!(closes.get(), 1);
    let released = view.downgrade();
    drop(view);
    cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    released.assert_released();
    assert_eq!(fs::read_to_string(&search).unwrap(), external);
    let saved = saved();
    assert_eq!(saved.timing.copy_wait_ms, 100);
    assert_eq!(saved.ui.overlay_opacity, 90);
    assert_eq!(app.read(|cx| cx.global::<Theme>().overlay_opacity), 90);
}
