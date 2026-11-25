//! 일반 설정 창의 `화면` 항목, `[ui]` 즉시 적용·저장, 자체 단축키 닫기와 기본 자리.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use exile_app::{
    overlay::settings_rect,
    ui::{
        settings_window::{
            LocalKey, SaveState, SettingsEvent, SettingsWindow, UiSettings, closes_settings,
        },
        text_input::TextInput,
        theme::Theme,
    },
};
use exile_core::{
    geometry::PhysicalRect,
    settings::{DEFAULT_SETTINGS_TOML, Hotkey, Settings, Ui},
};
use gpui::{
    AppContext as _, Capslock, Entity, EntityInputHandler as _, Keystroke, Modifiers,
    ModifiersChangedEvent, TestAppContext, VisualTestContext,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "exile-settings-window-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ui(font_family: &str, font_size: u8) -> Ui {
    Ui {
        font_family: font_family.into(),
        font_size,
        ..Ui::default()
    }
}

const FONTS: [&str; 5] = ["Gulim", "Batang", "굴림체", "Gulim", "굴림"];

struct Opened {
    view: Entity<SettingsWindow>,
    input: Entity<TextInput>,
    settings: Entity<UiSettings>,
    events: Rc<RefCell<Vec<SettingsEvent>>>,
    cx: &'static mut VisualTestContext,
}

fn open_with(settings: UiSettings, hotkey: Option<Hotkey>) -> Opened {
    let mut opened = open_on_character(settings, hotkey);
    opened.click("settings-section-화면");
    opened
}

fn open_on_character(settings: UiSettings, hotkey: Option<Hotkey>) -> Opened {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        })
    });
    let settings = app.new(|_| settings);
    let model = settings.clone();
    let fonts = FONTS.iter().map(|name| (*name).to_owned()).collect();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = std::sync::Arc::new(
        exile_core::datapack::DataPack::load(&root.join("datapack-mini")).unwrap(),
    );
    let guide = exile_core::guide::read_guide_files(&exile_core::guide::guide_files_in(
        &root.join("guide/valid"),
    ))
    .unwrap();
    let bank = exile_app::slots::SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = app.new(|_| exile_app::ui::SessionModel {
        session: exile_app::session::Session::new(pack, guide, bank, &Settings::default()).unwrap(),
        debug: Default::default(),
        force_redraw: false,
    });
    let handle = app.add_window(move |window, cx| {
        SettingsWindow::new(model, session, fonts, hotkey, window, cx)
    });
    let view = handle.root(&mut app).unwrap();
    let cx = VisualTestContext::from_window(*handle, &app).into_mut();
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &SettingsEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach()
    });
    cx.run_until_parked();
    let input = view.read_with(cx, |view, _| view.input().clone());
    Opened {
        view,
        input,
        settings,
        events,
        cx,
    }
}

fn open(initial: Ui) -> (Opened, TempDir) {
    let dir = TempDir::new();
    let opened = open_with(UiSettings::new(initial, dir.0.join("settings.toml")), None);
    (opened, dir)
}

impl Opened {
    fn click(&mut self, selector: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"));
        self.cx
            .simulate_click(bounds.center(), Modifiers::default());
    }

    fn shows(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn type_name(&mut self, name: &str) {
        self.click("settings-font-input");
        self.cx.simulate_keystrokes("ctrl-a backspace");
        self.cx.simulate_input(name);
    }

    fn changes(&self) -> Vec<Ui> {
        self.events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                SettingsEvent::Changed(ui) => Some(ui.clone()),
                SettingsEvent::Close => None,
            })
            .collect()
    }

    fn input_text(&mut self) -> String {
        self.input
            .read_with(self.cx, |input, _| input.text().to_owned())
    }
}

#[test]
fn configured_font_input_is_single_line_without_changing_the_setting() {
    let (mut opened, _dir) = open(ui("A\nB", 14));
    assert_eq!(opened.input_text(), "AB");
    assert!(opened.changes().is_empty());
    opened
        .input
        .update(opened.cx, |input, cx| input.set_text("C\tD", cx));
    assert_eq!(opened.input_text(), "CD");
}

