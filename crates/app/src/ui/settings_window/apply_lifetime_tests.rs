#[path = "../../../tests/ui/settings_window/navigation.rs"]
mod navigation;
#[path = "../../../tests/race_stress/settings_shutdown.rs"]
mod race_stress;
#[path = "../../../tests/ui/text_commit.rs"]
mod text_commit;

use std::{
    cell::Cell,
    io,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use exile_core::{
    game::Game,
    game_config::GameKeys,
    geometry::PhysicalRect,
    log::LogEvent,
    notepad,
    search_strings::SearchStrings,
    settings::{Hotkey, KeyName, Modifiers as HotkeyModifiers, SettingKey, Settings},
};
use exile_platform::log_reader::LogStatus;
use gpui::{
    AppContext, ClipboardItem, ClipboardKind, Entity, EntityInputHandler as _, Modifiers,
    MouseButton, MouseDownEvent, Platform as _, PlatformInput, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px, size,
};

use super::{Commit, GameIni, SettingsSection, SettingsStore, SettingsWindow};
use crate::{
    app_update::AppUpdateState,
    datapack_update::{UpdateControl, UpdateState},
    omni::DetectOutcome,
    overlay::{OverlayHandle, OverlayWindow, WindowTheme, settings_rect},
    save_queue::{SaveDone, SaveQueue},
    ui::{
        SessionModel,
        notepad::QolModel,
        pending_settings::{PendingSettings, PendingValue},
        text_input::TextInput,
        theme::Theme,
    },
};

impl SettingsStore {
    #[cfg(windows)]
    pub(crate) fn test_restart_with_timing(
        &mut self,
        pack: Arc<exile_core::datapack::DataPack>,
        cx: &mut gpui::Context<Self>,
    ) {
        let base = self.base.clone();
        let mut next = (*base).clone();
        next.paths.datapack_dir = RESTART_PACK.into();
        next.timing.copy_wait_ms = 110;
        let restart = Commit::Restart(SettingsSection::Advanced);
        assert!(self.commit(&base, &next, restart, pack, cx));
    }

    pub(crate) fn test_save_search(&mut self, cx: &mut gpui::Context<Self>) {
        let strings = SearchStrings::parse(
            self.search_strings_file(),
            "[[list]]\nid = 'mine'\nname = 'mine'\n",
        )
        .unwrap();
        assert!(self.commit_search(
            Arc::new(strings),
            super::SearchSaveMode::IfUnchanged(Some(b"original".to_vec())),
            false,
            cx,
        ));
    }
}

const SOURCE: &str = "[timing]\ncopy_wait_ms = 100\n";

fn setup(
    app: &mut TestAppContext,
    case: &str,
    restart: fn(SettingsSection) -> io::Result<()>,
) -> (PathBuf, Entity<SettingsStore>, Entity<SessionModel>) {
    let path = std::env::temp_dir().join(format!(
        "exile-apply-lifetime-{}-{case}.toml",
        std::process::id()
    ));
    std::fs::write(&path, SOURCE).unwrap();
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let settings = app.new(|_| {
        SettingsStore::new(
            Settings::default(),
            path.clone(),
            path.with_file_name("search_strings.toml"),
            restart,
        )
    });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(
        exile_core::datapack::DataPack::load(
            &root.join("datapack-mini"),
            exile_core::game::Game::Poe1,
        )
        .unwrap(),
    );
    let guide = exile_core::guide::read_guide_files(&exile_core::guide::guide_files_in(
        &root.join("guide/valid"),
    ))
    .unwrap();
    let bank = crate::slots::SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = app.new(|_| SessionModel {
        session: crate::session::Session::new(pack, guide, bank, &Settings::default()).unwrap(),
        debug: Default::default(),
        force_redraw: false,
    });
    (path, settings, session)
}

fn open_window(
    app: &mut TestAppContext,
    settings: &Entity<SettingsStore>,
    session: &Entity<SessionModel>,
) -> OverlayHandle<SettingsWindow> {
    OverlayWindow::open_test_window(app, WindowTheme::Global, |window, cx| {
        SettingsWindow::new(
            settings.clone(),
            session.clone(),
            Vec::new(),
            SettingsSection::Advanced,
            window,
            cx,
        )
    })
    .unwrap()
    .handle()
}

#[test]
fn theme_background_clamps_alpha_and_uses_the_expected_surface() {
    let mut theme = Theme::new("Malgun Gothic".into(), &Default::default());
    let dark = theme.colors.background;
    let chrome = theme.colors.settings_chrome;
    for (opacity, alpha, surface) in [
        (0, 0.2, dark),
        (20, 0.2, dark),
        (55, 0.55, dark),
        (89, 0.89, dark),
        (90, 0.9, chrome),
        (100, 1., chrome),
        (255, 1., chrome),
    ] {
        theme.overlay_opacity = opacity;
        assert_eq!(
            theme.background(),
            gpui::Rgba {
                a: alpha,
                ..surface
            }
        );
    }
}

#[test]
fn per_overlay_opacity_only_apply_repaints_quick_note() {
    use crate::ui::notepad::QuickNoteView;
    use exile_core::settings::OverlayKind;

    let mut app = TestAppContext::single();
    let (path, settings, _) = setup(&mut app, "quick-note-opacity", |_| Ok(()));
    let notes = app.new(|_| QolModel::default());
    let handle = app.add_window(|_, cx| QuickNoteView::new(notes, cx));
    app.run_until_parked();
    settings.update(&mut app, |settings, cx| {
        let mut live = settings.live().clone();
        live.ui
            .overlay_opacities
            .set(OverlayKind::Notepad, Some(40));
        settings.apply_live(live, cx);
    });
    app.run_until_parked_with_frame();
    handle
        .update(&mut app, |_, window, _| {
            let expected = gpui::Rgba {
                a: 0.4,
                ..crate::ui::theme::QUICK_NOTE_BACKGROUND
            };
            assert!(
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| { quad.background.as_solid() == Some(expected.into()) })
            );
        })
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn opacity_only_apply_refreshes_an_unsubscribed_overlay_window() {
    use gpui::{IntoElement, Render, Styled as _};

    struct Overlay(Rc<Cell<u8>>);
    impl Render for Overlay {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let theme = cx.global::<Theme>();
            self.0.set(theme.overlay_opacity);
            crate::ui::widgets::panel(theme, 1.).size_full()
        }
    }

    let mut app = TestAppContext::single();
    let (path, settings, _) = setup(&mut app, "opacity-refresh", |_| Ok(()));
    let rendered = Rc::new(Cell::new(0));
    let handle = app.add_window(|_, _| Overlay(rendered.clone()));
    app.run_until_parked();
    assert_eq!(rendered.get(), 100);
    settings.update(&mut app, |settings, cx| {
        let mut live = settings.live().clone();
        live.ui.overlay_opacity = 45;
        settings.apply_live(live, cx);
        assert_eq!(cx.global::<Theme>().overlay_opacity, 45);
    });
    app.run_until_parked_with_frame();
    assert_eq!(rendered.get(), 45);
    handle
        .update(&mut app, |_, window, cx| {
            assert!(window.painted_quads().iter().any(|quad| {
                quad.background.as_solid()
                    == Some(
                        gpui::Rgba {
                            a: 0.45,
                            ..cx.global::<Theme>().colors.background
                        }
                        .into(),
                    )
            }));
        })
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn layout_shift_diagnostic_copy_keeps_the_button_under_the_pointer() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "copy-layout", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let mut cx = VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let id = "settings-copy-diagnostics";
    let before = cx.debug_bounds(id).unwrap();
    cx.simulate_click(before.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-copy-diagnostics-done").is_some());
    assert_eq!(cx.debug_bounds(id).unwrap(), before);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn diagnostic_copy_reads_live_state_with_debug_panel_off() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "diagnostic-copy-live", |_| Ok(()));
    session.update(&mut app, |model, _| {
        model.session.apply_log(
            &LogEvent::LevelUp {
                character: "SyntheticPrivateCharacter".into(),
                level: 2,
            },
            0,
        );
        model.session.apply_log_status(LogStatus::Unreadable {
            path: PathBuf::from("synthetic-private-log-path"),
            kind: io::ErrorKind::PermissionDenied,
            reason: "synthetic raw log-reader error".into(),
        });
        model.debug.key_start_error = Some("synthetic raw hook error".into());
        model.debug.record_detect(
            None,
            Some(DetectOutcome::List("SyntheticPrivateList".into())),
            10,
        );
    });
    assert!(!settings.read_with(&app, |settings, _| settings.base.debug.panel));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let advanced = cx
        .debug_bounds("settings-section-advanced")
        .unwrap()
        .center();
    cx.simulate_click(advanced, Modifiers::default());
    cx.run_frame();
    let copy = cx
        .debug_bounds("settings-copy-diagnostics")
        .unwrap()
        .center();
    cx.simulate_click(copy, Modifiers::default());
    assert_eq!(
        cx.platform().read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some(format!(
            "version={}\ncommit={}\ngame=poe1\npack_patch=3.29.3.4\npack_format=1\nlog_reader=error\nlog_paused=false\ninput_hook=error\nscreen_detection=matched",
            env!("CARGO_PKG_VERSION"),
            crate::logging::BUILD_COMMIT,
        ).as_str()),
    );

    session.update(cx, |model, _| {
        assert!(model.debug.stats.is_none());
        model.debug.key_start_error = None;
        model.debug.hook_ready = true;
    });
    cx.simulate_click(copy, Modifiers::default());
    assert_eq!(
        cx.platform().read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some(format!(
            "version={}\ncommit={}\ngame=poe1\npack_patch=3.29.3.4\npack_format=1\nlog_reader=error\nlog_paused=false\ninput_hook=ready\nscreen_detection=matched",
            env!("CARGO_PKG_VERSION"),
            crate::logging::BUILD_COMMIT,
        ).as_str()),
    );

    session.update(cx, |model, _| {
        model.session.apply_log_status(LogStatus::Unreadable {
            path: PathBuf::from("synthetic-missing-log-path"),
            kind: io::ErrorKind::NotFound,
            reason: "synthetic raw missing-file error".into(),
        });
        model
            .session
            .toggle_log_pause(std::time::Instant::now(), None);
        model.debug.clear_hook();
        model
            .debug
            .record_detect(None, Some(DetectOutcome::NotFound), 20);
    });
    cx.simulate_click(copy, Modifiers::default());
    assert_eq!(
        cx.platform().read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some(format!(
            "version={}\ncommit={}\ngame=poe1\npack_patch=3.29.3.4\npack_format=1\nlog_reader=missing\nlog_paused=true\ninput_hook=waiting\nscreen_detection=not_found",
            env!("CARGO_PKG_VERSION"),
            crate::logging::BUILD_COMMIT,
        ).as_str()),
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn diagnostic_copy_reports_background_failure_until_a_successful_retry() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "diagnostic-copy-background", |_| Ok(()));
    session.update(&mut app, |model, _| {
        model.session.apply_log_status(LogStatus::Unreadable {
            path: PathBuf::from("synthetic-private-log-path"),
            kind: io::ErrorKind::PermissionDenied,
            reason: "synthetic raw log-reader error".into(),
        });
        model.debug.key_start_error = Some("synthetic raw hook error".into());
    });
    let (release, gate) = async_channel::bounded(1);
    let (started, attempts) = async_channel::unbounded();
    let (written, writes) = async_channel::unbounded();
    app.update(|cx| {
        cx.set_global(super::TextInputClipboard::new(
            || panic!("unexpected clipboard read"),
            move |text| {
                let (gate, started, written) = (gate.clone(), started.clone(), written.clone());
                async move {
                    started.try_send(()).unwrap();
                    let succeeds = gate.recv().await.unwrap();
                    if succeeds {
                        written.try_send(text).unwrap();
                    }
                    succeeds.then_some(1)
                }
            },
        ));
    });
    let handle = open_window(&mut app, &settings, &session);
    let mut cx = VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let modifiers = Modifiers::default();
    let advanced = cx
        .debug_bounds("settings-section-advanced")
        .unwrap()
        .center();
    cx.simulate_click(advanced, modifiers);
    cx.run_frame();
    let copy = cx
        .debug_bounds("settings-copy-diagnostics")
        .unwrap()
        .center();
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("sentinel".into()),
    );
    let error = "settings-copy-diagnostics-error";
    let done = "settings-copy-diagnostics-done";
    assert!(cx.debug_bounds(error).is_none());
    assert!(cx.debug_bounds(done).is_none());

    for succeeds in [false, true] {
        cx.simulate_click(copy, modifiers);
        cx.run_until_parked_with_frame();
        attempts.try_recv().unwrap();
        assert!(writes.is_empty());
        assert_eq!(
            cx.platform()
                .read_clipboard(ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("sentinel")
        );
        assert!(cx.debug_bounds(error).is_none());
        assert!(cx.debug_bounds(done).is_none());
        release.try_send(succeeds).unwrap();
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds(error).is_some(), !succeeds);
        assert_eq!(cx.debug_bounds(done).is_some(), succeeds);
        let feedback = cx
            .debug_bounds(if succeeds { done } else { error })
            .unwrap();
        assert_eq!(feedback.center().y, copy.y);
        assert!(cx.debug_bounds("settings-save-error").is_none());
        if !succeeds {
            assert!(writes.is_empty());
        }
    }
    assert_eq!(
        writes.try_recv().unwrap(),
        format!(
            "version={}\ncommit={}\ngame=poe1\npack_patch=3.29.3.4\npack_format=1\nlog_reader=error\nlog_paused=false\ninput_hook=error\nscreen_detection=not_run",
            env!("CARGO_PKG_VERSION"),
            crate::logging::BUILD_COMMIT,
        )
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn diagnostic_copy_acts_on_left_click_during_composition() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "diagnostic-copy-ime", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let view = handle.root(&mut app).unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let modifiers = Modifiers::default();
    let advanced = cx
        .debug_bounds("settings-section-advanced")
        .unwrap()
        .center();
    cx.simulate_click(advanced, modifiers);
    cx.run_frame();
    let position = cx
        .debug_bounds("settings-copy-diagnostics")
        .unwrap()
        .center();
    let input = view.read_with(cx, |view, _| view.input().clone());
    let sentinel = "synthetic clipboard sentinel";
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(sentinel.into()),
    );
    for button in [MouseButton::Right, MouseButton::Middle] {
        cx.simulate_mouse_down(position, button, modifiers);
        cx.simulate_mouse_up(position, button, modifiers);
        assert_eq!(
            cx.platform()
                .read_clipboard(ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some(sentinel)
        );
    }

    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    for before_redraw in [true, false] {
        cx.platform().write_clipboard(
            ClipboardKind::Standard,
            ClipboardItem::new_string(sentinel.into()),
        );
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(None, "명", None, window, cx);
            });
            if before_redraw {
                let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                assert!(result.default_prevented);
                assert!(result.propagate);
            }
        });
        if !before_redraw {
            cx.run_until_parked_with_frame();
            cx.update(|window, cx| {
                let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                assert!(result.default_prevented);
                assert!(result.propagate);
            });
        }
        cx.simulate_mouse_up(position, MouseButton::Left, modifiers);
        assert!(!input.read_with(cx, |input, _| input.is_composing()));
        assert!(
            cx.platform()
                .read_clipboard(ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap()
                .starts_with("version=")
        );
        cx.run_until_parked_with_frame();
    }

    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(sentinel.into()),
    );
    cx.simulate_mouse_down(position, MouseButton::Left, modifiers);
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "명", None, window, cx);
    });
    cx.simulate_mouse_up(position, MouseButton::Left, modifiers);
    assert!(
        cx.platform()
            .read_clipboard(ClipboardKind::Standard)
            .unwrap()
            .text()
            .unwrap()
            .starts_with("version=")
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn settings_size_scales_with_font_and_fits_the_work_area() {
    let work = PhysicalRect {
        x: 0,
        y: 0,
        width: 760,
        height: 600,
    };
    let base = SettingsWindow::content_size(14);
    assert_eq!(base, (780, 680));
    let larger = SettingsWindow::content_size(16);
    assert!(larger.0 > base.0 && larger.1 > base.1);
    assert_eq!(SettingsWindow::content_size(21), (1170, 1020));
    assert_eq!(settings_rect(work, larger, None), work);
}

#[test]
fn settings_sections_and_text_edits_share_the_same_viewport() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "viewport", |_| Ok(()));
    let handle = app.add_window(|window, cx| {
        SettingsWindow::new(
            settings,
            session,
            Vec::new(),
            SettingsSection::Advanced,
            window,
            cx,
        )
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    let viewport = size(px(420.), px(380.));
    cx.simulate_resize(viewport);
    cx.run_until_parked_with_frame();
    let close = cx.debug_bounds("settings-close").unwrap();
    for selector in [
        "settings-game_exe_names-0-delete",
        "settings-game_exe_names-0",
        "settings-game_exe_names-add-disabled",
    ] {
        let control = cx.debug_bounds(selector).unwrap();
        assert!(control.right() <= viewport.width);
        assert!(control.bottom() <= viewport.height);
    }
    let field = cx.debug_bounds("settings-datapack_dir").unwrap().center();
    cx.simulate_click(field, Modifiers::default());
    cx.simulate_input("log.txt");
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("settings-close").unwrap(), close);
    assert!(cx.debug_bounds("settings-apply-band").unwrap().bottom() <= viewport.height);

    let general = cx
        .debug_bounds("settings-section-general")
        .unwrap()
        .center();
    cx.simulate_click(general, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("settings-close").unwrap(), close);
    assert!(cx.debug_bounds("settings-hotkeys-reset-disabled").is_none());
    let hotkeys = cx
        .debug_bounds("settings-section-hotkeys")
        .unwrap()
        .center();
    cx.simulate_click(hotkeys, Modifiers::default());
    cx.run_until_parked_with_frame();
    let reset = cx.debug_bounds("settings-hotkeys-reset-disabled").unwrap();
    assert!(reset.right() <= viewport.width);

    navigation::open_section(cx, "guide");
    assert_eq!(cx.debug_bounds("settings-close").unwrap(), close);
    let character_tab = cx
        .debug_bounds("settings-guide-tab-character")
        .unwrap()
        .center();
    cx.simulate_click(character_tab, Modifiers::default());
    cx.run_until_parked_with_frame();
    let short_viewport = size(viewport.width, px(160.));
    cx.simulate_resize(short_viewport);
    cx.run_until_parked_with_frame();
    let selector = "character-condition-league-start";
    let control = cx.debug_bounds(selector).unwrap();
    assert!(control.top() >= short_viewport.height, "{control:?}");
    cx.simulate_event(ScrollEvent {
        position: point(px(360.), px(100.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(100.) - control.center().y)),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    let control = cx.debug_bounds(selector).unwrap();
    assert!(
        control.top() >= close.bottom() && control.bottom() <= short_viewport.height,
        "{control:?}"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn layout_shift_update_progress_and_status_keep_the_next_fields_in_place() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "update-layout", |_| Ok(()));
    settings.update(&mut app, |model, _| {
        model.track_updates(Arc::new(UpdateControl::new().0));
        model.set_datapack_state(UpdateState::Checking);
    });
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    let scale = cx.update(|window, _| window.scale_factor());
    for width in [780., 420.] {
        cx.simulate_resize(size(px(width / scale), px(980. / scale)));
        cx.run_until_parked_with_frame();
        let next = "settings-copy_wait_ms";
        let before = cx.debug_bounds(next).unwrap();
        let mut anchors = None;
        for state in [
            UpdateState::Downloading {
                received: 6 << 20,
                total: 29 << 19,
            },
            UpdateState::Downloading {
                received: 13 << 19,
                total: 29 << 19,
            },
            UpdateState::Downloading {
                received: 10 << 20,
                total: 29 << 19,
            },
            UpdateState::Installing,
            UpdateState::Ready {
                patch: "3.29.3.5".into(),
            },
            UpdateState::Failed("테스트 오류".into()),
            UpdateState::Checking,
        ] {
            let downloading = state.fraction().is_some();
            let status = state.text();
            settings.update(cx, |model, cx| {
                model.set_datapack_state(state);
                cx.notify();
            });
            cx.run_until_parked_with_frame();
            assert_eq!(
                cx.debug_bounds("settings-datapack-update-progress")
                    .is_some(),
                downloading
            );
            if downloading {
                let current = [
                    "settings-datapack-update-download-label",
                    "settings-datapack-update-download-total",
                    "settings-datapack-update-cancel",
                ]
                .map(|id| cx.debug_bounds(id).expect(id));
                if let Some(before) = anchors {
                    assert_eq!(current, before, "{width} {status}");
                }
                anchors = Some(current);
            }
            assert_eq!(cx.debug_bounds(next).unwrap(), before, "{width} {status}");
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn datapack_progress_updates_and_restart_preserves_unsaved_settings() {
    static RESTARTS: AtomicUsize = AtomicUsize::new(0);
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "datapack-progress", |section| {
        assert_eq!(section, SettingsSection::Advanced);
        RESTARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let (control, cancelled) = UpdateControl::new();
    let control = Arc::new(control);
    settings.update(&mut app, |model, _| model.track_updates(control));
    let handle = open_window(&mut app, &settings, &session);
    let mut cx = VisualTestContext::from_window(*handle, &app);
    let viewport = size(px(780.), px(620.));
    cx.simulate_resize(viewport);
    cx.run_until_parked_with_frame();

    let track = "settings-datapack-update-progress";
    assert!(cx.debug_bounds(track).is_none());
    settings.update(&mut app, |model, cx| {
        model.set_datapack_state(UpdateState::Downloading {
            received: 25,
            total: 100,
        });
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let bar = cx.debug_bounds(track).unwrap();
    assert!(bar.size.width > px(0.) && bar.right() <= viewport.width);
    let cancel = cx
        .debug_bounds("settings-datapack-update-cancel")
        .unwrap()
        .center();
    cx.simulate_click(cancel, Modifiers::default());
    cx.run_frame();
    assert!(cancelled.requested());

    let field = cx.debug_bounds("settings-copy_wait_ms").unwrap().center();
    cx.simulate_click(field, Modifiers::default());
    cx.simulate_input("9999");
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        &mut app
    ));
    settings.update(&mut app, |model, cx| {
        model.set_datapack_state(UpdateState::Ready {
            patch: "3.29.3.5".into(),
        });
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(track).is_none());
    assert!(
        cx.debug_bounds(
            "settings-datapack-update-unsaved:저장하지 못한 설정을 고친 뒤 재시작하세요."
        )
        .is_some()
    );
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    let restart = "settings-datapack-update-restart";
    let button = cx.debug_bounds(restart).unwrap().center();
    cx.simulate_click(button, Modifiers::default());
    cx.run_frame();
    assert_eq!(RESTARTS.load(Ordering::Relaxed), 0);

    let field = cx.debug_bounds("settings-copy_wait_ms").unwrap().center();
    cx.simulate_click(field, Modifiers::default());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("100");
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-restart-blocked").is_none());
    assert!(SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        &mut app
    ));
    let button = cx.debug_bounds(restart).unwrap().center();
    cx.simulate_click(button, Modifiers::default());
    assert_eq!(RESTARTS.load(Ordering::Relaxed), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn shell_shortcut_runs_in_background_and_reports_failure() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "shell-shortcut", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    handle
        .update(&mut app, |view, _, cx| {
            let executor = cx.background_executor().clone();
            view.run_shortcut(
                "폴더 열기",
                Ok(move || {
                    assert!(!executor.is_main_thread());
                    Err("Access denied: private-dir-xyz".into())
                }),
                cx,
            );
            assert!(view.shortcut_error.is_none());
        })
        .unwrap();
    app.run_until_parked();
    handle
        .update(&mut app, |view, _, _| {
            assert_eq!(
                view.shortcut_error.as_deref(),
                Some("폴더 열기에 실패했습니다. 다시 시도하세요")
            );
            assert!(view.shortcut_task.is_none());
        })
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

/// 재시작이 필요한 데이터 팩 폴더를 바꿔 적용한 뒤 창을 닫는다.
fn submit_and_close(handle: OverlayHandle<SettingsWindow>, app: &TestAppContext) {
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    handle
        .update(cx, |view, _, cx| {
            let input = view.edit_input(SettingKey::DatapackDir).unwrap().clone();
            input.update(cx, |input, cx| input.set_text(RESTART_PACK, cx));
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    let center = cx.debug_bounds("settings-apply").unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    cx.update(|window, _| window.remove_window());
}

const RESTART_PACK: &str = "restart-pack";
const RESTART_SAVED: &str =
    "[timing]\ncopy_wait_ms = 100\n[paths]\ndatapack_dir = \"restart-pack\"\n";

#[test]
fn settings_restart_owns_the_switch_while_saving_and_after_launch() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "switch-apply", |_| {
        STARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let lock = settings.read_with(&app, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let handle = open_window(&mut app, &settings, &session);
    submit_and_close(handle, &app);
    app.run_until_parked();
    let switch = |app: &mut TestAppContext| {
        if SettingsWindow::allow_external_restart(&settings, None, app) {
            STARTS.fetch_add(1, Ordering::Relaxed);
        }
    };
    switch(&mut app);
    drop(gate);
    app.run_until_parked();
    switch(&mut app);
    std::fs::remove_file(path).unwrap();
    assert_eq!(STARTS.load(Ordering::Relaxed), 1);
    assert!(settings.read_with(&app, |s, _| s.is_applying()));
}

#[test]
fn closing_during_apply_restarts_once_and_quit_drains_the_writer() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    for quit in [false, true] {
        let before = STARTS.load(Ordering::Relaxed);
        let mut app = TestAppContext::single();
        let (path, settings, session) =
            setup(&mut app, if quit { "quit" } else { "close" }, |_| {
                STARTS.fetch_add(1, Ordering::Relaxed);
                Err(io::Error::other("spawn failed"))
            });
        let lock = settings.read_with(&app, |s, _| s.file_write.clone());
        let gate = lock.try_lock().unwrap();
        let handle = open_window(&mut app, &settings, &session);
        submit_and_close(handle, &app);
        let drained = Rc::new(Cell::new(false));
        if quit {
            let saves = settings.update(&mut app, |store, cx| store.begin_quit(cx));
            let drained = drained.clone();
            app.update(|cx| {
                cx.spawn(async move |_| {
                    saves.await;
                    drained.set(true);
                })
                .detach()
            });
        }
        app.run_until_parked();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
        assert!(!drained.get());
        assert_eq!(STARTS.load(Ordering::Relaxed), before);
        drop(gate);
        app.run_until_parked();
        assert_eq!(STARTS.load(Ordering::Relaxed), before + usize::from(!quit));
        assert_eq!(drained.get(), quit);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), RESTART_SAVED);
        settings.read_with(&app, |settings, _| {
            assert_eq!(settings.base.paths.datapack_dir, RESTART_PACK);
            assert!(!settings.is_applying());
        });
        if !quit {
            let reopened = open_window(&mut app, &settings, &session);
            let cx = &mut VisualTestContext::from_window(*reopened, &app);
            cx.run_until_parked_with_frame();
            assert!(cx.debug_bounds("settings-apply-band").is_some());
            assert!(cx.debug_bounds("settings-apply-error").is_some());
            reopened
                .read_with(cx, |view, cx| {
                    assert!(
                        view.apply_save_error(cx)
                            .unwrap()
                            .contains("직접 재시작 필요")
                    );
                })
                .unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn failed_save_after_close_reopens_with_the_unsaved_value() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "closed-save-failure", |_| {
        panic!("failed writes must not restart")
    });
    let lock = settings.read_with(&app, |settings, _| settings.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let handle = open_window(&mut app, &settings, &session);
    let view = handle.root(&mut app).unwrap();
    let _subscription = app.update(|cx| {
        cx.subscribe(&view, move |_, event: &super::SettingsEvent, cx| {
            if *event == super::SettingsEvent::Close {
                handle
                    .update(cx, |_, window, _| window.remove_window())
                    .unwrap();
            }
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-copy_wait_ms-plus");
    click(cx, "settings-close");
    assert!(handle.root(&mut app).is_err());

    std::fs::write(&path, "[invalid").unwrap();
    drop(gate);
    app.run_until_parked();
    let reopened = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*reopened, &app);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-apply-error").is_some());
    assert!(cx.debug_bounds("settings-copy_wait_ms-value:110").is_some());
    assert!(cx.debug_bounds("settings-save-retry").is_some());
    assert_eq!(
        settings.read_with(cx, |settings, _| settings.base.timing.copy_wait_ms),
        100
    );
    click(cx, "settings-revert");
    assert!(cx.debug_bounds("settings-copy_wait_ms-value:100").is_some());
    assert!(cx.debug_bounds("settings-apply-band").is_none());
    assert!(SettingsWindow::allow_external_restart(
        &settings,
        Some(reopened),
        &mut app
    ));
    settings.read_with(&app, |model, _| assert_eq!(model.draft.to, model.base));
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn external_restart_waits_for_failed_opacity_save_and_retry(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "opacity-restart", |_| Ok(()));
    std::fs::write(&path, "[invalid").unwrap();
    settings.update(app, |store, cx| {
        let mut live = store.live().clone();
        live.ui.overlay_opacity = 45;
        store.apply_live(live, cx);
    });
    app.run_until_parked();
    assert!(settings.read_with(app, |store, _| store.save_error().is_some()));
    std::fs::write(&path, SOURCE).unwrap();
    assert!(!SettingsWindow::allow_external_restart(
        &settings, None, app
    ));

    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let lock = settings.read_with(app, |store, _| store.file_write.clone());
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-save-retry");
    assert!(!SettingsWindow::allow_external_restart(
        &settings, None, app
    ));
    click(cx, "settings-datapack_dir");
    cx.simulate_input(RESTART_PACK);
    cx.run_frame();
    assert!(cx.debug_bounds("settings-apply-disabled").is_some());
    drop(gate);
    app.run_until_parked_with_frame();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.ui.overlay_opacity, 45);
    assert!(cx.debug_bounds("settings-apply").is_some());
    cx.update(|window, _| window.remove_window());
    assert!(SettingsWindow::allow_external_restart(&settings, None, app));
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn a_live_failure_during_apply_keeps_the_saved_folder_pending(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "live-during-apply", |_| {
        panic!("a failed live save must not be lost on restart")
    });
    settings.update(app, |store, cx| {
        let base = store.wanted().clone();
        let mut next = (*base).clone();
        next.paths.datapack_dir = RESTART_PACK.into();
        let pack = session.read(cx).session.pack().clone();
        let restart = Commit::Restart(SettingsSection::Advanced);
        assert!(store.commit(&base, &next, restart, pack, cx));
        let mut live = store.live().clone();
        live.app.auto_close_minutes = u16::MAX;
        store.apply_live(live, cx);
    });
    app.run_until_parked();
    assert!(settings.read_with(app, |store, _| store.save_error().is_some()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), RESTART_SAVED);
    assert!(settings.read_with(app, |store, _| {
        store.running().needs_restart(store.wanted())
    }));
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn a_superseded_live_write_failure_keeps_the_previous_file_baseline(app: &mut TestAppContext) {
    let (path, settings, _) = setup(app, "live-failure", |_| Ok(()));
    let lock = settings.read_with(app, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let _observer = app.update(|cx| {
        cx.observe(&settings, |store, cx| {
            assert!(store.read(cx).save_error().is_none());
        })
    });
    settings.update(app, |store, cx| {
        let mut live = store.live().clone();
        live.ui.font_size = 17;
        live.app.auto_close_minutes = u16::MAX;
        store.apply_live(live, cx);
    });
    app.run_until_parked();
    settings.update(app, |store, cx| {
        let mut live = store.live().clone();
        live.app.auto_close_minutes = 5;
        store.apply_live(live, cx);
    });
    drop(gate);
    app.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.ui.font_size, 17);
    assert_eq!(saved.app.auto_close_minutes, 5);
}

#[test]
fn a_live_request_equal_to_a_failed_write_is_saved_again() {
    let mut app = TestAppContext::builder().with_seed(0).build();
    let (path, settings, _) = setup(&mut app, "live-equal-retry", |_| Ok(()));
    let lock = settings.read_with(&app, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let set_size = |app: &mut TestAppContext, size| {
        settings.update(app, |store, cx| {
            let mut live = store.live().clone();
            live.ui.font_size = size;
            store.apply_live(live, cx);
        });
    };
    set_size(&mut app, 17);
    app.run_until_parked();
    set_size(&mut app, 18);
    set_size(&mut app, 17);

    std::fs::write(&path, "[invalid").unwrap();
    drop(gate);
    // 백그라운드 작업만 돌려, 첫 저장이 실패한 뒤 그 결과를 받기 전에 파일을 되돌린다.
    while app.scheduler().tick_background_only() {}
    std::fs::write(&path, SOURCE).unwrap();
    app.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.ui.font_size, 17);
    settings.read_with(&app, |store, _| assert!(store.save_error().is_none()));
}

#[test]
fn an_unreadable_game_config_clears_the_keys_read_before() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "game-config-lost", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    app.run_until_parked();
    let view = handle.root(&mut app).unwrap();
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    let _subscription = app.update(|cx| {
        cx.subscribe(&view, move |_, event: &super::SettingsEvent, _| {
            seen.borrow_mut().push(event.clone());
        })
    });
    let keys = exile_core::game_config::parse_game_keys(
        "[ACTION_KEYS]\nuse_portal_scroll=80\nopen_passive_skills_panel=84\n",
    );
    assert_ne!(keys, GameKeys::default());
    for game_ini in [
        Some(GameIni {
            dialogue_to_chat: true,
            keys,
        }),
        None,
    ] {
        view.update(&mut app, |view, cx| {
            view.game_ini_read(Game::Poe1, game_ini, cx)
        });
    }
    app.run_until_parked();
    let read = |keys| super::SettingsEvent::GameKeysRead {
        game: Game::Poe1,
        keys,
    };
    assert_eq!(*events.borrow(), [read(keys), read(GameKeys::default())]);
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn quit_drains_the_latest_live_change_and_rejects_late_edits(app: &mut TestAppContext) {
    let (path, settings, _) = setup(app, "live-quit", |_| Ok(()));
    let lock = settings.read_with(app, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let set_size = |app: &mut TestAppContext, size| {
        settings.update(app, |store, cx| {
            let mut live = store.live().clone();
            live.ui.font_size = size;
            store.apply_live(live, cx);
        });
    };
    set_size(app, 15);
    app.run_until_parked();
    set_size(app, 16);
    set_size(app, 17);
    let saves = settings.update(app, |store, cx| store.begin_quit(cx));
    set_size(app, 18);
    let done = Rc::new(Cell::new(false));
    let drained = done.clone();
    app.update(|cx| {
        cx.spawn(async move |_| {
            saves.await;
            drained.set(true);
        })
        .detach()
    });
    app.run_until_parked();
    assert!(!done.get());
    drop(gate);
    app.run_until_parked();
    assert!(done.get());
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.ui.font_size, 17);
    assert_eq!(
        settings.read_with(app, |store, _| store.live().ui.font_size),
        17
    );
    assert_eq!(app.read(|cx| cx.global::<Theme>().font_size), 17);
}

#[gpui::test]
fn list_edit_order_preserves_the_file_running_values_and_draft(app: &mut TestAppContext) {
    for blocked in [false, true] {
        let (path, settings, session) = setup(app, "list-order", |_| Ok(()));
        let lock = settings.read_with(app, |store, _| store.file_write.clone());
        let mut window = PendingSettings::new(Settings::default());
        let submit = |app: &mut TestAppContext, window: &mut PendingSettings, kind| {
            let next = window.committable();
            settings.update(app, |store, cx| {
                let pack = session.read(cx).session.pack().clone();
                assert!(store.commit(window.base(), &next, kind, pack, cx));
            });
            window.rebase(Arc::new(next));
            app.run_until_parked();
        };
        let check =
            |app: &TestAppContext, bytes: &str, running: &Settings, draft: &Settings, failed| {
                assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
                settings.read_with(app, |store, _| {
                    assert_eq!(**store.running(), *running);
                    assert_eq!(**store.wanted(), *draft);
                    assert_eq!(store.apply_error().is_some(), failed);
                });
            };
        let initial = Settings::default();
        let gate = lock.try_lock().unwrap();
        window.set_number_text(SettingKey::CopyWaitMs, "170");
        submit(app, &mut window, Commit::Now);
        let first = window.pending().clone();
        check(app, SOURCE, &initial, &first, false);
        let outside = format!(
            "{SOURCE}[chat_macros]\ngroups = [{{ name = 'outside', key = 'F6' }}]\n[hotkeys]\nguide_prev = 'F5'\n"
        );
        std::fs::write(&path, &outside).unwrap();
        check(app, &outside, &initial, &first, false);
        window.edit_chat_groups(|groups| groups[0].name = "mine".into());
        let saved = outside.replace("100", "170");
        let mut running = Settings::parse(&path, &saved).unwrap();
        let mut gate = Some(gate);
        if blocked {
            let key = Some(Hotkey::parse("F9").unwrap());
            window.set(SettingKey::ToggleAlarm, PendingValue::Hotkey(key));
            window.edit_chat_groups(|groups| groups[0].key = key);
            assert!(window.has_errors());
            drop(gate.take());
            app.run_until_parked();
            check(app, &saved, &running, &running, false);
            window.rebase(settings.read_with(app, |store, _| store.wanted().clone()));
            gate = lock.try_lock();
            window.set_number_text(SettingKey::CopyWaitMs, "180");
            submit(app, &mut window, Commit::Now);
            window.edit_chat_groups(|groups| groups[0].key = Some(Hotkey::parse("F10").unwrap()));
        }
        assert!(!window.has_errors());
        submit(app, &mut window, Commit::Now);
        let mine = window.pending().clone();
        if blocked {
            check(app, &saved, &running, &mine, false);
        } else {
            check(app, &outside, &initial, &mine, false);
        }
        drop(gate);
        app.run_until_parked();
        let mut saved = saved;
        if blocked {
            running.timing.copy_wait_ms = 180;
            running.hotkeys.toggle_alarm = mine.hotkeys.toggle_alarm;
            saved = outside.replace("100", "180") + "toggle_alarm = \"F9\"\n";
        }
        let mut draft = running.clone();
        draft.chat_macros = mine.chat_macros.clone();
        check(app, &saved, &running, &draft, true);
        settings.read_with(app, |store, _| {
            assert_eq!(
                store.list_conflict().unwrap().key,
                SettingKey::ChatMacroGroups
            );
            assert!(
                store
                    .apply_error()
                    .unwrap()
                    .contains(SettingKey::ChatMacroGroups.label(Game::Poe1))
            );
        });
        settings.update(app, |store, _| store.discard_failed_save());
        check(app, &saved, &running, &running, false);
        std::fs::write(&path, SOURCE).unwrap();
        let mut window = PendingSettings::new(running.clone());
        window.set_number_text(SettingKey::CopyWaitMs, "190");
        submit(app, &mut window, Commit::Typing);
        check(app, SOURCE, &running, window.pending(), false);
        let drain = settings.update(app, |store, cx| store.begin_quit(cx));
        app.update(|cx| cx.spawn(async move |_| drain.await).detach());
        app.run_until_parked();
        let saved = SOURCE.replace("100", "190");
        let final_values = Settings::parse(&path, &saved).unwrap();
        check(app, &saved, &final_values, &final_values, false);
        std::fs::remove_file(path).unwrap();
    }
}

#[gpui::test]
fn list_conflict_choices_keep_other_edits_and_reject_stale_reads(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "list-choice", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let outside = format!("{SOURCE}[rune_ninja]\nautocorrect = ['a=>b']\n");
    std::fs::write(&path, &outside).unwrap();
    let lock = settings.read_with(cx, |store, _| store.file_write.clone());
    let edit = |cx: &mut VisualTestContext, rule: &'static str| {
        handle
            .update(cx, |view, _, cx| {
                view.edits
                    .edit_string_list(SettingKey::RuneNinjaAutocorrect, |list| {
                        list.push(rule.into())
                    });
                view.commit_edits(cx);
            })
            .unwrap();
        cx.run_until_parked();
    };
    edit(cx, "c=>d");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    settings.read_with(cx, |store, _| {
        assert!(store.apply_error().unwrap().contains("자동 교정"));
        assert_eq!(
            store.wanted().rune_ninja.autocorrect.last().unwrap(),
            "c=>d"
        );
    });
    click(cx, "settings-keep-editing");
    assert!(cx.debug_bounds("settings-use-file-list").is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    click(cx, "settings-save-retry");
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-use-file-list");
    edit(cx, "e=>f");
    drop(gate);
    cx.run_until_parked();
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-use-file-list");
    let changed = outside.replace("a=>b", "g=>h");
    std::fs::write(&path, &changed).unwrap();
    drop(gate);
    cx.run_until_parked();
    settings.read_with(cx, |store, _| {
        assert!(store.save_failed());
        assert_eq!(
            store.wanted().rune_ninja.autocorrect.last().unwrap(),
            "e=>f"
        );
    });
    click(cx, "settings-copy_wait_ms-plus");
    handle
        .update(cx, |view, _, cx| {
            view.edits.pending.set(
                SettingKey::DatapackDir,
                PendingValue::Text(RESTART_PACK.into()),
            );
            view.commit_edits(cx);
        })
        .unwrap();
    cx.run_until_parked();
    let changed = changed.replace("100", "110");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    click(cx, "settings-use-file-list");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    settings.read_with(cx, |store, _| {
        assert_eq!(store.wanted().rune_ninja.autocorrect, ["g=>h"]);
        assert_eq!(store.running().rune_ninja.autocorrect, ["g=>h"]);
        assert_eq!(store.running().timing.copy_wait_ms, 110);
        assert!(store.apply_error().is_none());
    });
    handle
        .update(cx, |view, _, _| {
            assert_eq!(
                view.edits.pending.pending().paths.datapack_dir,
                RESTART_PACK
            );
        })
        .unwrap();

    let outside = format!("{SOURCE}[paths]\ngame_exe_names = ['Outside.exe']\n");
    std::fs::write(&path, &outside).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let mine =
        Arc::new(SearchStrings::parse(&search, "[[list]]\nid = 'mine'\nname = 'mine'\n").unwrap());
    std::fs::write(&search, "# outside").unwrap();
    settings.update(cx, |store, cx| {
        store.search_strings_file = search.clone();
        assert!(store.commit_search(
            mine.clone(),
            super::SearchSaveMode::IfUnchanged(None),
            false,
            cx
        ));
    });
    handle
        .update(cx, |view, _, cx| {
            view.edits
                .edit_string_list(SettingKey::GameExeNames, |names| {
                    names.push("Mine.exe".into())
                });
            view.commit_edits(cx);
        })
        .unwrap();
    cx.run_until_parked();
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-use-file-list");
    handle
        .update(cx, |view, _, cx| {
            view.edits
                .edit_string_list(SettingKey::GameExeNames, Vec::clear);
            view.commit_edits(cx);
            assert!(view.edits.pending.has_errors());
        })
        .unwrap();
    drop(gate);
    cx.run_until_parked();
    assert!(settings.read_with(cx, |store, _| store.save_failed()));
    click(cx, "settings-use-file-list");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    settings.read_with(cx, |store, _| {
        assert_eq!(store.running().paths.game_exe_names, ["Outside.exe"]);
        assert!(store.apply_error().is_none());
        assert!(Arc::ptr_eq(
            &store.search_failed.as_ref().unwrap().strings,
            &mine
        ));
    });
    handle
        .read_with(cx, |view, _| {
            assert_eq!(
                view.edits.pending.pending().paths.game_exe_names,
                ["Outside.exe"]
            );
            assert_eq!(
                view.edits.pending.pending().paths.datapack_dir,
                RESTART_PACK
            );
        })
        .unwrap();

    // 첫 저장이 이미 시작됐으면 원래 값으로 돌린 편집도 그 저장 뒤에 반영해야 한다.
    let gate = lock.try_lock().unwrap();
    for name in ["Next.exe", "Outside.exe"] {
        handle
            .update(cx, |view, _, cx| {
                view.edits
                    .edit_string_list(SettingKey::GameExeNames, |names| names[0] = name.into());
                view.commit_edits(cx);
            })
            .unwrap();
        cx.run_until_parked();
    }
    settings.read_with(cx, |store, _| assert_eq!(store.draft.seen, store.draft.to));
    drop(gate);
    cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["Outside.exe"]);
    settings.read_with(cx, |store, _| {
        assert_eq!(**store.running(), saved);
        assert_eq!(store.draft.to, store.draft.seen);
        assert!(store.apply_error().is_none());
    });
    std::fs::remove_file(path).unwrap();
}

fn add_autocorrect_rule(
    cx: &mut VisualTestContext,
    handle: OverlayHandle<SettingsWindow>,
    rule: &str,
) {
    handle
        .update(cx, |view, _, cx| {
            view.edits
                .edit_string_list(SettingKey::RuneNinjaAutocorrect, |list| {
                    list.push(rule.into())
                });
            view.commit_edits(cx);
        })
        .unwrap();
    cx.run_until_parked();
}

/// 바깥에서 바뀐 목록 하나 때문에 다른 설정이 저장되지 않거나 종료할 때 사라지면 안 된다.
#[gpui::test]
fn quitting_with_a_list_conflict_keeps_the_other_edits(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "list-quit", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let outside = format!("{SOURCE}[rune_ninja]\nautocorrect = ['a=>b']\n");
    std::fs::write(&path, &outside).unwrap();
    add_autocorrect_rule(cx, handle, "c=>d");
    click(cx, "settings-keep-editing");
    click(cx, "settings-copy_wait_ms-plus");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside.replace("100", "110")
    );
    settings.read_with(cx, |store, _| {
        assert_eq!(store.running().timing.copy_wait_ms, 110);
        assert_eq!(store.running().rune_ninja.autocorrect, ["a=>b"]);
        assert_eq!(
            store.wanted().rune_ninja.autocorrect.last().unwrap(),
            "c=>d"
        );
        assert!(store.save_failed());
    });
    assert!(cx.debug_bounds("settings-use-file-list").is_some());

    let lock = settings.read_with(cx, |store, _| store.file_write.clone());
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-copy_wait_ms-plus");
    let saves = settings.update(cx, |store, cx| store.begin_quit(cx));
    let drained = Rc::new(Cell::new(false));
    let finished = drained.clone();
    cx.update(|window, cx| {
        cx.spawn(async move |_| {
            saves.await;
            finished.set(true);
        })
        .detach();
        window.remove_window();
    });
    drop(gate);
    app.run_until_parked();
    assert!(drained.get());
    assert!(handle.root(app).is_err());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside.replace("100", "120")
    );
    std::fs::remove_file(path).unwrap();
}

/// 재시작하면 저장하지 못한 목록 편집이 사라진다. 폴더만 저장하고 사용자가 고를 때까지 재시작하지 않는다.
#[gpui::test]
fn a_list_conflict_stops_the_restart_but_saves_the_folder(app: &mut TestAppContext) {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    let before = STARTS.load(Ordering::Relaxed);
    let (path, settings, session) = setup(app, "list-restart", |_| {
        STARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let outside = format!("{SOURCE}[rune_ninja]\nautocorrect = ['a=>b']\n");
    std::fs::write(&path, &outside).unwrap();
    add_autocorrect_rule(cx, handle, "c=>d");
    click(cx, "settings-keep-editing");
    handle
        .update(cx, |view, _, cx| {
            view.edits.pending.set(
                SettingKey::DatapackDir,
                PendingValue::Text(RESTART_PACK.into()),
            );
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    click(cx, "settings-apply");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.datapack_dir, RESTART_PACK);
    assert_eq!(saved.rune_ninja.autocorrect, ["a=>b"]);
    assert_eq!(STARTS.load(Ordering::Relaxed), before);
    assert!(settings.read_with(cx, |store, _| store.save_failed()));
    click(cx, "settings-use-file-list");
    click(cx, "settings-apply");
    assert_eq!(STARTS.load(Ordering::Relaxed), before + 1);
    std::fs::remove_file(path).unwrap();
}

/// 막혀 있던 편집을 처음 값으로 되돌리면 편집이 없어진 것이므로, 그사이 읽은 파일의 목록을 보인다.
#[gpui::test]
fn undoing_a_blocked_list_edit_shows_the_list_in_use(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "list-undone", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let edit_names = |cx: &mut VisualTestContext, names: Vec<String>| {
        handle
            .update(cx, |view, _, cx| {
                view.edits
                    .edit_string_list(SettingKey::GameExeNames, |list| *list = names);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
    };
    edit_names(cx, Vec::new());
    let outside = format!("{SOURCE}[paths]\ngame_exe_names = ['Outside.exe']\n");
    std::fs::write(&path, &outside).unwrap();
    click(cx, "settings-copy_wait_ms-plus");
    settings.read_with(cx, |store, _| {
        assert_eq!(store.running().paths.game_exe_names, ["Outside.exe"]);
    });
    edit_names(cx, Settings::default().paths.game_exe_names);
    handle
        .read_with(cx, |view, _| {
            assert_eq!(
                view.edits.pending.pending().paths.game_exe_names,
                ["Outside.exe"]
            );
        })
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside.replace("100", "110")
    );
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn the_file_list_can_be_used_after_other_keys_change(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "list-other-keys", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let outside = format!("{SOURCE}[rune_ninja]\nautocorrect = ['a=>b']\n");
    std::fs::write(&path, &outside).unwrap();
    add_autocorrect_rule(cx, handle, "c=>d");
    settings.update(cx, |store, cx| {
        let mut live = store.live().clone();
        live.ui.font_size = 17;
        store.apply_live(live, cx);
    });
    cx.run_until_parked();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("font_size = 17"), "{text}");
    std::fs::write(&path, text.replace("100", "150")).unwrap();
    click(cx, "settings-use-file-list");
    settings.read_with(cx, |store, _| {
        assert_eq!(store.apply_error(), None);
        assert_eq!(store.running().rune_ninja.autocorrect, ["a=>b"]);
        assert_eq!(store.running().timing.copy_wait_ms, 150);
    });
    std::fs::remove_file(path).unwrap();
}

/// 앞선 저장이 바깥에서 바뀐 그룹을 새 기준으로 받아도, 그 전에 고친 그룹이 덮으면 안 된다.
#[gpui::test]
fn a_group_edit_during_another_save_keeps_groups_changed_outside(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "groups-outside", |_| Ok(()));
    let commit = |app: &mut TestAppContext, change: &dyn Fn(&mut Settings)| {
        settings.update(app, |store, cx| {
            let from = store.wanted().clone();
            let mut to = (*from).clone();
            change(&mut to);
            let pack = session.read(cx).session.pack().clone();
            assert!(store.commit(&from, &to, Commit::Now, pack, cx));
        });
        app.run_until_parked();
    };
    commit(app, &|to| {
        to.chat_macros.groups[0].name = "a".into();
        let mut b = to.chat_macros.groups[0].clone();
        b.name = "b".into();
        b.key = None;
        to.chat_macros.groups.push(b);
    });

    let before = std::fs::read_to_string(&path).unwrap();
    let lock = settings.read_with(app, |store, _| store.file_write.clone());
    let gate = lock.try_lock().unwrap();
    commit(app, &|to| to.timing.copy_wait_ms = 170);
    let outside = std::fs::read_to_string(&path)
        .unwrap()
        .replace("name = \"b\"", "name = \"outside\"")
        // 바깥에서 그룹의 F5를 앱 단축키로 옮겼다.
        .replace("key = \"F5\"", "key = \"F6\"")
        + "[hotkeys]\nguide_prev = \"F5\"\n";
    std::fs::write(&path, &outside).unwrap();
    commit(app, &|to| to.chat_macros.groups[0].name = "edited".into());
    drop(gate);
    app.run_until_parked();

    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("copy_wait_ms = 170"), "{file}");
    assert!(file.contains("name = \"outside\""), "{file}");
    settings.read_with(app, |store, _| {
        assert!(store.save_failed());
        // 실행 중인 설정은 파일에 있는 조합이어야 한다. 섞이면 F5가 두 곳에 배정된다.
        let running = store.running();
        assert_eq!(running.chat_macros.groups[1].name, "outside");
        assert!(exile_core::input::build_tables(running, exile_platform::keys::resolve).is_ok());
    });

    // 그룹 편집을 버린 뒤에는 다른 설정을 저장해도 그룹을 쓰지 않는다.
    settings.update(app, |store, _| store.discard_failed_save());
    std::fs::write(&path, &before).unwrap();
    commit(app, &|to| to.timing.copy_wait_ms = 190);
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("copy_wait_ms = 190"), "{file}");
    assert!(file.contains("name = \"b\""), "{file}");
    std::fs::remove_file(path).unwrap();
}

/// 오류로 막혀 아직 맡기지 않은 그룹 편집도, 그사이 바깥에서 바뀐 그룹을 덮으면 안 된다.
#[gpui::test]
fn a_blocked_group_edit_keeps_groups_changed_outside(app: &mut TestAppContext) {
    for resolved_during_a_save in [false, true] {
        blocked_group_edit(app, resolved_during_a_save);
    }
}

fn blocked_group_edit(app: &mut TestAppContext, resolved_during_a_save: bool) {
    let (path, settings, session) = setup(app, "groups-blocked", |_| Ok(()));
    let mut window =
        PendingSettings::new((*settings.read_with(app, |s, _| s.wanted().clone())).clone());
    let commit = |app: &mut TestAppContext, window: &mut PendingSettings| {
        let next = window.committable();
        settings.update(app, |store, cx| {
            let pack = session.read(cx).session.pack().clone();
            assert!(store.commit(window.base(), &next, Commit::Now, pack, cx));
        });
        window.rebase(Arc::new(next));
        app.run_until_parked();
        window.rebase(settings.read_with(app, |s, _| s.wanted().clone()));
    };
    window.edit_chat_groups(|groups| groups[0].name = "first".into());
    commit(app, &mut window);

    let key = |text: &str| Some(Hotkey::parse(text).unwrap());
    window.set(SettingKey::ToggleAlarm, PendingValue::Hotkey(key("F9")));
    window.edit_chat_groups(|groups| groups[0].key = key("F9"));
    assert!(window.has_errors());
    let outside = std::fs::read_to_string(&path)
        .unwrap()
        .replace("name = \"first\"", "name = \"outside\"");
    std::fs::write(&path, outside).unwrap();
    window.set_number_text(SettingKey::CopyWaitMs, "170");
    commit(app, &mut window);
    let lock = settings.read_with(app, |store, _| store.file_write.clone());
    let gate = resolved_during_a_save.then(|| lock.try_lock().unwrap());
    if gate.is_some() {
        window.set_number_text(SettingKey::CopyWaitMs, "180");
        commit(app, &mut window);
    }
    window.edit_chat_groups(|groups| groups[0].key = key("F10"));
    assert!(!window.has_errors());
    commit(app, &mut window);
    drop(gate);
    app.run_until_parked();

    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("name = \"outside\""), "{file}");
    assert!(settings.read_with(app, |store, _| store.save_failed()));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn quit_after_background_save_prevents_restart() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    let mut app = TestAppContext::builder().with_seed(0).build();
    let (path, settings, session) = setup(&mut app, "before-restart", |_| {
        STARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    settings.update(&mut app, |settings, cx| {
        let mut pending = (*settings.base).clone();
        pending.paths.datapack_dir = RESTART_PACK.into();
        let pack = session.read(cx).session.pack().clone();
        let base = settings.base.clone();
        let restart = Commit::Restart(SettingsSection::Advanced);
        assert!(settings.commit(&base, &pending, restart, pack, cx));
    });

    assert!(app.tick());
    while app.scheduler().tick_background_only() {}
    let saved = std::fs::read_to_string(&path).unwrap();
    let saves = settings.update(&mut app, |store, cx| store.begin_quit(cx));
    app.update(|cx| cx.spawn(async move |_| saves.await).detach());
    app.run_until_parked();
    std::fs::remove_file(path).unwrap();

    assert_eq!(saved, RESTART_SAVED);
    assert_eq!(STARTS.load(Ordering::Relaxed), 0);
}

#[test]
fn invalid_prefix_during_save_preserves_submitted_number() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "invalid-during-save", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    let lock = settings.read_with(cx, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let input = handle
        .read_with(cx, |view, _| {
            view.edit_input(SettingKey::CopyWaitMs).unwrap().clone()
        })
        .unwrap();
    input.update(cx, |input, cx| input.set_text("170", cx));
    cx.run_until_parked();
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert!(settings.read_with(cx, |s, _| matches!(
        s.apply_state,
        super::ApplyState::Saving { .. }
    )));
    for text in ["250", "2500"] {
        input.update(cx, |input, cx| input.set_text(text, cx));
        cx.run_until_parked();
    }
    drop(gate);
    cx.run_until_parked();
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 170);
    assert_eq!(input.read_with(cx, |i, _| i.text().to_owned()), "2500");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn invalid_prefix_color_stays_out_of_the_file() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "invalid-color", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    let key = SettingKey::RuneNinjaColorHigh;
    let input = handle
        .read_with(cx, |view, _| view.edit_input(key).unwrap().clone())
        .unwrap();
    for text in ["112233", "1122334"] {
        input.update(cx, |input, cx| input.set_text(text, cx));
        cx.run_until_parked();
    }
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(key.text(&saved), key.text(&Settings::default()));
    assert_eq!(input.read_with(cx, |i, _| i.text().to_owned()), "1122334");
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn rc01_quit_retries_failed_settings_live_and_search_writes(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "failed-quit", |_| panic!("quit must not restart"));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let strings = SearchStrings::parse(&search, "[[list]]\nid = 'test'\nname = 'test'\n").unwrap();
    std::fs::create_dir(&search).unwrap();
    std::fs::write(&path, "[invalid").unwrap();
    settings.update(app, |store, cx| {
        let base = store.base.clone();
        let mut next = (*base).clone();
        next.timing.copy_wait_ms = 170;
        let pack = session.read(cx).session.pack().clone();
        assert!(store.commit(&base, &next, Commit::Now, pack, cx));
        let mut live = store.live().clone();
        live.ui.overlay_opacity = 45;
        store.apply_live(live, cx);
        store.search_strings_file = search.clone();
        assert!(store.commit_search(
            Arc::new(strings.clone()),
            super::SearchSaveMode::IfUnchanged(None),
            false,
            cx
        ));
    });
    app.run_until_parked();
    settings.read_with(app, |store, _| {
        assert!(store.save_failed());
        assert!(store.save_error().is_some());
        assert!(store.search_failed.is_some());
    });
    std::fs::write(&path, SOURCE).unwrap();
    std::fs::remove_dir(&search).unwrap();
    let saves = settings.update(app, |store, cx| store.begin_quit(cx));
    app.update(|cx| cx.spawn(async move |_| saves.await).detach());
    app.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 170);
    assert_eq!(saved.ui.overlay_opacity, 45);
    let source = std::fs::read_to_string(&search).unwrap();
    assert_eq!(SearchStrings::parse(&search, &source).unwrap(), strings);
}

#[gpui::test]
fn rc01_quit_does_not_repeat_unconfirmed_search_overwrite(app: &mut TestAppContext) {
    let (path, settings, _) = setup(app, "failed-overwrite-quit", |_| {
        panic!("quit must not restart")
    });
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let strings = SearchStrings::parse(&search, "[[list]]\nid = 'test'\nname = 'test'\n").unwrap();
    std::fs::create_dir(&search).unwrap();
    settings.update(app, |store, cx| {
        store.search_strings_file = search.clone();
        assert!(store.commit_search(
            Arc::new(strings),
            super::SearchSaveMode::Overwrite,
            false,
            cx
        ));
    });
    app.run_until_parked();
    std::fs::remove_dir(&search).unwrap();
    std::fs::write(&search, "# external").unwrap();
    let saves = settings.update(app, |store, cx| store.begin_quit(cx));
    app.update(|cx| cx.spawn(async move |_| saves.await).detach());
    app.run_until_parked();
    assert_eq!(std::fs::read_to_string(&search).unwrap(), "# external");
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn rc01_quit_retries_failed_restart_without_launch(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "restart-retry-on-quit", |_| {
        panic!("quit must not restart")
    });
    std::fs::write(&path, "[invalid").unwrap();
    settings.update(app, |store, cx| {
        let base = store.base.clone();
        let mut next = (*base).clone();
        next.paths.datapack_dir = RESTART_PACK.into();
        let pack = session.read(cx).session.pack().clone();
        assert!(store.commit(
            &base,
            &next,
            Commit::Restart(SettingsSection::Advanced),
            pack,
            cx
        ));
    });
    app.run_until_parked();
    assert!(settings.read_with(app, |store, _| store.restart_draft().is_some()));
    std::fs::write(&path, SOURCE).unwrap();
    let saves = settings.update(app, |store, cx| store.begin_quit(cx));
    app.update(|cx| cx.spawn(async move |_| saves.await).detach());
    app.run_until_parked();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved, RESTART_SAVED);
}

#[gpui::test]
fn rc01_live_failure_warns_before_tray_quit(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "failed-live-close", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let original = app.read(|cx| cx.global::<Theme>().overlay_opacity);
    std::fs::write(&path, "[invalid").unwrap();
    settings.update(app, |store, cx| {
        let mut live = store.live().clone();
        live.ui.overlay_opacity = 45;
        store.apply_live(live, cx);
    });
    app.run_until_parked();
    assert!(settings.read_with(app, |store, _| store.save_error().is_some()));
    assert!(
        handle
            .update(app, |view, _, cx| view.warn_before_close(cx))
            .unwrap()
    );
    std::fs::write(&path, SOURCE).unwrap();
    handle
        .update(app, |view, _, cx| view.discard_and_close(cx))
        .unwrap();
    let saves = settings.update(app, |store, cx| store.begin_quit(cx));
    app.update(|cx| cx.spawn(async move |_| saves.await).detach());
    app.run_until_parked();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(saved, SOURCE);
    assert_eq!(
        app.read(|cx| cx.global::<Theme>().overlay_opacity),
        original
    );
    settings.read_with(app, |store, _| {
        assert_eq!(store.live().ui.overlay_opacity, original);
        assert!(store.save_error().is_none());
    });
}

#[gpui::test]
fn quitting_saves_what_was_still_being_typed(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "quit-typing", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let strings =
        SearchStrings::parse(&search, "[[list]]\nid = \"typed\"\nname = \"typed\"\n").unwrap();
    let saves = settings.update(app, |store, cx| {
        store.search_strings_file = search.clone();
        let base = store.base.clone();
        let mut next = (*base).clone();
        next.timing.copy_wait_ms = 170;
        let pack = session.read(cx).session.pack().clone();
        assert!(store.commit(&base, &next, Commit::Typing, pack, cx));
        assert!(store.commit_search(
            Arc::new(strings.clone()),
            super::persistence::SearchSaveMode::IfUnchanged(None),
            true,
            cx
        ));
        store.begin_quit(cx)
    });
    app.update(|cx| cx.spawn(async move |_| saves.await).detach());
    app.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 170);
    let source = std::fs::read_to_string(&search).unwrap();
    assert_eq!(SearchStrings::parse(&search, &source).unwrap(), strings);
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn search_edits_made_during_a_save_are_written_after_it(app: &mut TestAppContext) {
    let (path, settings, _session) = setup(app, "search-chain", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let named = |name: &str| {
        let source = format!("[[list]]\nid = \"list\"\nname = \"{name}\"\n");
        Arc::new(SearchStrings::parse(&search, &source).unwrap())
    };
    let lock = settings.read_with(app, |store, _| store.file_write.clone());
    let gate = lock.try_lock().unwrap();
    for name in ["first", "second", "third"] {
        settings.update(app, |store, cx| {
            store.search_strings_file = search.clone();
            let mode = super::persistence::SearchSaveMode::IfUnchanged(None);
            assert!(store.commit_search(named(name), mode, false, cx));
        });
        app.run_until_parked();
    }
    drop(gate);
    app.run_until_parked();
    assert!(!settings.read_with(app, |store, _| store.is_search_saving()));
    let source = std::fs::read_to_string(&search).unwrap();
    assert_eq!(
        SearchStrings::parse(&search, &source).unwrap(),
        *named("third")
    );
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn typing_during_a_save_still_waits_for_a_pause(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "typing-behind-save", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let named = |name: &str| {
        let source = format!("[[list]]\nid = \"list\"\nname = \"{name}\"\n");
        Arc::new(SearchStrings::parse(&search, &source).unwrap())
    };
    let commit = |app: &mut TestAppContext, ms: u32, name: &str, typing: bool| {
        settings.update(app, |store, cx| {
            store.search_strings_file = search.clone();
            let from = store.wanted().clone();
            let mut to = (*from).clone();
            to.timing.copy_wait_ms = ms;
            let pack = session.read(cx).session.pack().clone();
            let kind = if typing { Commit::Typing } else { Commit::Now };
            assert!(store.commit(&from, &to, kind, pack, cx));
            let mode = super::persistence::SearchSaveMode::IfUnchanged(None);
            assert!(store.commit_search(named(name), mode, typing, cx));
        });
        app.run_until_parked();
    };
    let lock = settings.read_with(app, |store, _| store.file_write.clone());
    let gate = lock.try_lock().unwrap();
    commit(app, 170, "first", false);
    commit(app, 180, "typing", true);
    drop(gate);
    app.run_until_parked();

    let saved = || {
        let ms = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .timing
            .copy_wait_ms;
        let source = std::fs::read_to_string(&search).unwrap();
        let strings = SearchStrings::parse(&search, &source).unwrap();
        (ms, strings.lists[0].name.clone())
    };
    assert_eq!(saved(), (170, "first".to_owned()));
    app.advance_clock(std::time::Duration::from_millis(500));
    app.run_until_parked();
    assert_eq!(saved(), (180, "typing".to_owned()));
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn a_search_edit_that_fails_after_closing_comes_back_when_reopened(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "search-failed", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let list = |name: &str| format!("[[list]]\nid = \"list\"\nname = \"{name}\"\n");
    let mine = Arc::new(SearchStrings::parse(&search, &list("mine")).unwrap());
    std::fs::write(&search, list("external")).unwrap();
    settings.update(app, |store, cx| {
        store.search_strings_file = search.clone();
        let mode = super::persistence::SearchSaveMode::IfUnchanged(None);
        assert!(store.commit_search(mine, mode, false, cx));
    });
    app.run_until_parked();
    assert_eq!(std::fs::read_to_string(&search).unwrap(), list("external"));
    assert!(!SettingsWindow::allow_external_restart(
        &settings, None, app
    ));

    // 다른 화면만 열었다 닫아도 말없이 버리지 않는다.
    let general = open_window(app, &settings, &session);
    general
        .update(app, |view, _, cx| {
            view.request_close(cx);
            assert!(view.close_armed);
        })
        .unwrap();
    assert!(settings.read_with(app, |store, _| store.search_failed.is_some()));

    let handle = app.add_window(|window, cx| {
        SettingsWindow::new(
            settings.clone(),
            session,
            Vec::new(),
            SettingsSection::SearchStrings,
            window,
            cx,
        )
    });
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked_with_frame();
    click(cx, "search-list-0");
    let name = |cx: &VisualTestContext| {
        handle
            .read_with(cx, |view, cx| {
                let input = view.search_input("search-list-name").unwrap();
                input.read(cx).text().to_owned()
            })
            .unwrap()
    };
    assert_eq!(name(cx), "mine");
    assert!(cx.debug_bounds("search-stale").is_some());

    click(cx, "search-reload");
    assert_eq!(name(cx), "mine");
    activate(cx);
    cx.run_until_parked_with_frame();
    hold(cx, "search-reload", 500);
    assert_eq!(name(cx), "external");
    assert!(cx.debug_bounds("search-stale").is_none());
    assert!(settings.read_with(cx, |store, _| store.search_failed.is_none()));
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn failed_overwrite_recovery_requires_fresh_confirmation(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "search-overwrite", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let mine = SearchStrings::parse(
        &search,
        "[[list]]\nid = 'vendor'\nname = '상인'\n\
         [[list.entry]]\nname = '품질'\nstrings = ['quality']\n",
    )
    .unwrap();
    let draft = mine.to_toml();
    let external = draft.replace("quality", "level");
    // 파일 자리에 디렉터리를 두어 창이 없는 동안 덮어쓰기를 실패시킨다.
    std::fs::create_dir(&search).unwrap();
    settings.update(app, |store, cx| {
        store.search_strings_file = search.clone();
        assert!(store.commit_search(Arc::new(mine), super::SearchSaveMode::Overwrite, false, cx));
    });
    app.run_until_parked();
    std::fs::remove_dir(&search).unwrap();
    std::fs::write(&search, &external).unwrap();
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "search-strings");
    click(cx, "search-list-0-entry-0");
    click(cx, "search-entry-close");
    assert!(cx.debug_bounds("search-entry-name").is_none());
    assert_eq!(std::fs::read_to_string(&search).unwrap(), external);
    assert!(cx.debug_bounds("search-stale").is_some());

    click(cx, "search-overwrite");
    assert_eq!(std::fs::read_to_string(&search).unwrap(), draft);
    assert!(cx.debug_bounds("search-stale").is_none());
    std::fs::remove_file(path).unwrap();
}

fn ready_datapack(model: &mut SettingsStore, cx: &mut gpui::Context<SettingsStore>) {
    model.track_updates(Arc::new(UpdateControl::new().0));
    model.set_datapack_state(UpdateState::Ready {
        patch: "3.29.3.5".into(),
    });
    cx.notify();
}

#[gpui::test]
fn pack_waits_for_the_app_with_one_cancel_button(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "queued-pack", |_| Ok(()));
    let (control, cancelled) = UpdateControl::new();
    settings.update(app, |model, _| {
        model.track_updates(Arc::new(control));
        model.set_datapack_state(UpdateState::Checking);
        model.set_app_state(AppUpdateState::Downloading {
            received: 6 << 20,
            total: 14 << 20,
        });
    });
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(780.), px(980.)));
    cx.run_until_parked_with_frame();
    let pack_cancel = "settings-datapack-update-cancel";
    let app_cancel = "settings-app-update-cancel";
    assert!(cx.debug_bounds(pack_cancel).is_none());
    let pack = cx.debug_bounds("settings-datapack-update-status").unwrap();
    cx.simulate_mouse_move(pack.center(), None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-field-message-tooltip:대기 중 (앱 업데이트 후 확인)")
            .is_some()
    );
    settings.update(cx, |model, cx| {
        model.set_app_state(AppUpdateState::UpToDate);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-field-message-tooltip:대기 중 (앱 업데이트 후 확인)")
            .is_none()
    );
    assert!(
        cx.debug_bounds("settings-field-message-tooltip:새 데이터 팩 확인 중")
            .is_some()
    );
    settings.update(cx, |model, cx| {
        model.set_app_state(AppUpdateState::Checking);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    click(cx, app_cancel);
    assert!(cancelled.requested());

    settings.update(cx, |model, cx| {
        model.track_updates(Arc::new(UpdateControl::new().0));
        model.set_app_state(AppUpdateState::UpToDate);
        model.set_datapack_state(UpdateState::Checking);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(app_cancel).is_none());
    assert!(cx.debug_bounds(pack_cancel).is_some());
    settings.update(cx, |model, cx| {
        model.set_app_state(AppUpdateState::Ready {
            version: "0.2.0".into(),
        });
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-app-update-restart").is_none());
    assert!(cx.debug_bounds(pack_cancel).is_some());
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn failed_update_restart_keeps_the_settings_editor_available(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "update-restart-failed", |_| {
        Err(io::ErrorKind::PermissionDenied.into())
    });
    settings.update(app, ready_datapack);
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked_with_frame();
    click(cx, "settings-datapack-update-restart");
    assert!(
        cx.debug_bounds("settings-datapack-update-restart-error")
            .is_some()
    );
    settings.read_with(cx, |store, _| {
        assert!(!store.is_applying());
        assert!(store.apply_error().is_none());
    });
    click(cx, "settings-copy_wait_ms-plus");
    cx.run_until_parked();
    assert_eq!(
        settings.read_with(cx, |store, _| store.running().timing.copy_wait_ms),
        110
    );
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn app_and_pack_updates_share_one_restart_button(app: &mut TestAppContext) {
    static RESTARTS: AtomicUsize = AtomicUsize::new(0);
    let before = RESTARTS.load(Ordering::Relaxed);
    let (path, settings, session) = setup(app, "app-update", |_| {
        RESTARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let (control, cancelled) = UpdateControl::new();
    settings.update(app, |model, cx| {
        model.track_updates(Arc::new(control));
        model.set_app_state(AppUpdateState::Downloading {
            received: 1,
            total: 2,
        });
        cx.notify();
    });
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-app-update-progress").is_some());
    assert!(
        cx.debug_bounds("settings-datapack-update-status").is_none(),
        "자동 갱신하지 않는 팩의 줄이 보인다"
    );
    click(cx, "settings-app-update-cancel");
    assert!(cancelled.requested());

    settings.update(cx, |model, cx| {
        model.set_app_state(AppUpdateState::Ready {
            version: "0.2.0".into(),
        });
        model.set_datapack_state(UpdateState::Ready {
            patch: "3.29.3.5".into(),
        });
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-datapack-update-status").is_some()
            && cx
                .debug_bounds("settings-datapack-update-restart")
                .is_none()
    );
    click(cx, "settings-app-update-restart");
    assert_eq!(RESTARTS.load(Ordering::Relaxed), before + 1);
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn explicit_pack_folder_does_not_promise_to_apply_the_staged_update(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "explicit-pack", |_| Ok(()));
    settings.update(app, ready_datapack);
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let current = session.read_with(cx, |m, _| m.session.pack().dir.display().to_string());
    click(cx, "settings-datapack_dir");
    cx.simulate_input(&current);
    cx.run_until_parked_with_frame();
    let explained = cx
        .debug_bounds(
            "settings-datapack-update-unsaved:지정한 폴더의 팩을 사용하므로 받아 둔 팩은 적용되지 않습니다.",
        )
        .is_some();
    click(cx, "settings-apply");
    settings.read_with(cx, |s, _| {
        assert_eq!(
            s.base.paths.datapack_dir, current,
            "지정한 팩 폴더가 저장되어야 합니다"
        );
    });
    std::fs::remove_file(path).unwrap();
    assert!(
        explained,
        "현재 팩 폴더를 직접 지정하면 재시작해도 받아 둔 팩은 적용되지 않습니다."
    );
}

#[test]
fn an_edit_is_saved_at_once_without_restarting_and_reports_applied() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "live-apply", |_| Ok(()));
    settings.update(&mut app, ready_datapack);
    let results = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = results.clone();
    let _subscription = app.update(|cx| {
        cx.subscribe(&settings, move |_, result: &super::ApplyResult, _| {
            seen.borrow_mut().push(result.clone());
        })
    });
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-copy_wait_ms-plus");
    cx.run_until_parked();

    assert_eq!(*results.borrow(), [super::ApplyResult::Applied]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[timing]\ncopy_wait_ms = 110\n"
    );
    settings.read_with(cx, |settings, _| {
        assert_eq!(settings.running().timing.copy_wait_ms, 110);
        assert!(!settings.is_applying());
        assert!(settings.apply_error().is_none());
    });
    assert!(cx.debug_bounds("settings-copy_wait_ms-value:110").is_some());
    assert!(cx.debug_bounds("settings-apply-band").is_none());
    click(cx, "settings-datapack-update-restart");
    assert_eq!(
        *results.borrow(),
        [
            super::ApplyResult::Applied,
            super::ApplyResult::RestartStarted(SettingsSection::Advanced)
        ],
        "저장 후 ‘지금 재시작’을 누르면 한 번만 재시작해야 합니다"
    );
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn open_editor_follows_the_store_when_apply_starts(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "editor-apply", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let lock = settings.read_with(app, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    settings.update(app, |store, cx| {
        let pack = session.read(cx).session.pack().clone();
        let base = store.base.clone();
        let mut draft = (*base).clone();
        draft.timing.copy_wait_ms = 110;
        let restart = Commit::Restart(SettingsSection::Advanced);
        assert!(store.commit(&base, &draft, restart, pack, cx));
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-apply-disabled").is_some());
    click(cx, "settings-close");
    assert!(cx.debug_bounds("settings-close-warning").is_none());
    drop(gate);
    cx.run_until_parked();
    assert_eq!(
        settings.read_with(cx, |s, _| s.running().timing.copy_wait_ms),
        110
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn restart_to_apply_waits_for_the_search_name_save() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "search-apply", |_| {
        STARTS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let list = SearchStrings::parse(&search, "[[list]]\nid = 'vendor'\nname = '상인'\n").unwrap();
    std::fs::write(&search, list.to_toml()).unwrap();
    let lock = settings.update(&mut app, |store, _| {
        store.search_strings_file = search.clone();
        store.file_write.clone()
    });
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-datapack_dir");
    cx.simulate_input(RESTART_PACK);
    navigation::open_section(cx, "search-strings");
    assert!(cx.debug_bounds("settings-apply").is_some());
    click(cx, "search-list-0");
    click(cx, "search-list-name");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("새 이름");
    cx.run_frame();
    assert!(settings.read_with(cx, |store, _| store.is_search_saving()));
    assert!(cx.debug_bounds("settings-apply-disabled").is_some());
    let gate = lock.try_lock().unwrap();
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-apply-disabled").is_some());
    drop(gate);
    cx.run_until_parked();
    let saved = SearchStrings::parse(&search, &std::fs::read_to_string(&search).unwrap()).unwrap();
    assert_eq!(saved.lists[0].name, "새 이름");
    assert_eq!(STARTS.load(Ordering::Relaxed), 0);
    click(cx, "settings-apply");
    assert_eq!(STARTS.load(Ordering::Relaxed), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn layout_shift_restart_keeps_apply_and_revert_in_place_while_saving() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "restart-layout", |_| Ok(()));
    let lock = settings.read_with(&app, |store, _| store.file_write.clone());
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-datapack_dir");
    cx.simulate_input(RESTART_PACK);
    cx.run_until_parked_with_frame();
    let apply = cx.debug_bounds("settings-apply").unwrap();
    let revert = cx.debug_bounds("settings-revert").unwrap();
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-apply");
    assert!(settings.read_with(cx, |store, _| store.is_applying()));
    assert_eq!(cx.debug_bounds("settings-revert"), Some(revert));
    assert_eq!(cx.debug_bounds("settings-apply-disabled"), Some(apply));
    drop(gate);
    cx.run_until_parked();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn restart_to_apply_keeps_text_typed_during_the_settings_write() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    type Field = fn(&SettingsWindow, &gpui::App) -> Entity<TextInput>;
    let fields: [(&str, Field); 4] = [
        ("quick-note", |view, cx| {
            view.quick_note.read(cx).input().clone()
        }),
        ("alarm", |view, cx| view.timers.read(cx).inputs()[0].clone()),
        ("map-note", |view, cx| {
            view.map_notes.read(cx).add_input.clone()
        }),
        ("tracked", |view, cx| {
            view.character.read(cx).tracked_input().clone()
        }),
    ];
    for (case, field) in fields {
        let before = STARTS.load(Ordering::Relaxed);
        let mut app = TestAppContext::single();
        let (path, settings, session) = setup(&mut app, &format!("typed-{case}"), |_| {
            STARTS.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        let lock = settings.read_with(&app, |store, _| store.file_write.clone());
        let handle = open_window(&mut app, &settings, &session);
        let cx = &mut VisualTestContext::from_window(*handle, &app);
        cx.run_until_parked();
        click(cx, "settings-datapack_dir");
        cx.simulate_input(RESTART_PACK);
        let gate = lock.try_lock().unwrap();
        click(cx, "settings-apply");
        assert!(settings.read_with(cx, |store, _| store.is_applying()));
        let input = handle.read_with(cx, field).unwrap();
        input.update(cx, |input, cx| input.set_text("초안", cx));
        drop(gate);
        cx.run_until_parked_with_frame();

        assert_eq!(STARTS.load(Ordering::Relaxed), before, "{case}");
        assert_eq!(
            input.read_with(cx, |input, _| input.text().to_owned()),
            "초안"
        );
        settings.read_with(cx, |store, _| {
            assert_eq!(store.base.paths.datapack_dir, RESTART_PACK, "{case}");
            assert!(!store.is_applying(), "{case}");
        });
        assert!(
            cx.debug_bounds("settings-apply-disabled").is_some(),
            "{case}"
        );
        if case == "quick-note" {
            assert!(cx.debug_bounds("settings-apply-list-dirty").is_some());
        }

        input.update(cx, |input, cx| input.set_text("", cx));
        cx.run_until_parked_with_frame();
        click(cx, "settings-apply");
        assert_eq!(STARTS.load(Ordering::Relaxed), before + 1, "{case}");
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn restart_to_apply_waits_for_a_paste_started_during_the_settings_write() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    for (case, section, field) in [
        ("alarm", "alarm", "qol-timer-name-input"),
        ("tracked", "guide", "character-tracked"),
    ] {
        let before = STARTS.load(Ordering::Relaxed);
        let mut app = TestAppContext::single();
        let (path, settings, session) = setup(&mut app, &format!("paste-{case}"), |_| {
            STARTS.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        let finish = delayed_paste(&mut app);
        let lock = settings.read_with(&app, |store, _| store.file_write.clone());
        let handle = open_window(&mut app, &settings, &session);
        let cx = &mut VisualTestContext::from_window(*handle, &app);
        cx.simulate_resize(size(px(1060.), px(1000.)));
        cx.run_until_parked_with_frame();
        click(cx, "settings-datapack_dir");
        cx.simulate_input(RESTART_PACK);
        navigation::open_section(cx, section);
        let gate = lock.try_lock().unwrap();
        click(cx, "settings-apply");
        assert!(settings.read_with(cx, |store, _| store.is_applying()));
        click(cx, field);
        cx.simulate_input("A");
        cx.simulate_keystrokes("ctrl-a ctrl-c backspace ctrl-v");
        drop(gate);
        cx.run_until_parked();
        assert!(!settings.read_with(cx, |store, _| store.is_applying()));
        assert_eq!(STARTS.load(Ordering::Relaxed), before, "{case}");

        finish(cx, None);
        navigation::open_section(cx, "advanced");
        click(cx, "settings-apply");
        assert_eq!(STARTS.load(Ordering::Relaxed), before + 1, "{case}");
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn restart_apply_blocks_search_edits_and_restores_them_on_save_failure() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    for fail in [false, true] {
        let before = STARTS.load(Ordering::Relaxed);
        let mut app = TestAppContext::single();
        let (path, settings, session) = setup(&mut app, "apply-search", |_| {
            STARTS.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        let dir = tempfile::tempdir().unwrap();
        let search = dir.path().join("search_strings.toml");
        std::fs::write(
            &search,
            "[[list]]\nid = 'vendor'\nname = '상인'\n\
             [[list.entry]]\nname = '품질'\nstrings = ['quality']\n",
        )
        .unwrap();
        let lock = settings.update(&mut app, |store, _| {
            store.search_strings_file = search;
            store.file_write.clone()
        });
        let handle = open_window(&mut app, &settings, &session);
        let cx = &mut VisualTestContext::from_window(*handle, &app);
        cx.run_until_parked();
        click(cx, "settings-datapack_dir");
        cx.simulate_input(RESTART_PACK);
        navigation::open_section(cx, "search-strings");
        click(cx, "search-list-0-entry-0");

        let gate = lock.try_lock().unwrap();
        click(cx, "settings-apply");
        assert!(cx.debug_bounds("settings-apply-disabled").is_some());
        click(cx, "search-entry-name");
        cx.simulate_input("수정");
        handle
            .read_with(cx, |view, cx| {
                let name = view.search_input("search-entry-name").unwrap();
                assert_eq!(name.read(cx).text(), "품질");
            })
            .unwrap();
        click(cx, "search-list-0-add");
        assert!(cx.debug_bounds("search-dirty").is_none());
        assert!(
            cx.debug_bounds("search-copy-expression-0-disabled")
                .is_some()
        );
        assert_eq!(STARTS.load(Ordering::Relaxed), before);

        if fail {
            std::fs::write(&path, "[invalid").unwrap();
        }
        drop(gate);
        cx.run_until_parked_with_frame();
        assert_eq!(STARTS.load(Ordering::Relaxed), before + usize::from(!fail));
        if fail {
            assert!(cx.debug_bounds("settings-apply-error").is_some());
            click(cx, "search-entry-name");
            cx.simulate_input("수정");
            cx.run_frame();
            assert!(cx.debug_bounds("search-dirty").is_some());
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn reopening_during_apply_shows_the_saving_band() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "reopen", |_| {
        Err(io::Error::other("spawn failed"))
    });
    let lock = settings.read_with(&app, |s, _| s.file_write.clone());
    let gate = lock.try_lock().unwrap();
    let handle = open_window(&mut app, &settings, &session);
    submit_and_close(handle, &app);

    let reopened = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*reopened, &app);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-apply-band").is_some());
    assert!(cx.debug_bounds("settings-apply-disabled").is_some());
    assert!(cx.debug_bounds("settings-apply-error").is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
    navigation::open_section(cx, "map-info");
    assert!(
        cx.debug_bounds("settings-preset-map-new-disabled")
            .is_some()
    );
    right_click(cx, map_chip("default"));
    assert!(
        cx.debug_bounds("settings-menu-duplicate-disabled")
            .is_some()
    );
    assert!(cx.debug_bounds("settings-menu-rename-disabled").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());

    drop(gate);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-apply-error").is_some());
    assert!(cx.debug_bounds("settings-preset-map-new").is_some());
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn a_reopened_window_allows_restart_only_after_the_search_save_finishes(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "search-restart", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    let draft = SearchStrings::parse(
        &search,
        exile_core::search_strings::DEFAULT_SEARCH_STRINGS_TOML,
    )
    .unwrap();
    let lock = settings.read_with(app, |model, _| model.file_write.clone());
    let gate = lock.try_lock().unwrap();
    settings.update(app, |model, cx| {
        model.search_strings_file = search.clone();
        model.track_updates(Arc::new(UpdateControl::new().0));
        model.set_datapack_state(UpdateState::Ready {
            patch: "3.30.0.1".into(),
        });
        assert!(model.commit_search(
            Arc::new(draft),
            super::persistence::SearchSaveMode::IfUnchanged(None),
            false,
            cx
        ));
    });
    settings.update(app, |store, cx| {
        let draft = store.base.clone();
        let pack = session.read(cx).session.pack().clone();
        let restart = Commit::Restart(SettingsSection::Advanced);
        assert!(!store.commit(&draft, &draft, restart, pack, cx));
        assert!(!store.is_applying());
        store.restart_to_update(SettingsSection::Advanced, cx);
        assert!(!store.is_applying());
    });
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    let restart = "settings-datapack-update-restart";
    click(cx, restart);
    assert!(!settings.read_with(app, |model, _| model.is_applying()));
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        app
    ));

    drop(gate);
    cx.run_until_parked();
    assert!(search.is_file());
    assert!(SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        app
    ));
    click(cx, restart);
    assert!(settings.read_with(app, |model, _| model.is_applying()));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn closing_during_search_save_keeps_the_writer_and_quit_drains_it() {
    let mut app = TestAppContext::single();
    let (settings_path, settings, session) = setup(&mut app, "search-quit", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("search_strings.toml");
    let lock = settings.update(&mut app, |settings, _| {
        settings.search_strings_file = path.clone();
        settings.file_write.clone()
    });
    let gate = lock.try_lock().unwrap();
    let open_search = |app: &mut TestAppContext| {
        OverlayWindow::open_test_window(app, WindowTheme::Global, |window, cx| {
            SettingsWindow::new(
                settings.clone(),
                session.clone(),
                Vec::new(),
                SettingsSection::SearchStrings,
                window,
                cx,
            )
        })
        .unwrap()
        .handle()
    };
    let handle = open_search(&mut app);
    let mut cx = VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked_with_frame();
    click(&mut cx, "search-list-0");
    let name = cx.debug_bounds("search-list-name").unwrap().center();
    cx.simulate_click(name, Modifiers::default());
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("Saved after close");
    cx.update(|window, _| window.remove_window());
    assert!(settings.read_with(&app, |settings, _| settings.is_search_saving()));
    assert!(!SettingsWindow::allow_external_restart(
        &settings, None, &mut app
    ));

    let reopened = open_search(&mut app);
    let cx = &mut VisualTestContext::from_window(*reopened, &app);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("search-saving").is_some());
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(reopened),
        &mut app
    ));
    assert!(cx.debug_bounds("search-save").is_none());
    assert!(cx.debug_bounds("search-reload").is_none());

    reopened
        .update(cx, |view, _, cx| {
            view.enter_search(cx);
            assert_eq!(view.search.loads, 0);
        })
        .unwrap();

    let saves = settings.update(&mut app, |store, cx| store.begin_quit(cx));
    let drained = Rc::new(Cell::new(false));
    let finished = drained.clone();
    app.update(|cx| {
        cx.spawn(async move |_| {
            saves.await;
            finished.set(true);
        })
        .detach();
    });
    app.run_until_parked();
    assert!(!drained.get());
    assert!(!path.exists());
    drop(gate);
    app.run_until_parked_with_frame();

    assert!(drained.get());
    assert!(!settings.read_with(&app, |settings, _| settings.is_search_saving()));
    let saved = SearchStrings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.lists[0].name, "Saved after close");
    assert!(cx.debug_bounds("search-saving").is_none());
    assert!(cx.debug_bounds("search-reload").is_some());
    reopened
        .read_with(cx, |view, _| assert_eq!(view.search.loads, 1))
        .unwrap();
    std::fs::remove_file(settings_path).unwrap();
}

#[test]
fn dirty_close_waits_for_an_explicit_discard() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "dirty-close", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let view = handle.root(&mut app).unwrap();
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    // 창을 열면 GameKeysRead도 나오므로 닫기만 센다.
    let _subscription = app.update(|cx| {
        cx.subscribe(&view, move |_, event: &super::SettingsEvent, _| {
            if *event == super::SettingsEvent::Close {
                seen.borrow_mut().push(event.clone());
            }
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let center = cx.debug_bounds(id).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let request_close = |cx: &mut VisualTestContext| {
        handle
            .update(cx, |view, _, cx| view.request_close(cx))
            .unwrap();
        cx.run_until_parked_with_frame();
    };
    let set_pack = |cx: &mut VisualTestContext, text: &str| {
        handle
            .update(cx, |view, _, cx| {
                let input = view.edit_input(SettingKey::DatapackDir).unwrap().clone();
                input.update(cx, |input, cx| input.set_text(text, cx));
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    };
    let row = cx.debug_bounds("settings-copy_wait_ms").unwrap();
    set_pack(cx, RESTART_PACK);
    assert_eq!(cx.debug_bounds("settings-copy_wait_ms").unwrap(), row);
    assert!(cx.debug_bounds("notice-icon:warning").is_some());
    request_close(cx);
    assert_eq!(cx.debug_bounds("settings-copy_wait_ms").unwrap(), row);
    assert!(cx.debug_bounds("settings-apply-band").is_none());
    assert!(cx.debug_bounds("settings-close-warning").is_some());
    request_close(cx);
    click(cx, "settings-close");
    assert!(cx.debug_bounds("settings-close-warning").is_some());
    assert!(events.borrow().is_empty());

    click(cx, "settings-close-keep");
    assert!(cx.debug_bounds("settings-close-warning").is_none());
    assert!(cx.debug_bounds("settings-apply").is_some());
    assert!(events.borrow().is_empty());

    request_close(cx);
    set_pack(cx, "");
    assert!(cx.debug_bounds("settings-close-warning").is_none());
    set_pack(cx, RESTART_PACK);
    assert!(cx.debug_bounds("settings-close-warning").is_none());

    request_close(cx);
    click(cx, "settings-close-discard");
    assert_eq!(*events.borrow(), [super::SettingsEvent::Close]);
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn choosing_file_groups_after_a_blocked_move_keeps_only_matching_inputs(app: &mut TestAppContext) {
    let (path, handle) = open_section(app, "group-conflict-move", SettingsSection::ChatMacros);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(1060.), px(1400.)));
    cx.run_until_parked_with_frame();
    click(cx, "settings-chat-group-add");
    click(cx, "settings-chat-group-1-name");
    cx.simulate_input("second");
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let outside = format!(
        "{SOURCE}[chat_macros]\ngroups = [{{ name = 'outside' }}, {{ name = 'second' }}, {{}}]\n"
    );
    std::fs::write(&path, outside).unwrap();
    click(cx, "settings-chat-group-add");
    click(cx, "settings-chat-group-2-cmd-input");
    cx.simulate_input("/hideout");

    // 키 충돌로 저장소에 맡기지 못한 이동은 창에만 반영된다.
    handle
        .update(cx, |view, _, cx| {
            view.edits
                .edit_chat_groups(|groups| groups[1].key = groups[0].key);
            view.move_chat_group(0, 1, cx);
            assert!(view.edits.pending.has_errors());
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-chat-group-1-name-value:빠른 이동")
            .is_some()
    );
    click(cx, "settings-use-file-list");
    for selector in [
        "settings-chat-group-0-name-value:outside",
        "settings-chat-group-1-name-value:second",
        "settings-chat-group-2-cmd-value:/hideout",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn close_warns_for_nonempty_list_drafts() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "list-draft-close", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let command = handle
        .read_with(cx, |view, _| view.chat_command_input(0).unwrap().clone())
        .unwrap();
    let executable = handle
        .read_with(cx, |view, _| {
            view.edit_input(SettingKey::GameExeNames).unwrap().clone()
        })
        .unwrap();
    for (input, text) in [(command, "/fixture"), (executable, "fixture.exe")] {
        input.update(cx, |input, cx| input.set_text(text, cx));
        cx.run_until_parked();
        handle
            .update(cx, |view, _, cx| view.request_close(cx))
            .unwrap();
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds("settings-close-warning").is_some(),
            "{text}"
        );
        input.update(cx, |input, cx| input.set_text("   ", cx));
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds("settings-close-warning").is_none(),
            "{text}"
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn clean_close_emits_close_at_once() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "clean-close", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let view = handle.root(&mut app).unwrap();
    let closed = Rc::new(Cell::new(0));
    let count = closed.clone();
    let _subscription = app.update(|cx| {
        cx.subscribe(&view, move |_, event: &super::SettingsEvent, _| {
            if *event == super::SettingsEvent::Close {
                count.set(count.get() + 1);
            }
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    handle
        .update(cx, |view, _, cx| view.request_close(cx))
        .unwrap();
    cx.run_until_parked_with_frame();
    assert_eq!(closed.get(), 1);
    assert!(cx.debug_bounds("settings-close-warning").is_none());
    std::fs::remove_file(path).unwrap();
}

fn open_section(
    app: &mut TestAppContext,
    case: &str,
    section: SettingsSection,
) -> (PathBuf, OverlayHandle<SettingsWindow>) {
    let (path, settings, session) = setup(app, case, |_| Ok(()));
    let handle = OverlayWindow::open_test_window(app, WindowTheme::Global, |window, cx| {
        SettingsWindow::new(settings, session, Vec::new(), section, window, cx)
    })
    .unwrap()
    .handle();
    (path, handle)
}

fn open_guide_with_key_conflict(
    app: &mut TestAppContext,
    case: &str,
) -> (PathBuf, OverlayHandle<SettingsWindow>) {
    let (path, settings, session) = setup(app, case, |_| Ok(()));
    settings.update(app, |settings, _| {
        let hotkeys = &mut Arc::make_mut(&mut settings.draft.to).hotkeys;
        hotkeys.guide_next = hotkeys.guide_prev;
    });
    let handle = OverlayWindow::open_test_window(app, WindowTheme::Global, |window, cx| {
        SettingsWindow::new(
            settings,
            session,
            Vec::new(),
            SettingsSection::Guide,
            window,
            cx,
        )
    })
    .unwrap()
    .handle();
    (path, handle)
}

fn right_click(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_frame();
    let center = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not rendered"))
        .center();
    cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked_with_frame();
}

fn map_chip(id: &str) -> &'static str {
    match id {
        "default" => "settings-preset-map-chip-default",
        "p1" => "settings-preset-map-chip-p1",
        "p2" => "settings-preset-map-chip-p2",
        _ => panic!("unknown map preset {id}"),
    }
}

/// 프리셋 칩을 우클릭해 메뉴를 열고 항목을 클릭한다.
fn preset_menu_click(cx: &mut VisualTestContext, chip: &str, slug: &str) {
    right_click(cx, map_chip(chip));
    click(
        cx,
        match slug {
            "rename" => "settings-menu-rename",
            "duplicate" => "settings-menu-duplicate",
            _ => panic!("unknown preset action {slug}"),
        },
    );
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_frame();
    let center = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not rendered"))
        .center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked_with_frame();
}

/// 메모 파일이 읽기 전용이라 고친 내용을 받아들이지 못하는 설정 창.
fn read_only_note_window(app: &mut TestAppContext, case: &str) -> OverlayHandle<SettingsWindow> {
    let (path, settings, session) = setup(app, case, |_| Ok(()));
    let model = app.new(|_| {
        let mut model = QolModel::load(path.with_file_name("no-notepad.json"), Rc::default());
        model.set_read_only(true);
        model
    });
    let handle = OverlayWindow::open_test_window(app, WindowTheme::Global, |window, cx| {
        SettingsWindow::new(
            settings,
            session,
            Vec::new(),
            SettingsSection::Memo,
            window,
            cx,
        )
        .with_qol(model, window, cx)
    })
    .unwrap()
    .handle();
    std::fs::remove_file(path).unwrap();
    handle
}

fn allow_note_saves(handle: OverlayHandle<SettingsWindow>, cx: &mut impl AppContext) {
    handle
        .update(cx, |view, _, cx| {
            view.qol.update(cx, |model, _| model.set_read_only(false));
        })
        .unwrap();
}

fn saved_notes(
    handle: OverlayHandle<SettingsWindow>,
    cx: &impl AppContext,
) -> notepad::NotepadStore {
    handle
        .read_with(cx, |view, cx| view.qol.read(cx).notes.clone())
        .unwrap()
}

#[test]
fn page_messages_leave_the_rows_in_place_and_reveal_the_next_blocker() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "band-order", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    let id = "settings-paste_delay_ms-plus";
    let row = cx.debug_bounds(id).unwrap();
    handle
        .update(cx, |view, _, cx| {
            let input = view.map_notes.read(cx).add_input.clone();
            input.update(cx, |input, cx| input.set_text("초안", cx));
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(id).unwrap(), row);
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        cx
    ));
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(id).unwrap(), row);
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    click(cx, "settings-close");
    assert_eq!(cx.debug_bounds(id).unwrap(), row);
    assert!(cx.debug_bounds("settings-restart-blocked").is_none());
    assert!(cx.debug_bounds("settings-close-warning").is_some());
    click(cx, "settings-close-keep");
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    handle
        .update(cx, |view, _, _| {
            view.content_scroll
                .set_offset(point(px(0.), -view.content_scroll.max_offset().y));
        })
        .unwrap();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked_with_frame();
    let band = cx.debug_bounds("settings-restart-blocked").unwrap();
    assert!(band.bottom() >= px(618.));
    assert!(
        cx.debug_bounds("settings-copy-diagnostics")
            .unwrap()
            .bottom()
            <= band.top()
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn page_messages_keep_note_retry_available_on_an_unrelated_disabled_page() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "retry-disabled");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(820.)));
    cx.run_until_parked_with_frame();
    let row = cx.debug_bounds("qol-title").unwrap();
    click(cx, "qol-body");
    cx.simulate_input("초안");
    cx.run_frame();
    assert_eq!(cx.debug_bounds("qol-title").unwrap(), row);
    assert!(cx.debug_bounds("qol-error").is_some());
    navigation::open_section(cx, "anoints");
    if !handle
        .read_with(cx, |view, _| view.feature_is_off(SettingsSection::Anoints))
        .unwrap()
    {
        click(cx, "settings-anoints-enabled");
    }
    assert!(
        handle
            .read_with(cx, |view, _| view.feature_is_off(SettingsSection::Anoints))
            .unwrap()
    );
    allow_note_saves(handle, cx);
    click(cx, "qol-retry-note");
    assert!(cx.debug_bounds("qol-retry-note").is_none());
    assert_eq!(saved_notes(handle, cx).tabs[0].body().text(), "초안");
}

#[test]
fn page_messages_keep_the_note_retry_reachable_while_a_restart_is_blocked() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "retry-blocked");
    let settings = handle
        .read_with(&app, |view, _| view.settings.clone())
        .unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "qol-body");
    cx.simulate_input("초안");
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        cx
    ));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("qol-retry-note").is_some());
}

#[test]
fn page_messages_state_notes_leave_the_rows_in_place() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "state-notes", SettingsSection::ChatMacros);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(1400.)));
    cx.run_until_parked_with_frame();
    let change = |cx: &mut VisualTestContext, change: &dyn Fn(&mut SettingsWindow)| {
        handle
            .update(cx, |view, _, cx| {
                change(view);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    };
    let ini = |dialogue_to_chat, portal| {
        Some(GameIni {
            dialogue_to_chat,
            keys: GameKeys {
                portal,
                passive_tree: None,
            },
        })
    };
    let f5 = Some(Hotkey {
        modifiers: HotkeyModifiers(0),
        key: KeyName::F(5),
    });

    // 게임 키와 겹침
    let below = "settings-chat-group-add";
    change(cx, &|view| {
        view.edits.edit_chat_groups(|groups| groups[0].key = f5);
    });
    let row = cx.debug_bounds(below).unwrap();
    change(cx, &|view| view.game_ini = ini(true, f5));
    assert!(
        cx.debug_bounds("settings-chat-group-0-game-key-clash")
            .is_some()
    );
    assert_eq!(cx.debug_bounds(below).unwrap(), row, "game key note");

    // 단축키 없음
    change(cx, &|view| {
        view.edits.edit_chat_groups(|groups| groups[0].key = None);
    });
    assert!(cx.debug_bounds("settings-chat-macros-no-hotkey").is_some());
    assert_eq!(cx.debug_bounds(below).unwrap(), row, "no hotkey");

    change(cx, &|view| {
        view.game_ini = None;
        view.section.set(SettingsSection::MapTracker);
    });
    let below = "settings-map-notes";
    let row = cx.debug_bounds(below).unwrap();
    change(cx, &|view| view.game_ini = ini(false, None));
    assert!(cx.debug_bounds("settings-dialogue-to-chat-off").is_some());
    assert_eq!(cx.debug_bounds(below).unwrap(), row, "dialogue to chat");

    change(cx, &|view| view.section.set(SettingsSection::Advanced));
    let below = "settings-copy-diagnostics";
    let row = cx.debug_bounds(below).unwrap();
    change(cx, &|view| view.guide_transfer_done = Some("완료".into()));
    assert!(cx.debug_bounds("settings-guide-transfer-done").is_some());
    assert_eq!(cx.debug_bounds(below).unwrap(), row, "guide transfer");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn page_messages_update_row_hints_leave_the_rows_in_place() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "update-hint", |_| Ok(()));
    let (control, _cancelled) = UpdateControl::new();
    let control = Arc::new(control);
    settings.update(&mut app, |model, _| model.track_updates(control));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(1400.)));
    cx.run_until_parked_with_frame();
    settings.update(cx, |model, cx| {
        model.set_datapack_state(UpdateState::Ready {
            patch: "3.29.3.5".into(),
        });
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let below = "settings-copy-diagnostics";
    let row = cx.debug_bounds(below).unwrap();
    click(cx, "settings-copy_wait_ms");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("999999");
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds(
            "settings-datapack-update-unsaved:저장하지 못한 설정을 고친 뒤 재시작하세요."
        )
        .is_some()
    );
    assert_eq!(cx.debug_bounds(below).unwrap(), row);
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn cheatsheet_settings_keep_the_latest_list_across_reentry_and_read_errors(
    app: &mut TestAppContext,
) {
    let (path, settings, session) = setup(app, "sheet-refresh", |_| Ok(()));
    let home = tempfile::tempdir().unwrap();
    settings.update(app, |settings, _| {
        settings.search_strings_file = home.path().join("search_strings.toml");
    });
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(780.), px(1100.)));
    let hold_scan = |cx: &mut VisualTestContext| {
        let (release, gate) = async_channel::bounded(1);
        handle
            .update(cx, |view, window, cx| {
                view.select_section(SettingsSection::CheatSheets, window, cx);
                let scan = cx
                    .background_executor()
                    .spawn(async move { gate.recv().await.ok() });
                view.await_user_sheets(scan, cx);
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("settings-user-sheets-loading").is_some());
        assert!(cx.debug_bounds("settings-user-sheets-empty").is_none());
        release
    };
    let release = hold_scan(cx);

    let sheets = home.path().join("cheatsheets");
    std::fs::create_dir(&sheets).unwrap();
    std::fs::write(sheets.join("first.png"), []).unwrap();
    for section in [SettingsSection::Advanced, SettingsSection::CheatSheets] {
        handle
            .update(cx, |view, window, cx| {
                view.select_section(section, window, cx)
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    }
    let _ = release.try_send(Vec::new());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-user-sheet-first.png").is_some());
    assert!(cx.debug_bounds("settings-user-sheets-loading").is_none());

    std::fs::remove_file(sheets.join("first.png")).unwrap();
    std::fs::remove_dir(&sheets).unwrap();
    std::fs::write(&sheets, []).unwrap();
    click(cx, "settings-refresh-user-sheets");
    assert!(cx.debug_bounds("settings-user-sheets-error").is_some());
    assert!(cx.debug_bounds("settings-user-sheet-first.png").is_some());

    std::fs::remove_file(&sheets).unwrap();
    std::fs::create_dir(&sheets).unwrap();
    click(cx, "settings-refresh-user-sheets");
    assert!(cx.debug_bounds("settings-user-sheets-error").is_none());
    assert!(cx.debug_bounds("settings-user-sheet-first.png").is_none());
    assert!(cx.debug_bounds("settings-user-sheets-empty").is_some());

    let release = hold_scan(cx);
    cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    std::fs::write(sheets.join("reopened.png"), []).unwrap();
    let reopened = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*reopened, app);
    cx.simulate_resize(size(px(780.), px(1100.)));
    reopened
        .update(cx, |view, window, cx| {
            view.select_section(SettingsSection::CheatSheets, window, cx);
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    let _ = release.try_send(Vec::new());
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-user-sheet-reopened.png")
            .is_some()
    );
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn failed_sheet_paste_refreshes_an_externally_filled_folder(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "sheet-full", |_| Ok(()));
    let home = tempfile::tempdir().unwrap();
    settings.update(app, |settings, _| {
        settings.search_strings_file = home.path().join("search_strings.toml");
    });
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(780.), px(1100.)));
    handle
        .update(cx, |view, window, cx| {
            view.select_section(SettingsSection::CheatSheets, window, cx);
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-user-sheets-empty").is_some());

    let sheets = home.path().join("cheatsheets");
    std::fs::create_dir(&sheets).unwrap();
    for n in 0..16 {
        std::fs::write(sheets.join(format!("{n:02}.png")), []).unwrap();
    }
    handle
        .update(cx, |view, _, cx| {
            view.paste_user_sheet(
                || {
                    Ok(Some(exile_platform::clipboard::ClipboardImage {
                        width: 1,
                        height: 1,
                        rgba: vec![0; 4],
                    }))
                },
                cx,
            );
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-user-sheet-00.png").is_some());
    assert!(cx.debug_bounds("settings-shortcut-error").is_some());
    handle
        .update(cx, |view, _, _| {
            assert!(view.shortcut_error.as_deref().unwrap().contains("16개"));
        })
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn page_messages_only_empty_sheet_clipboard_shows_capture_keys() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "sheet-clipboard", SettingsSection::CheatSheets);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(700.), px(820.)));
    let empty = crate::ui::cheatsheets::paste_user_sheet(&path, || Ok(None)).unwrap_err();
    for (reason, capture) in [
        (empty.as_str(), true),
        ("그림이 너무 큽니다. 더 작은 영역을 캡처하세요", false),
        ("Win+Shift+S.png 파일을 저장하지 못했습니다", false),
    ] {
        handle
            .update(cx, |view, _, cx| {
                view.shortcut_error = Some(super::feature_sections::sheet_paste_error(reason));
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        let band = cx.debug_bounds("settings-shortcut-error").unwrap();
        assert!(cx.debug_bounds("notice-icon:error").is_some());
        for selector in [
            "keycap:Win+Shift+S:Win",
            "keycap:Win+Shift+S:Shift",
            "keycap:Win+Shift+S:S",
        ] {
            let cap = cx.debug_bounds(selector);
            assert_eq!(cap.is_some(), capture, "{reason} {selector}");
            if let Some(cap) = cap {
                assert!(band.left() <= cap.left() && cap.right() <= band.right());
                assert!(band.top() <= cap.top() && cap.bottom() <= band.bottom());
            }
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn page_messages_tall_band_still_lets_the_last_row_scroll_above_it() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "tall-band", SettingsSection::Advanced);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 28;
        window.refresh();
    });
    cx.simulate_resize(size(px(700.), px(900.)));
    cx.run_until_parked_with_frame();
    handle
        .update(cx, |view, _, cx| {
            view.shortcut_error = Some("긴 오류 문구입니다 ".repeat(40));
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    // 첫 프레임에서 잰 메시지 높이를 다음 프레임의 스크롤 여백에 반영한다.
    cx.run_frame();
    handle
        .update(cx, |view, _, cx| {
            let max = view.content_scroll.max_offset().y;
            view.content_scroll.set_offset(point(px(0.), -max));
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    let band = cx.debug_bounds("settings-shortcut-error").unwrap();
    assert!(band.size.height > px(120.), "{band:?}");
    let last = cx.debug_bounds("settings-copy-diagnostics").unwrap();
    assert!(last.bottom() <= band.top(), "{last:?} {band:?}");
    std::fs::remove_file(path).unwrap();
}

/// 조건 적용이 실패하면 오류와 초안이 함께 남는다.
#[test]
fn page_messages_a_character_error_keeps_the_condition_buttons_reachable() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "condition-error", SettingsSection::Guide);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(820.)));
    cx.run_until_parked_with_frame();
    click(cx, "settings-guide-tab-character");
    click(cx, "character-condition-library");
    handle
        .update(cx, |view, _, cx| {
            view.character.update(cx, |character, cx| {
                character.set_error(Some("표시할 단계가 없습니다".into()), cx);
            });
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("notice-icon:error").is_some());
    assert!(
        cx.debug_bounds(
            "character-conditions:표시할 단계가 없습니다\n적용하면 진행이 초기화됩니다."
        )
        .is_some(),
        "오류와 상관없이 무엇이 사라지는지 보여야 한다"
    );
    assert!(cx.debug_bounds("character-conditions-apply").is_some());
    click(cx, "character-conditions-cancel");
    assert!(cx.debug_bounds("character-conditions-cancel").is_none());
    std::fs::remove_file(path).unwrap();
}

/// 띠가 가려진 동안에는 포인터가 단추를 벗어났는지 볼 수 없다.
#[test]
fn page_messages_a_hidden_confirm_band_drops_the_hold() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "condition-hold", SettingsSection::Guide);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(820.)));
    cx.run_until_parked_with_frame();
    click(cx, "settings-guide-tab-character");
    click(cx, "character-condition-library");
    let apply = cx
        .debug_bounds("character-conditions-apply")
        .unwrap()
        .center();
    activate(cx);
    cx.run_until_parked();
    cx.simulate_mouse_down(apply, MouseButton::Left, Modifiers::default());
    let held = |cx: &mut VisualTestContext| {
        handle
            .read_with(cx, |view, _| view.conditions_hold.target().is_some())
            .unwrap()
    };
    assert!(held(cx));
    for error in [Some("가림".to_owned()), None] {
        handle
            .update(cx, |view, _, cx| {
                view.shortcut_error = error;
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    }
    assert!(cx.debug_bounds("character-conditions-apply").is_some());
    assert!(!held(cx));
    std::fs::remove_file(path).unwrap();
}

/// 재시작을 막은 검색 오류로 가는 단추와 막힌 이유가 함께 보인다.
#[test]
fn page_messages_a_blocked_restart_keeps_the_search_issue_button() {
    let mut app = TestAppContext::single();
    let (_path, settings, session) = setup(&mut app, "issue-blocked", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    std::fs::write(
        &search,
        "[[list]]\nid = 'vendor'\nname = '상인'\n\
         [[list.entry]]\nname = '등급'\ntemplate = 'tier:{n}'\nn = { start = 2, min = 1, max = 10 }\n",
    )
    .unwrap();
    settings.update(&mut app, |store, _| store.search_strings_file = search);
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    navigation::open_section(cx, "search-strings");
    click(cx, "search-list-0-entry-0");
    click(cx, "search-n-max");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("0");
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("search-next-issue").is_some());
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        cx
    ));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    assert!(cx.debug_bounds("search-next-issue").is_some());
}

#[test]
fn page_messages_character_errors_and_progress_reset_leave_conditions_in_place() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "condition-band", SettingsSection::Guide);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(820.)));
    cx.run_until_parked_with_frame();
    click(cx, "settings-guide-tab-character");
    let id = "character-condition-library";
    let row = cx.debug_bounds(id).unwrap();
    let error = |cx: &mut VisualTestContext, message| {
        handle
            .update(cx, |view, _, cx| {
                view.character
                    .update(cx, |character, cx| character.set_error(message, cx));
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    };
    error(cx, Some("오류".into()));
    assert_eq!(cx.debug_bounds(id).unwrap(), row);
    assert!(cx.debug_bounds("notice-icon:error").is_some());
    error(cx, None);
    click(cx, id);
    assert_eq!(cx.debug_bounds(id).unwrap(), row);
    assert!(cx.debug_bounds("notice-icon:warning").is_some());
    assert!(
        cx.debug_bounds("character-conditions-cancel")
            .unwrap()
            .bottom()
            > px(760.)
    );
    click(cx, "character-conditions-cancel");
    assert!(cx.debug_bounds("character-conditions-cancel").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn quick_note_keeps_all_200_characters_and_leaves_longer_input_editable() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "quick-note-limit");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    let state = |cx: &VisualTestContext| {
        handle
            .read_with(cx, |view, cx| {
                let input = view.quick_note.read(cx).input().read(cx);
                (
                    view.qol.read(cx).quick_note.clone(),
                    input.text().to_owned(),
                )
            })
            .unwrap()
    };

    let note = format!("{}10", "가".repeat(198));
    click(cx, "qol-quick-note-input");
    text_commit::commit_text(cx, &format!(" {note}"));
    cx.simulate_keystrokes("enter");
    assert_eq!(state(cx), (Some(note.clone()), String::new()));

    let next = format!("{}10", "나".repeat(198));
    let oversized = format!(" {next}1");
    text_commit::commit_text(cx, &oversized);
    cx.simulate_keystrokes("enter");
    cx.run_frame();
    let unchanged = (Some(note), oversized);
    assert_eq!(state(cx), unchanged);
    assert!(cx.debug_bounds("input-note:201/200").is_some());
    click(cx, "qol-show-quick-note");
    assert_eq!(state(cx), unchanged);
    click(cx, "qol-quick-note-input");
    cx.simulate_keystrokes("end backspace");
    cx.run_frame();
    assert!(cx.debug_bounds("input-note:201/200").is_none());
    click(cx, "qol-show-quick-note");
    assert_eq!(state(cx), (Some(next), String::new()));
}

#[test]
fn rc01_quick_note_draft_warns_only_when_enabled() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "quick-note-close");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    click(cx, "qol-quick-note-input");
    cx.simulate_input("작성 중");
    for enabled in [true, false] {
        if !enabled {
            click(cx, "settings-notepad_enabled");
        }
        handle
            .update(cx, |view, _, cx| {
                assert!(view.has_retained_input(cx));
                assert_eq!(
                    view.list_draft_key(cx),
                    enabled.then_some(SettingKey::QuickNote)
                );
                assert_eq!(view.has_input_in_progress(cx), enabled);
                assert_eq!(view.warn_before_close(cx), enabled);
                view.disarm_close(cx);
            })
            .unwrap();
    }
}

#[test]
fn a_number_being_typed_holds_the_restart_until_it_is_stored() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "typed-number");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    activate(cx);
    handle
        .update(cx, |view, window, cx| {
            view.select_section(SettingsSection::General, window, cx);
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    let in_progress = |cx: &mut VisualTestContext| {
        handle
            .read_with(cx, |view, cx| view.has_input_in_progress(cx))
            .unwrap()
    };
    click(cx, "settings-auto-close-input");
    assert!(!in_progress(cx));
    cx.simulate_input("37");
    assert!(in_progress(cx));
    handle
        .read_with(cx, |view, cx| {
            assert!(view.blocks_exit(super::ExitKind::GameSwitch, cx));
        })
        .unwrap();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked_with_frame();
    assert!(!in_progress(cx));

    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("42");
    let stored = handle
        .update(cx, |view, _, cx| {
            view.warn_before_close(cx);
            view.settings.read(cx).live().app.auto_close_minutes
        })
        .unwrap();
    assert_eq!(stored, 42);
}

#[test]
fn disabling_notepad_dismisses_quick_note_and_rejects_late_submit() {
    use crate::ui::{notepad::QuickPanel, text_input::TextInputEvent};
    use exile_platform::hook::TextKey;

    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "quick-note-off");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    let (model, input) = handle
        .read_with(cx, |view, cx| {
            (view.qol.clone(), view.quick_note.read(cx).input().clone())
        })
        .unwrap();
    click(cx, "qol-quick-note-input");
    cx.simulate_input("작성 중");
    let id = model.update(cx, |model, _| {
        model.set_quick_note("표시 중");
        model.toggle_quick_draft();
        model.quick_draft_id().unwrap()
    });
    click(cx, "settings-notepad_enabled");
    model.update(cx, |model, _| {
        assert_eq!(model.quick_panel(), QuickPanel::Hidden);
        assert!(!model.type_quick_note(id, TextKey::Enter));
    });
    input.update(cx, |_, cx| cx.emit(TextInputEvent::Submit));
    cx.run_until_parked();
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "작성 중"
    );
    click(cx, "qol-show-quick-note");
    click(cx, "settings-notepad_enabled");
    assert_eq!(
        model.read_with(cx, |model, _| model.quick_panel()),
        QuickPanel::Hidden
    );
    click(cx, "qol-show-quick-note");
    assert!(cx.debug_bounds("qol-quick-note-shown:작성 중").is_some());
    click(cx, "settings-notepad_enabled");
    assert!(cx.debug_bounds("qol-quick-note-none").is_some());
}

#[test]
fn full_note_edits_keep_unselected_text_and_caret() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-limit");
    allow_note_saves(handle, &mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();

    let tail = format!("{}Z", "가".repeat(notepad::MAX_NOTE_LINE_CHARS - 3));
    let full = format!("가나{tail}");
    for (index, id) in [(1usize, "qol-body"), (0, "qol-title")] {
        click(cx, id);
        let input = handle
            .read_with(cx, |view, cx| view.notes.read(cx).inputs()[index].clone())
            .unwrap();
        let assert_unchanged = |cx: &VisualTestContext, caret: usize| {
            input.read_with(cx, |input, _| {
                assert_eq!(input.text(), full);
                assert_eq!(input.selection(), caret..caret);
            });
            let saved = saved_notes(handle, cx);
            let tab = &saved.tabs[0];
            assert_eq!([tab.title.as_str(), tab.lines[0].text()][index], full);
        };

        cx.platform().write_clipboard(
            ClipboardKind::Standard,
            ClipboardItem::new_string(full.clone()),
        );
        cx.simulate_keystrokes("ctrl-a ctrl-v home");
        cx.simulate_input("x");
        assert_unchanged(cx, 0);

        cx.platform().write_clipboard(
            ClipboardKind::Standard,
            ClipboardItem::new_string("😀끝".into()),
        );
        cx.simulate_keystrokes("right ctrl-v");
        assert_unchanged(cx, 3);

        cx.simulate_keystrokes("shift-right ctrl-v");
        input.update_in(cx, |input, window, cx| {
            assert_eq!(input.text(), format!("가😀{tail}"));
            assert_eq!(input.selection(), 7..7);
            input.replace_and_mark_text_in_range(Some(1..3), "ㅎㅏ", Some(2..2), window, cx);
            assert_eq!(input.marked_text_range(window, cx), Some(1..2));
            assert_eq!(input.selection(), 6..6);
            input.replace_text_in_range(None, "한", window, cx);
            assert_eq!(input.text(), format!("가한{tail}"));
            assert_eq!(input.selection(), 6..6);
        });
    }
    let saved = saved_notes(handle, cx);
    assert_eq!(saved.tabs[0].title, format!("가한{tail}"));
    assert_eq!(saved.tabs[0].lines[0].text(), format!("가한{tail}"));
}

#[test]
fn rejected_composition_keeps_the_selection_and_saved_note() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-ime-limit");
    allow_note_saves(handle, &mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "qol-body");
    let input = handle
        .read_with(cx, |view, cx| view.notes.read(cx).inputs()[1].clone())
        .unwrap();
    let body = format!("보스\n{}", "가".repeat(notepad::MAX_NOTE_LINE_CHARS));
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(body.clone()),
    );
    cx.simulate_keystrokes("ctrl-a ctrl-v ctrl-home shift-end shift-right");

    let assert_unchanged = |cx: &VisualTestContext| {
        cx.run_until_parked();
        input.read_with(cx, |input, _| {
            assert_eq!(input.text(), body);
            assert_eq!(input.selection(), 0..7);
            assert!(!input.is_composing());
            assert!(input.overflow().unwrap().chars);
        });
        assert_eq!(saved_notes(handle, cx).tabs[0].body().text(), body);
    };
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㅎ", Some(1..1), window, cx);
    });
    assert_unchanged(cx);
    input.update_in(cx, |input, window, cx| {
        input.replace_text_in_range(None, "한", window, cx);
    });
    assert_unchanged(cx);

    // Windows IME는 결과 뒤나 조합 취소 때 빈 문자열을 보낼 수 있다.
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "", None, window, cx);
        input.replace_text_in_range(None, "", window, cx);
    });
    assert_unchanged(cx);
}

#[test]
fn pasted_note_lines_are_saved_and_lines_over_the_limit_are_reported() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-paste");
    allow_note_saves(handle, &mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();

    click(cx, "qol-body");
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("1막\r\n#\r\n2막".into()),
    );
    cx.simulate_keystrokes("ctrl-v");
    cx.run_frame();
    assert!(cx.debug_bounds("qol-body-overflow").is_none());
    let saved = saved_notes(handle, cx);
    assert_eq!(saved.tabs[0].body().text(), "1막\n#\n2막");
    assert_eq!(saved.tabs[0].pages().len(), 2);

    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(vec!["줄"; notepad::MAX_NOTE_LINES].join("\n")),
    );
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    cx.run_frame();
    let hint = cx.debug_bounds("settings-quick_note").unwrap();
    cx.simulate_keystrokes("ctrl-z");
    let long = vec!["줄"; notepad::MAX_NOTE_LINES + 2].join("\n");
    cx.platform()
        .write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(long));
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    cx.run_frame();
    assert!(cx.debug_bounds("qol-body-overflow").is_some());
    assert_eq!(cx.debug_bounds("settings-quick_note").unwrap(), hint);
    let saved = saved_notes(handle, cx);
    assert_eq!(
        saved.tabs[0].body().text(),
        ["줄"; notepad::MAX_NOTE_LINES].join("\n")
    );

    cx.simulate_keystrokes("ctrl-z");
    cx.run_frame();
    assert!(cx.debug_bounds("qol-body-overflow").is_none());
    let saved = saved_notes(handle, cx);
    assert_eq!(saved.tabs[0].body().text(), "1막\n#\n2막");
}

#[test]
fn failed_note_edit_explains_why_a_ready_datapack_cannot_restart() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-datapack");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(620.)));
    handle
        .update(cx, |view, _, cx| {
            view.settings.update(cx, |model, cx| {
                model.track_updates(Arc::new(UpdateControl::new().0));
                model.set_datapack_state(UpdateState::Ready {
                    patch: "3.29.3.5".into(),
                });
                cx.notify();
            });
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    click(cx, "qol-body");
    cx.simulate_input("미저장");
    navigation::open_section(cx, "advanced");
    assert!(cx.debug_bounds("settings-apply-band").is_none());
    let restart = "settings-datapack-update-restart";
    let restarting = |cx: &mut VisualTestContext| {
        handle
            .read_with(cx, |view, cx| view.settings.read(cx).is_applying())
            .unwrap()
    };
    click(cx, restart);
    assert!(!restarting(cx));
    let hint = "settings-datapack-update-unsaved:메모를 저장한 뒤 재시작하세요.";
    assert!(cx.debug_bounds(hint).is_some());

    navigation::open_section(cx, "memo");
    allow_note_saves(handle, cx);
    click(cx, "qol-retry-note");
    navigation::open_section(cx, "advanced");
    assert!(cx.debug_bounds(hint).is_none());
    assert!(!restarting(cx));
    click(cx, restart);
    assert!(restarting(cx));
}

#[test]
fn failed_note_edit_survives_reselection_and_requires_explicit_discard() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-close");
    let closed = Rc::new(Cell::new(false));
    let seen = closed.clone();
    let _subscription = app.update(|cx| {
        cx.subscribe(&handle.entity(cx).unwrap(), move |_, event, _| {
            if matches!(event, super::SettingsEvent::Close) {
                seen.set(true);
            }
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "qol-body");
    cx.simulate_input("저장 전");
    click(cx, "qol-tab-0");
    handle
        .read_with(cx, |view, cx| {
            assert_eq!(view.notes.read(cx).inputs()[1].read(cx).text(), "저장 전");
            assert!(view.notes.read(cx).error().is_some());
            assert!(view.qol.read(cx).notes.tabs[0].lines[0].text().is_empty());
        })
        .unwrap();

    click(cx, "settings-close");
    assert!(cx.debug_bounds("settings-close-warning").is_some());
    assert!(!closed.get());
    click(cx, "settings-close-keep");
    click(cx, "qol-retry-note");
    click(cx, "settings-close");
    assert!(!closed.get());
    click(cx, "settings-close-discard");
    assert!(closed.get());
}

#[test]
fn failed_note_edits_retry_latest_text_without_rolling_back_alarms() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-retry");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    click(cx, "qol-title");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("준비");
    click(cx, "qol-body");
    cx.simulate_input("장비");
    cx.simulate_input(" 확인");
    click(cx, "qol-add-tab");
    assert!(cx.debug_bounds("qol-tab-1").is_none());
    click(cx, "settings-notepad_enabled");
    navigation::open_section(cx, "alarm");
    click(cx, "settings-alarm_enabled");

    allow_note_saves(handle, cx);
    handle
        .update(cx, |view, _, cx| {
            view.qol.update(cx, |model, _| {
                let now = std::time::Instant::now();
                model
                    .update_alarms(now, |clock| {
                        clock.start(
                            now,
                            exile_core::notepad::AlarmKind::Countdown {
                                total_secs: 300,
                                repeat: false,
                            },
                            None,
                        )
                    })
                    .unwrap();
            });
        })
        .unwrap();
    click(cx, "qol-retry-note");
    assert!(cx.debug_bounds("qol-retry-note").is_none());
    let saved = saved_notes(handle, cx);
    assert_eq!(saved.tabs[0].title, "준비");
    assert_eq!(saved.tabs[0].body().text(), "장비 확인");
    assert_eq!(saved.alarms.len(), 1);
    click(cx, "settings-close");
    assert!(cx.debug_bounds("settings-close-warning").is_none());
}

#[test]
fn pin_waits_for_the_replacement_paste() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "pin-paste");
    let finish = delayed_paste(&mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    click(cx, "qol-quick-note-input");
    cx.simulate_input("기존");
    cx.simulate_keystrokes("ctrl-a ctrl-c enter ctrl-v");
    click(cx, "qol-show-quick-note");
    assert!(cx.debug_bounds("qol-quick-note-shown:기존").is_some());
    finish(cx, Some((2, "교체".into())));
    click(cx, "qol-show-quick-note");
    assert!(cx.debug_bounds("qol-quick-note-shown:교체").is_some());
}

fn delayed_paste(
    app: &mut TestAppContext,
) -> impl Fn(&mut VisualTestContext, Option<(u32, String)>) + use<> {
    // 앞선 복사를 멈춰 제출 뒤에 클립보드를 읽게 한다.
    let (release, gate) = async_channel::bounded(1);
    let (send, reads) = async_channel::bounded(1);
    app.update(|cx| {
        cx.set_global(super::TextInputClipboard::new(
            move || reads.try_recv().unwrap(),
            move |_| {
                let gate = gate.clone();
                async move {
                    gate.recv().await.unwrap();
                    Some(1)
                }
            },
        ));
    });
    move |cx: &mut VisualTestContext, result| {
        let read = match result {
            Some((sequence, text)) => Ok((sequence, Some(text))),
            None => Err(exile_platform::clipboard::ClipboardError::Open),
        };
        send.try_send(read).unwrap();
        release.try_send(()).unwrap();
        cx.run_until_parked();
    }
}

#[test]
fn pasting_a_picture_leaves_the_timer_form_usable() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "timer-picture");
    allow_note_saves(handle, &mut app);
    app.update(|cx| {
        cx.set_global(super::TextInputClipboard::new(
            || Ok((1, None)),
            |_| async { Some(1) },
        ));
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "alarm");
    click(cx, "qol-timer-name-input");
    cx.simulate_input("A");
    click(cx, "qol-timer-time-input");
    cx.simulate_input("10");
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("qol-error").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let timers = saved_notes(handle, cx).timers;
    let added = timers.iter().find(|timer| timer.name == "A").unwrap();
    assert_eq!(added.total_secs, 600);
}

#[test]
fn note_newline_follows_paste_and_keeps_the_selection_on_failure() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "newline-paste");
    allow_note_saves(handle, &mut app);
    let finish = delayed_paste(&mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "qol-body");
    cx.simulate_input("원문");
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v enter");
    finish(cx, None);
    assert_eq!(saved_notes(handle, cx).tabs[0].body().text(), "원문");
    cx.simulate_keystrokes("ctrl-c ctrl-v enter");
    finish(cx, Some((2, "교체".into())));
    assert_eq!(saved_notes(handle, cx).tabs[0].body().text(), "교체\n");
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v enter ctrl-c ctrl-v");
    finish(cx, Some((3, "첫째".into())));
    finish(cx, Some((4, "둘째".into())));
    assert_eq!(saved_notes(handle, cx).tabs[0].body().text(), "첫째\n둘째");
}

#[test]
fn timer_name_trims_before_applying_the_limit() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "timer-spaces");
    allow_note_saves(handle, &mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "alarm");
    click(cx, "qol-timer-time-input");
    cx.simulate_input("10");
    click(cx, "qol-timer-name-input");
    text_commit::commit_text(cx, &format!("{}AB", " ".repeat(199)));
    cx.simulate_keystrokes("enter");
    assert!(
        saved_notes(handle, cx)
            .timers
            .iter()
            .any(|t| t.name == "AB")
    );
}

#[test]
fn timer_enter_waits_for_a_successful_name_paste() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "timer-paste");
    allow_note_saves(handle, &mut app);
    let mut expected = vec![notepad::SavedTimer {
        name: "A".into(),
        total_secs: 300,
    }];
    let model = handle.read_with(&app, |view, _| view.qol.clone()).unwrap();
    model.update(&mut app, |model, _| {
        model.notes.timers.clone_from(&expected)
    });
    let finish = delayed_paste(&mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "alarm");
    click(cx, "qol-timer-time-input");
    cx.simulate_input("10");
    click(cx, "qol-timer-name-input");
    cx.simulate_input("A");
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v enter");
    assert_eq!(saved_notes(handle, cx).timers, expected);
    finish(cx, None);
    assert_eq!(saved_notes(handle, cx).timers, expected);
    // 실패한 붙여넣기를 기다리며 누른 Enter가 반복되어도 예전 이름으로 저장하지 않는다.
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            modifiers: Modifiers::default(),
            key: "enter".into(),
            key_char: None,
        },
        is_held: true,
        prefer_character_input: false,
    });
    cx.run_until_parked_with_frame();
    assert_eq!(saved_notes(handle, cx).timers, expected);

    assert!(cx.debug_bounds("qol-error").is_some());
    cx.simulate_keystrokes("enter");
    assert_eq!(saved_notes(handle, cx).timers, expected);
    click(cx, "qol-add-timer");
    assert_eq!(saved_notes(handle, cx).timers, expected);
    click(cx, "qol-timer-name-input");
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v");
    click(cx, "qol-add-timer");
    finish(cx, None);
    assert_eq!(saved_notes(handle, cx).timers, expected);

    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v enter home");
    finish(cx, Some((2, "C".into())));
    assert_eq!(saved_notes(handle, cx).timers, expected);

    // 같은 선택에 대한 두 읽기 중 첫 번째만 실패한다.
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v ctrl-c ctrl-v enter");
    finish(cx, None);
    assert_eq!(saved_notes(handle, cx).timers, expected);
    finish(cx, Some((3, "B".into())));
    expected.push(notepad::SavedTimer {
        name: "B".into(),
        total_secs: 600,
    });
    assert_eq!(saved_notes(handle, cx).timers, expected);
}

