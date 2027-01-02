mod apply_and_close;
mod disabled;
mod finder;
mod finder_keys;
mod fonts_and_sliders;
mod home;
mod hotkeys_and_macros;
mod maps_and_presets;
pub(super) mod navigation;
mod preview;
mod search_and_menus;
mod sections_and_guide;
mod stash_ninja;
mod undo_and_menus;

use crate::activate_window;
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::atomic::Ordering, time::Duration};

use exile_app::{
    overlay::settings_rect,
    ui::{
        settings_window::{
            ApplyResult, LocalKey, SettingsEvent, SettingsSection, SettingsStore, SettingsWindow,
            closes_settings,
        },
        text_input::TextInput,
        theme::Theme,
        widgets,
    },
};
use exile_core::{
    game::Game,
    geometry::PhysicalRect,
    settings::{
        AppSettings, DEFAULT_SETTINGS_TOML, DisplaySettings, GuideSettings, Hotkey, Hotkeys,
        LiveGuideSettings, LiveSettings, SettingKey, Settings,
    },
};
use gpui::{
    AppContext as _, Capslock, Entity, EntityInputHandler as _, Focusable as _, Keystroke,
    Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, PlatformInput, TestAppContext,
    VisualTestContext,
};

use tempfile::TempDir;

fn live(font_family: &str, font_size: u8) -> LiveSettings {
    LiveSettings {
        ui: DisplaySettings {
            font_family: font_family.into(),
            font_size,
            ..Default::default()
        },
        ..Default::default()
    }
}

const FONTS: [&str; 5] = ["Gulim", "Batang", "굴림체", "Gulim", "굴림"];

struct Opened {
    character: Entity<exile_app::ui::character_settings::CharacterSettings>,
    view: Entity<SettingsWindow>,
    session: Entity<exile_app::ui::SessionModel>,
    input: Entity<TextInput>,
    settings: Entity<SettingsStore>,
    events: Rc<RefCell<Vec<SettingsEvent>>>,
    changes: Rc<RefCell<Vec<LiveSettings>>>,
    outcomes: Rc<RefCell<Vec<ApplyResult>>>,
    cx: VisualTestContext,
    _leaks: crate::leak_check::LeakCheck,
}

fn open_with(live: LiveSettings, path: PathBuf, hotkey: Option<Hotkey>) -> Opened {
    open_with_in(&mut TestAppContext::single(), live, path, hotkey)
}

fn focused(o: &mut Opened, id: &'static str) -> bool {
    let Some(bounds) = o.cx.debug_bounds(id) else {
        return false;
    };
    o.cx.update(|window, cx| {
        let focus = gpui::Hsla::from(cx.global::<Theme>().colors.focus_border);
        window.painted_quads().iter().any(|quad| {
            quad.bounds == bounds.scale(window.scale_factor()) && quad.border_color == focus
        })
    })
}

fn tab_to(o: &mut Opened, id: &'static str) {
    for _ in 0..80 {
        o.cx.simulate_keystrokes("tab");
        o.cx.run_until_parked_with_frame();
        if focused(o, id) {
            return;
        }
    }
    panic!("Tab으로 {id}에 닿지 못했습니다");
}

fn open_with_in(
    app: &mut TestAppContext,
    live: LiveSettings,
    path: PathBuf,
    hotkey: Option<Hotkey>,
) -> Opened {
    let mut opened = open_on_guide(app, live, path, hotkey);
    opened.open_section("general");
    opened
}

fn open_on_guide(
    app: &mut TestAppContext,
    live: LiveSettings,
    path: PathBuf,
    hotkey: Option<Hotkey>,
) -> Opened {
    let search_strings_file = path.with_file_name("search_strings.toml");
    open_configured_in(
        app,
        SettingsStore::new(
            Settings {
                ui: live.ui,
                app: live.app,
                guide: GuideSettings {
                    guide_fade_seconds: live.guide.guide_fade_seconds,
                    campaign_timer: live.guide.campaign_timer,
                    guide_xp_penalty: live.guide.guide_xp_penalty,
                    zone_layouts: live.guide.zone_layouts,
                    slot_switch: live.guide.slot_switch,
                    lab_layout: live.guide.lab_layout,
                    ..Default::default()
                },
                hotkeys: exile_core::settings::Hotkeys {
                    toggle_settings: hotkey,
                    ..Default::default()
                },
                ..Default::default()
            },
            path,
            search_strings_file,
            |_| Ok(()),
        ),
        SettingsSection::Guide,
        Game::Poe1,
    )
}