#[test]
fn size_change_keeps_resolved_font_and_saves_configured_name() {
    let (opened, _dir) = open(ui("Absent Family", 14));
    opened.settings.update(opened.cx, |settings, cx| {
        settings.apply(ui("Absent Family", 15), cx);
        assert_eq!(settings.ui().font_family, "Absent Family");
        assert_eq!(cx.global::<Theme>().font_family.as_ref(), "Malgun Gothic");
        assert_eq!(cx.global::<Theme>().font_size, 15);
    });
}

#[test]
fn choosing_display_focuses_font_without_clicking_input() {
    let dir = TempDir::new();
    let mut opened = open_on_character(
        UiSettings::new(ui("Gulim", 14), dir.0.join("settings.toml")),
        None,
    );
    assert!(!opened.shows("settings-font-apply"));
    opened.click("settings-section-화면");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Batang");
    assert_eq!(opened.input_text(), "Batang");
}

#[test]
fn installed_name_applies_with_enter_and_with_apply() {
    let (mut opened, _dir) = open(ui("Gulim", 14));
    opened.type_name("batang");
    opened.cx.simulate_keystrokes("enter");
    // The installed list's spelling is what the theme and settings.toml receive.
    assert_eq!(opened.changes(), [ui("Batang", 14)]);
    opened.type_name("굴림체");
    opened.click("settings-font-apply");
    assert_eq!(opened.changes(), [ui("Batang", 14), ui("굴림체", 14)]);
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn enter_during_composition_does_not_apply_a_partial_font() {
    let (mut opened, _dir) = open(ui("Gulim", 14));
    opened.type_name("굴림");
    // The IME is still composing 체: neither 굴림체 nor a partial name is applied.
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㅊ", None, window, cx);
    });
    opened.cx.simulate_keystrokes("enter");
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx);
    });
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.changes().is_empty());
    assert!(!opened.shows("settings-font-error"));
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "체", window, cx);
    });
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [ui("굴림체", 14)]);
}

#[test]
fn missing_font_shows_an_error_without_changing_anything() {
    let (mut opened, _dir) = open(ui("Gulim", 14));
    opened.type_name("No Such Font");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.changes().is_empty());
    assert!(opened.shows("settings-font-error"));
    assert_eq!(
        opened
            .view
            .read_with(opened.cx, |view, _| view.ui().clone()),
        ui("Gulim", 14)
    );
    opened.type_name("Batang");
    opened.click("settings-font-apply");
    assert_eq!(opened.changes(), [ui("Batang", 14)]);
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn font_rows_are_sorted_unique_and_a_click_fills_and_applies() {
    let (mut opened, _dir) = open(ui("Gulim", 14));
    let rows = opened
        .view
        .read_with(opened.cx, |view, _| view.font_names().to_vec());
    assert_eq!(rows, ["Batang", "Gulim", "굴림", "굴림체"]);
    opened.click("settings-font-row:굴림");
    assert_eq!(opened.input_text(), "굴림");
    assert_eq!(opened.changes(), [ui("굴림", 14)]);
}

#[test]
fn font_size_steps_by_one_and_stops_at_8_and_48() {
    let (mut opened, _dir) = open(ui("Gulim", 47));
    opened.click("settings-size-plus");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [ui("Gulim", 48)]);

    let (mut opened, _dir) = open(ui("Gulim", 9));
    opened.click("settings-size-minus");
    opened.click("settings-size-minus");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [ui("Gulim", 8), ui("Gulim", 9)]);
}

#[test]
fn last_queued_value_is_saved_and_a_failed_save_keeps_the_applied_value() {
    let dir = TempDir::new();
    let path = dir.0.join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let opened = open_with(UiSettings::new(Ui::default(), path.clone()), None);
    let Opened { settings, cx, .. } = opened;
    settings.update(cx, |settings, cx| {
        for size in [15, 16, 17] {
            settings.apply(ui("Batang", size), cx);
        }
    });
    cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.ui, ui("Batang", 17));
    assert_eq!(cx.read(|cx| cx.global::<Theme>().font_size), 17);
    assert!(settings.read_with(cx, |s, _| s.save_error().is_none()));

    // A file the app would reject is never overwritten; the screen keeps the new value.
    let broken = "[ui\nfont_size = 14\n";
    std::fs::write(&path, broken).unwrap();
    settings.update(cx, |settings, cx| settings.apply(ui("Gulim", 20), cx));
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    assert!(settings.read_with(cx, |s, _| s.save_error().is_some()));
    assert_eq!(
        settings.read_with(cx, |s, _| s.ui().clone()),
        ui("Gulim", 20)
    );
    let theme = cx.read(|cx| {
        let theme = cx.global::<Theme>();
        (theme.font_family.to_string(), theme.font_size)
    });
    assert_eq!(theme, ("Gulim".to_owned(), 20));
    // The error is a line inside the settings window, not a short notice.
    assert!(cx.debug_bounds("settings-save-error").is_some());

    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    settings.update(cx, |settings, cx| settings.apply(ui("Gulim", 21), cx));
    cx.run_until_parked();
    assert!(settings.read_with(cx, |s, _| s.save_error().is_none()));
    assert!(cx.debug_bounds("settings-save-error").is_none());
}