#[test]
fn timer_enter_waits_for_both_pastes_in_order() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "timer-two-pastes");
    allow_note_saves(handle, &mut app);
    let finish = delayed_paste(&mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "alarm");
    click(cx, "qol-timer-time-input");
    cx.simulate_input("10");
    click(cx, "qol-timer-name-input");
    cx.simulate_input("A");
    let before = saved_notes(handle, cx).timers;
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v ctrl-c ctrl-v enter");
    finish(cx, Some((2, "AX".into())));
    assert_eq!(saved_notes(handle, cx).timers, before);
    finish(cx, Some((3, "Y".into())));
    assert!(
        saved_notes(handle, cx)
            .timers
            .iter()
            .any(|t| t.name == "AXY")
    );
}

#[test]
fn game_switch_waits_for_unsubmitted_note_color() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-color-switch");
    allow_note_saves(handle, &mut app);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    click(cx, "qol-bg-color-other");
    cx.simulate_input("123456");
    let retained = |cx: &VisualTestContext| {
        handle
            .read_with(cx, SettingsWindow::has_retained_input)
            .unwrap()
    };
    assert!(retained(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!retained(cx));
}

#[test]
fn game_switch_warns_for_unsaved_settings() {
    let mut app = TestAppContext::single();
    let (_, settings, session) = setup(&mut app, "switch-unsaved", |_| unreachable!());
    let handle = open_window(&mut app, &settings, &session);
    handle
        .update(&mut app, |view, _, _| {
            view.edits.pending.set(
                SettingKey::DatapackDir,
                PendingValue::Text(RESTART_PACK.into()),
            );
        })
        .unwrap();
    assert!(!SettingsWindow::allow_restart(
        super::ExitKind::GameSwitch,
        &settings,
        Some(handle),
        &mut app
    ));
    assert!(
        handle
            .read_with(&app, |view, _| view.restart_blocked)
            .unwrap()
    );
}