fn open_configured(settings: SettingsStore, section: SettingsSection) -> Opened {
    open_configured_for_game(settings, section, Game::Poe1)
}

fn open_configured_for_game(
    settings: SettingsStore,
    section: SettingsSection,
    game: Game,
) -> Opened {
    open_configured_in(&mut TestAppContext::single(), settings, section, game)
}

fn open_configured_in(
    app: &mut TestAppContext,
    settings: SettingsStore,
    section: SettingsSection,
    game: Game,
) -> Opened {
    let fonts = FONTS.iter().map(|name| (*name).to_owned()).collect();
    open_with_slots(app, settings, section, fonts, game, None, true)
}

fn open_configured_with_fonts(
    settings: SettingsStore,
    section: SettingsSection,
    fonts: Vec<String>,
    game: Game,
    vendor_pack_dir: Option<PathBuf>,
) -> Opened {
    open_with_slots(
        &mut TestAppContext::single(),
        settings,
        section,
        fonts,
        game,
        vendor_pack_dir,
        true,
    )
}

fn open_with_slots(
    app: &mut TestAppContext,
    settings: SettingsStore,
    section: SettingsSection,
    fonts: Vec<String>,
    game: Game,
    vendor_pack_dir: Option<PathBuf>,
    writable: bool,
) -> Opened {
    let leaks = crate::leak_check::LeakCheck::new(app);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    app.update(|cx| {
        cx.set_global(exile_app::ui::icon_set::IconSet::load(
            &root.join("datapack-mini"),
        ));
        cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default()))
    });
    let settings = app.new(|_| settings);
    let model = settings.clone();
    let mut pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    pack.meta.game = game;
    if let Some(dir) = vendor_pack_dir {
        pack.dir = dir;
    }
    let pack = std::sync::Arc::new(pack);
    let guide = exile_core::guide::read_guide_files(&exile_core::guide::guide_files_in(
        &root.join("guide/valid"),
    ))
    .unwrap();
    let mut value = exile_core::state::SlotState::default();
    if game == Game::Poe1 && !writable {
        let raw = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
        let pob = exile_core::pob::parse(raw, &pack).unwrap();
        value.skill_set_selection = exile_core::state::initial_skill_selection(&pob);
        value.tree_selection = exile_core::state::initial_tree_selection(&pob);
        value.pob = Some(exile_core::state::PobRaw {
            raw: raw.into(),
            imported_at: "synthetic".into(),
        });
    }
    let slots = [(
        1,
        exile_core::state::Loaded {
            value,
            writable,
            notices: vec![],
        },
    )]
    .into();
    let bank = exile_app::slots::SlotBank::new(slots, 1, &pack, &guide).unwrap();
    let session = app.new(|_| exile_app::ui::SessionModel {
        session: exile_app::session::Session::new(pack, guide, bank, &Settings::default()).unwrap(),
        debug: Default::default(),
        force_redraw: false,
    });
    let window_session = session.clone();
    let character = Rc::new(RefCell::new(None));
    let sink = character.clone();
    let _observe = app.update(|cx| {
        cx.observe_new::<exile_app::ui::character_settings::CharacterSettings>(move |_, _, cx| {
            *sink.borrow_mut() = Some(cx.entity());
        })
    });
    let (view, mut cx) = app.add_window_view(move |window, cx| {
        SettingsWindow::new(model, window_session, fonts, section, window, cx)
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let changed = changes.clone();
    let mut previous = settings.read_with(&cx, |s, _| s.live().clone());
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let applied = Rc::clone(&outcomes);
    cx.update(|_, cx| {
        cx.observe(&settings, move |model, cx| {
            let live = model.read(cx).live();
            if *live != previous {
                previous.clone_from(live);
                changed.borrow_mut().push(live.clone());
            }
        })
        .detach();
        cx.subscribe(&settings, move |_, outcome: &ApplyResult, _| {
            applied.borrow_mut().push(outcome.clone())
        })
        .detach();
        // 게임 설정 파일이 있는 PC에서만 오는 이벤트라 기록하지 않는다.
        cx.subscribe(&view, move |_, event: &SettingsEvent, _| {
            if !matches!(event, SettingsEvent::GameKeysRead { .. }) {
                sink.borrow_mut().push(event.clone())
            }
        })
        .detach()
    });
    cx.run_until_parked_with_frame();
    let input = view.read_with(&cx, |view, _| view.input().clone());
    let mut opened = Opened {
        character: character.take().unwrap(),
        view,
        session,
        input,
        settings,
        events,
        changes,
        outcomes,
        cx,
        _leaks: leaks,
    };
    // 가이드 화면을 여는 시험은 대부분 뒤쪽 탭을 본다. 첫 탭은 `슬롯`이다.
    if section == SettingsSection::Guide {
        opened.click("settings-guide-tab-general");
    }
    opened
}

fn bonuses_window(writable: bool) -> Opened {
    let settings = SettingsStore::new(
        Settings::default(),
        "settings.toml".into(),
        "search_strings.toml".into(),
        |_| Ok(()),
    );
    let mut o = open_with_slots(
        &mut TestAppContext::single(),
        settings,
        SettingsSection::Guide,
        vec![],
        Game::Poe2,
        None,
        writable,
    );
    o.cx.simulate_resize(gpui::size(gpui::px(850.), gpui::px(720.)));
    o.cx.run_until_parked_with_frame();
    o.click("settings-guide-tab-character");
    assert!(o.shows("character-bonuses-summary:0/29"));
    assert!(!o.shows("character-build-section"));
    assert!(!o.shows("character-bonus-beira"));
    o.click("character-open-bonuses");
    assert!(o.shows("character-bonuses-modal"));
    o
}

fn open_font_list(opened: &mut Opened) {
    assert!(!opened.shows("settings-font-input"));
    opened.click("settings-font-select");
    assert!(opened.shows("settings-font-input"));
}

fn open(initial: LiveSettings) -> (Opened, TempDir) {
    open_in(&mut TestAppContext::single(), initial)
}

fn open_in(app: &mut TestAppContext, initial: LiveSettings) -> (Opened, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let opened = open_with_in(app, initial, dir.path().join("settings.toml"), None);
    (opened, dir)
}

impl Opened {
    fn open_section(&mut self, token: &str) {
        navigation::open_section(&mut self.cx, token);
    }

    fn delete_twice_before_redraw(&mut self, selector: &'static str) {
        let position = self.cx.debug_bounds(selector).unwrap().center();
        self.cx.update(|window, cx| {
            for _ in 0..2 {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(gpui::MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
            }
        });
        self.cx.run_until_parked_with_frame();
    }

    fn click(&mut self, selector: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"));
        self.cx
            .simulate_click(bounds.center(), Modifiers::default());
        self.cx.run_until_parked_with_frame();
    }

    fn commit_text(&mut self, text: &str) {
        crate::text_commit::commit_text(&mut self.cx, text);
    }

    /// 입력칸의 글이 멈추기를 기다려 바로 저장까지 마친다.
    fn settle(&mut self) {
        advance(self, 500);
    }

    fn click_slider(&mut self, selector: &'static str, fraction: f32) {
        let bounds = self.cx.debug_bounds(selector).unwrap();
        let knob = self
            .cx
            .update(|window, cx| cx.global::<Theme>().px(14., window.scale_factor()));
        let mut position = bounds.center();
        position.x = bounds.left() + knob * 0.5 + (bounds.size.width - knob) * fraction;
        self.cx.simulate_click(position, Modifiers::default());
        self.cx.run_until_parked_with_frame();
    }

    fn shows(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn assert_below(&mut self, button: &'static str, list: &'static str) {
        let top = self.cx.debug_bounds(button).unwrap().top();
        let bottom = self.cx.debug_bounds(list).unwrap().bottom();
        assert!(top >= bottom, "{button}: {top:?} < {bottom:?}");
    }

    fn drag(&mut self, from: &'static str, to: &'static str) {
        let center = |opened: &mut Self, selector: &'static str| {
            opened
                .cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is not rendered"))
                .center()
        };
        let (start, end) = (center(self, from), center(self, to));
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_down(start, MouseButton::Left, modifiers);
        self.cx
            .simulate_mouse_move(end, MouseButton::Left, modifiers);
        self.cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        self.cx.run_until_parked_with_frame();
    }

    fn type_name(&mut self, name: &str) {
        self.click("settings-font-input");
        self.cx.simulate_keystrokes("ctrl-a backspace");
        self.cx.simulate_input(name);
    }

    fn changes(&self) -> Vec<LiveSettings> {
        self.changes.borrow().clone()
    }

    fn input_text(&mut self) -> String {
        self.input
            .read_with(&self.cx, |input, _| input.text().to_owned())
    }
}

fn assert_composing_font_click_applies_once(before_redraw: bool) {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("굴림");
    // 끝 글자를 조합하는 동안 목록은 이미 걸러져 있어 줄이 움직이지 않는다.
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㅊ", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    let position = opened
        .cx
        .debug_bounds("settings-font-row:굴림체")
        .unwrap()
        .center();
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    };
    let input = opened.input.clone();
    opened.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "체", None, window, cx);
        });
        if before_redraw {
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.propagate);
        }
    });
    if !before_redraw {
        opened.cx.simulate_event(down);
    }

    input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "굴림체");
    });
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-font-error"));
    assert_eq!(opened.changes(), [live("굴림체", 14)]);
}