/// GPUI on Windows reports Shift+digit as the shifted character without Shift
/// (the platform keyboard mapper's `map_key_equivalent`). This is a US layout.
fn us_layout(mut keystroke: Keystroke) -> Keystroke {
    if keystroke.modifiers.shift {
        keystroke.modifiers.shift = false;
        keystroke.key = match keystroke.key.as_str() {
            "1" => "!".into(),
            "`" => "~".into(),
            other => other.into(),
        };
    }
    keystroke
}

fn key(source: &'static str) -> Keystroke {
    Keystroke::parse(source).unwrap()
}

fn down(keystroke: &Keystroke) -> LocalKey<'_> {
    LocalKey::Down {
        keystroke,
        is_held: false,
    }
}

fn closes(hotkey: &Option<Hotkey>, active: bool, local: LocalKey<'_>) -> bool {
    closes_settings(hotkey.as_ref(), active, local, &us_layout)
}

#[test]
fn active_settings_closes_on_its_own_hotkey() {
    let hotkey = |text| Some(Hotkey::parse(text).unwrap());
    let f2 = hotkey("Ctrl+F2");
    // The same key and the same modifier set, pressed in the active settings window.
    assert!(closes(&f2, true, down(&key("ctrl-f2"))));
    // An empty setting, another key, another modifier set, or an inactive window.
    assert!(!closes(&None, true, down(&key("ctrl-f2"))));
    assert!(!closes(&f2, true, down(&key("ctrl-f3"))));
    assert!(!closes(&f2, true, down(&key("f2"))));
    assert!(!closes(&f2, true, down(&key("ctrl-shift-f2"))));
    assert!(!closes(&f2, false, down(&key("ctrl-f2"))));
    // Auto-repeat of the key that opened the window is not a new press.
    assert!(!closes(
        &f2,
        true,
        LocalKey::Down {
            keystroke: &key("ctrl-f2"),
            is_held: true,
        }
    ));
    // Letters, the backtick and shifted keys follow GPUI's Windows key names.
    assert!(closes(&hotkey("S"), true, down(&key("s"))));
    assert!(closes(&hotkey("`"), true, down(&key("`"))));
    assert!(closes(&hotkey("Shift+`"), true, down(&key("~"))));
    assert!(closes(&hotkey("Shift+1"), true, down(&key("!"))));
    assert!(!closes(&hotkey("Shift+1"), true, down(&key("1"))));
    assert!(closes(&hotkey("Esc"), true, down(&key("escape"))));

    // GPUI reports CapsLock as a lock-state change, not a key press. The change
    // GPUI synthesizes while the window is being activated arrives inactive.
    let caps = hotkey("CapsLock");
    let none = Modifiers::none();
    assert!(closes(&caps, true, capslock(false, &flip(true, none))));
    assert!(closes(&caps, true, capslock(true, &flip(false, none))));
    assert!(!closes(&caps, false, capslock(false, &flip(true, none))));
    assert!(!closes(&caps, true, capslock(true, &flip(true, none))));
    let ctrl = Modifiers::control();
    assert!(!closes(&caps, true, capslock(false, &flip(true, ctrl))));
    assert!(!closes(&f2, true, capslock(false, &flip(true, ctrl))));
}

fn flip(on: bool, modifiers: Modifiers) -> ModifiersChangedEvent {
    ModifiersChangedEvent {
        modifiers,
        capslock: Capslock { on },
    }
}