#[test]
fn game_switch_waits_for_an_incomplete_stash_range() {
    use exile_core::stash_ninja::{
        Tab,
        config::{Config, Field},
    };
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "stash-range-switch");
    let (settings, top) = handle
        .update(&mut app, |view, _, cx| {
            view.set_stash_config(Ok(Some(Config::default())), Some((Tab::Currency1, 20)), cx);
            let top = view.stash_profile_input(0, Field::Top, cx).unwrap().clone();
            (view.settings.clone(), top)
        })
        .unwrap();
    for (text, expected) in [("0", true), ("5", false)] {
        top.update(&mut app, |input, cx| input.set_text(text, cx));
        assert_eq!(
            !SettingsWindow::allow_restart(
                super::ExitKind::GameSwitch,
                &settings,
                Some(handle),
                &mut app
            ),
            expected
        );
        handle
            .update(&mut app, |view, _, cx| {
                assert_eq!(view.has_retained_input(cx), expected);
                assert!(!view.restart_blocked);
            })
            .unwrap();
    }
}

#[test]
fn game_switch_waits_for_a_run_note_paste_but_not_saved_text() {
    use exile_core::map_tracker::{MapRunRecord, MapTrackerSnapshot};
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "run-note-paste");
    let finish = delayed_paste(&mut app);
    app.update(|cx| {
        cx.set_global(crate::ui::map_tracker::MapDisplay {
            enabled: true,
            notes_writable: true,
            snapshot: MapTrackerSnapshot {
                recent_runs: vec![MapRunRecord {
                    started_at: "2026-01-01T00:00:00Z".into(),
                    area_id: "MapSynthetic".into(),
                    name: "견본 지도".into(),
                    level: 80,
                    elapsed_secs: 75,
                    deaths: 0,
                    portals: 1,
                    mechanics: vec![],
                    note: "보스".into(),
                }],
                ..Default::default()
            }
            .into(),
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    handle
        .update(cx, |view, window, cx| view.show_map_notes(window, cx))
        .unwrap();
    cx.run_until_parked_with_frame();
    click(cx, "settings-map-run-edit-0");
    click(cx, "settings-map-run-input");
    let retained = |cx: &VisualTestContext| {
        handle
            .read_with(cx, SettingsWindow::has_retained_input)
            .unwrap()
    };
    assert!(!retained(cx));
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v");
    assert!(retained(cx), "최근 맵 메모 붙여넣기 대기 중");
    finish(cx, Some((2, "완료".into())));
    assert!(!retained(cx));
    handle
        .read_with(cx, |view, cx| {
            let [_, run] = view.map_notes.read(cx).inputs();
            assert_eq!(run.read(cx).text(), "완료");
        })
        .unwrap();
}

#[test]
fn opening_map_notes_scrolls_to_the_input_below_a_full_list() {
    use exile_core::map_tracker::{MAX_MAP_NOTES, MapNote, MapTrackerSnapshot};
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "map-note-reveal");
    app.update(|cx| {
        cx.set_global(crate::ui::map_tracker::MapDisplay {
            enabled: true,
            notes_writable: true,
            snapshot: MapTrackerSnapshot {
                notes: (1..MAX_MAP_NOTES)
                    .map(|index| MapNote::parse(&format!("메모{index}")).unwrap())
                    .collect(),
                ..Default::default()
            }
            .into(),
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(620.)));
    handle
        .update(cx, |view, window, cx| view.show_map_notes(window, cx))
        .unwrap();
    cx.run_until_parked_with_frame();
    cx.run_frame();
    let input = cx.debug_bounds("settings-map-note-input").unwrap();
    let page = handle
        .read_with(cx, |view, _| view.content_scroll.bounds())
        .unwrap();
    assert!(page.top() <= input.top() && input.bottom() <= page.bottom());
    cx.simulate_input("보스");
    handle
        .read_with(cx, |view, cx| {
            let [add, _] = view.map_notes.read(cx).inputs();
            assert_eq!(add.read(cx).text(), "보스");
        })
        .unwrap();
}

#[test]
fn unfinished_note_and_timer_fields_block_external_restart() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "draft-restart");
    let settings = handle
        .read_with(&app, |view, _| view.settings.clone())
        .unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    for field in [
        "qol-quick-note-input",
        "qol-timer-name-input",
        "qol-timer-time-input",
    ] {
        if field == "qol-timer-name-input" {
            navigation::open_section(cx, "alarm");
        }
        click(cx, field);
        assert!(SettingsWindow::allow_external_restart(
            &settings,
            Some(handle),
            cx
        ));
        cx.simulate_input("1");
        assert!(
            !SettingsWindow::allow_external_restart(&settings, Some(handle), cx),
            "{field}"
        );
        let toggle = if field == "qol-quick-note-input" {
            "settings-notepad_enabled"
        } else {
            "settings-alarm_enabled"
        };
        click(cx, toggle);
        assert!(
            handle
                .read_with(cx, SettingsWindow::has_retained_input)
                .unwrap(),
            "{field}"
        );
        click(cx, toggle);
        click(cx, field);
        cx.simulate_keystrokes("ctrl-a backspace");
        assert!(SettingsWindow::allow_external_restart(
            &settings,
            Some(handle),
            cx
        ));
    }
}

#[test]
fn undoing_a_deleted_timer_runs_its_alarm_again_unless_four_are_running() {
    use std::time::Instant;

    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "timer-undo");
    allow_note_saves(handle, &mut app);
    let model = handle.read_with(&app, |view, _| view.qol.clone()).unwrap();
    let now = Instant::now();
    let countdown = |total_secs| notepad::AlarmKind::Countdown {
        total_secs,
        repeat: false,
    };
    model.update(&mut app, |model, _| {
        assert!(model.notes.save_timer("오니", 3600));
        model
            .clock
            .restart(now, countdown(3600), "오니".into())
            .unwrap();
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "alarm");
    let timers = model.read_with(cx, |model, _| model.notes.timers.clone());
    let end = model.read_with(cx, |model, _| model.clock.active()[0].at);
    let delete = "qol-delete-timer-오니";

    click(cx, delete);
    model.read_with(cx, |model, _| assert!(model.clock.active().is_empty()));
    click(cx, "settings-undo");
    model.read_with(cx, |model, _| {
        assert_eq!(model.notes.timers, timers);
        assert!(model.clock.runs_timer("오니"));
        assert_eq!(model.clock.active()[0].at, end);
    });
    let saved = saved_notes(handle, cx);
    assert_eq!(saved.alarms.len(), 1, "다시 시작해도 알람이 남는다");
    assert_eq!(saved.alarms[0].timer.as_deref(), Some("오니"));

    click(cx, delete);
    model.update(cx, |model, _| {
        for _ in 0..notepad::MAX_ACTIVE_ALARMS {
            model.clock.start(now, countdown(600), None).unwrap();
        }
    });
    click(cx, "settings-undo");
    model.read_with(cx, |model, _| {
        assert_eq!(model.notes.timers, timers, "줄은 돌아온다");
        assert!(!model.clock.runs_timer("오니"));
        assert_eq!(model.clock.active().len(), notepad::MAX_ACTIVE_ALARMS);
    });
}

/// 바깥에서 바뀐 묶음에는 지운 명령을 끼워 넣지 않는다.
#[test]
fn a_deleted_command_is_not_offered_back_after_an_outside_change() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "macro-outside", SettingsSection::ChatMacros);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let commit = |cx: &mut VisualTestContext, change: &dyn Fn(&mut Settings)| {
        handle
            .update(cx, |view, _, cx| {
                let pack = view.session.read(cx).session.pack().clone();
                view.settings.update(cx, |store, cx| {
                    let from = store.wanted().clone();
                    let mut to = (*from).clone();
                    change(&mut to);
                    assert!(store.commit(&from, &to, Commit::Now, pack, cx));
                });
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    };
    click(cx, "settings-chat-group-0-cmd-1-delete");
    commit(cx, &|to| to.timing.copy_wait_ms = 170);
    assert!(cx.debug_bounds("settings-undo").is_some());
    commit(cx, &|to| {
        to.chat_macros.groups[0].commands.remove(0);
    });
    assert!(cx.debug_bounds("settings-undo").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn deleting_a_saved_timer_stops_only_its_alarm_after_a_successful_save() {
    use std::time::{Duration, Instant};

    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "timer-delete");
    let model = handle.read_with(&app, |view, _| view.qol.clone()).unwrap();
    let now = Instant::now();
    let countdown = |total_secs, repeat| notepad::AlarmKind::Countdown { total_secs, repeat };
    model.update(&mut app, |model, _| {
        assert!(model.notes.save_timer("5분 알람", 30));
        model.clock.start(now, countdown(300, false), None).unwrap();
        model
            .clock
            .restart(now, countdown(30, true), "5분 알람".into())
            .unwrap();
        model.notes.alarms = model.clock.saved(now, 1_000);
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();

    navigation::open_section(cx, "alarm");
    let delete = "qol-delete-timer-5분 알람";
    click(cx, delete);
    assert!(cx.debug_bounds("qol-error").is_some());
    assert_eq!(
        model.read_with(cx, |model, _| model.clock.active().len()),
        2
    );

    allow_note_saves(handle, cx);
    click(cx, delete);
    assert!(cx.debug_bounds(delete).is_none());

    let live = model.read_with(cx, |model, _| model.clock.clone());
    let saved = saved_notes(handle, cx);
    let mut restored = notepad::AlarmClock::default();
    restored.restore(&saved.alarms, now, 1_000);
    for mut clock in [live, restored] {
        assert_eq!(clock.active().len(), 1);
        assert_eq!(clock.active()[0].kind, countdown(300, false));
        assert!(clock.expired(now + Duration::from_secs(30)).is_empty());
    }
}

fn queue_note_saves(
    model: &Entity<QolModel>,
    file: PathBuf,
    app: &mut TestAppContext,
) -> async_channel::Receiver<SaveDone> {
    let (tx, saves) = async_channel::unbounded();
    let queue = Rc::new(std::cell::RefCell::new(Some(SaveQueue::start(tx))));
    model.write(app, QolModel::load(file, queue));
    saves
}

#[gpui::test]
fn a_failed_background_note_save_blocks_a_restart_until_the_retry_is_written(
    app: &mut TestAppContext,
) {
    let handle = read_only_note_window(app, "note-background");
    let (settings, model) = handle
        .read_with(app, |view, _| (view.settings.clone(), view.qol.clone()))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(notepad::FILE);
    let saves = queue_note_saves(&model, file.clone(), app);
    let finish = |cx: &mut VisualTestContext, done: SaveDone| {
        model.update(cx, |model, cx| {
            if model.finish_save(&done) {
                cx.notify();
            }
        });
        cx.run_until_parked_with_frame();
    };
    let can_restart = |cx: &mut VisualTestContext| {
        SettingsWindow::allow_external_restart(&settings, Some(handle), cx)
    };
    std::fs::create_dir(&file).unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    click(cx, "qol-body");
    cx.simulate_input("보");
    cx.run_frame();
    assert!(cx.debug_bounds("qol-retry-note").is_none());
    assert!(!can_restart(cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    finish(cx, saves.recv_blocking().unwrap());
    assert!(cx.debug_bounds("qol-retry-note").is_some());
    assert!(!can_restart(cx));

    // 앱에 남아 다시 저장될 메모라, 창을 닫을 때 버린다고 묻지 않는다.
    handle
        .update(cx, |view, _, cx| {
            view.request_close(cx);
            assert!(!view.close_armed);
        })
        .unwrap();

    std::fs::remove_dir(&file).unwrap();
    click(cx, "qol-retry-note");
    assert!(!can_restart(cx));
    finish(cx, saves.recv_blocking().unwrap());
    assert!(cx.debug_bounds("settings-restart-blocked").is_none());
    assert!(can_restart(cx));
    assert!(cx.debug_bounds("qol-retry-note").is_none());
    assert_eq!(
        notepad::NotepadStore::load(&file).value.tabs[0]
            .body()
            .text(),
        "보"
    );

    // 앞선 저장의 성공으로 다음 편집까지 저장됐다고 볼 수 없다.
    click(cx, "qol-body");
    cx.simulate_input("스");
    let earlier = saves.recv_blocking().unwrap();
    assert!(earlier.result.is_ok());
    cx.simulate_input("전");
    finish(cx, earlier);
    assert!(!can_restart(cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("qol-retry-note").is_none());
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    finish(cx, saves.recv_blocking().unwrap());
    assert!(cx.debug_bounds("settings-restart-blocked").is_none());
    assert!(can_restart(cx));
}

#[gpui::test]
fn restart_to_apply_rechecks_notes_edited_during_the_settings_write(app: &mut TestAppContext) {
    edit_note_during_restart(app, false);
}

#[gpui::test]
fn rejected_note_edit_during_apply_keeps_the_editor_open(app: &mut TestAppContext) {
    edit_note_during_restart(app, true);
}

fn edit_note_during_restart(app: &mut TestAppContext, read_only: bool) {
    let dir = tempfile::tempdir().unwrap();
    let case = if read_only {
        "rejected-note-during-apply"
    } else {
        "note-during-apply"
    };
    let handle = read_only_note_window(app, case);
    let (settings, model) = handle
        .read_with(app, |view, _| (view.settings.clone(), view.qol.clone()))
        .unwrap();
    let saves = (!read_only).then(|| queue_note_saves(&model, dir.path().join(notepad::FILE), app));
    let lock = settings.update(app, |store, _| {
        store.path = dir.path().join("settings.toml");
        store.file_write.clone()
    });
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    navigation::open_section(cx, "advanced");
    click(cx, "settings-datapack_dir");
    cx.simulate_input(RESTART_PACK);
    navigation::open_section(cx, "memo");
    let gate = lock.try_lock().unwrap();
    click(cx, "settings-apply");
    assert!(settings.read_with(cx, |store, _| store.is_applying()));
    click(cx, "qol-body");
    cx.simulate_input("글");
    if read_only {
        handle
            .read_with(cx, |view, cx| {
                assert_eq!(view.notes.read(cx).draft(1), Some("글"))
            })
            .unwrap();
    } else {
        assert_eq!(saved_notes(handle, cx).tabs[0].body().text(), "글");
    }
    drop(gate);
    cx.run_until_parked_with_frame();
    settings.read_with(cx, |store, _| {
        assert_eq!(store.base.paths.datapack_dir, RESTART_PACK);
        assert!(!store.is_applying());
    });
    let Some(saves) = saves else {
        assert!(cx.debug_bounds("settings-apply").is_none());
        assert!(cx.debug_bounds("qol-retry-note").is_some());
        handle
            .read_with(cx, |view, cx| {
                assert_eq!(view.notes.read(cx).draft(1), Some("글"))
            })
            .unwrap();
        return;
    };
    assert!(cx.debug_bounds("settings-apply-disabled").is_some());
    let done = saves.recv_blocking().unwrap();
    model.update(cx, |model, cx| {
        assert!(model.finish_save(&done));
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-apply").is_some());
    click(cx, "settings-apply");
    assert!(settings.read_with(cx, |store, _| store.is_applying()));
}

#[test]
fn tab_to_a_long_note_shows_the_line_with_the_caret() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-tab-caret");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    cx.run_until_parked_with_frame();
    activate(cx);
    click(cx, "qol-body");
    for _ in 0..30 {
        cx.simulate_input("가");
        cx.simulate_keystrokes("enter");
    }
    cx.run_until_parked_with_frame();
    let body = handle
        .read_with(cx, |view, cx| view.notes.read(cx).inputs()[1].clone())
        .unwrap();
    let end = body.read_with(cx, |body, _| body.selection().end);
    let field = cx.debug_bounds("qol-body").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: field.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(5000.))),
        ..Default::default()
    });
    click(cx, "qol-title");
    for _ in 0..40 {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked_with_frame();
        if body.update_in(cx, |body, window, cx| {
            gpui::Focusable::focus_handle(body, cx).is_focused(window)
        }) {
            break;
        }
    }
    let field = cx.debug_bounds("qol-body").unwrap();
    cx.simulate_click(
        point(field.left() + px(20.), field.bottom() - px(14.)),
        Modifiers::default(),
    );
    let shown = body.read_with(cx, |body, _| body.selection().end);
    assert!(end - shown <= 8, "{shown} {end}");

    cx.update(|_, cx| cx.global_mut::<Theme>().font_size = 48);
    cx.simulate_resize(size(px(1152.), px(768.)));
    cx.simulate_keystrokes("ctrl-home");
    cx.run_until_parked_with_frame();
    cx.simulate_keystrokes("tab shift-tab");
    cx.run_until_parked_with_frame();
    let page = handle
        .read_with(cx, |view, _| view.content_scroll.bounds())
        .unwrap();
    body.update_in(cx, |body, window, cx| {
        assert!(gpui::Focusable::focus_handle(body, cx).is_focused(window));
        let crate::ui::widgets::FocusedStop::At(caret) = body.tab_stop() else {
            panic!("메모 본문이 꺼져 있습니다");
        };
        assert!(
            caret.top() >= page.top() && caret.bottom() <= page.bottom(),
            "{caret:?} {page:?}"
        );
    });
}

#[test]
fn failed_note_edit_can_be_undone_or_saved_on_tab_change() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-tab");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "qol-body");
    cx.simulate_input("취소");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.run_frame();
    assert!(cx.debug_bounds("qol-retry-note").is_none());
    cx.simulate_input("다음 지도");
    allow_note_saves(handle, cx);
    click(cx, "qol-add-tab");
    click(cx, "qol-tab-0");
    assert!(cx.debug_bounds("qol-body-value:다음 지도").is_some());
    assert!(cx.debug_bounds("qol-retry-note").is_none());
}

#[test]
fn deleting_a_chat_group_command_removes_only_that_command() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "macro-delete", SettingsSection::ChatMacros);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let list = |cx: &mut VisualTestContext| {
        handle
            .read_with(cx, |view, _| {
                view.edits.pending.pending().chat_macros.groups[0]
                    .commands
                    .clone()
            })
            .unwrap()
    };
    let before = list(cx);
    assert!(before.len() >= 2);

    click(cx, "settings-chat-group-0-cmd-1-delete");
    let mut expected = before.clone();
    expected.remove(1);
    assert_eq!(list(cx), expected);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn deleted_macro_undo_survives_a_failed_save() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "macro-undo-save", SettingsSection::ChatMacros);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let row = "settings-chat-group-0-cmd-1:/kingsmarch";
    let delete = "settings-chat-group-0-cmd-1-delete";
    std::fs::write(&path, "[invalid").unwrap();
    click(cx, delete);
    assert!(cx.debug_bounds("settings-apply-error").is_some());
    click(cx, "settings-undo");
    assert!(cx.debug_bounds(row).is_some());

    std::fs::write(&path, SOURCE).unwrap();
    click(cx, delete);
    assert!(cx.debug_bounds(row).is_none());
    assert!(cx.debug_bounds("settings-apply-band").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn apply_band_jumps_to_the_page_with_a_blocking_field_error() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_guide_with_key_conflict(&mut app, "error-jump");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-guide-tab-general");
    assert!(cx.debug_bounds("settings-error-jump-guide").is_none());

    navigation::open_section(cx, "general");
    click(cx, "settings-error-jump-guide");
    handle
        .read_with(cx, |view, _| {
            assert_eq!(view.section.get(), SettingsSection::Guide)
        })
        .unwrap();
    assert!(cx.debug_bounds("settings-guide_next").is_some());
    assert!(cx.debug_bounds("settings-error-jump-guide").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn apply_band_jumps_from_guide_character_to_general() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_guide_with_key_conflict(&mut app, "guide-tab-error");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-guide-tab-character");
    click(cx, "settings-error-jump-guide");
    assert!(cx.debug_bounds("settings-guide_next").is_some());
    assert!(cx.debug_bounds("settings-error-jump-guide").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_guide_page_opens_on_the_slot_tab() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "guide-first-tab", SettingsSection::Guide);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let slots = |cx: &mut VisualTestContext| cx.debug_bounds("character-active-guide").is_some();
    assert!(slots(cx));
    click(cx, "settings-guide-tab-general");
    assert!(!slots(cx));
    navigation::open_section(cx, "general");
    navigation::open_section(cx, "guide");
    assert!(slots(cx));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_read_only_preset_file_dims_the_tabs_and_the_grid_once() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "preset-read-only");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    let fill = |cx: &mut VisualTestContext, id: &'static str| {
        let bounds = cx.debug_bounds(id).unwrap();
        cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .find(|quad| quad.bounds == bounds.scale(window.scale_factor()))
                .unwrap()
                .background
                .as_solid()
                .unwrap()
                .a
        })
    };
    let chip = "map-mod-chip-reflect_phys";
    let on = fill(cx, chip);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        exile_core::state::map_mod_presets_path(dir.path()),
        r#"{"format_version":4000000000}"#,
    )
    .unwrap();
    fixture.presets.update(cx, |model, cx| {
        *model = crate::presets::PresetModel::load(dir.path()).0;
        assert!(!model.map_mod_writable());
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert_eq!(fill(cx, chip), on * 0.55);
    right_click(cx, "settings-preset-map-chip-default");
    assert!(cx.debug_bounds("settings-menu").is_none());
    right_click(cx, chip);
    assert!(cx.debug_bounds("settings-menu").is_none(), "{chip}");
    // 모드를 찾는 일은 파일을 바꾸지 않는다.
    click(cx, "settings-map_info-search");
    cx.simulate_input("반사");
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-mod-chip-reflect_phys").is_some());
    click(cx, "settings-map_info-enabled");
    assert_eq!(fill(cx, chip), on * 0.55);
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn visible_error_does_not_hide_jump_to_another_section() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "multiple-errors", |_| Ok(()));
    settings.update(&mut app, |settings, _| {
        let base = Arc::make_mut(&mut settings.draft.to);
        base.timing.copy_wait_ms = 2001;
        base.progress.lookahead_steps = u32::MAX;
    });
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-copy_wait_ms-value:2001")
            .is_some()
    );
    click(cx, "settings-error-jump-guide");
    assert!(
        cx.debug_bounds("settings-lookahead_steps-value:4294967295")
            .is_some()
    );
    assert!(cx.debug_bounds("settings-error-jump-advanced").is_some());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn apply_band_shows_error_for_a_field_unavailable_in_this_game() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "unavailable-field", |_| Ok(()));
    settings.update(&mut app, |settings, _| {
        Arc::make_mut(&mut settings.draft.to).vendor_alert_max_level = 0
    });
    let handle = open_window(&mut app, &settings, &session);
    let closed = Rc::new(Cell::new(false));
    let seen = Rc::clone(&closed);
    let _subscription = app.update(|cx| {
        cx.subscribe(&handle.entity(cx).unwrap(), move |_, event, _| {
            if matches!(event, super::SettingsEvent::Close) {
                seen.set(true);
            }
        })
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-apply-file-error-vendor_alert_max_level")
            .is_some()
    );
    assert!(cx.debug_bounds("settings-error-jump-guide").is_none());
    click(cx, "settings-close");
    assert!(closed.get());
    assert!(cx.debug_bounds("settings-close-warning").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn preset_card_refreshes_on_failure_and_success_without_user_input() {
    use crate::presets::PresetModel;
    use std::time::{Duration, Instant};
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "preset-refresh", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let presets = app.new(|_| PresetModel::load(dir.path()).0);
    let handle = app.add_window(|window, cx| {
        SettingsWindow::new(
            settings,
            session,
            Vec::new(),
            SettingsSection::MapInfo,
            window,
            cx,
        )
        .with_presets(presets.clone(), cx)
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(850.), px(800.)));
    cx.run_until_parked_with_frame();
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    let now = Instant::now();
    presets.update(cx, |p, _| {
        p.map_mods.add("map").unwrap();
        p.enqueue_dirty(&queue, now);
    });
    let mut done = rx.recv_blocking().unwrap();
    done.result = Err("failed".into());
    presets.update(cx, |p, cx| p.finish_and_notify(&done, now, cx));
    cx.run_until_parked_with_frame();
    let selector = "settings-preset-map-error:failed";
    assert!(cx.debug_bounds(selector).is_some());
    let row = cx.debug_bounds("settings-map_info-search").unwrap();
    let due = now + Duration::from_secs(3);
    presets.update(cx, |p, _| p.enqueue_dirty(&queue, due));
    queue.shutdown();
    let done = rx.try_recv().unwrap();
    assert!(done.result.is_ok());
    presets.update(cx, |p, cx| p.finish_and_notify(&done, due, cx));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(selector).is_none());
    assert_eq!(cx.debug_bounds("settings-map_info-search").unwrap(), row);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn tray_quit_keeps_the_typed_preset_name() {
    use crate::{presets::PresetModel, save_queue::SaveQueue};
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "preset-quit", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let presets = app.new(|_| PresetModel::load(dir.path()).0);
    let handle = app.add_window(|window, cx| {
        SettingsWindow::new(
            settings.clone(),
            session,
            vec![],
            SettingsSection::MapInfo,
            window,
            cx,
        )
        .with_presets(presets.clone(), cx)
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(850.), px(800.)));
    cx.run_until_parked_with_frame();
    preset_menu_click(cx, "default", "rename");
    cx.simulate_input("보스용");
    let _drain = settings.update(cx, |store, cx| store.begin_quit(cx));
    let (tx, _rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    presets.update(cx, |model, _| model.enqueue_shutdown(&queue));
    queue.shutdown();
    let (saved, _) = PresetModel::load(dir.path());
    assert_eq!(saved.map_mod_chips()[0].name, "보스용");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn restart_to_apply_first_keeps_the_typed_preset_name() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "preset-apply", SettingsSection::MapInfo);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(850.), px(800.)));
    cx.run_until_parked_with_frame();
    handle
        .update(cx, |view, _, cx| {
            let input = view.edit_input(SettingKey::DatapackDir).unwrap().clone();
            input.update(cx, |input, cx| input.set_text(RESTART_PACK, cx));
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    preset_menu_click(cx, "default", "rename");
    cx.simulate_input("보존");
    click(cx, "settings-apply");
    assert_ne!(std::fs::read_to_string(&path).unwrap(), SOURCE);
    handle
        .read_with(cx, |view, cx| {
            assert_eq!(view.map_preset_names(cx), ["보존"]);
        })
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_open_preset_name_draft_blocks_an_external_restart_until_cancelled() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "preset-draft-restart", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    navigation::open_section(cx, "map-info");
    assert!(SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        &mut app
    ));
    preset_menu_click(cx, "default", "rename");
    assert!(!SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        &mut app
    ));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-restart-blocked").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(SettingsWindow::allow_external_restart(
        &settings,
        Some(handle),
        &mut app
    ));
    std::fs::remove_file(path).unwrap();
}