fn type_font_size(opened: &mut Opened, text: &str) {
    opened.click("settings-size-input");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input(text);
}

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

#[expect(
    clippy::disallowed_methods,
    reason = "정적 리터럴 테스트 키 입력 생성 전용"
)]
fn key(source: &'static str) -> Keystroke {
    Keystroke::parse(source).unwrap()
}

fn down(keystroke: &Keystroke) -> LocalKey<'_> {
    LocalKey::Down {
        keystroke,
        is_held: false,
        numpad: false,
    }
}

fn closes(hotkey: &Option<Hotkey>, active: bool, local: LocalKey<'_>) -> bool {
    closes_settings(hotkey.as_ref(), active, local, &us_layout)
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

fn open_pending(source: &str) -> (Opened, TempDir, PathBuf) {
    open_pending_on(source, SettingsSection::General)
}

fn open_pending_on(source: &str, section: SettingsSection) -> (Opened, TempDir, PathBuf) {
    open_pending_in(&mut TestAppContext::single(), source, section)
}

fn open_pending_in(
    app: &mut TestAppContext,
    source: &str,
    section: SettingsSection,
) -> (Opened, TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    (
        open_configured_in(app, pending_store(&path), section, Game::Poe1),
        dir,
        path,
    )
}

/// `source`에서 시작해 파일에 저장된 설정 수.
fn saved_changes(source: &str, path: &std::path::Path) -> usize {
    let before = Settings::parse(path, source).unwrap();
    let after = Settings::parse(path, &std::fs::read_to_string(path).unwrap()).unwrap();
    exile_core::settings::changed_count(&before, &after)
}

fn reopen_pending(path: &std::path::Path, section: SettingsSection) -> Opened {
    open_configured(pending_store(path), section)
}

fn pending_store(path: &std::path::Path) -> SettingsStore {
    let base = Settings::parse(path, &std::fs::read_to_string(path).unwrap()).unwrap();
    SettingsStore::new(
        base,
        path.to_owned(),
        path.with_file_name("search_strings.toml"),
        |_| Ok(()),
    )
    .with_executable_dir(path.with_file_name("bin"))
}

fn record(opened: &mut Opened, field: &'static str, stroke: &str) {
    opened.click(field);
    assert!(opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes(stroke);
}

fn key_propagates(opened: &mut Opened, stroke: &'static str, is_held: bool) -> bool {
    let propagate = opened.cx.update(|window, cx| {
        window
            .dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: key(stroke),
                    is_held,
                    prefer_character_input: false,
                }),
                cx,
            )
            .propagate
    });
    opened.cx.run_until_parked_with_frame();
    propagate
}