fn capslock(was_on: bool, event: &ModifiersChangedEvent) -> LocalKey<'_> {
    LocalKey::Capslock { was_on, event }
}

#[test]
fn inactive_window_ignores_the_hotkey_and_the_close_box_closes() {
    let dir = TempDir::new();
    let mut opened = open_with(
        UiSettings::new(ui("Gulim", 14), dir.0.join("settings.toml")),
        Some(Hotkey::parse("F2").unwrap()),
    );
    // A fresh test window is not the active OS window.
    opened.cx.simulate_keystrokes("f2");
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close");
    assert!(matches!(
        opened.events.borrow().as_slice(),
        [SettingsEvent::Close]
    ));
}

#[test]
fn settings_window_is_centered_and_limited_to_the_available_area() {
    let rect = |x, y, width, height| PhysicalRect {
        x,
        y,
        width,
        height,
    };
    let work = rect(0, 0, 3840, 2112);
    // On the game client's center.
    assert_eq!(
        settings_rect(Some(rect(0, 0, 3840, 2160)), work),
        rect(1320, 650, 1200, 860)
    );
    // A small windowed client shrinks the draft size.
    assert_eq!(
        settings_rect(Some(rect(100, 50, 1024, 768)), work),
        rect(100, 50, 1024, 768)
    );
    // No game: the primary monitor's work area.
    assert_eq!(
        settings_rect(None, rect(0, 0, 1920, 1040)),
        rect(360, 90, 1200, 860)
    );
    assert_eq!(
        settings_rect(None, rect(0, 0, 1280, 680)),
        rect(40, 0, 1200, 680)
    );
}

#[test]
fn save_runs_one_at_a_time_keeps_the_last_value_and_ignores_stale_results() {
    let mut queue = SaveState::default();
    // (a) The first request starts the worker; requests made while it runs only queue.
    assert!(queue.request(ui("Gulim", 15)));
    assert_eq!(queue.take_next(), Some(ui("Gulim", 15)));
    assert!(!queue.request(ui("Gulim", 16)));
    assert!(!queue.request(ui("Gulim", 17)));
    // The older write fails while a newer value waits: that result is stale, no error line.
    queue.finished(Err("disk".into()));
    assert_eq!(queue.error(), None);
    // (b) Only the last value is written next, then the worker stops.
    assert_eq!(queue.take_next(), Some(ui("Gulim", 17)));
    assert_eq!(queue.take_next(), None);
    // A request after the worker stopped starts a new one.
    assert!(queue.request(ui("Gulim", 18)));

    // The latest write failing shows its error, and a newer success clears it (c).
    let mut queue = SaveState::default();
    assert!(queue.request(ui("Gulim", 15)));
    queue.take_next();
    queue.finished(Err("disk".into()));
    assert_eq!(queue.error(), Some("저장 실패: disk"));
    assert!(!queue.request(ui("Gulim", 16)));
    assert_eq!(queue.take_next(), Some(ui("Gulim", 16)));
    queue.finished(Ok(()));
    assert_eq!(queue.error(), None);

    // A failure that is overtaken by a newer queued value never hides that value's result.
    let mut queue = SaveState::default();
    assert!(queue.request(ui("Gulim", 15)));
    queue.take_next();
    assert!(!queue.request(ui("Gulim", 16)));
    queue.finished(Err("disk".into()));
    queue.take_next();
    queue.finished(Ok(()));
    assert_eq!(queue.error(), None);
}

#[test]
fn applying_the_current_value_again_emits_nothing() {
    let (mut opened, _dir) = open(ui("Gulim", 14));
    opened.type_name("gulim");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-font-apply");
    opened.click("settings-font-row:Gulim");
    assert!(opened.changes().is_empty());
}

#[test]
fn a_family_the_system_knows_under_another_language_name_is_installed() {
    // Depends on the real system fonts: Windows ships Malgun Gothic, whose Korean
    // name `맑은 고딕` is the only one a Korean-locale font list contains.
    let (mut opened, _dir) = open(ui("Gulim", 14));
    opened.type_name("Malgun Gothic");
    opened.cx.simulate_keystrokes("enter");
    opened.type_name("맑은 고딕");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(
        opened.changes(),
        [ui("Malgun Gothic", 14), ui("맑은 고딕", 14)]
    );
    assert!(!opened.shows("settings-font-error"));
}