fn hold(cx: &mut VisualTestContext, id: &'static str, ms: u64) {
    let center = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not rendered"))
        .center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_millis(ms));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked_with_frame();
}

struct MenuFixture {
    path: PathBuf,
    handle: OverlayHandle<SettingsWindow>,
    presets: Entity<crate::presets::PresetModel>,
}

/// 지도 모드 구역에 기본 프리셋과 위험도를 바꾼 `p1`, 바꾸지 않은 `p2`가 있고 기본이 활성인 창.
fn menu_fixture(app: &mut TestAppContext, case: &str) -> MenuFixture {
    let (path, handle) = open_section(app, case, SettingsSection::MapInfo);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(850.), px(800.)));
    activate(cx);
    let presets = handle
        .read_with(cx, |view, _| view.presets.clone())
        .unwrap();
    presets.update(cx, |model, cx| {
        model.map_mods.add("one").unwrap();
        model
            .set_active_map_mod_danger("reflect_phys", Some(exile_core::map_info::ModDanger::Safe))
            .unwrap();
        model.map_mods.add("two").unwrap();
        model.map_mods.select("default").unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    MenuFixture {
        path,
        handle,
        presets,
    }
}

impl MenuFixture {
    fn book(&self, cx: &VisualTestContext) -> (String, Vec<(String, String)>, bool) {
        self.presets.read_with(cx, |model, _| {
            let book = model.map_mod_book();
            (
                book.active_id().to_owned(),
                book.presets()
                    .iter()
                    .map(|p| (p.id.clone(), p.name.clone()))
                    .collect(),
                model.map_mods.can_reset("p1"),
            )
        })
    }
}

#[test]
fn menu_acts_on_inactive_presets_and_only_duplicating_the_active_one_switches() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "menu-inactive");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);

    preset_menu_click(cx, "p1", "rename");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("renamed");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (active, presets, _) = fixture.book(cx);
    assert_eq!(active, "default");
    assert!(presets.contains(&("p1".into(), "renamed".into())));

    preset_menu_click(cx, "p1", "duplicate");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (active, presets, _) = fixture.book(cx);
    assert_eq!((active.as_str(), presets.len()), ("default", 4));

    right_click(cx, map_chip("p1"));
    hold(cx, "settings-menu-reset-hold", 499);
    assert!(cx.debug_bounds("settings-menu").is_some());
    assert!(fixture.book(cx).2, "499ms hold must not reset");
    hold(cx, "settings-menu-reset-hold", 500);
    assert!(cx.debug_bounds("settings-menu").is_none());
    let (active, _, can_reset) = fixture.book(cx);
    assert_eq!((active.as_str(), can_reset), ("default", false));

    right_click(cx, map_chip("p2"));
    hold(cx, "settings-menu-delete-hold", 500);
    let (active, presets, _) = fixture.book(cx);
    assert_eq!(active, "default");
    assert!(!presets.iter().any(|(id, _)| id == "p2"));

    click(cx, map_chip("p1"));
    assert_eq!(fixture.book(cx).0, "p1");
    preset_menu_click(cx, "p1", "duplicate");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (active, _, _) = fixture.book(cx);
    assert!(!["default", "p1"].contains(&active.as_str()), "{active}");
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn escape_closes_only_the_menu_and_other_keys_close_it_too() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "menu-escape");
    let closed = Rc::new(Cell::new(0));
    let counter = closed.clone();
    let _subscription = fixture
        .handle
        .update(&mut app, |_, _, cx| {
            cx.subscribe_self(move |_, event: &super::SettingsEvent, _| {
                if matches!(event, super::SettingsEvent::Close) {
                    counter.set(counter.get() + 1);
                }
            })
        })
        .unwrap();
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    right_click(cx, map_chip("p1"));
    assert!(cx.debug_bounds("settings-menu").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());
    assert_eq!(closed.get(), 0);
    right_click(cx, map_chip("p1"));
    cx.simulate_keystrokes("x");
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn outside_clicks_close_the_menu_without_reaching_the_chip_underneath() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "menu-outside");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    let chip = "map-mod-chip-reflect_phys";
    let overridden = |fixture: &MenuFixture, cx: &VisualTestContext| {
        fixture
            .presets
            .read_with(cx, |model, _| !model.active_map_mod_overrides().is_empty())
    };
    fixture.presets.update(cx, |model, cx| {
        model
            .set_active_map_mod_danger("reflect_phys", Some(exile_core::map_info::ModDanger::Safe))
            .unwrap();
        cx.notify();
    });
    cx.run_until_parked();

    right_click(cx, map_chip("p1"));
    click(cx, chip);
    assert!(cx.debug_bounds("settings-menu").is_none());
    assert!(
        overridden(&fixture, cx),
        "left click must not cycle the chip"
    );
    assert!(
        cx.debug_bounds("map-mod-chip-reflect_phys-badge:무해")
            .is_some()
    );

    right_click(cx, map_chip("p1"));
    right_click(cx, chip);
    assert!(cx.debug_bounds("settings-menu").is_none());
    assert!(
        overridden(&fixture, cx),
        "right click must not reset the chip"
    );

    cx.simulate_resize(size(px(850.), px(420.)));
    cx.run_until_parked_with_frame();
    right_click(cx, map_chip("p1"));
    let before = cx.debug_bounds(chip).unwrap();
    cx.simulate_event(ScrollEvent {
        position: before.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    assert_eq!(
        cx.debug_bounds(chip).unwrap(),
        before,
        "scroll must not pass through"
    );
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn the_danger_menu_resets_a_map_mod_only_after_a_choice() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "menu-chip-right");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    fixture.presets.update(cx, |model, cx| {
        model
            .set_active_map_mod_danger("reflect_phys", Some(exile_core::map_info::ModDanger::Safe))
            .unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("map-mod-chip-reflect_phys-badge:무해")
            .is_some()
    );
    right_click(cx, "map-mod-chip-reflect_phys");
    assert!(
        cx.debug_bounds("map-mod-chip-reflect_phys-badge:무해")
            .is_some()
    );
    click(cx, "settings-menu-danger-default");
    assert!(cx.debug_bounds("settings-menu").is_none());
    assert!(
        cx.debug_bounds("map-mod-chip-reflect_phys-badge:무해")
            .is_none()
    );
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn the_menu_stays_inside_the_window_near_the_bottom_right_corner() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "menu-corner");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    cx.simulate_scale_factor_change(1.);
    let viewport = cx.update(|window, _| window.viewport_size());
    fixture
        .handle
        .update(cx, |view, window, cx| {
            cx.global_mut::<Theme>().font_size = 16;
            let target = super::context_menu::MenuTarget::Preset {
                kind: super::PresetKind::MapMods,
                id: "p1".into(),
            };
            view.open_menu(
                target,
                point(viewport.width - px(2.), viewport.height - px(2.)),
                window,
                cx,
            );
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    let menu = cx.debug_bounds("settings-menu").unwrap();
    assert!(menu.left() >= px(0.) && menu.top() >= px(0.), "{menu:?}");
    assert!(
        menu.right() <= viewport.width && menu.bottom() <= viewport.height,
        "{menu:?} in {viewport:?}"
    );
    let margin = cx.update(|window, cx| {
        cx.global::<Theme>()
            .px(crate::ui::theme::MENU_EDGE_MARGIN, window.scale_factor())
    });
    assert!(menu.size.height < viewport.height - margin * 2., "{menu:?}");
    let scroll = cx.debug_bounds("settings-menu-scroll").unwrap();
    let last_row = cx.debug_bounds("settings-menu-delete-hold").unwrap();
    assert!(last_row.bottom() <= scroll.bottom());
    assert!(scroll.bottom() - last_row.bottom() <= px(1.), "{scroll:?}");
    let max_offset = fixture
        .handle
        .read_with(cx, |view, _| view.menu_scroll.max_offset())
        .unwrap();
    assert!(max_offset.y <= px(0.), "{max_offset:?}");
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn deactivating_the_window_cancels_a_menu_hold() {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, "menu-deactivate");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    right_click(cx, map_chip("p1"));
    let center = cx
        .debug_bounds("settings-menu-reset-hold")
        .unwrap()
        .center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu-reset-fill").is_some());
    cx.deactivate_window();
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());
    activate(cx);
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(
        fixture.book(cx).2,
        "the canceled hold must not reset the preset"
    );
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn menu_hold_is_canceled_by_a_mismatched_release() {
    assert_reset_hold_canceled("menu-hold-release", |cx, center| {
        cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    });
}

#[test]
fn menu_hold_stays_canceled_after_the_pointer_returns() {
    assert_reset_hold_canceled("menu-hold-pointer", |cx, center| {
        let outside = point(gpui::px(0.), gpui::px(0.));
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
        cx.run_frame();
        assert!(cx.debug_bounds("settings-menu-reset-fill").is_none());
        cx.simulate_mouse_move(center, MouseButton::Left, Modifiers::default());
    });
}

fn assert_reset_hold_canceled(
    case: &str,
    cancel: impl FnOnce(&mut VisualTestContext, gpui::Point<gpui::Pixels>),
) {
    let mut app = TestAppContext::single();
    let fixture = menu_fixture(&mut app, case);
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    right_click(cx, map_chip("p1"));
    let center = cx
        .debug_bounds("settings-menu-reset-hold")
        .unwrap()
        .center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu-reset-fill").is_some());
    cancel(cx, center);
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu-reset-fill").is_none());
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    assert!(fixture.book(cx).2);
    std::fs::remove_file(&fixture.path).unwrap();
}

struct SlotFixture {
    path: PathBuf,
    handle: OverlayHandle<SettingsWindow>,
    session: Entity<SessionModel>,
    events: Rc<std::cell::RefCell<Vec<crate::ui::character_settings::CharacterEvent>>>,
    _wire: gpui::Subscription,
}

fn start_character(session: &mut crate::session::Session, character: &str) {
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    session.apply_log(
        &LogEvent::LevelUp {
            character: character.into(),
            level: 2,
        },
        0,
    );
}

fn slot_fixture(app: &mut TestAppContext, case: &str) -> SlotFixture {
    use crate::{session::Session, slots::SlotBank, ui::character_settings::CharacterEvent};
    use exile_core::state::{Loaded, PobRaw, SlotState};

    let (path, settings, _) = setup(app, case, |_| Ok(()));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(
        exile_core::datapack::DataPack::load(
            &root.join("datapack-mini"),
            exile_core::game::Game::Poe1,
        )
        .unwrap(),
    );
    let guide = exile_core::guide::read_guide_files(&exile_core::guide::guide_files_in(
        &root.join("guide/valid"),
    ))
    .unwrap();
    let raw = std::fs::read_to_string(root.join("pob/fixed_build.xml")).unwrap();
    let loaded = |value, writable| Loaded {
        value,
        writable,
        notices: Vec::new(),
    };
    let with_pob = SlotState {
        pob: Some(PobRaw {
            raw,
            imported_at: "synthetic".into(),
        }),
        ..Default::default()
    };
    let bank = SlotBank::new(
        [
            (1, loaded(SlotState::default(), true)),
            (2, loaded(with_pob, false)),
            (3, loaded(SlotState::default(), true)),
        ]
        .into(),
        3,
        &pack,
        &guide,
    )
    .unwrap();
    let session = app.new(|_| SessionModel {
        session: Session::new(pack, guide, bank, &Settings::default()).unwrap(),
        debug: Default::default(),
        force_redraw: false,
    });
    let handle = OverlayWindow::open_test_window(app, WindowTheme::Global, |window, cx| {
        SettingsWindow::new(
            settings,
            session.clone(),
            Vec::new(),
            SettingsSection::Guide,
            window,
            cx,
        )
    })
    .unwrap()
    .handle();
    let character = handle
        .read_with(app, |view, _| view.character.clone())
        .unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(850.), px(900.)));
    activate(cx);
    session.update(cx, |model, cx| {
        let session = &mut model.session;
        start_character(session, "FixtureThird");
        session.select_slot(1).unwrap();
        start_character(session, "FixtureOld");
        session.set_campaign_timer_enabled(true);
        assert!(
            session
                .toggle_campaign_timer(|| "synthetic".into())
                .unwrap()
        );
        cx.notify();
    });
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    let weak = session.downgrade();
    let wire = cx.update(|_, cx| {
        cx.subscribe(&character, move |_, event: &CharacterEvent, cx| {
            sink.borrow_mut().push(event.clone());
            weak.update(cx, |model, cx| {
                let session = &mut model.session;
                match event {
                    CharacterEvent::Duplicate(slot) => drop(session.duplicate_slot(*slot).unwrap()),
                    CharacterEvent::Rename { slot, name } => {
                        session.rename_slot(*slot, name).unwrap()
                    }
                    CharacterEvent::MoveSlot { slot, to } => session.move_slot(*slot, *to),
                    CharacterEvent::Delete(slot) => session.delete_slot(*slot).unwrap(),
                    CharacterEvent::ResetProgress(slot) => session.reset_progress(*slot).unwrap(),
                    CharacterEvent::Select(slot) => session.select_slot(*slot).unwrap(),
                    CharacterEvent::CopyPob { .. } => {}
                    CharacterEvent::PermanentBonus(..)
                    | CharacterEvent::Add
                    | CharacterEvent::Import(_)
                    | CharacterEvent::ConfirmConditions(_)
                    | CharacterEvent::SkillSet(..)
                    | CharacterEvent::SkillSetsAll(_)
                    | CharacterEvent::Tree(..)
                    | CharacterEvent::TreesAll(_)
                    | CharacterEvent::Choice(..)
                    | CharacterEvent::Acquired(..) => panic!("{event:?}"),
                }
                cx.notify();
            })
            .unwrap();
        })
    });
    click(cx, "settings-guide-tab-character");
    SlotFixture {
        path,
        handle,
        session,
        events,
        _wire: wire,
    }
}