fn assert_key_consumed(opened: &mut Opened, stroke: &'static str, is_held: bool) {
    assert!(
        !key_propagates(opened, stroke, is_held),
        "{stroke} 키가 Windows 기본 키 처리기로 전달되면 안 된다"
    );
}

const CHAT_MACRO_SETTINGS: &str = concat!(
    "[chat_macros]\ngroups = [\n",
    "  { name = '빠른 이동', commands = ['/hideout', '/guild', '/heist'] },\n",
    "  { name = '사용자', commands = ['/exit', '/dnd'] },\n]\n",
);
/// 이 PC에서 실행 중인 게임이 [`SettingsStore`]의 가이드 검사 대상을 바꾸지 않게 한다.
const NO_RUNNING_GAME: &str = "[paths]\ngame_exe_names = ['not-a-running-game.exe']\n";
const HOTKEY_RESET: &str = "settings-hotkeys-reset";
const CMD_INPUT: &str = "settings-chat-group-1-cmd-input";
const CMD_ADD: &str = "settings-chat-group-1-cmd-add";
const EXE_ADD: &str = "settings-game_exe_names-add";
const EXE_ADD_DISABLED: &str = "settings-game_exe_names-add-disabled";
const CUSTOM_TIMING_AND_MACROS: &str = concat!(
    "[timing]\ncopy_wait_ms = 170 # custom timing\n",
    "[chat_macros]\ngroups = [\n",
    "  { name = '빠른 이동', commands = ['/hideout', '/guild', '/heist'] },\n",
    "  { name = '사용자', commands = ['/afk test', '/dnd test'] },\n]\n",
);

fn assert_inline_editor(opened: &mut Opened, id: &'static str) {
    let field = opened.cx.debug_bounds(id).unwrap();
    opened.cx.update(|window, _| {
        let bounds = field.scale(window.scale_factor());
        let quads = window.painted_quads();
        let line = quads
            .iter()
            .find(|q| q.bounds == bounds && q.border_color.a > 0.)
            .expect(id);
        assert_eq!(line.border_widths.top.as_f32(), 0., "{id}");
        assert_eq!(line.corner_radii.top_left.as_f32(), 0., "{id}");
    });
}

fn settings_edit_input(opened: &mut Opened, key: SettingKey) -> Entity<TextInput> {
    opened
        .view
        .read_with(&opened.cx, |view, _| view.edit_input(key).unwrap().clone())
}

fn chat_command_input(opened: &mut Opened, group: usize) -> Entity<TextInput> {
    opened.view.read_with(&opened.cx, |view, _| {
        view.chat_command_input(group).unwrap().clone()
    })
}

fn assert_settings_button_guards(
    opened: &mut Opened,
    selector: &'static str,
    input: &Entity<TextInput>,
    assert_unchanged: impl Fn(&mut Opened),
) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    let modifiers = Modifiers::default();
    for (down, up) in [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ] {
        opened.cx.simulate_mouse_down(position, down, modifiers);
        opened.cx.simulate_mouse_up(position, up, modifiers);
        opened.cx.run_until_parked_with_frame();
        assert_unchanged(opened);
    }

    input.update_in(&mut opened.cx, |input, window, cx| {
        let text = input.text().to_owned();
        input.replace_and_mark_text_in_range(Some(0..0), "명", None, window, cx);
        assert_eq!(input.text(), format!("명{text}"));
    });
    opened.cx.run_until_parked_with_frame();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Right, modifiers);
    input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert!(input.text().starts_with('명'));
    });
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Right, modifiers);
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_text_in_range(Some(0..1), "", window, cx)
    });
    opened.cx.run_until_parked_with_frame();
    assert_unchanged(opened);
}

fn assert_composing_macro_click_adds_once(before_redraw: bool) {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click(CMD_INPUT);
    opened.cx.simulate_input("/oos");
    let position = opened.cx.debug_bounds(CMD_ADD).unwrap().center();
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    };
    let draft = opened.view.read_with(&opened.cx, |view, _| {
        view.chat_command_input(1).unwrap().clone()
    });
    opened.cx.update(|window, cx| {
        draft.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "명", None, window, cx);
        });
        if before_redraw {
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.propagate);
        }
    });
    if !before_redraw {
        opened.cx.run_until_parked_with_frame();
        assert!(opened.shows(CMD_ADD));
        opened.cx.update(|window, cx| {
            let result = window.dispatch_event(PlatformInput::MouseDown(down), cx);
            assert!(result.propagate);
        });
    }

    assert!(!draft.read_with(&opened.cx, |input, _| input.is_composing()));
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows(CMD_ADD));
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-chat-group-1-cmd-0:/exit"));
    assert!(opened.shows("settings-chat-group-1-cmd-1:/dnd"));
    assert!(opened.shows("settings-chat-group-1-cmd-2:/oos명"));
    assert!(!opened.shows("settings-chat-group-1-cmd-3:/oos명"));
    assert!(draft.read_with(&opened.cx, |input, _| input.text().is_empty()));
    assert!(!opened.shows("settings-apply-band"));
}

fn right_click(opened: &mut Opened, selector: &'static str) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Right, Modifiers::default());
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Right, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
}