fn slot_row(number: u8) -> &'static str {
    match number {
        1 => "character-slot-1",
        2 => "character-slot-2",
        3 => "character-slot-3",
        4 => "character-slot-4",
        _ => panic!("unknown character slot {number}"),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SlotGuardState {
    active_slot: u8,
    timer_running: bool,
    guide_paused: bool,
}

impl SlotFixture {
    fn untouched(&self, cx: &VisualTestContext) -> SlotGuardState {
        self.session.read_with(cx, |model, _| {
            let session = &model.session;
            SlotGuardState {
                active_slot: session.active_slot(),
                timer_running: session.campaign_timer_running(),
                guide_paused: session.guide_paused(),
            }
        })
    }
}

#[gpui::test]
fn large_slot_menu_scrolls_to_the_delete_hold(app: &mut TestAppContext) {
    let fixture = slot_fixture(app, "slot-menu-large");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, app);
    let delete = scroll_large_slot_menu_to_delete(&fixture, cx);
    hold(cx, delete, 500);
    assert!(cx.debug_bounds("settings-menu").is_none());
    fixture.session.read_with(cx, |model, _| {
        assert!(model.session.slot_state(3).is_none());
    });
    std::fs::remove_file(&fixture.path).unwrap();
}

#[gpui::test]
fn scrolling_away_and_back_cancels_the_slot_delete_hold(app: &mut TestAppContext) {
    let fixture = slot_fixture(app, "slot-menu-hold-scroll");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, app);
    let delete = scroll_large_slot_menu_to_delete(&fixture, cx);
    let row = cx.debug_bounds(delete).unwrap();
    let center = row.center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());

    let held = |cx: &VisualTestContext| {
        fixture
            .handle
            .read_with(cx, |view, _| view.menu_hold.target().is_some())
            .unwrap()
    };
    assert!(held(cx));
    cx.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Pixels(point(px(0.), px(-540.))),
        ..Default::default()
    });
    cx.run_frame();
    assert!(held(cx), "scrolling at the bottom must preserve the hold");
    assert_eq!(cx.debug_bounds(delete).unwrap(), row);

    for delta in [540., -540.] {
        let scroll = ScrollEvent {
            position: center,
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        };
        cx.update_window(*fixture.handle, |view, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(scroll), cx);
            assert!(
                view.downcast::<crate::overlay::OverlayRoot<SettingsWindow>>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .read(cx)
                    .menu_hold
                    .target()
                    .is_none(),
                "the hold must already be canceled when wheel dispatch finishes"
            );
        })
        .unwrap();
        cx.run_until_parked_with_frame();
        assert_eq!(
            cx.debug_bounds(delete).unwrap().contains(&center),
            delta < 0.
        );
    }
    assert_eq!(cx.debug_bounds(delete).unwrap(), row);
    cx.advance_clock(std::time::Duration::from_millis(501));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked_with_frame();
    fixture.session.read_with(cx, |model, _| {
        assert!(
            model.session.slot_state(3).is_some(),
            "scrolling must cancel deletion"
        );
    });
    assert!(cx.debug_bounds("settings-menu").is_some());
    std::fs::remove_file(&fixture.path).unwrap();
}