fn preset_chip(kind: &str, id: &str) -> &'static str {
    match (kind, id) {
        ("map", "default") => "settings-preset-map-chip-default",
        ("map", "p1") => "settings-preset-map-chip-p1",
        ("map", "p2") => "settings-preset-map-chip-p2",
        ("betrayal", "default") => "settings-preset-betrayal-chip-default",
        ("betrayal", "p1") => "settings-preset-betrayal-chip-p1",
        ("betrayal", "p2") => "settings-preset-betrayal-chip-p2",
        _ => panic!("unknown preset chip {kind}/{id}"),
    }
}

fn open_preset_menu(opened: &mut Opened, kind: &str, id: &str) {
    right_click(opened, preset_chip(kind, id));
}

fn menu_click(opened: &mut Opened, kind: &str, id: &str, slug: &str) {
    open_preset_menu(opened, kind, id);
    opened.click(match slug {
        "duplicate" => "settings-menu-duplicate",
        "rename" => "settings-menu-rename",
        "delete" => "settings-menu-delete",
        _ => panic!("unknown menu action {slug}"),
    });
}

fn menu_hold(opened: &mut Opened, kind: &str, id: &str, slug: &str, ms: u64) {
    activate_window(&mut opened.cx);
    open_preset_menu(opened, kind, id);
    let selector = match slug {
        "reset" => "settings-menu-reset-hold",
        "delete" => "settings-menu-delete-hold",
        _ => panic!("unknown hold action {slug}"),
    };
    hold_open_menu(opened, selector, ms);
}

/// 길게 누르기는 활성 창에서만 받는다.
fn activate(opened: &mut Opened) {
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
}

fn hold_open_menu(opened: &mut Opened, selector: &'static str, ms: u64) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    let modifiers = Modifiers::default();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Left, modifiers);
    advance(opened, ms);
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, modifiers);
    opened.cx.run_until_parked_with_frame();
}

fn scroll_during_hold(opened: &mut Opened, button: &'static str, fill: &'static str, height: f32) {
    use gpui::{ScrollDelta, ScrollEvent, point, px, size};

    opened.cx.simulate_resize(size(px(1060.), px(height)));
    activate(opened);
    let scroll = |position, dy| ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        ..Default::default()
    };
    opened
        .cx
        .simulate_event(scroll(point(px(740.), px(height / 2.)), -5000.));
    opened.cx.run_until_parked_with_frame();
    let row = opened.cx.debug_bounds(button).unwrap();
    let center = row.center();
    opened.cx.simulate_event(scroll(center, 100.));
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.cx.debug_bounds(button).unwrap().contains(&center));
    opened.cx.simulate_event(scroll(center, -100.));
    opened.cx.run_until_parked_with_frame();
    assert_eq!(opened.cx.debug_bounds(button), Some(row));
    opened
        .cx
        .simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    advance(opened, 100);
    opened.cx.simulate_event(scroll(center, -100.));
    opened.cx.run_until_parked_with_frame();
    assert!(
        opened.shows(fill),
        "a wheel event at the bottom must keep the hold"
    );
    // 다시 그리기 전에 돌아와도 첫 휠 이벤트가 누르기를 취소해야 한다.
    opened.cx.update(|window, cx| {
        for dy in [100., -100.] {
            window.dispatch_event(PlatformInput::Scroll(scroll(center, dy)), cx);
        }
    });
    opened.cx.run_until_parked_with_frame();
    assert_eq!(opened.cx.debug_bounds(button), Some(row));
    assert!(!opened.shows(fill));
    advance(opened, 401);
    opened
        .cx
        .simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
}

fn close_menu(opened: &mut Opened) {
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-menu"));
}

fn open_map_overrides() -> (Opened, TempDir, PathBuf) {
    let (mut opened, dir, path) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    for chip in [
        MAP_MOD_PHYS,
        MAP_MOD_ELE,
        MAP_MOD_ELE,
        MAP_MOD_ELE,
        "map-mod-chip-less_leech_cap",
    ] {
        opened.click(chip);
    }
    (opened, dir, path)
}

const MAP_SETTINGS: &str = concat!(
    "[timing]\ncopy_wait_ms = 123 # 보존\n\n",
    "[map_info]\nenabled = true\n",
);
const MAP_MOD_COUNT_3: &str = "settings-map_info-override-count:변경한 위험도 3개";
const MAP_MOD_COUNT_0: &str = "settings-map_info-override-count:변경한 위험도 0개";
const MAP_MOD_SEARCH: &str = "settings-map_info-search";
const MAP_MOD_SEARCH_EMPTY: &str = "settings-map_info-search-empty";
const MAP_MOD_PHYS: &str = "map-mod-chip-reflect_phys";
const MAP_MOD_ELE: &str = "map-mod-chip-reflect_ele";

fn filter_map_mods(opened: &mut Opened, query: &str) {
    opened.click(MAP_MOD_SEARCH);
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    if !query.is_empty() {
        opened.commit_text(query);
    }
}

fn open_search() -> (Opened, TempDir, PathBuf) {
    open_search_with("")
}

fn open_search_with(extra: &str) -> (Opened, TempDir, PathBuf) {
    open_search_in(&mut TestAppContext::single(), extra)
}

fn open_search_in(app: &mut TestAppContext, extra: &str) -> (Opened, TempDir, PathBuf) {
    let (mut opened, dir, settings_path) =
        open_pending_in(app, DEFAULT_SETTINGS_TOML, SettingsSection::General);
    let path = settings_path.with_file_name("search_strings.toml");
    std::fs::write(
        &path,
        format!(
            r#"
[[list]]
id = "vendor"
name = "Original"

[[list.entry]]
name = "Tier"
template = "tier:{{n}}"
n = {{ start = 2, min = 1, max = 10 }}
{extra}
"#
        ),
    )
    .unwrap();
    opened.open_section("search-strings");
    opened.cx.run_until_parked_with_frame();
    (opened, dir, path)
}

fn cramp(opened: &mut Opened) -> gpui::Size<gpui::Pixels> {
    let scale = opened.cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
        window.scale_factor()
    });
    let size = gpui::size(gpui::px(1920. / scale), gpui::px(1040. / scale));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked_with_frame();
    size
}

fn scroll_page(opened: &mut Opened, size: gpui::Size<gpui::Pixels>) {
    let page = opened
        .cx
        .debug_bounds("settings-content-scrollbar")
        .unwrap();
    opened.cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(size.width * 0.5, page.top() + page.size.height * 0.1),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-5000.))),
        ..Default::default()
    });
    opened.cx.run_until_parked_with_frame();
}

fn search_input(opened: &mut Opened, id: &str) -> Entity<TextInput> {
    opened
        .view
        .read_with(&opened.cx, |view, _| view.search_input(id).unwrap().clone())
}

fn edit_search(opened: &mut Opened, id: &str, value: &str) {
    let input = search_input(opened, id);
    input.update(&mut opened.cx, |input, cx| input.set_text(value, cx));
    opened.cx.run_until_parked_with_frame();
}

fn edit_path(opened: &mut Opened, key: SettingKey, path: &str) {
    let input = opened
        .view
        .read_with(&opened.cx, |view, _| view.edit_input(key).unwrap().clone());
    input.update(&mut opened.cx, |input, cx| {
        input.set_text(path.to_owned(), cx)
    });
    opened.cx.run_until_parked_with_frame();
}

fn advance(opened: &mut Opened, ms: u64) {
    opened.cx.advance_clock(Duration::from_millis(ms));
    opened.cx.run_until_parked_with_frame();
}

fn write_guide_pack_fixture(dir: &std::path::Path) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    for file in [
        "meta.json",
        "game/names.json",
        "game/gems.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
        "guide/act-1.toml",
    ] {
        let source = if file.starts_with("guide/") {
            fixtures.join("guide/valid/act-1.toml")
        } else {
            fixtures.join("datapack-mini").join(file)
        };
        let dest = dir.join(file);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(source, dest).unwrap();
    }
}

fn assert_press_focuses_target_immediately(draw_before_platform_frame: bool) {
    use exile_core::settings::SettingKey;
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    let root_focus = opened.cx.update(|window, cx| {
        assert!(!window.is_window_active());
        window.focused(cx).unwrap()
    });
    let [source, target] = opened.view.read_with(&opened.cx, |view, _| {
        [SettingKey::CopyWaitMs, SettingKey::PasteDelayMs]
            .map(|key| view.edit_input(key).unwrap().clone())
    });
    assert_eq!(
        target.read_with(&opened.cx, |input, _| input.text().to_owned()),
        "100"
    );

    opened.click("settings-copy_wait_ms");
    source.update_in(&mut opened.cx, |input, window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
        input.replace_and_mark_text_in_range(Some(0..3), "120", None, window, cx);
    });
    let position = opened
        .cx
        .debug_bounds("settings-paste_delay_ms")
        .unwrap()
        .center();
    opened.cx.update(|window, cx| {
        let event = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        let result = window.dispatch_event(PlatformInput::MouseDown(event), cx);
        assert!(result.propagate);
        assert!(!root_focus.is_focused(window));
        assert!(target.read(cx).focus_handle(cx).is_focused(window));
        assert!(!source.read(cx).is_composing());
        if !draw_before_platform_frame {
            window.run_next_frame_callbacks(cx);
            assert!(target.read(cx).focus_handle(cx).is_focused(window));
        }
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_input("9");
    source.read_with(&opened.cx, |input, _| {
        assert_eq!(input.text(), "120");
        assert!(!input.is_composing());
    });
    opened.cx.update(|window, cx| {
        if draw_before_platform_frame {
            window.run_next_frame_callbacks(cx);
        }
        assert!(target.read(cx).focus_handle(cx).is_focused(window));
    });
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    target.read_with(&opened.cx, |input, _| {
        assert_eq!(input.text(), "1900");
        assert!(!input.is_composing());
    });
    opened.settle();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 120);
}