fn scroll_large_slot_menu_to_delete(
    fixture: &SlotFixture,
    cx: &mut VisualTestContext,
) -> &'static str {
    let viewport = size(px(800.), px(540.));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(viewport);
    let margin = fixture
        .handle
        .update(cx, |view, window, cx| {
            cx.global_mut::<Theme>().font_size = 48;
            assert_eq!(window.viewport_size(), viewport);
            assert_eq!(window.scale_factor(), 1.);
            let generation = view.session.read(cx).session.view_generation();
            view.open_menu(
                super::context_menu::MenuTarget::Slot {
                    number: 3,
                    generation,
                },
                point(viewport.width - px(2.), viewport.height - px(2.)),
                window,
                cx,
            );
            cx.global::<Theme>()
                .px(crate::ui::theme::MENU_EDGE_MARGIN, window.scale_factor())
        })
        .unwrap();
    cx.run_until_parked_with_frame();

    let panel = cx.debug_bounds("settings-menu").unwrap();
    assert!(panel.left() >= px(0.) && panel.top() >= px(0.), "{panel:?}");
    assert!(
        panel.right() <= viewport.width && panel.bottom() <= viewport.height,
        "{panel:?} in {viewport:?}"
    );
    assert!(
        panel.size.width <= viewport.width - margin * 2.,
        "{panel:?}"
    );
    assert!(
        panel.size.height <= viewport.height - margin * 2.,
        "{panel:?}"
    );

    let delete = "settings-menu-delete-hold";
    assert!(cx.debug_bounds(delete).unwrap().bottom() > panel.bottom());
    let name = cx
        .debug_bounds("settings-menu-title:3. FixtureThird")
        .unwrap();
    let scroll = cx.debug_bounds("settings-menu-scroll").unwrap();
    cx.simulate_event(ScrollEvent {
        position: scroll.center(),
        delta: ScrollDelta::Pixels(point(px(0.), -viewport.height)),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    let row = cx.debug_bounds(delete).unwrap();
    let scrollbar = cx.debug_bounds("settings-menu-scrollbar").unwrap();
    assert!(row.left() >= scroll.left() && row.right() <= scrollbar.left());
    assert!(row.top() >= scroll.top() && row.bottom() <= scroll.bottom());
    assert_eq!(
        cx.debug_bounds("settings-menu-title:3. FixtureThird")
            .unwrap(),
        name
    );

    delete
}

#[gpui::test]
fn resetting_conflicting_slot_clears_tracked_error_and_preserves_draft(app: &mut TestAppContext) {
    let fixture = slot_fixture(app, "slot-menu-tracked");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, app);
    // 예전 저장 파일에는 같은 이름을 추적하는 슬롯이 여럿 있을 수 있다.
    fixture.session.update(cx, |model, cx| {
        let session = &mut model.session;
        let fourth = session.duplicate_slot(3).unwrap();
        session.bank.slot_mut(fourth).unwrap().state.character_name = "FixtureThird".into();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    click(cx, "character-tracked");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("FixtureThird");
    cx.simulate_keystrokes("enter");
    cx.run_frame();
    assert!(cx.debug_bounds("character-tracked-error").is_some());

    right_click(cx, slot_row(3));
    hold(cx, "settings-menu-new-character-hold", 500);
    let warning = cx.debug_bounds("character-tracked-error").unwrap();
    cx.simulate_mouse_move(warning.center(), None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("settings-field-message-tooltip:4번 슬롯에서 추적 중")
            .is_some()
    );

    right_click(cx, slot_row(4));
    hold(cx, "settings-menu-new-character-hold", 500);
    assert!(cx.debug_bounds("character-tracked-error").is_none());
    fixture.session.read_with(cx, |model, _| {
        let session = &model.session;
        assert!(session.slot_state(3).unwrap().character_name.is_empty());
        assert!(session.slot_state(4).unwrap().character_name.is_empty());
        assert_eq!(session.active_state().character_name, "FixtureOld");
    });

    click(cx, "character-tracked");
    cx.simulate_keystrokes("enter");
    fixture.session.read_with(cx, |model, _| {
        assert_eq!(model.session.active_state().character_name, "FixtureThird");
    });
    std::fs::remove_file(&fixture.path).unwrap();
}

#[gpui::test]
fn slot_menu_moves_guides_without_switching_characters(app: &mut TestAppContext) {
    let fixture = slot_fixture(app, "slot-menu-order");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, app);
    let before = fixture.untouched(cx);
    right_click(cx, slot_row(3));
    assert!(
        cx.debug_bounds("settings-menu-move-down-disabled")
            .is_some()
    );
    click(cx, "settings-menu-move-up");
    assert!(
        cx.debug_bounds("character-slot-name-3:2. FixtureThird")
            .is_some()
    );
    right_click(cx, slot_row(3));
    assert!(
        cx.debug_bounds("settings-menu-title:2. FixtureThird")
            .is_some()
    );
    click(cx, "settings-menu-move-up");
    right_click(cx, slot_row(3));
    assert!(cx.debug_bounds("settings-menu-move-up-disabled").is_some());
    click(cx, "settings-menu-move-down");
    assert_eq!(fixture.untouched(cx), before);
    fixture.session.read_with(cx, |model, _| {
        assert_eq!(model.session.slot_order(), &[1, 3, 2])
    });
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn slot_menu_acts_on_inactive_slots_without_touching_the_active_one() {
    let mut app = TestAppContext::single();
    let fixture = slot_fixture(&mut app, "slot-menu-inactive");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    let before = fixture.untouched(cx);
    assert_eq!(before.active_slot, 1);
    assert!(before.timer_running && !before.guide_paused);

    right_click(cx, slot_row(3));
    assert!(
        cx.debug_bounds("settings-menu-title:3. FixtureThird")
            .is_some()
    );
    hold(cx, "settings-menu-new-character-hold", 499);
    assert!(cx.debug_bounds("settings-menu").is_some());
    hold(cx, "settings-menu-new-character-hold", 500);
    assert!(cx.debug_bounds("settings-menu").is_none());
    let third = |cx: &VisualTestContext| {
        fixture.session.read_with(cx, |model, _| {
            model.session.slot_state(3).unwrap().character_name.clone()
        })
    };
    assert!(third(cx).is_empty());
    assert_eq!(fixture.untouched(cx), before);

    right_click(cx, slot_row(3));
    click(cx, "settings-menu-duplicate");
    assert_eq!(fixture.untouched(cx), before);
    assert!(cx.debug_bounds("character-slot-4").is_some());

    right_click(cx, slot_row(3));
    click(cx, "settings-menu-rename");
    assert!(cx.debug_bounds("character-rename").is_some());
    cx.simulate_input("보조");
    right_click(cx, slot_row(1));
    assert!(
        cx.debug_bounds("settings-menu").is_none(),
        "no menu while a rename input is open"
    );
    click(cx, "character-rename-done");
    fixture.session.read_with(cx, |model, _| {
        assert_eq!(model.session.slot_state(3).unwrap().guide_name, "보조");
        assert!(model.session.active_state().guide_name.is_empty());
    });
    assert_eq!(fixture.untouched(cx), before);

    right_click(cx, slot_row(4));
    hold(cx, "settings-menu-delete-hold", 500);
    assert!(cx.debug_bounds("character-slot-4").is_none());
    assert_eq!(fixture.untouched(cx), before);

    right_click(cx, slot_row(1));
    click(cx, "settings-menu-duplicate");
    assert_ne!(
        fixture.untouched(cx).active_slot,
        1,
        "copying the active slot switches"
    );
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn slot_menu_gates_items_and_resetting_the_active_slot_drops_the_condition_draft() {
    let mut app = TestAppContext::single();
    let fixture = slot_fixture(&mut app, "slot-menu-gates");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);

    right_click(cx, slot_row(2));
    for slug in [
        "settings-menu-rename-disabled",
        "settings-menu-duplicate-disabled",
        "settings-menu-new-character-disabled",
        "settings-menu-delete-disabled",
        "settings-menu-copy-pob",
    ] {
        assert!(cx.debug_bounds(slug).is_some(), "{slug}");
    }
    click(cx, "settings-menu-copy-pob");
    assert!(matches!(
        fixture.events.borrow().as_slice(),
        [crate::ui::character_settings::CharacterEvent::CopyPob { slot: 2, .. }]
    ));
    right_click(cx, slot_row(1));
    assert!(cx.debug_bounds("settings-menu-copy-pob-disabled").is_some());
    cx.simulate_keystrokes("escape");

    click(cx, "character-condition-알리라");
    assert!(cx.debug_bounds("character-conditions-cancel").is_some());
    right_click(cx, slot_row(3));
    hold(cx, "settings-menu-new-character-hold", 500);
    assert!(
        cx.debug_bounds("character-conditions-cancel").is_some(),
        "an inactive slot reset keeps the draft"
    );
    right_click(cx, slot_row(1));
    hold(cx, "settings-menu-new-character-hold", 500);
    assert!(cx.debug_bounds("character-conditions-cancel").is_none());
    std::fs::remove_file(&fixture.path).unwrap();
}

#[test]
fn a_view_generation_change_closes_the_slot_menu_and_cancels_its_hold() {
    let mut app = TestAppContext::single();
    let fixture = slot_fixture(&mut app, "slot-menu-stale");
    let cx = &mut VisualTestContext::from_window(*fixture.handle, &app);
    right_click(cx, slot_row(3));
    let center = cx
        .debug_bounds("settings-menu-delete-hold")
        .unwrap()
        .center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_frame();
    assert!(cx.debug_bounds("settings-menu-delete-fill").is_some());
    fixture.session.update(cx, |model, cx| {
        model.session.select_slot(2).unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    fixture.session.read_with(cx, |model, _| {
        assert!(model.session.slot_state(3).is_some());
    });

    right_click(cx, slot_row(3));
    assert!(cx.debug_bounds("settings-menu").is_some());
    fixture.session.update(cx, |model, cx| {
        model.session.select_slot(1).unwrap();
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());
    std::fs::remove_file(&fixture.path).unwrap();
}

/// 고정 GPUI 테스트 창은 처음에 비활성이라 길게 누르기가 시작되지 않는다.
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
fn activate(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
}

#[test]
fn inactive_notepad_menu_actions_leave_failed_text_drafts_pending() {
    let mut app = TestAppContext::single();
    let handle = read_only_note_window(&mut app, "note-inactive-menu");
    handle
        .update(&mut app, |view, _, cx| {
            view.qol.update(cx, |model, _| model.notes.add_tab());
            view.notes.update(cx, |notes, cx| notes.refresh_inputs(cx));
        })
        .unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.simulate_resize(size(px(1060.), px(1000.)));
    activate(cx);
    cx.run_until_parked_with_frame();
    click(cx, "qol-body");
    cx.simulate_input("Pending text");
    cx.run_until_parked_with_frame();
    allow_note_saves(handle, cx);

    right_click(cx, "qol-tab-0");
    click(cx, "settings-menu-pin");
    handle
        .read_with(cx, |view, cx| {
            assert_eq!(view.qol.read(cx).notes.active_tab, 1);
            assert!(view.qol.read(cx).notes.tabs[0].pinned);
            assert_eq!(view.notes.read(cx).draft(1), Some("Pending text"));
        })
        .unwrap();

    right_click(cx, "qol-tab-0");
    let position = cx
        .debug_bounds("settings-menu-delete-hold")
        .unwrap()
        .center();
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    handle
        .read_with(cx, |view, cx| {
            let notes = &view.qol.read(cx).notes;
            assert_eq!(notes.active_tab, 0);
            assert_eq!(notes.tabs.len(), 1);
            assert_eq!(notes.tabs[0].title, "새 메모");
            assert!(notes.tabs[0].lines[0].text().is_empty());
            assert_eq!(view.notes.read(cx).draft(1), Some("Pending text"));
            assert_eq!(
                view.notes.read(cx).inputs()[1].read(cx).text(),
                "Pending text"
            );
        })
        .unwrap();
}

#[test]
fn guide_import_refuses_a_folder_the_pack_update_deletes() {
    let mut app = TestAppContext::single();
    let (path, _, session) = setup(&mut app, "managed-guide", |_| Ok(()));
    let home = tempfile::tempdir().unwrap();
    let act = include_str!("../../../../core/tests/fixtures/guide/valid/act-2.toml");
    for (folder, existing, refused) in [
        // 팩도 폴더도 아직 없다.
        ("datapack/guide", false, true),
        ("datapack/guide", true, true),
        ("datapack-poe2/guide", true, true),
        ("datapack/later/guide", false, true),
        ("custom", true, false),
        ("later", false, false),
    ] {
        let dir = home.path().join(folder);
        let written = dir.join("act-2.toml");
        if existing {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&written, act).unwrap();
        }
        let mut saved = Settings::default();
        saved.paths.guide_dir = dir.to_str().unwrap().into();
        let settings = app.new(|_| {
            SettingsStore::new(
                saved,
                home.path().join("settings.toml"),
                home.path().join("search_strings.toml"),
                |_| Ok(()),
            )
        });
        let handle = open_window(&mut app, &settings, &session);
        app.platform().write_clipboard(
            ClipboardKind::Standard,
            ClipboardItem::new_string(format!("{act}\n# edited\n")),
        );
        handle
            .update(&mut app, |view, _, cx| view.transfer_guide(true, cx))
            .unwrap();
        app.run_until_parked();
        let error = handle
            .read_with(&app, |view, _| view.shortcut_error.clone())
            .unwrap();
        assert_eq!(
            error.is_some_and(|error| error.contains("데이터 팩 밖")),
            refused,
            "{folder}"
        );
        let after = std::fs::read_to_string(written).ok();
        let kept = after.as_deref() == existing.then_some(act);
        assert_eq!(kept, refused, "{folder}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn guide_import_distinguishes_open_failure_from_empty_clipboard() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "guide-import-open", |_| Ok(()));
    let handle = open_window(&mut app, &settings, &session);
    app.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(String::new()),
    );
    for (failed, message) in [
        (false, "클립보드에 가이드가 없습니다"),
        (true, "클립보드를 읽지 못했습니다. 다시 시도하세요."),
    ] {
        if failed {
            app.update(|cx| {
                cx.set_global(super::TextInputClipboard::new(
                    || Err(exile_platform::clipboard::ClipboardError::Open),
                    |_| async { panic!("unexpected clipboard write") },
                ))
            });
        }
        handle
            .update(&mut app, |view, _, cx| view.transfer_guide(true, cx))
            .unwrap();
        app.run_until_parked();
        if failed {
            app.update(|cx| drop(cx.remove_global::<super::TextInputClipboard>()));
            app.run_until_parked();
        }
        handle
            .read_with(&app, |view, _| {
                let error = view.shortcut_error.as_deref().unwrap();
                assert!(error.contains(message), "{error}");
                assert!(view.guide_transfer_done.is_none());
            })
            .unwrap();
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn guide_import_rejects_a_different_clipboard_sequence() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "guide-clipboard-changed", |_| Ok(()));
    let home = tempfile::tempdir().unwrap();
    settings.update(&mut app, |s, _| {
        s.search_strings_file = home.path().join("search_strings.toml")
    });
    let handle = open_window(&mut app, &settings, &session);
    app.update(|cx| {
        cx.set_global(super::TextInputClipboard::new(
            || {
                Ok((
                    exile_platform::clipboard::sequence().wrapping_add(1),
                    Some(
                        include_str!("../../../../core/tests/fixtures/guide/valid/act-2.toml")
                            .into(),
                    ),
                ))
            },
            |_| std::future::ready(None),
        ))
    });
    handle
        .update(&mut app, |view, _, cx| view.transfer_guide(true, cx))
        .unwrap();
    app.run_until_parked();
    app.update(|cx| drop(cx.remove_global::<super::TextInputClipboard>()));
    app.run_until_parked();
    assert!(!home.path().join("guide/act-2.toml").exists());
    assert!(
        handle
            .read_with(&app, |view, _| view.shortcut_error.is_some())
            .unwrap()
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn guide_transfer_imports_the_clipboard_guide_and_exports_it_back() {
    let mut app = TestAppContext::single();
    let (path, _, session) = setup(&mut app, "guide-transfer", |_| Ok(()));
    let home = tempfile::tempdir().unwrap();
    let search_strings = home.path().join("search_strings.toml");
    let settings = app.new(|_| {
        SettingsStore::new(
            Settings::default(),
            path.clone(),
            search_strings,
            |_| Ok(()),
        )
    });
    let handle = open_window(&mut app, &settings, &session);
    let act2 = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../core/tests/fixtures/guide/valid/act-2.toml"),
    )
    .unwrap();
    let transfer = |app: &mut TestAppContext, clipboard: &str, import: bool| {
        app.platform().write_clipboard(
            ClipboardKind::Standard,
            ClipboardItem::new_string(clipboard.into()),
        );
        handle
            .update(app, |view, _, cx| view.transfer_guide(import, cx))
            .unwrap();
        app.run_until_parked();
        handle
            .update(app, |view, _, _| {
                assert!(view.shortcut_task.is_none());
                (
                    view.guide_transfer_done.clone(),
                    view.shortcut_error.clone(),
                )
            })
            .unwrap()
    };

    let (done, error) = transfer(&mut app, &act2, true);
    assert_eq!((done.as_deref(), error), (Some("2막을 가져왔습니다"), None));
    let written = home.path().join("guide/act-2.toml");
    assert_eq!(std::fs::read_to_string(&written).unwrap(), act2);

    let (done, error) = transfer(&mut app, "sentinel", false);
    assert_eq!(
        (done.as_deref(), error),
        (Some("가이드를 클립보드에 복사했습니다."), None)
    );
    let exported = app
        .platform()
        .read_clipboard(ClipboardKind::Standard)
        .and_then(|item| item.text())
        .unwrap();
    assert!(exported.contains(act2.trim_end()));

    let (done, error) = transfer(&mut app, "가이드가 아닌 글", true);
    assert_eq!(done, None);
    assert!(error.unwrap().starts_with("클립보드에서 가져오기 실패: "));
    assert_eq!(std::fs::read_to_string(&written).unwrap(), act2);
    std::fs::write(&written, [0xff]).unwrap();
    let (done, error) = transfer(&mut app, "sentinel", false);
    assert_eq!(done, None);
    assert_eq!(
        error.as_deref(),
        Some("가이드를 내보내지 못했습니다. 가이드 파일을 확인하세요")
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn guide_import_rejects_a_saved_managed_folder() {
    let mut app = TestAppContext::single();
    let (path, _, session) = setup(&mut app, "saved-managed-guide", |_| Ok(()));
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("datapack-poe2/guide");
    std::fs::create_dir_all(&folder).unwrap();
    let act = folder.join("act-1.toml");
    let original = include_str!("../../../../core/tests/fixtures/guide/valid/act-1.toml");
    std::fs::write(&act, original).unwrap();
    let mut base = Settings::default();
    base.paths.guide_dir = folder.to_str().unwrap().into();
    let settings = app.new(|_| {
        SettingsStore::new(
            base,
            home.path().join("settings.toml"),
            home.path().join("poe1/search_strings.toml"),
            |_| Ok(()),
        )
    });
    let handle = open_window(&mut app, &settings, &session);
    app.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(format!("# 수정본\n{original}")),
    );
    handle
        .update(&mut app, |view, _, cx| view.transfer_guide(true, cx))
        .unwrap();
    app.run_until_parked();

    handle
        .read_with(&app, |view, _| {
            let error = view.shortcut_error.as_deref().unwrap();
            assert!(error.contains("데이터 팩 밖"), "{error}");
            assert!(view.guide_transfer_done.is_none());
        })
        .unwrap();
    assert_eq!(std::fs::read_to_string(act).unwrap(), original);
    assert!(!folder.join("backup").exists());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn dialogue_to_chat_warning_shows_only_when_the_game_turned_it_off() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "dialogue-to-chat", |_| Ok(()));
    let handle = app.add_window(|window, cx| {
        SettingsWindow::new(
            settings.clone(),
            session.clone(),
            Vec::new(),
            SettingsSection::MapTracker,
            window,
            cx,
        )
    });
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    for (state, shown) in [(None, false), (Some(true), false), (Some(false), true)] {
        handle
            .update(cx, |view, _, cx| {
                view.game_ini = state.map(|dialogue_to_chat| GameIni {
                    dialogue_to_chat,
                    keys: GameKeys::default(),
                });
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        assert_eq!(
            cx.debug_bounds("settings-dialogue-to-chat-off").is_some(),
            shown,
            "{state:?}"
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn map_events_page_warns_about_dialogue_only_while_the_mercenary_notice_is_on() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "map-events-dialogue", SettingsSection::MapEvents);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    for (key, shown) in [
        (SettingKey::MapEventInfamous, false),
        (SettingKey::MapEventsEnabled, true),
    ] {
        handle
            .update(cx, |view, _, cx| {
                view.game_ini = Some(GameIni {
                    dialogue_to_chat: false,
                    keys: GameKeys::default(),
                });
                view.edits.pending.set(key, PendingValue::Bool(true));
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        assert_eq!(
            cx.debug_bounds("settings-dialogue-to-chat-off").is_some(),
            shown,
            "{key:?}"
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn chat_macro_key_shows_which_game_key_takes_it() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "macro-key-clash", SettingsSection::ChatMacros);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    let f = |n| {
        Some(Hotkey {
            modifiers: HotkeyModifiers(0),
            key: KeyName::F(n),
        })
    };
    handle
        .update(cx, |view, _, cx| {
            view.edits.edit_chat_groups(|groups| {
                groups[0].key = f(5);
                groups.push(exile_core::chat_macros::ChatGroup {
                    name: "사용자".into(),
                    key: f(9),
                    commands: vec!["/exit".into()],
                    ..Default::default()
                });
            });
            view.edits.sync_chat_group_inputs(&[], cx);
            cx.notify();
        })
        .unwrap();
    let clash = |cx: &mut VisualTestContext| {
        [
            cx.debug_bounds("settings-chat-group-0-game-key-clash"),
            cx.debug_bounds("settings-chat-group-1-game-key-clash"),
        ]
        .map(|bounds| bounds.is_some())
    };
    let cases = [
        (None, [false, false]),
        (Some(GameKeys::default()), [false, false]),
        (
            Some(GameKeys {
                portal: f(5),
                passive_tree: None,
            }),
            [true, false],
        ),
        (
            Some(GameKeys {
                portal: f(6),
                passive_tree: f(9),
            }),
            [false, true],
        ),
    ];
    for (keys, shown) in cases {
        handle
            .update(cx, |view, _, cx| {
                view.game_ini = keys.map(|keys| GameIni {
                    dialogue_to_chat: true,
                    keys,
                });
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        assert_eq!(clash(cx), shown, "{keys:?}");
    }
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn game_key_notes_show_the_effective_caps_without_moving_rows(app: &mut TestAppContext) {
    let (path, handle) = open_section(app, "game-key-caps", SettingsSection::Hotkeys);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.simulate_resize(size(px(780.), px(1800.)));
    cx.run_until_parked_with_frame();
    let read = |cx: &mut VisualTestContext, source: &str| {
        let ini = GameIni {
            dialogue_to_chat: true,
            keys: exile_core::game_config::parse_game_keys(source),
        };
        handle
            .update(cx, |view, _, cx| {
                view.edits
                    .pending
                    .set(SettingKey::MapTrackerEnabled, PendingValue::Bool(true));
                view.game_ini_read(Game::Poe1, Some(ini), cx);
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    };
    let rows = |cx: &mut VisualTestContext| {
        ["settings-game_passive_tree", "settings-portal_reminder"]
            .map(|id| cx.debug_bounds(id).unwrap())
    };
    read(cx, "");
    let before = rows(cx);
    read(
        cx,
        "[ACTION_KEYS]\nopen_passive_skills_panel=79 2\nuse_portal_scroll=66\n",
    );
    assert_eq!(rows(cx), before);
    for (id, keys, tooltip) in [
        (
            "settings-game_passive_tree-game-key-used",
            &["keycap:Ctrl+O:Ctrl", "keycap:Ctrl+O:O"][..],
            "settings-field-message-tooltip:게임 설정에서 읽은 키(Ctrl+O)를 대신 씁니다.",
        ),
        (
            "settings-portal_reminder-game-key-used",
            &["keycap:B:B"][..],
            "settings-field-message-tooltip:게임 설정에서 읽은 키(B)를 씁니다.",
        ),
    ] {
        let note = cx.debug_bounds(id).unwrap();
        for &key in keys {
            let cap = cx.debug_bounds(key).unwrap_or_else(|| panic!("{key}"));
            assert!(note.left() <= cap.left() && cap.right() <= note.right());
            assert!(note.top() <= cap.top() && cap.bottom() <= note.bottom());
        }
        cx.simulate_mouse_move(note.center(), None, Modifiers::default());
        cx.advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds(tooltip).is_some(), "{tooltip}");
    }
    read(cx, "");
    assert!(
        cx.debug_bounds("settings-portal_reminder-game-key-missing")
            .is_some()
    );
    assert!(cx.debug_bounds("keycap:B:B").is_none());
    assert!(cx.debug_bounds("keycap:Ctrl+O:O").is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn hotkeys_page_shows_which_game_key_is_used() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_section(&mut app, "game-key-note", SettingsSection::Hotkeys);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    let f5 = Some(Hotkey {
        modifiers: HotkeyModifiers(0),
        key: KeyName::F(5),
    });
    let key = |text| Some(Hotkey::parse(text).unwrap());
    let read = |keys| {
        Some(GameIni {
            dialogue_to_chat: true,
            keys,
        })
    };
    let both = GameKeys {
        portal: f5,
        passive_tree: f5,
    };
    let selectors = [
        "settings-game_passive_tree-game-key-used",
        "settings-game_passive_tree-game-key-missing",
        "settings-portal_reminder-game-key-used",
        "settings-portal_reminder-game-key-missing",
    ];
    for (ini, portal_key, shown) in [
        (None, None, [false; 4]),
        (read(both), None, [true, false, true, false]),
        (
            read(GameKeys {
                portal: key("CapsLock"),
                passive_tree: key("O"),
            }),
            None,
            [true, false, false, true],
        ),
        (
            read(GameKeys {
                portal: key("B"),
                passive_tree: key("Q"),
            }),
            None,
            [false, true, true, false],
        ),
        (read(GameKeys::default()), None, [false, true, false, true]),
        (read(GameKeys::default()), f5, [false, true, false, false]),
    ] {
        handle
            .update(cx, |view, _, cx| {
                view.game_ini = ini;
                let pending = &mut view.edits.pending;
                pending.set(SettingKey::MapTrackerEnabled, PendingValue::Bool(true));
                pending.set(SettingKey::PortalReminder, PendingValue::Hotkey(portal_key));
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        assert_eq!(
            selectors.map(|selector| cx.debug_bounds(selector).is_some()),
            shown,
            "{ini:?} {portal_key:?}"
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn composition_press_switches_tabs_once_for_every_settings_input(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "composition-table", |_| Ok(()));
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    std::fs::write(
        &search,
        r#"
[[list]]
id = "sample"
name = "목록"
[[list.entry]]
name = "항목"
strings = ["값"]
[[list.entry.when]]
level = { min = 1, max = 21 }
"#,
    )
    .unwrap();
    settings.update(app, |store, _| store.search_strings_file = search);
    let handle = open_window(app, &settings, &session);
    let view = handle.root(app).unwrap();
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    navigation::open_section(cx, "search-strings");
    click(cx, "search-list-0-entry-0");
    navigation::open_section(cx, "guide");
    click(cx, "settings-guide-tab-character");
    let character = view.read_with(cx, |view, _| view.character.clone());
    character.update_in(cx, |character, window, cx| {
        character.start_rename(1, window, cx)
    });
    let inputs = view.read_with(cx, |view, cx| {
        view.text_inputs(cx).cloned().collect::<Vec<_>>()
    });
    view.read_with(cx, |view, cx| {
        assert!(inputs.contains(character.read(cx).rename_input().unwrap()));
        for id in [
            "search-string-input-0",
            "search-level-0-min",
            "search-level-0-max",
        ] {
            assert!(inputs.contains(view.search_input(id).unwrap()), "{id}");
        }
        assert_eq!(view.notes.read(cx).inputs().len(), 2);
        assert!(inputs.contains(&view.note_color_input));
    });
    let finder = view.read_with(cx, |view, _| view.finder.input.clone());
    assert!(inputs.contains(&finder));
    for (index, field) in inputs.iter().filter(|input| **input != finder).enumerate() {
        let before = field.read_with(cx, |input, _| input.text().to_owned());
        field.update_in(cx, |input, window, cx| {
            let end = before.encode_utf16().count();
            input.replace_and_mark_text_in_range(Some(end..end), "한", None, window, cx);
            assert!(input.is_composing(), "{index}");
        });
        cx.run_until_parked_with_frame();
        field.read_with(cx, |input, _| {
            assert!(input.is_composing(), "{index}");
            assert_eq!(input.text(), format!("{before}한"), "{index}");
        });
        // 다른 곳을 눌러도 조합하던 글이 남고, 그 누름도 제 일을 한다.
        let tab = ["settings-guide-tab-general", "settings-guide-tab-character"][index % 2];
        let position = cx.debug_bounds(tab).unwrap().center();
        cx.simulate_click(position, Modifiers::default());
        field.read_with(cx, |input, _| {
            assert!(!input.is_composing(), "{index}");
            assert_eq!(input.text(), format!("{before}한"), "{index}");
        });
        let general = view.read_with(cx, |view, _| {
            view.section.guide_tab == super::GuideTab::General
        });
        assert_eq!(general, index % 2 == 0, "{index}");
    }
    // 찾기에서 조합하면 탭 대신 검색 결과가 나타난다. 결과 여백을 눌러 조합을 확정한다.
    finder.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "한", None, window, cx);
        assert!(input.is_composing());
    });
    cx.run_until_parked_with_frame();
    let results = cx.debug_bounds("settings-finder-results").unwrap();
    assert!(cx.debug_bounds("settings-guide-tab-general").is_none());
    cx.simulate_click(
        results.origin + gpui::point(px(1.), px(1.)),
        Modifiers::default(),
    );
    finder.read_with(cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "한");
    });
    click(cx, "settings-finder-clear");
    assert!(cx.debug_bounds("settings-guide-tab-general").is_some());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn finder_only_protects_unfinished_input_on_close_and_external_restart() {
    let mut app = TestAppContext::single();
    let (path, settings, session) = setup(&mut app, "finder-close", |_| Ok(()));
    let finish = delayed_paste(&mut app);
    let handle = open_window(&mut app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("알람");
    cx.run_frame();
    let input = handle
        .read_with(cx, |view, _| view.rendered_text_input().unwrap().clone())
        .unwrap();
    let check = |cx: &mut VisualTestContext, blocked: bool| {
        assert_eq!(
            handle
                .update(cx, |view, _, cx| view.warn_before_close(cx))
                .unwrap(),
            blocked,
        );
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("settings-close-warning").is_some(), blocked);
        assert_eq!(
            SettingsWindow::allow_external_restart(&settings, Some(handle), cx),
            !blocked
        );
        settings.read_with(cx, |store, _| {
            assert!(matches!(store.apply_state, super::ApplyState::Idle));
            assert!(store.saving.is_none() && !store.is_search_saving());
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
    };
    check(cx, false);
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
    });
    check(cx, true);
    input.update_in(cx, |input, window, cx| input.unmark_text(window, cx));
    check(cx, false);

    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v");
    assert!(
        handle
            .read_with(cx, SettingsWindow::has_retained_input)
            .unwrap()
    );
    check(cx, true);
    finish(cx, Some((2, "지도".into())));
    assert!(
        !handle
            .read_with(cx, SettingsWindow::has_retained_input)
            .unwrap()
    );
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "지도"
    );
    check(cx, false);
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn finder_keeps_the_original_settings_save_deadline(app: &mut TestAppContext) {
    let (path, settings, session) = setup(app, "finder-save-deadline", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    let input = handle
        .read_with(cx, |view, _| {
            view.edit_input(SettingKey::CopyWaitMs).unwrap().clone()
        })
        .unwrap();
    input.update(cx, |input, cx| input.set_text("170", cx));
    cx.run_until_parked();
    let half_pause = std::time::Duration::from_millis(250);
    cx.advance_clock(half_pause);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("알람");
    cx.run_frame();
    assert!(cx.debug_bounds("settings-finder-results").is_some());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
    cx.advance_clock(half_pause);
    cx.run_until_parked_with_frame();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved, SOURCE.replace("100", "170"));
    assert!(cx.debug_bounds("settings-finder-results").is_some());
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn finder_external_navigation_reveals_the_current_section_without_resetting_the_tab(
    app: &mut TestAppContext,
) {
    let (path, settings, session) = setup(app, "finder-external-navigation", |_| Ok(()));
    let handle = open_window(app, &settings, &session);
    let cx = &mut VisualTestContext::from_window(*handle, app);
    cx.run_until_parked();
    navigation::open_section(cx, "guide");
    click(cx, "settings-guide-tab-general");
    assert!(cx.debug_bounds("settings-guide_next").is_some());
    for (target, selector) in [
        (SettingsSection::Guide, "settings-guide_next"),
        (SettingsSection::Advanced, "settings-datapack_dir"),
    ] {
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("알람");
        cx.run_frame();
        assert!(cx.debug_bounds("settings-finder-results").is_some());
        handle
            .update(cx, |view, window, cx| {
                view.select_external_section(target, window, cx);
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("settings-finder-results").is_none());
        assert!(cx.debug_bounds(selector).is_some());
        assert!(
            handle
                .read_with(cx, |view, _| view.rendered_text_input().is_none())
                .unwrap()
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn finder_rechecks_composition_and_paste_when_apply_finishes() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    for case in ["confirmed", "ime", "paste"] {
        let before = STARTS.load(Ordering::Relaxed);
        let mut app = TestAppContext::single();
        let (path, settings, session) = setup(&mut app, &format!("finder-{case}"), |_| {
            STARTS.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        let finish = delayed_paste(&mut app);
        let lock = settings.read_with(&app, |store, _| store.file_write.clone());
        let handle = open_window(&mut app, &settings, &session);
        let cx = &mut VisualTestContext::from_window(*handle, &app);
        cx.run_until_parked();
        click(cx, "settings-datapack_dir");
        cx.simulate_input(RESTART_PACK);
        let gate = lock.try_lock().unwrap();
        click(cx, "settings-apply");
        assert!(settings.read_with(cx, |store, _| store.is_applying()));
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("알람");
        cx.run_frame();
        assert!(cx.debug_bounds("settings-finder-results").is_some());
        let input = handle
            .read_with(cx, |view, _| view.rendered_text_input().unwrap().clone())
            .unwrap();
        if case == "ime" {
            input.update_in(cx, |input, window, cx| {
                input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
            });
        } else if case == "paste" {
            cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-v");
            assert!(input.read_with(cx, |input, _| input.is_pasting()));
        }
        drop(gate);
        cx.run_until_parked();
        assert_eq!(
            STARTS.load(Ordering::Relaxed),
            before + usize::from(case == "confirmed"),
            "{case}"
        );
        settings.read_with(cx, |store, _| {
            assert_eq!(store.base.paths.datapack_dir, RESTART_PACK)
        });
        if case == "paste" {
            finish(cx, Some((2, "지도".into())));
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn finder_keeps_the_apply_error_and_jumps_back_to_the_hidden_field() {
    let mut app = TestAppContext::single();
    let (path, handle) = open_guide_with_key_conflict(&mut app, "finder-error-jump");
    let cx = &mut VisualTestContext::from_window(*handle, &app);
    cx.run_until_parked();
    click(cx, "settings-guide-tab-general");
    assert!(cx.debug_bounds("settings-error-jump-guide").is_none());
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("알람");
    cx.run_frame();
    assert!(cx.debug_bounds("settings-finder-results").is_some());
    assert!(cx.debug_bounds("settings-guide_next").is_none());
    click(cx, "settings-error-jump-guide");
    assert!(cx.debug_bounds("settings-finder-results").is_none());
    assert!(cx.debug_bounds("settings-guide_next").is_some());
    assert!(cx.debug_bounds("settings-apply-band").is_some());
    std::fs::remove_file(path).unwrap();
}