struct OnScreen {
    opened: Opened,
    _dir: TempDir,
    work: PhysicalRect,
    window: PhysicalRect,
    scale: f32,
}

impl OnScreen {
    fn new(app: &mut TestAppContext, font_size: u8, work: PhysicalRect) -> Self {
        let (mut opened, dir) = open_in(app, live("Gulim", font_size));
        let scale = opened.cx.update(|window, cx| {
            cx.global_mut::<Theme>().font_size = font_size;
            cx.refresh_windows();
            window.scale_factor()
        });
        let window = settings_rect(work, SettingsWindow::content_size(font_size), None);
        let mut screen = Self {
            opened,
            _dir: dir,
            work,
            window,
            scale,
        };
        screen.lay_out();
        screen
    }

    fn lay_out(&mut self) {
        self.opened.cx.simulate_resize(gpui::size(
            gpui::px(self.window.width as f32 / self.scale),
            gpui::px(self.window.height as f32 / self.scale),
        ));
        self.opened.cx.run_until_parked_with_frame();
    }

    fn button(&mut self, selector: &'static str) -> [f32; 4] {
        let bounds = self.opened.cx.debug_bounds(selector).unwrap();
        let (x, y) = (self.window.x as f32, self.window.y as f32);
        [
            x + f32::from(bounds.left()) * self.scale,
            y + f32::from(bounds.top()) * self.scale,
            x + f32::from(bounds.right()) * self.scale,
            y + f32::from(bounds.bottom()) * self.scale,
        ]
    }

    fn click(&mut self, (x, y): (f32, f32)) {
        self.opened.cx.simulate_click(
            gpui::point(
                gpui::px((x - self.window.x as f32) / self.scale),
                gpui::px((y - self.window.y as f32) / self.scale),
            ),
            Modifiers::default(),
        );
        let font_size = self
            .opened
            .settings
            .read_with(&self.opened.cx, |s, _| s.live().ui.font_size);
        let (anchor, size) = self.opened.view.update(&mut self.opened.cx, |view, _| {
            (
                view.take_size_anchor().expect("the click must hit a step"),
                SettingsWindow::content_size(font_size),
            )
        });
        let before = self.window;
        self.window = settings_rect(self.work, size, Some(before));
        self.lay_out();
        let moved = anchor.moved_origin(before, self.scale);
        self.window = settings_rect(self.work, size, Some(moved));
    }
}

fn preset_name_text(opened: &mut Opened) -> String {
    opened.cx.run_until_parked_with_frame();
    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.read_with(&opened.cx, |input, _| input.text().to_owned())
}

fn type_preset_name(opened: &mut Opened, name: &str) {
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    if !name.is_empty() {
        opened.commit_text(name);
    }
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
}

fn add_preset(opened: &mut Opened, kind: &str, name: &str) {
    opened.click(match kind {
        "map" => "settings-preset-map-new",
        "betrayal" => "settings-preset-betrayal-new",
        _ => panic!("unknown preset kind {kind}"),
    });
    type_preset_name(opened, name);
}

fn open_rune_settings() -> (Opened, TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let store = SettingsStore::new(
        Settings::parse(&path, DEFAULT_SETTINGS_TOML).unwrap(),
        path.clone(),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(store, SettingsSection::General, Game::Poe2);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(1450.)));
    opened.cx.run_until_parked_with_frame();
    opened.open_section("rune-ninja");
    opened.click("settings-rune_ninja-enabled");
    (opened, dir, path)
}
