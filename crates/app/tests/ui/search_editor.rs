use crate::activate_window;
use std::{cell::RefCell, fmt::Write as _, fs, path::PathBuf, rc::Rc, sync::Arc};

use exile_app::{
    omni::TemplateCache,
    ui::{
        SessionModel,
        settings_window::{SettingsEvent, SettingsSection, SettingsStore, SettingsWindow},
        text_input::{TextInput, TextInputClipboard},
        theme::Theme,
    },
};
use exile_core::{
    datapack::DataPack,
    detect::CaptureContext,
    game::Game,
    guide::{guide_files_in, read_guide_files},
    search_strings::{
        Condition, DEFAULT_SEARCH_STRINGS_TOML, EntryBody, LevelRange, MAX_STRING_CHARS,
        SearchStrings, default_toml,
    },
    settings::{DEFAULT_SETTINGS_TOML, Settings},
};
use gpui::{
    AppContext as _, Bounds, ClipboardItem, ClipboardKind, Entity, EntityInputHandler as _,
    FocusHandle, Focusable as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Platform as _, PlatformInput, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use tempfile::TempDir;

fn left_down(position: gpui::Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseDown(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    })
}

const SOURCE: &str = r#"# 사용자 주석
[[list]]
id = "vendor"
name = "상인"

[[list.entry]]
name = "품질"
strings = ["quality", "level"]

[[list.entry]]
name = "등급"
template = "tier:{n}"
n = { start = 2, min = 1, max = 10 }

[[list]]
id = "backup"
name = "예비"
"#;

fn long_lists() -> String {
    let mut source = String::new();
    for list in ["first", "second"] {
        writeln!(source, "[[list]]\nid = \"{list}\"\nname = \"{list}\"").unwrap();
        for index in 0..16 {
            writeln!(
                source,
                "\n[[list.entry]]\nname = \"Row {index}\"\nstrings = [\"value\"]"
            )
            .unwrap();
        }
    }
    source
}

struct Editor {
    view: Entity<SettingsWindow>,
    cx: VisualTestContext,
    root_focus: FocusHandle,
    path: PathBuf,
    _dir: TempDir,
    _leaks: crate::leak_check::LeakCheck,
}

impl Editor {
    fn open(source: Option<&str>) -> Self {
        Self::open_for_game(source, Game::Poe1)
    }

    fn open_for_game(source: Option<&str>, game: Game) -> Self {
        Self::open_with_pack(source, game, |_| {})
    }

    fn open_with_pack(
        source: Option<&str>,
        game: Game,
        prepare: impl FnOnce(&mut DataPack),
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search_strings.toml");
        if let Some(source) = source {
            fs::write(&path, source).unwrap();
        }
        let settings_path = dir.path().join("settings.toml");
        fs::write(&settings_path, DEFAULT_SETTINGS_TOML).unwrap();

        let mut app = TestAppContext::single();
        let leaks = crate::leak_check::LeakCheck::new(&app);
        app.update(|cx| {
            cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default()));
        });
        let base = Settings {
            game,
            ..Settings::default()
        };
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap();
        pack.meta.game = game;
        prepare(&mut pack);
        let pack = Arc::new(pack);
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = exile_app::slots::SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let session = app.new(|_| SessionModel {
            session: exile_app::session::Session::new(pack, guide, bank, &base).unwrap(),
            debug: Default::default(),
            force_redraw: false,
        });
        let settings =
            app.new(|_| SettingsStore::new(base, settings_path, path.clone(), |_| Ok(())));
        let (view, mut cx) = app.add_window_view(move |window, cx| {
            SettingsWindow::new(
                settings,
                session,
                Vec::new(),
                SettingsSection::SearchStrings,
                window,
                cx,
            )
        });
        cx.run_until_parked_with_frame();
        let root_focus = cx.update(|window, cx| window.focused(cx).unwrap());
        let mut editor = Self {
            view,
            cx,
            root_focus,
            path,
            _dir: dir,
            _leaks: leaks,
        };
        // 화면은 모두 접힌 채 열린다. 첫 목록의 첫 항목을 펼쳐 둔다.
        for first in ["search-list-0-entry-0", "search-list-0"] {
            if editor.shows(first) {
                editor.click(first);
                break;
            }
        }
        editor
    }

    fn open_scrollable(source: &str) -> Self {
        let editor = Self::open(Some(source));
        editor.cx.simulate_resize(gpui::size(px(800.), px(235.)));
        editor.cx.run_until_parked_with_frame();
        editor
    }

    fn click(&mut self, selector: &'static str) {
        let bounds = self.bounds(selector);
        self.cx
            .simulate_click(bounds.center(), Modifiers::default());
        self.cx.run_until_parked_with_frame();
    }

    fn click_twice_before_redraw(&mut self, selector: &'static str) {
        let position = self.bounds(selector).center();
        self.cx.update(|window, cx| {
            for _ in 0..2 {
                window.dispatch_event(left_down(position), cx);
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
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

    fn right_click(&mut self, selector: &'static str) {
        let position = self.bounds(selector).center();
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_down(position, MouseButton::Right, modifiers);
        self.cx
            .simulate_mouse_up(position, MouseButton::Right, modifiers);
        self.cx.run_until_parked_with_frame();
    }

    fn hold_menu_delete(&mut self, millis: u64) {
        self.hold("settings-menu-delete-hold", millis);
    }

    /// 길게 누르기는 활성 창에서만 받는다.
    fn hold(&mut self, selector: &'static str, millis: u64) {
        activate_window(&mut self.cx);
        self.cx.run_until_parked_with_frame();
        let position = self.bounds(selector).center();
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_down(position, MouseButton::Left, modifiers);
        self.cx
            .advance_clock(std::time::Duration::from_millis(millis));
        self.cx.run_until_parked();
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        self.cx.run_until_parked_with_frame();
    }

    fn keys(&mut self, keystrokes: &str) {
        self.cx.simulate_keystrokes(keystrokes);
        self.cx.run_until_parked_with_frame();
    }

    fn drag(&mut self, from: &'static str, to: &'static str) {
        let start = self.bounds(from).center();
        let end = self.bounds(to).center();
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_down(start, MouseButton::Left, modifiers);
        self.cx
            .simulate_mouse_move(end, MouseButton::Left, modifiers);
        self.cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        self.cx.run_until_parked_with_frame();
    }

    fn bounds(&mut self, selector: &'static str) -> Bounds<Pixels> {
        self.cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"))
    }

    fn scroll_entries(&mut self, delta: Pixels) {
        let position = self.bounds("search-entries").center();
        self.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), delta)),
            ..Default::default()
        });
        self.cx.run_until_parked_with_frame();
    }

    fn tab_from_name_to_value(&mut self, scrolled: Pixels) {
        use gpui::Focusable as _;

        activate_window(&mut self.cx);
        let name = self.input("search-entry-name");
        let value = self.input("search-value");
        name.update_in(&mut self.cx, |input, window, cx| {
            window.focus(&input.focus_handle(cx), cx);
        });
        self.cx.run_until_parked_with_frame();
        self.scroll_entries(scrolled);
        for _ in 0..10 {
            self.keys("tab");
            if value.update_in(&mut self.cx, |input, window, cx| {
                input.focus_handle(cx).is_focused(window)
            }) {
                self.cx.run_until_parked_with_frame();
                return;
            }
        }
        panic!("Tab으로 search-value에 닿지 못했습니다");
    }

    fn entries_offset(&mut self) -> Pixels {
        self.bounds("search-list-0").top() - self.bounds("search-entries").top()
    }

    fn shows(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn assert_notice_visible(&mut self, selector: &'static str) {
        let issues = self.bounds("settings-message-band");
        let notice = self.bounds(selector);
        assert!(
            notice.top() >= issues.top() && notice.bottom() <= issues.bottom(),
            "{selector} {notice:?} {issues:?}"
        );
    }

    fn input(&mut self, id: &str) -> Entity<TextInput> {
        self.view
            .read_with(&self.cx, |view, _| view.search_input(id).unwrap().clone())
    }

    fn text(&mut self, id: &str) -> String {
        self.input(id)
            .read_with(&self.cx, |input, _| input.text().to_owned())
    }

    fn clear_field(&mut self, id: &'static str) {
        self.click(id);
        self.cx.simulate_keystrokes("ctrl-a backspace");
    }

    fn replace(&mut self, id: &'static str, value: &str) {
        self.clear_field(id);
        self.cx.simulate_input(value);
        self.cx.run_until_parked_with_frame();
    }

    fn replace_search_value(&mut self, value: &str) {
        self.clear_field("search-value");
        crate::text_commit::commit_text(&mut self.cx, value);
        assert_eq!(self.text("search-value"), value);
    }

    /// 치던 글의 저장까지 끝낸다. 주석이 있는 파일의 첫 저장은 버튼을 누른다.
    fn save(&mut self) {
        self.cx.advance_clock(std::time::Duration::from_millis(500));
        self.cx.run_until_parked_with_frame();
        if self.shows("search-save") {
            self.click("search-save");
        }
    }

    fn parsed_disk(&self) -> SearchStrings {
        SearchStrings::parse(&self.path, &fs::read_to_string(&self.path).unwrap()).unwrap()
    }

    fn refresh_calibration(&mut self, templates: &TemplateCache, context: &CaptureContext) {
        let saved = self.parsed_disk();
        self.view.update(&mut self.cx, |view, cx| {
            view.update_search_calibration(&saved, templates, true, true, Some(context), cx)
        });
        self.cx.run_until_parked_with_frame();
    }

    fn clipboard_text(&self) -> Option<String> {
        self.cx
            .platform()
            .read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
    }

    fn root_is_focused(&mut self) -> bool {
        self.cx
            .update(|window, _| self.root_focus.is_focused(window))
    }
}

#[test]
fn round_trip_clears_dirty_and_format_warning() {
    let mut editor = Editor::open(Some(SOURCE));
    assert!(editor.shows("search-drops-comments"));
    assert!(!editor.shows("search-dirty"));
    let mut expected = editor.parsed_disk();
    let EntryBody::Strings(values) = &mut expected.lists[0].entries[0].body else {
        panic!("문자열 항목")
    };
    values[0] = "새 검색".into();

    editor.replace("search-value", "새 검색");
    assert!(editor.shows("search-dirty"));
    editor.save();

    assert_eq!(editor.parsed_disk(), expected);
    assert!(!editor.shows("search-save"));
    assert!(!editor.shows("search-dirty"));
    assert!(!editor.shows("search-drops-comments"));
}

#[test]
fn quick_add_creates_and_reuses_the_universal_list() {
    let mut editor = Editor::open(Some(SOURCE));
    let baseline = editor.parsed_disk();

    editor.click("search-universal-add");
    editor.cx.simulate_input("quality");
    editor.cx.run_until_parked();
    assert_eq!(editor.text("search-string-input-0"), "quality");
    assert_eq!(editor.parsed_disk(), baseline);
    editor.save();

    editor.click("search-list-0");
    editor.click("search-list-2-add");
    editor.cx.simulate_input("level");
    editor.cx.run_until_parked();
    assert_eq!(editor.text("search-string-input-0"), "level");
    editor.save();

    let saved = editor.parsed_disk();
    assert_eq!(
        &saved.lists[..baseline.lists.len()],
        baseline.lists.as_slice()
    );
    assert_eq!(saved.lists.len(), baseline.lists.len() + 1);
    let universal = saved.universal().unwrap();
    assert_eq!(universal.name, "범용");
    assert_eq!(universal.entries.len(), 2);
    for (entry, value) in universal.entries.iter().zip(["quality", "level"]) {
        assert_eq!(entry.body, EntryBody::Strings(vec![value.to_owned()]));
        assert!(entry.when.is_empty());
    }
}

#[test]
fn broken_file_displays_diagnostic_and_can_reload() {
    let broken = "[[list]]\nid = [";
    let mut editor = Editor::open(Some(broken));
    assert!(editor.shows("search-broken"));
    assert!(
        editor.shows("search-broken-message:search_strings.toml:2:7 unclosed array, expected `]`")
    );
    assert!(!editor.shows("search-save"));
    assert!(!editor.shows("search-add-list"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), broken);

    fs::write(&editor.path, SOURCE).unwrap();
    editor.click("search-reload");
    assert!(!editor.shows("search-broken"));
    assert!(editor.shows("search-save"));
    editor.click("search-list-0-entry-0");
    editor.click("search-string-0");
    assert_eq!(editor.text("search-value"), "quality");
}

#[test]
fn external_change_is_preserved_on_save_and_reloaded_on_request() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.replace("search-value", "edited");
    let external = SOURCE.replace("quality", "external");
    fs::write(&editor.path, &external).unwrap();
    editor.save();
    assert!(editor.shows("search-stale"));
    assert!(editor.shows("search-drops-comments"));
    assert!(editor.shows("search-dirty"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), external);

    editor.click("search-copy-expression-0");
    assert_eq!(editor.clipboard_text().as_deref(), Some("edited"));
    assert!(editor.shows("search-stale"));
    assert!(editor.shows("search-dirty"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), external);

    assert!(!editor.shows("search-save"));
    editor.click("search-reload");
    assert_eq!(editor.text("search-value"), "edited");
    editor.hold("search-reload", 500);
    assert_eq!(editor.text("search-value"), "external");
    assert!(!editor.shows("search-stale"));
    assert!(!editor.shows("search-dirty"));
    assert!(editor.shows("search-save"));
}

#[test]
fn page_messages_search_fields_keep_the_editor_and_numbers_fixed() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    let viewport = editor.bounds("search-entries");
    let numbers = editor.bounds("search-n-max");
    editor.replace("search-n-start", "9999999999999");
    assert!(editor.shows("search-value-issue"));
    assert_eq!(editor.bounds("search-entries"), viewport);
    assert_eq!(editor.bounds("search-n-max"), numbers);
    editor.replace("search-n-start", "2");
    editor.replace("search-value", "tier");
    assert!(editor.shows("search-value-issue"));
    assert_eq!(
        editor.bounds("input-invalid"),
        editor.bounds("search-template")
    );
    assert_eq!(editor.bounds("search-entries"), viewport);
    assert_eq!(editor.bounds("search-n-max"), numbers);
}

#[test]
fn fields_that_block_saving_are_outlined() {
    let mut editor = Editor::open(Some(SOURCE));
    assert!(!editor.shows("input-invalid"));
    editor.click("search-entry-1");
    assert!(!editor.shows("input-invalid"));
    editor.replace("search-n-start", "999");
    assert_eq!(
        editor.bounds("input-invalid"),
        editor.bounds("search-n-start")
    );
}

#[test]
fn too_long_strings_and_templates_warn_and_can_be_saved() {
    let mut editor = Editor::open(Some(SOURCE));
    let long = "가".repeat(MAX_STRING_CHARS + 1);
    editor.replace_search_value(&long);
    assert_eq!(
        editor.bounds("input-warning"),
        editor.bounds("search-value")
    );
    assert!(!editor.shows("input-invalid"));
    editor.save();

    editor.click("search-entry-1");
    assert!(!editor.shows("input-warning"));
    let template = format!("{long}{{n}}");
    editor.replace_search_value(&template);
    assert_eq!(
        editor.bounds("input-warning"),
        editor.bounds("search-template")
    );
    assert!(!editor.shows("input-invalid"));
    editor.save();

    let saved = editor.parsed_disk();
    let EntryBody::Strings(strings) = &saved.lists[0].entries[0].body else {
        panic!("문자열 항목이어야 한다");
    };
    assert!(strings.contains(&long));
    assert!(matches!(
        &saved.lists[0].entries[1].body,
        EntryBody::Template { template: saved, .. } if *saved == template
    ));
}

#[test]
fn page_messages_search_band_leaves_the_footer_and_add_buttons_usable() {
    let mut editor = Editor::open(Some(SOURCE));
    let footer = editor.bounds("search-save");
    let add = editor.bounds("search-list-0-add");
    fs::write(&editor.path, SOURCE.replace("level", "external")).unwrap();
    editor.replace("search-value", "draft");
    editor.save();
    let band = editor.bounds("settings-message-band");
    assert_eq!(editor.bounds("search-overwrite").bottom(), footer.bottom());
    assert_eq!(editor.bounds("search-list-0-add"), add);
    assert!(band.bottom() <= footer.top(), "{band:?} {footer:?}");
    editor.cx.update(|window, _| {
        let band = band.scale(window.scale_factor());
        let mut found = false;
        for quad in window.painted_quads() {
            if quad.bounds == band && quad.content_mask.bounds.bottom() >= band.bottom() {
                assert_eq!(quad.corner_radii.bottom_right.0, 0.);
                assert_eq!(quad.corner_radii.bottom_left.0, 0.);
                found = true;
            }
        }
        assert!(found);
    });
    // 띠가 없을 때에도 바닥줄 아래에 빈 자리를 남기지 않는다.
    let window = editor.cx.update(|window, _| window.viewport_size());
    assert!(
        window.height - footer.bottom() < gpui::px(20.),
        "{footer:?}"
    );
}

#[test]
fn page_messages_search_last_row_scrolls_above_the_band() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    for _ in 0..4 {
        editor.click("search-add-condition");
    }
    fs::write(&editor.path, SOURCE.replace("level", "external")).unwrap();
    editor.replace("search-entry-name", "초안");
    editor.save();
    editor.cx.simulate_resize(gpui::size(px(780.), px(360.)));
    editor.cx.run_until_parked_with_frame();
    let top = editor.bounds("settings-message-band").top();
    let position = editor.bounds("search-entries").center();
    let scroll = |editor: &mut Editor, by: f32| {
        editor.cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by))),
            ..Default::default()
        });
        editor.cx.run_until_parked_with_frame();
    };
    // 조건을 더하면 끝으로 스크롤되므로 위로 올려 끝 줄이 띠 아래에 있는 것부터 확인한다.
    scroll(&mut editor, 10000.);
    assert!(editor.bounds("search-condition-3").bottom() > top);
    scroll(&mut editor, -10000.);
    let last = editor.bounds("search-condition-3");
    let band = editor.bounds("settings-message-band");
    assert!(last.bottom() <= band.top(), "{last:?} {band:?}");
}

#[test]
fn the_stale_notice_is_visible_over_duplicate_warnings() {
    let source = SOURCE.replace(r#"["quality", "level"]"#, r#"["a", "a", "a", "a"]"#);
    let mut editor = Editor::open(Some(&source));
    editor.replace("search-entry-name", "초안");
    let editor_bounds = editor.bounds("search-entries");
    fs::write(&editor.path, SOURCE).unwrap();
    editor.save();
    editor.assert_notice_visible("search-stale");
    assert_eq!(editor.bounds("search-entries"), editor_bounds);
    assert_eq!(editor.text("search-entry-name"), "초안");
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);
}

#[test]
fn a_stale_file_is_overwritten_by_one_click_and_reloaded_by_a_hold() {
    let mut editor = Editor::open(Some(SOURCE));
    let mut expected = editor.parsed_disk();
    assert!(!editor.shows("search-overwrite"));
    editor.replace("search-value", "draft");
    let external = SOURCE.replace("quality", "external");
    fs::write(&editor.path, &external).unwrap();
    editor.save();
    assert!(editor.shows("search-stale"));

    // 다시 읽으면 고친 것이 사라지므로 한 번 누르거나 일찍 떼면 그대로다.
    editor.click("search-reload");
    editor.hold("search-reload", 499);
    assert_eq!(editor.text("search-value"), "draft");
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), external);

    editor.click("search-overwrite");
    expected.lists[0].entries[0].body = EntryBody::Strings(vec!["draft".into(), "level".into()]);
    assert_eq!(editor.parsed_disk(), expected);
    assert!(!editor.shows("search-overwrite"));
    assert!(!editor.shows("search-stale"));
    assert!(!editor.shows("search-dirty"));
}

#[test]
fn mixed_mouse_buttons_do_not_confirm_stale_overwrite() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.replace("search-value", "local draft");
    let external = SOURCE.replace("quality", "external");
    fs::write(&editor.path, &external).unwrap();
    editor.save();
    assert!(editor.shows("search-stale"));

    let position = editor.cx.debug_bounds("search-overwrite").unwrap().center();
    let modifiers = Modifiers::default();
    editor
        .cx
        .simulate_mouse_down(position, MouseButton::Left, modifiers);
    editor
        .cx
        .simulate_mouse_up(position, MouseButton::Right, modifiers);
    editor.cx.run_until_parked_with_frame();
    assert_eq!(fs::read(&editor.path).unwrap(), external.as_bytes());
    assert!(editor.shows("search-overwrite"));

    editor.click("search-overwrite");
    assert!(!editor.shows("search-save"));
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["local draft".into(), "level".into()]),
    );
}

#[test]
fn closing_requires_confirmation_when_only_the_add_list_form_has_text() {
    let mut editor = Editor::open(Some(SOURCE));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    editor.cx.update(|_, cx| {
        // 게임 설정 파일이 있는 PC에서만 오는 이벤트라 기록하지 않는다.
        cx.subscribe(&editor.view, move |_, event: &SettingsEvent, _| {
            if !matches!(event, SettingsEvent::GameKeysRead { .. }) {
                sink.borrow_mut().push(event.clone());
            }
        })
        .detach();
    });
    editor.click("search-add-list");
    editor.replace("search-new-id", "custom");
    editor.replace("search-new-name", "New list");
    assert!(!editor.shows("search-dirty"));

    editor.click("settings-close");
    assert!(editor.shows("settings-close-warning"));
    assert!(events.borrow().is_empty());
    assert_eq!(editor.text("search-new-id"), "custom");
    assert_eq!(editor.text("search-new-name"), "New list");

    editor.click("settings-close");
    assert!(editor.shows("settings-close-warning"));
    assert!(events.borrow().is_empty());
    editor.click("settings-close-discard");
    assert_eq!(events.borrow().as_slice(), [SettingsEvent::Close]);
    assert_eq!(fs::read(&editor.path).unwrap(), SOURCE.as_bytes());
}

#[test]
fn reloading_needs_a_hold_when_only_the_add_list_form_has_text() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-add-list");
    editor.replace("search-new-id", "custom");
    editor.replace("search-new-name", "New list");
    assert!(!editor.shows("search-dirty"));
    editor.save();
    assert_eq!(fs::read(&editor.path).unwrap(), SOURCE.as_bytes());

    editor.click("search-reload");
    assert_eq!(editor.text("search-new-id"), "custom");
    assert_eq!(editor.text("search-new-name"), "New list");

    editor.hold("search-reload", 500);
    assert!(!editor.shows("search-new-id"));
    assert!(!editor.shows("search-new-name"));
    assert_eq!(editor.text("search-new-id"), "");
    assert_eq!(editor.text("search-new-name"), "");
}

#[test]
fn advanced_calibration_summary_distinguishes_pending_and_empty_status() {
    let mut editor = Editor::open(Some(SOURCE));
    crate::settings_window::navigation::open_section(&mut editor.cx, "advanced");
    assert!(editor.shows("settings-calibration-summary:정규식에서 확인"));

    let view = editor.view.clone();
    view.update(&mut editor.cx, |view, cx| {
        view.update_search_calibration(
            &SearchStrings::parse(&editor.path, "").unwrap(),
            &Default::default(),
            false,
            false,
            None,
            cx,
        );
    });
    editor.cx.run_until_parked_with_frame();
    assert!(editor.shows("settings-calibration-summary:보정 대상 없음"));

    let saved = editor.parsed_disk();
    view.update(&mut editor.cx, |view, cx| {
        view.update_search_calibration(&saved, &Default::default(), true, true, None, cx);
    });
    editor.cx.run_until_parked_with_frame();
    assert!(editor.shows("settings-calibration-summary:보정 완료 0/2"));
}

#[test]
fn restart_apply_waits_until_search_changes_are_saved_or_reverted() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.cx.simulate_resize(gpui::size(px(780.), px(620.)));
    editor.cx.run_until_parked_with_frame();
    crate::settings_window::navigation::open_section(&mut editor.cx, "advanced");
    editor.replace("settings-datapack_dir", "test-pack");
    assert!(editor.shows("settings-apply"));
    editor.click("settings-open-search-calibration");

    let key = editor.bounds("settings-universal");
    let editor_bounds = editor.bounds("search-editor");
    let search_save = editor.bounds("search-save");
    let apply = editor.bounds("settings-apply");
    assert!(editor_bounds.contains(&key.center()));
    assert!(editor_bounds.bottom() <= search_save.top());
    // 적용 띠는 바닥줄을 가리지 않게 편집 칸 위에 겹쳐 있다.
    assert!(apply.bottom() <= search_save.top());
    assert!(search_save.bottom() <= px(620.));

    for (value, action) in [("discard", "search-revert"), ("saved", "search-save")] {
        editor.replace("search-value", value);
        assert!(editor.shows("settings-apply-search-dirty"));
        assert!(editor.shows("settings-apply-disabled"));
        editor.click("settings-apply-disabled");
        assert_eq!(
            fs::read_to_string(editor.path.with_file_name("settings.toml")).unwrap(),
            DEFAULT_SETTINGS_TOML
        );
        editor.hold(action, 500);
        assert!(!editor.shows("settings-apply-search-dirty"));
        assert!(editor.shows("settings-apply"));
    }
}

#[test]
fn reverting_unsaved_edits_needs_a_hold() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.replace("search-value", "edited");
    assert!(editor.shows("search-dirty"));
    editor.click("search-revert");
    assert_eq!(editor.text("search-value"), "edited");
    editor.hold("search-revert", 499);
    assert_eq!(editor.text("search-value"), "edited");
    editor.hold("search-revert", 500);
    assert_eq!(editor.text("search-value"), "quality");
    assert!(!editor.shows("search-dirty"));

    // 이미 저장한 편집은 한 번에 되돌린다.
    let mut editor = Editor::open(Some(&formatted()));
    editor.replace("search-value", "edited");
    editor.save();
    assert!(!editor.shows("search-dirty"));
    editor.click("search-revert");
    assert_eq!(editor.text("search-value"), "quality");
}

#[test]
fn reverting_a_hidden_add_list_draft_unblocks_settings_apply() {
    let mut editor = Editor::open(Some(SOURCE));
    crate::settings_window::navigation::open_section(&mut editor.cx, "advanced");
    editor.replace("settings-datapack_dir", "test-pack");
    crate::settings_window::navigation::open_section(&mut editor.cx, "search-strings");
    editor.click("search-add-list");
    editor.replace("search-new-id", "custom");
    editor.click("search-list-1");
    assert!(!editor.shows("search-new-id"));
    assert!(editor.shows("settings-apply-disabled"));

    editor.hold("search-revert", 500);
    assert!(editor.shows("settings-apply"));
    editor.click("search-add-list");
    assert_eq!(editor.text("search-new-id"), "");
}

#[test]
fn save_button_commits_preedit_before_saving() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-value");
    let input = editor.input("search-value");
    input.update_in(&mut editor.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..7), "검", None, window, cx);
    });
    editor.cx.run_until_parked_with_frame();
    assert!(editor.shows("search-dirty"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);
    editor.click("search-save");
    assert!(!input.read_with(&editor.cx, |input, _| input.is_composing()));
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["검".into(), "level".into()])
    );
    assert!(!editor.shows("search-save"));
}

#[test]
fn quick_add_preserves_preedit_when_switching_lists() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-value");
    let input = editor.input("search-value");
    input.update_in(&mut editor.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..7), "검색", None, window, cx);
    });
    editor.cx.run_until_parked_with_frame();
    editor.click("search-universal-add");
    assert!(!input.read_with(&editor.cx, |input, _| input.is_composing()));
    editor.cx.simulate_input("universal");
    editor.cx.run_until_parked();
    editor.save();
    let saved = editor.parsed_disk();
    assert_eq!(
        saved.lists[0].entries[0].body,
        EntryBody::Strings(vec!["검색".into(), "level".into()])
    );
    assert_eq!(
        saved.universal().unwrap().entries[0].body,
        EntryBody::Strings(vec!["universal".into()])
    );
}

#[test]
fn new_list_preedit_stays_in_the_form_until_added() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-add-list");
    editor.replace("search-new-id", "custom");
    editor.click("search-new-name");
    let input = editor.input("search-new-name");
    input.update_in(&mut editor.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "새 목록", None, window, cx);
    });
    editor.cx.run_until_parked_with_frame();

    // 다른 항목을 더해도 적던 폼은 숨기기만 한다.
    editor.click("search-universal-add");
    assert!(!input.read_with(&editor.cx, |input, _| input.is_composing()));
    assert!(!editor.shows("search-new-id"));
    assert_eq!(editor.text("search-value"), "");
    editor.click("search-add-list");
    assert_eq!(editor.text("search-new-id"), "custom");
    assert_eq!(editor.text("search-new-name"), "새 목록");
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);

    editor.click("search-add-list-submit");
    assert!(!editor.shows("search-new-id"));
    editor.save();
    let saved = editor.parsed_disk();
    assert_eq!(saved.universal().unwrap().entries.len(), 1);
    let added = saved.lists.last().unwrap();
    assert_eq!(added.id, "custom");
    assert_eq!(added.name, "새 목록");
}

#[test]
fn search_composition_survives_tab_navigation_and_global_revert() {
    let mut editor = Editor::open(Some(SOURCE));
    crate::settings_window::navigation::open_section(&mut editor.cx, "advanced");
    editor.replace("settings-datapack_dir", "test-pack");
    crate::settings_window::navigation::open_section(&mut editor.cx, "search-strings");
    editor.click("search-value");
    let input = editor.input("search-value");
    for selector in ["settings-section-advanced", "settings-revert"] {
        input.update_in(&mut editor.cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(Some(0..7), "검", None, window, cx);
        });
        editor.cx.run_until_parked_with_frame();
        editor.click(selector);
        assert!(!input.read_with(&editor.cx, |input, _| input.is_composing()));
        if selector == "settings-section-advanced" {
            assert!(!editor.shows("search-editor"));
            assert!(editor.shows("settings-apply-band"));
            crate::settings_window::navigation::open_section(&mut editor.cx, "search-strings");
        } else {
            assert!(!editor.shows("settings-apply-band"));
        }
        assert!(editor.shows("search-editor"));
        assert_eq!(editor.text("search-value"), "검");
    }
    editor.save();
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["검".into(), "level".into()])
    );
}

#[test]
fn composition_transfers_mouse_focus_directly() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-value");
    let source = editor.input("search-value");
    let target = editor.input("search-entry-name");
    source.update_in(&mut editor.cx, |input, window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
        input.replace_and_mark_text_in_range(Some(0..7), "검색", None, window, cx);
    });
    let position = editor
        .cx
        .debug_bounds("search-entry-name")
        .unwrap()
        .center();
    editor.cx.update(|window, cx| {
        assert!(!window.is_window_active());
        window.dispatch_event(left_down(position), cx);
        assert!(!editor.root_focus.is_focused(window));
        assert!(target.read(cx).focus_handle(cx).is_focused(window));
        assert!(!source.read(cx).is_composing());
    });
    editor.cx.run_until_parked();
    editor.cx.simulate_input("9");
    editor.cx.update(|window, cx| {
        window.run_next_frame_callbacks(cx);
        assert!(!editor.root_focus.is_focused(window));
        assert!(target.read(cx).focus_handle(cx).is_focused(window));
        assert!(!source.read(cx).is_composing());
    });
    editor
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    assert_eq!(editor.text("search-entry-name"), "품질9");
    assert_eq!(editor.text("search-value"), "검색");
    assert!(editor.shows("search-dirty"));
}

#[test]
fn hiding_focused_number_or_add_form_moves_focus_to_root() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.click("search-n-start");
    let start = editor.input("search-n-start");
    editor
        .cx
        .update(|window, cx| assert!(start.read(cx).focus_handle(cx).is_focused(window)));

    editor.click("search-entry-0");
    assert!(!editor.shows("search-n-start"));
    assert!(editor.root_is_focused());
    assert!(
        editor
            .view
            .read_with(&editor.cx, |view, _| view.rendered_text_input().is_none())
    );
    editor.click("search-add-list");
    editor.click("search-new-id");
    editor.click("search-add-list-cancel");
    assert!(!editor.shows("search-new-id"));
    assert!(editor.root_is_focused());
}

#[test]
fn raw_number_error_blocks_save_and_revert_restores_numbers() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.replace("search-n-start", "9999999999999");
    editor.replace("search-entry-name", "새 이름");
    editor.click("search-entry-0");
    editor.click("search-list-1");
    editor.click("search-list-0-add");
    editor.right_click("search-entry-1");
    assert!(editor.shows("settings-menu-duplicate-disabled"));
    editor.keys("escape");
    assert!(!editor.shows("settings-menu"));
    assert_eq!(editor.text("search-n-start"), "9999999999999");
    assert_eq!(editor.text("search-entry-name"), "새 이름");
    assert!(!editor.shows("search-entry-2"));
    assert!(editor.shows("search-value-issue"));
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);

    editor.hold("search-revert", 500);
    assert_eq!(editor.text("search-n-start"), "2");
    assert!(!editor.shows("search-value-issue"));
    assert!(!editor.shows("search-dirty"));

    editor.replace("search-n-start", "3");
    editor.replace("search-value", "tier");
    assert!(editor.shows("search-value-issue"));
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);
    editor.replace("search-value", "min:{n}");
    editor.save();
    let EntryBody::Template { template, n } = &editor.parsed_disk().lists[0].entries[1].body else {
        panic!("숫자 항목")
    };
    assert_eq!(template, "min:{n}");
    assert_eq!(n.start, 3);
}

#[test]
fn wheel_hint_shows_only_where_the_wheel_moves() {
    let two = r#"["quality", "level"]"#;
    let one = SOURCE.replace(two, r#"["quality"]"#);
    let blanks = SOURCE.replace(two, r#"["a", " ", "b"]"#);
    for (source, order, wheel) in [
        (SOURCE.to_owned(), "search-order:1 → 2", true),
        (blanks, "search-value-issue", false),
        // 문자열이 하나여도 목록 안에서는 다음 항목으로 넘어간다. 범용은 항목 안에서만 돈다.
        (one.clone(), "search-order:", true),
        (one.replace("vendor", "universal"), "search-order:", false),
        (
            SOURCE.replace("vendor", "universal"),
            "search-order:1 → 2",
            true,
        ),
        (SOURCE.replace(two, r#"[""]"#), "search-order:", false),
    ] {
        let mut editor = Editor::open(Some(&source));
        assert!(editor.shows(order), "{order}");
        assert_eq!(editor.shows("search-wheel-hint"), wheel, "{order}");
    }
}

/// 오늘 쓰는 모양의 파일. 범용이 가운데에 있고 꺼 둔 목록, 빈 항목, 숫자, 조건이 모두 있다.
const TODAY: &str = r#"[[list]]
id = "vendor"
name = "상인"
[[list.entry]]
name = "이동 속도"
strings = ["movement speed", " ", "\"이동 속도\""]
[[list.entry]]
name = "빈 항목"
strings = [""]
[[list.entry]]
name = "저항"
template = "저항 {n}%"
n = { start = 30, min = 10, max = 45 }
[[list.entry.when]]
town = ["숲 야영지"]
level = { min = 1, max = 21 }
[[list]]
id = "universal"
name = "내 범용"
[[list.entry]]
name = "자주 쓰는 것"
strings = ["life", "mana"]
[[list]]
id = "maps"
name = "지도"
enabled = false
[[list.entry]]
name = "위험"
strings = ["danger"]
[[list]]
id = "flasks"
name = "플라스크"
"#;

#[test]
fn universal_shows_first_without_moving_anything_in_todays_file() {
    let mut editor = Editor::open(Some(TODAY));
    let mut expected = editor.parsed_disk();
    let top = |editor: &mut Editor, row| editor.bounds(row).top();
    let universal = top(&mut editor, "search-list-1");
    assert!(universal < top(&mut editor, "search-list-0"));
    assert!(universal < top(&mut editor, "search-list-1-entry-0"));
    assert!(top(&mut editor, "search-list-1-entry-0") < top(&mut editor, "search-list-0"));
    assert!(top(&mut editor, "search-entry-2") < top(&mut editor, "search-list-2"));
    assert!(top(&mut editor, "search-list-2") < top(&mut editor, "search-list-3"));

    // 고른 것만으로는 아무것도 바뀌지 않는다.
    for row in ["search-list-1", "search-list-2", "search-list-0"] {
        editor.click(row);
    }
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), TODAY);

    editor.click("search-list-1");
    editor.replace("search-list-name", "새 이름");
    editor.save();
    expected.lists[1].name = "새 이름".into();
    assert_eq!(editor.parsed_disk(), expected);
}

#[test]
fn universal_cannot_be_moved_or_deleted_and_other_lists_step_over_it() {
    let mut editor = Editor::open(Some(TODAY));
    let ids = |editor: &mut Editor| {
        editor.save();
        let mut ids: Vec<_> = editor
            .parsed_disk()
            .lists
            .into_iter()
            .map(|list| list.id)
            .collect();
        ids.retain(|id| id != "universal");
        ids.join(" ")
    };
    editor.click("search-list-1");
    editor.drag("search-list-1", "search-list-0");
    for key in ["alt-up", "alt-down"] {
        editor.keys(key);
    }
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), TODAY);
    // 다른 목록을 범용 위에 놓아도 그대로다.
    editor.drag("search-list-0", "search-list-1");
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), TODAY);
    editor.right_click("search-list-1");
    assert!(editor.shows("settings-menu-delete-disabled"));
    editor.keys("escape");

    // 파일에서 범용이 사이에 있어도 보이는 이웃과 한 번에 자리를 바꾼다.
    editor.click("search-list-0");
    editor.keys("alt-down");
    assert_eq!(ids(&mut editor), "maps vendor flasks");
    editor.keys("alt-up");
    assert_eq!(ids(&mut editor), "vendor maps flasks");
    editor.keys("alt-up");
    assert_eq!(ids(&mut editor), "vendor maps flasks");
    let mut lists = editor.parsed_disk().lists;
    let mut expected = SearchStrings::parse(&editor.path, TODAY).unwrap().lists;
    for lists in [&mut lists, &mut expected] {
        lists.sort_by(|a, b| a.id.cmp(&b.id));
    }
    assert_eq!(lists, expected);
}

#[test]
fn each_list_adds_to_itself() {
    let mut editor = Editor::open(Some(TODAY));
    let mut expected = editor.parsed_disk();
    for (add, list) in [("search-list-3-add", 3), ("search-list-1-add", 1)] {
        editor.click(add);
        editor.save();
        let saved = editor.parsed_disk();
        let entry = saved.lists[list].entries.last().unwrap().clone();
        assert_eq!(entry.body, EntryBody::Strings(vec![String::new()]), "{add}");
        expected.lists[list].entries.push(entry);
        assert_eq!(saved, expected, "{add}");
    }
}

#[test]
fn a_dimmed_list_and_item_still_open_for_editing() {
    let mut editor = Editor::open(Some(TODAY));
    editor.click("search-entry-1");
    assert_eq!(editor.text("search-entry-name"), "빈 항목");
    editor.click("search-list-2");
    editor.click("search-list-2-enabled");
    editor.save();
    let mut expected = SearchStrings::parse(&editor.path, TODAY).unwrap();
    expected.lists[2].enabled = true;
    assert_eq!(editor.parsed_disk(), expected);
}

#[test]
fn condition_row_says_always_only_without_conditions() {
    let mut editor = Editor::open(Some(TODAY));
    assert!(editor.shows("search-always"));
    let add = editor.bounds("search-add-condition");
    editor.click("search-entry-2");
    assert!(!editor.shows("search-always"));
    assert!(editor.shows("search-condition-0"));
    assert_eq!(editor.bounds("search-add-condition").right(), add.right());
    editor.click("search-list-1-entry-0");
    assert!(
        !editor.shows("search-add-condition"),
        "범용에는 조건이 없다"
    );
}

#[test]
fn copy_icon_copies_its_own_string_without_moving_the_cursor() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-string-0");
    assert!(!editor.shows("search-dirty"));
    // 커서를 둔 줄이 아니라 누른 줄을 복사하고, 커서는 그대로 둔다.
    editor.click("search-copy-expression-1");

    assert_eq!(editor.clipboard_text().as_deref(), Some("level"));
    let first = editor.input("search-string-input-0");
    editor
        .cx
        .update(|window, cx| assert!(first.read(cx).focus_handle(cx).is_focused(window)));
    let copied = "search-copy-expression-copied";
    assert!(editor.shows(copied));
    editor.click("search-string-1");
    assert!(!editor.shows(copied));
    assert_eq!(editor.clipboard_text().as_deref(), Some("level"));
    assert!(!editor.shows("search-dirty"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);
}

#[test]
fn copy_expression_reports_background_failure_until_a_successful_retry() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("sentinel".into()),
    );
    let (release, gate) = async_channel::bounded(1);
    let (started, attempts) = async_channel::unbounded();
    let (written, writes) = async_channel::unbounded();
    editor.cx.update(|_, cx| {
        cx.set_global(TextInputClipboard::new(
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

    let error = "search-copy-expression-error";
    let copied = "search-copy-expression-copied";
    let copy = "search-copy-expression-0";
    let button_size = editor.cx.debug_bounds(copy).unwrap().size;
    assert!(!editor.shows(error));
    assert!(!editor.shows(copied));
    assert!(!editor.shows("search-dirty"));
    assert!(!editor.shows("search-next-issue"));
    for succeeds in [false, true] {
        editor.click(copy);
        attempts.try_recv().unwrap();
        assert!(!editor.shows(copied));
        assert!(writes.is_empty());
        assert_eq!(editor.clipboard_text().as_deref(), Some("sentinel"));
        release.try_send(succeeds).unwrap();
        editor.cx.run_until_parked_with_frame();
        assert_eq!(editor.shows(error), !succeeds);
        assert_eq!(editor.shows(copied), succeeds);
        assert_eq!(editor.cx.debug_bounds(copy).unwrap().size, button_size);
        assert!(!editor.shows("search-save-error"));
        assert!(!editor.shows("search-dirty"));
        assert!(!editor.shows("search-next-issue"));
        if !succeeds {
            assert!(writes.is_empty());
        }
    }
    assert_eq!(writes.try_recv().unwrap(), "tier:2");

    editor.click("search-entry-0");
    assert_eq!(editor.text("search-entry-name"), "품질");
    assert!(!editor.shows(copied));

    editor.click("search-entry-1");
    editor.click(copy);
    attempts.try_recv().unwrap();
    editor.drag("search-entry-close", "search-entry-0");
    assert_eq!(editor.text("search-entry-name"), "등급");
    assert!(editor.shows("search-dirty"));
    release.try_send(true).unwrap();
    editor.cx.run_until_parked_with_frame();
    assert_eq!(writes.try_recv().unwrap(), "tier:2");
    assert!(!editor.shows(copied));
    assert!(!editor.shows(error));

    editor.click(copy);
    attempts.try_recv().unwrap();
    assert!(!editor.shows(copied));
    editor.replace("search-value", "바뀐:{n}");
    release.try_send(true).unwrap();
    editor.cx.run_until_parked_with_frame();
    assert_eq!(writes.try_recv().unwrap(), "tier:2");
    assert!(!editor.shows(copied));
    assert!(!editor.shows(error));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);
}

#[test]
fn copy_expression_expands_the_draft_template_and_keeps_focus() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.replace("search-value", "등급:{n} 이상");
    editor.replace("search-n-start", "7");
    assert!(editor.shows("search-dirty"));
    let start = editor.input("search-n-start");
    editor.click("search-copy-expression-0");

    assert_eq!(editor.clipboard_text().as_deref(), Some("등급:7 이상"));
    editor
        .cx
        .update(|window, cx| assert!(start.read(cx).focus_handle(cx).is_focused(window)));
    assert!(editor.shows("search-dirty"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), SOURCE);
}

#[test]
fn copy_expression_is_disabled_without_a_renderable_value() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("기존".into()),
    );
    let disabled = "search-copy-expression-0-disabled";

    editor.click("search-entry-1");
    for start in ["0", "9999999999999"] {
        editor.replace("search-n-start", start);
        editor.click(disabled);
        assert_eq!(editor.clipboard_text().as_deref(), Some("기존"));
    }
    editor.replace("search-n-start", "2");
    for template in ["tier", "{n}:{n}"] {
        editor.replace("search-value", template);
        editor.click(disabled);
        assert_eq!(editor.clipboard_text().as_deref(), Some("기존"));
    }

    editor.click("search-entry-0");
    editor.click("search-add-string");
    let disabled = "search-copy-expression-2-disabled";
    editor.click(disabled);
    assert_eq!(editor.clipboard_text().as_deref(), Some("기존"));
    editor.replace_search_value(&"가".repeat(MAX_STRING_CHARS + 1));
    editor.click(disabled);
    assert_eq!(editor.clipboard_text().as_deref(), Some("기존"));

    editor.click("search-list-1");
    assert!(!editor.shows("search-copy-expression-0"));
    assert_eq!(editor.clipboard_text().as_deref(), Some("기존"));
}

#[test]
fn copy_expression_ignores_non_left_clicks_and_commits_preedit() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("기존".into()),
    );
    editor.click("search-value");
    let input = editor.input("search-value");
    let position = editor
        .cx
        .debug_bounds("search-copy-expression-0")
        .unwrap()
        .center();
    let modifiers = Modifiers::default();
    for button in [MouseButton::Right, MouseButton::Left] {
        editor.cx.simulate_mouse_down(position, button, modifiers);
        editor
            .cx
            .simulate_mouse_up(position, MouseButton::Right, modifiers);
        assert_eq!(editor.clipboard_text().as_deref(), Some("기존"));
    }

    editor.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            assert!(input.focus_handle(cx).is_focused(window));
            input.replace_and_mark_text_in_range(Some(0..7), "검", None, window, cx);
        });
        window.dispatch_event(left_down(position), cx);
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
    });
    editor
        .cx
        .simulate_mouse_up(position, MouseButton::Left, modifiers);
    assert!(!input.read_with(&editor.cx, |input, _| input.is_composing()));
    assert_eq!(editor.clipboard_text().as_deref(), Some("검"));
}

#[test]
fn control_characters_render_read_only_and_survive_other_edits() {
    let source = SOURCE
        .replace(
            r#"strings = ["quality", "level"]"#,
            r#"strings = ["a\nb", "ok"]"#,
        )
        .replace("상인", r"상\t인")
        .replace("품질", r"품\r질")
        .replace("tier:{n}", r"tier:\t{n}");
    let mut editor = Editor::open(Some(&source));
    editor.click("search-list-0");
    assert!(editor.shows("search-list-name-read-only"));
    assert!(!editor.shows("search-list-name"));
    editor.click("search-entry-0");
    editor.click("search-string-0");
    for (preview, input) in [
        ("search-entry-name-read-only", "search-entry-name"),
        ("search-string-input-0-read-only", "search-string-input-0"),
    ] {
        assert!(editor.shows(preview));
        assert!(!editor.shows(input));
    }
    editor.click("search-entry-1");
    assert!(editor.shows("search-value-read-only"));
    assert!(!editor.shows("search-value"));
    editor.click("search-entry-0");
    editor.click("search-string-1");
    editor.replace("search-value", "ok2");
    editor.click("search-string-0");
    assert!(editor.root_is_focused());
    assert!(editor.shows("search-string-input-1"));
    editor.save();

    let mut expected = SearchStrings::parse(&editor.path, &source).unwrap();
    expected.lists[0].entries[0].body = EntryBody::Strings(vec!["a\nb".into(), "ok2".into()]);
    assert_eq!(editor.parsed_disk(), expected);
}

#[test]
fn dragging_a_row_moves_it_and_keeps_the_selection() {
    let mut editor = Editor::open(Some(SOURCE));
    assert_eq!(editor.text("search-entry-name"), "품질");
    editor.drag("search-entry-1", "search-entry-0");
    assert_eq!(editor.text("search-entry-name"), "품질");
    editor.drag("search-list-1", "search-list-0");
    assert_eq!(editor.text("search-list-name"), "상인");
    editor.save();

    let parsed = editor.parsed_disk();
    assert_eq!(parsed.lists[0].id, "backup");
    assert_eq!(parsed.lists[1].entries[0].name, "등급");
    assert_eq!(parsed.lists[1].entries[1].name, "품질");
}

#[test]
fn dragging_a_string_number_reorders_but_selecting_text_does_not() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.drag("search-string-input-0", "search-string-input-1");
    assert_eq!(editor.text("search-string-input-0"), "quality");
    editor.drag("search-string-0", "search-string-1");
    editor.save();
    assert_eq!(strings_on_disk(&editor, 0, 0), ["level", "quality"]);
}

#[test]
fn the_string_count_is_a_drag_target() {
    let mut editor = Editor::open(Some(SOURCE));
    let count = editor.bounds("search-string-count-0").center();
    editor
        .cx
        .simulate_mouse_move(count, None, Modifiers::default());
    editor.cx.run_until_parked_with_frame();
    editor.cx.update(|window, cx| {
        let hover = gpui::Background::from(cx.global::<Theme>().colors.settings_control_hover);
        assert!(window.painted_quads().iter().any(
            |q| q.background == hover && q.bounds.contains(&count.scale(window.scale_factor()))
        ));
    });
    editor.drag("search-string-count-0", "search-string-count-1");
    editor.save();
    assert_eq!(strings_on_disk(&editor, 0, 0), ["level", "quality"]);
}

#[test]
fn keyboard_reorder_is_ignored_during_a_row_drag() {
    let source = SOURCE.replace(
        "[[list]]\nid = \"backup\"",
        "[[list.entry]]\nname = \"Third\"\nstrings = [\"third\"]\n\n[[list]]\nid = \"backup\"",
    );
    let mut editor = Editor::open(Some(&source));
    let mut expected = editor.parsed_disk();
    editor.click("search-entry-0");
    let start = editor.bounds("search-entry-close").center();
    let middle = editor.bounds("search-entry-1").center();
    let modifiers = Modifiers::default();
    editor
        .cx
        .simulate_mouse_down(start, MouseButton::Left, modifiers);
    editor
        .cx
        .simulate_mouse_move(middle, MouseButton::Left, modifiers);
    editor.cx.update(|_, cx| assert!(cx.has_active_drag()));
    editor.keys("alt-down");
    assert!(!editor.shows("search-dirty"));

    let end = editor.bounds("search-entry-2").center();
    editor
        .cx
        .simulate_mouse_move(end, MouseButton::Left, modifiers);
    editor
        .cx
        .simulate_mouse_up(end, MouseButton::Left, modifiers);
    editor.cx.run_until_parked();
    editor.save();

    expected.lists[0].entries.rotate_left(1);
    assert_eq!(editor.parsed_disk(), expected);
}

#[test]
fn added_entry_becomes_the_keyboard_reorder_target() {
    let source = format!("{SOURCE}\n[[list.entry]]\nname = \"Existing\"\nstrings = [\"value\"]\n");
    let mut editor = Editor::open(Some(&source));
    editor.click("search-list-1");
    editor.click("search-list-1-add");
    editor.replace("search-entry-name", "New");
    editor.keys("alt-up");
    editor.save();

    let parsed = editor.parsed_disk();
    assert_eq!(parsed.lists[0].id, "vendor");
    assert_eq!(parsed.lists[1].id, "backup");
    assert_eq!(parsed.lists[1].entries[0].name, "New");
    assert_eq!(parsed.lists[1].entries[1].name, "Existing");
}

#[test]
fn deleting_the_last_string_twice_before_redraw_keeps_the_other_strings() {
    let source = SOURCE.replace("\"level\"", "\"level\", \"extra\"");
    let mut editor = Editor::open(Some(&source));
    editor.click_twice_before_redraw("search-string-2-delete");

    assert_eq!(editor.text("search-string-input-0"), "quality");
    assert_eq!(editor.text("search-string-input-1"), "level");
    assert!(!editor.shows("search-string-input-2"));
    editor.save();
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["quality".into(), "level".into()])
    );
}

#[test]
fn deleting_the_middle_string_twice_before_redraw_preserves_the_next_string() {
    let source = formatted().replace("\"level\"", "\"level\", \"extra\"");
    let mut editor = Editor::open(Some(&source));
    editor.click_twice_before_redraw("search-string-1-delete");

    assert_eq!(strings_on_disk(&editor, 0, 0), ["quality", "extra"]);
    assert!(editor.shows("settings-deleted:level"));
    editor.click("settings-undo");
    assert_eq!(
        strings_on_disk(&editor, 0, 0),
        ["quality", "level", "extra"]
    );
}

#[test]
fn row_operations_preserve_selection_and_require_list_delete_confirmation() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-list-0");
    editor.keys("alt-down");
    assert_eq!(editor.text("search-list-name"), "상인");
    editor.click("search-entry-0");
    editor.keys("alt-down");
    assert_eq!(editor.text("search-entry-name"), "품질");
    editor.click("search-string-0");
    editor.keys("alt-down");
    assert_eq!(editor.text("search-value"), "quality");
    editor.click("search-string-0-delete");
    assert_eq!(editor.text("search-value"), "quality");
    editor.click("search-string-0-delete");
    assert!(editor.shows("search-value"));
    editor.click("search-add-string");
    editor.replace("search-value", "new");
    editor.save();

    let parsed = editor.parsed_disk();
    assert_eq!(parsed.lists[0].id, "backup");
    assert_eq!(parsed.lists[1].id, "vendor");
    assert!(matches!(
        parsed.lists[1].entries[0].body,
        EntryBody::Template { .. }
    ));
    assert_eq!(
        parsed.lists[1].entries[1].body,
        EntryBody::Strings(vec!["quality".into(), "new".into()])
    );

    editor.click("search-list-1");
    editor.right_click("search-list-1");
    editor.hold_menu_delete(499);
    assert!(editor.shows("search-list-1"));
    editor.keys("escape");
    editor.right_click("search-list-0");
    editor.hold_menu_delete(500);
    assert_eq!(editor.text("search-list-name"), "상인");
    editor.right_click("search-list-0");
    editor.hold_menu_delete(500);
    assert!(!editor.shows("search-list-name"));
    assert!(editor.root_is_focused());
    editor.save();
    assert!(editor.parsed_disk().lists.is_empty());
}

#[test]
fn duplicate_entry_inserts_after_selection_and_saves_both_entry_kinds() {
    let mut editor = Editor::open(Some(SOURCE));
    let mut expected = editor.parsed_disk();
    editor.click("search-list-1");
    assert!(!editor.shows("search-dirty"));

    editor.click("search-list-0-entry-0");
    editor.click("search-string-1");
    editor.right_click("search-entry-0");
    editor.click("settings-menu-duplicate");
    assert_eq!(editor.text("search-entry-name"), "품질 (복사)");
    assert_eq!(editor.text("search-value"), "level");
    assert!(editor.shows("search-dirty"));

    editor.click("search-entry-2");
    assert_eq!(editor.text("search-entry-name"), "등급");
    editor.right_click("search-entry-2");
    editor.click("settings-menu-duplicate");
    assert_eq!(editor.text("search-entry-name"), "등급 (복사)");
    assert_eq!(editor.text("search-value"), "tier:{n}");
    assert_eq!(editor.text("search-n-start"), "2");
    assert_eq!(editor.text("search-n-min"), "1");
    assert_eq!(editor.text("search-n-max"), "10");
    assert!(editor.shows("search-dirty"));
    editor.save();

    let entries = &mut expected.lists[0].entries;
    let mut strings = entries[0].clone();
    strings.name = "품질 (복사)".into();
    let mut template = entries[1].clone();
    template.name = "등급 (복사)".into();
    entries.insert(1, strings);
    entries.push(template);
    assert_eq!(editor.parsed_disk(), expected);
    assert!(!editor.shows("search-dirty"));
}

#[test]
fn tab_shows_the_caret_of_an_expression_longer_than_the_list() {
    let mut editor = Editor::open_scrollable(SOURCE);
    editor.click("search-string-0");
    editor.replace("search-value", &"가".repeat(3000));
    editor.tab_from_name_to_value(px(10_000.));
    let field = editor.bounds("search-string-input-0");
    let view = editor.bounds("search-entries");
    assert!(field.size.height > view.size.height);
    assert!(
        field.bottom() <= view.bottom() + px(8.),
        "{field:?} {view:?}"
    );
}

#[test]
fn tab_scrolls_the_list_to_the_next_field() {
    let mut editor = Editor::open_scrollable(&long_lists());
    editor.tab_from_name_to_value(px(-10_000.));
    let field = editor.bounds("search-value");
    let view = editor.bounds("search-entries");
    assert!(field.top() >= view.top() && field.bottom() <= view.bottom());
}

#[test]
fn tab_scrolls_both_the_list_and_the_page_around_it_at_the_largest_font() {
    let mut editor = Editor::open(Some(&long_lists()));
    editor
        .cx
        .update(|_, cx| cx.global_mut::<Theme>().font_size = 48);
    editor.cx.simulate_resize(gpui::size(px(1152.), px(768.)));
    editor.cx.run_until_parked_with_frame();
    editor.tab_from_name_to_value(px(10_000.));
    let field = editor.bounds("search-value");
    let page = editor.bounds("settings-content-scrollbar");
    assert!(
        field.top() >= page.top() && field.bottom() <= page.bottom(),
        "{field:?} {page:?}"
    );

    editor.replace("search-value", &"가".repeat(3000));
    editor.keys("home");
    editor.tab_from_name_to_value(px(-10_000.));
    let field = editor.bounds("search-string-input-0");
    assert!(field.size.height > page.size.height);
    assert!(
        field.top() >= page.top() - px(8.) && field.top() < page.bottom() - px(48.),
        "{field:?} {page:?}"
    );
}

#[test]
fn save_button_stays_pinned_while_entries_scroll() {
    let mut editor = Editor::open_scrollable(&long_lists());
    let save = editor.bounds("search-save");
    let entry = editor.bounds("search-entry-0");
    assert!(save.top() >= editor.bounds("search-entries").bottom());

    editor.scroll_entries(px(-1000.));

    assert!(editor.bounds("search-entry-0").top() < entry.top());
    assert_eq!(editor.bounds("search-save"), save);

    editor.cx.simulate_resize(gpui::size(px(800.), px(350.)));
    editor.cx.run_until_parked_with_frame();
    let save = editor.bounds("search-save");
    assert!(save.bottom() <= px(350.));
    assert!(save.top() >= editor.bounds("search-entries").bottom());
}

#[test]
fn dragging_at_the_entries_edge_scrolls_until_the_limit_or_drop() {
    let source = long_lists();
    let (first, _) = source.split_once("[[list]]\nid = \"second\"").unwrap();
    let mut editor = Editor::open_scrollable(first);
    editor.click("search-entry-close");
    editor.scroll_entries(px(-10_000.));
    let limit = editor.entries_offset();
    editor.scroll_entries(px(10_000.));

    let viewport = editor.bounds("search-entries");
    let edge = point(viewport.center().x, viewport.bottom() - px(8.));
    let modifiers = Modifiers::default();
    let start_drag = |editor: &mut Editor, edge| {
        let start = editor.bounds("search-list-0-entry-0").center();
        editor
            .cx
            .simulate_mouse_down(start, MouseButton::Left, modifiers);
        editor
            .cx
            .simulate_mouse_move(edge, MouseButton::Left, modifiers);
        editor.cx.run_until_parked_with_frame();
        editor.cx.update(|_, cx| assert!(cx.has_active_drag()));
    };
    let frame = |editor: &mut Editor| {
        editor.cx.run_until_parked_with_frame();
        editor.entries_offset()
    };
    let drop_at_edge = |editor: &mut Editor, edge| {
        editor.cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: edge,
                    button: MouseButton::Left,
                    modifiers,
                    click_count: 1,
                }),
                cx,
            );
        });
        editor.cx.run_until_parked_with_frame();
        editor.cx.update(|_, cx| assert!(!cx.has_active_drag()));
    };

    start_drag(&mut editor, edge);
    let mut previous = editor.entries_offset();
    for _ in 0..3 {
        let offset = frame(&mut editor);
        assert!(
            offset < previous,
            "offset={offset:?}, previous={previous:?}, limit={limit:?}, viewport={viewport:?}"
        );
        previous = offset;
    }
    for _ in 0..100 {
        if frame(&mut editor) == limit {
            break;
        }
    }
    assert_eq!(editor.entries_offset(), limit);
    assert_eq!(frame(&mut editor), limit);
    let last = editor.bounds("search-list-0-entry-15").center();
    editor
        .cx
        .simulate_mouse_move(last, MouseButton::Left, modifiers);
    drop_at_edge(&mut editor, last);
    let after_drop = editor.entries_offset();
    assert_eq!(frame(&mut editor), after_drop);
    editor.save();
    let saved = editor.parsed_disk();
    let entries = &saved.lists[0].entries;
    for (index, entry) in entries.iter().enumerate() {
        assert_eq!(entry.name, format!("Row {}", (index + 1) % 16));
    }

    editor.scroll_entries(px(10_000.));
    let viewport = editor.bounds("search-entries");
    let edge = point(viewport.center().x, viewport.bottom() - px(8.));
    start_drag(&mut editor, edge);
    let before_frame = editor.entries_offset();
    let offset = frame(&mut editor);
    assert!(offset < before_frame && offset > limit);
    // 다음 자동 스크롤 프레임이 오기 전에 가장자리를 벗어난다.
    editor.cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: viewport.center(),
                pressed_button: Some(MouseButton::Left),
                modifiers,
            }),
            cx,
        );
    });
    assert_eq!(frame(&mut editor), offset);

    editor
        .cx
        .simulate_mouse_move(edge, MouseButton::Left, modifiers);
    editor.cx.run_until_parked_with_frame();
    assert!(frame(&mut editor) < offset);
    drop_at_edge(&mut editor, edge);
    let after_drop = editor.entries_offset();
    assert_eq!(frame(&mut editor), after_drop);
}

#[test]
fn adding_and_duplicating_an_entry_reveal_it_in_the_entries_viewport() {
    let mut editor = Editor::open_scrollable(&long_lists());
    let viewport = editor.bounds("search-entries");
    let last = editor.bounds("search-entry-15");
    assert!(
        !viewport.intersects(&last),
        "viewport={viewport:?}, last={last:?}"
    );
    editor.click("search-entry-name");

    let add = editor.bounds("search-list-0-add");
    editor.scroll_entries(viewport.center().y - add.center().y);
    editor.click("search-list-0-add");
    editor.cx.run_until_parked_with_frame();
    assert!(viewport.intersects(&editor.bounds("search-value")));
    assert_eq!(editor.bounds("search-entries"), viewport);
    editor.keys("escape");
    assert_eq!(editor.text("search-entry-name"), "새 항목");
    assert!(editor.entries_offset() < px(0.));
    assert_eq!(editor.bounds("search-entries"), viewport);

    editor.click("search-entry-more");
    editor.click("settings-menu-duplicate");
    editor.cx.run_until_parked_with_frame();
    assert!(viewport.intersects(&editor.bounds("search-value")));
    assert_eq!(editor.text("search-entry-name"), "새 항목 (복사)");
    assert_eq!(editor.bounds("search-entries"), viewport);
    assert!(editor.root_is_focused());
}

#[test]
fn alt_arrows_move_the_selected_entry_and_reveal_it_at_either_edge() {
    for (from, to, source, destination, keystroke) in [
        (6, 5, "search-entry-6", "search-entry-5", "alt-up"),
        (7, 8, "search-entry-7", "search-entry-8", "alt-down"),
    ] {
        let mut editor = Editor::open_scrollable(&long_lists());
        let viewport = editor.bounds("search-entries");
        let row = editor.bounds(source);
        let delta = if to < from {
            viewport.top() - row.top() - px(1.)
        } else {
            viewport.bottom() - row.bottom() + px(1.)
        };
        editor.scroll_entries(delta);
        let viewport = editor.bounds("search-entries");
        assert!(viewport.contains(&editor.bounds(source).center()));
        let target = editor.bounds(destination);
        assert!(
            !viewport.intersects(&target),
            "viewport={viewport:?}, target={target:?}, from={from}, delta={delta:?}"
        );

        editor.click(source);
        let selection = editor.text("search-entry-name");
        assert_eq!(selection, format!("Row {from}"));
        editor.keys(keystroke);
        assert_eq!(editor.text("search-entry-name"), selection);
        assert!(viewport.intersects(&editor.bounds(destination)));
        assert_eq!(editor.bounds("search-entries"), viewport);
        editor.save();
        assert_eq!(
            editor.parsed_disk().lists[0].entries[to].name,
            format!("Row {from}")
        );
    }
}

#[test]
fn incomplete_entry_clicks_leave_the_entries_offset_and_draft_untouched() {
    let source = long_lists();
    let mut editor = Editor::open_scrollable(&source);
    editor.scroll_entries(px(-1000.));
    let offset = editor.entries_offset();
    assert!(offset < px(0.));
    editor.keys("alt-up");
    assert_eq!(editor.entries_offset(), offset);
    assert!(!editor.shows("search-dirty"));

    let position = editor.bounds("search-list-1-add").center();
    let modifiers = Modifiers::default();
    for button in [MouseButton::Right, MouseButton::Left] {
        editor.cx.simulate_mouse_down(position, button, modifiers);
        editor
            .cx
            .simulate_mouse_up(position, MouseButton::Right, modifiers);
        editor.cx.run_until_parked_with_frame();
        assert_eq!(editor.entries_offset(), offset);
        assert!(!editor.shows("search-entry-16"));
        assert!(!editor.shows("search-dirty"));
    }

    editor.scroll_entries(px(10_000.));
    editor.click("search-entry-name");
    let offset = editor.entries_offset();
    let position = editor.bounds("search-list-0-add").center();
    let input = editor.input("search-entry-name");
    editor.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(0..5), "조합", None, window, cx);
        });
        let result = window.dispatch_event(left_down(position), cx);
        assert!(result.default_prevented);
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
    });
    input.update_in(&mut editor.cx, |input, window, cx| {
        assert!(!input.is_composing());
        input.replace_text_in_range(Some(0..2), "Row 0", window, cx);
    });
    editor
        .cx
        .simulate_mouse_up(position, MouseButton::Right, modifiers);
    editor.cx.run_until_parked_with_frame();
    assert_eq!(editor.entries_offset(), offset);
    assert_eq!(editor.text("search-entry-name"), "Row 0");
    assert!(!editor.shows("search-entry-16"));
    assert!(!editor.shows("search-dirty"));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), source);
}

#[test]
fn selecting_another_list_reveals_it_and_reloading_resets_the_tree_offset() {
    let mut editor = Editor::open_scrollable(&long_lists());
    let top = editor.entries_offset();
    editor.scroll_entries(px(-125.));
    assert!(editor.entries_offset() < top);
    let viewport = editor.bounds("search-entries");
    let target = editor.bounds("search-list-1");
    editor.scroll_entries(viewport.center().y - target.center().y);
    editor.click("search-list-1");
    assert_eq!(editor.text("search-list-name"), "second");

    editor.click("search-list-1");
    editor.click("search-reload");
    assert!((editor.entries_offset() - top).abs() <= px(4.));
}

#[test]
fn add_list_draft_survives_add_button_and_row_clicks() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-add-list");
    editor.replace("search-new-id", "custom");
    editor.replace("search-new-name", "새 목록");
    for (selector, name) in [("search-list-0", "상인"), ("search-list-1", "예비")] {
        editor.click(selector);
        assert!(!editor.shows("search-new-id"));
        assert_eq!(editor.text("search-list-name"), name);
        editor.click("search-add-list");
        assert_eq!(editor.text("search-new-id"), "custom");
        assert_eq!(editor.text("search-new-name"), "새 목록");
    }
    editor.click("search-list-0");
    editor.right_click("search-list-0");
    assert!(editor.shows("settings-menu-duplicate-disabled"));
    editor.click("settings-layer-backdrop");
    editor.click("search-reload");
    editor.click("search-add-list");
    assert_eq!(editor.text("search-new-id"), "custom");
    editor.click("search-add-list-submit");
    assert_eq!(editor.text("search-list-name"), "새 목록");

    editor.right_click("search-list-0");
    editor.click("settings-menu-duplicate");
    editor.click("search-list-0");
    editor.click("search-add-list");
    assert_eq!(editor.text("search-new-id"), "vendor_copy");
    editor.click("search-add-list-submit");
    editor.save();
    let parsed = editor.parsed_disk();
    assert_eq!(parsed.lists[1].id, "vendor_copy");
    assert_eq!(parsed.lists[1].entries, parsed.lists[0].entries);
}

#[test]
fn issue_click_opens_its_editor_and_keeps_the_add_list_draft() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.replace("search-n-max", "0");
    editor.click("search-list-1");
    editor.click("search-add-list");
    editor.replace("search-new-id", "custom");
    editor.replace("search-new-name", "새 목록");
    editor.click("search-next-issue");
    assert!(!editor.shows("search-new-id"));
    assert_eq!(editor.text("search-entry-name"), "등급");
    editor.replace("search-n-max", "10");
    assert!(!editor.shows("search-next-issue"));

    editor.click("search-add-list");
    assert_eq!(editor.text("search-new-id"), "custom");
    assert_eq!(editor.text("search-new-name"), "새 목록");
    editor.click("search-add-list-submit");
    editor.save();
    let parsed = editor.parsed_disk();
    assert_eq!(parsed.lists[2].id, "custom");
    assert_eq!(parsed.lists[2].name, "새 목록");
}

#[test]
fn selecting_a_row_closes_an_empty_add_list_form() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-add-list");
    editor.click("search-list-1");
    assert!(!editor.shows("search-new-id"));
    assert_eq!(editor.text("search-list-name"), "예비");
}

#[test]
fn enter_in_the_add_list_form_adds_the_list_only_when_the_id_is_valid() {
    let mut editor = Editor::open(None);
    editor.click("search-add-list");
    editor.replace("search-new-id", "valid");
    let row = editor.bounds("search-new-name");
    editor.replace("search-new-id", "Vendor");
    editor.keys("enter");
    assert!(editor.shows("search-new-id-error"));
    assert_eq!(editor.bounds("search-new-name"), row);
    editor.replace("search-new-id", "custom");
    editor.replace("search-new-name", "검색 목록");
    editor.keys("enter");
    assert!(!editor.shows("search-new-id"));
    assert_eq!(editor.text("search-list-name"), "검색 목록");
}

#[test]
fn missing_search_file_uses_running_game_defaults() {
    for game in Game::ALL {
        let mut editor = Editor::open_for_game(Some(SOURCE), game);
        assert_eq!(editor.text("search-entry-name"), "품질");
        fs::remove_file(&editor.path).unwrap();
        editor.click("search-reload");
        assert!(!editor.shows("search-dirty"));
        assert!(!editor.shows("search-drops-comments"));
        assert!(!editor.path.exists());
        for row in ["search-entry-0", "search-entry-1", "search-entry-2"] {
            assert_eq!(editor.shows(row), game == Game::Poe2, "{game:?} {row}");
        }

        editor.click("search-add-list");
        editor.replace("search-new-id", "custom");
        editor.click("search-add-list-submit");
        editor.save();
        let saved = editor.parsed_disk();
        let defaults = SearchStrings::parse(&editor.path, default_toml(game)).unwrap();
        assert_eq!(saved.lists.len(), 2);
        assert_eq!(saved.lists[0], defaults.lists[0]);
        assert_eq!(saved.lists[1].id, "custom");
    }
}

#[test]
fn absent_file_is_clean_until_edited_and_add_list_validates_ids() {
    let mut editor = Editor::open(None);
    assert_eq!(editor.text("search-list-name"), "상인");
    assert!(!editor.shows("search-dirty"));
    assert!(!editor.shows("search-drops-comments"));
    editor.save();
    assert!(!editor.path.exists());

    editor.click("search-add-list");
    editor.replace("search-new-id", "Vendor");
    assert!(editor.shows("search-new-id-error"));
    editor.click("search-add-list-submit");
    assert!(editor.shows("search-new-id"));
    editor.replace("search-new-id", "custom");
    editor.replace("search-new-name", "검색 목록");
    editor.click("search-add-list-submit");
    assert!(!editor.shows("search-new-id"));
    assert_eq!(editor.text("search-list-name"), "검색 목록");
    editor.click("search-list-1-add");
    assert_eq!(editor.text("search-value"), "");
    editor.save();

    let parsed = editor.parsed_disk();
    let default = SearchStrings::parse(&editor.path, DEFAULT_SEARCH_STRINGS_TOML).unwrap();
    assert_eq!(parsed.lists[0], default.lists[0]);
    assert_eq!(parsed.lists[1].id, "custom");
    assert_eq!(parsed.lists[1].name, "검색 목록");
    assert_eq!(
        parsed.lists[1].entries[0].body,
        EntryBody::Strings(vec![String::new()])
    );
}

#[test]
fn closing_hides_the_editor_and_issue_click_reopens_its_entry() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.replace("search-n-max", "0");
    editor.click("search-entry-0");
    editor.click("search-entry-close");
    assert!(!editor.shows("search-entry-name"));
    editor.click("search-next-issue");
    assert!(editor.shows("search-entry-1"));
    assert_eq!(editor.text("search-entry-name"), "등급");
    editor.click("search-list-0");
    assert!(editor.shows("search-list-name"));
    assert!(!editor.shows("search-entry-name"));
}

#[test]
fn search_enter_does_not_cancel_a_pending_paste() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.cx.update(|_, cx| {
        cx.set_global(TextInputClipboard::new(
            || Ok((1, Some("pasted".into()))),
            |_| std::future::ready(None),
        ));
    });
    editor.click("search-string-input-0");
    editor.keys("ctrl-a ctrl-v enter");
    assert_eq!(editor.text("search-string-input-0"), "pasted");
    assert_eq!(editor.text("search-value"), "pasted");
    editor.keys("enter");
    assert_eq!(editor.text("search-value"), "level");
}

#[test]
fn search_enter_repeat_does_not_add_another_row() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-string-input-0");
    editor.keys("enter");
    editor.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            modifiers: Modifiers::default(),
            key: "enter".into(),
            key_char: None,
        },
        is_held: true,
        prefer_character_input: false,
    });
    editor.cx.run_until_parked_with_frame();
    assert_eq!(editor.text("search-value"), "level");
    assert!(!editor.shows("search-string-input-2"));
}

#[test]
fn search_enter_does_not_advance_during_a_discard_hold() {
    let mut editor = Editor::open(Some(SOURCE));
    activate_window(&mut editor.cx);
    editor.replace("search-string-input-0", "draft");
    let first = editor.input("search-string-input-0");
    for button in ["search-reload", "search-revert"] {
        let position = editor.bounds(button).center();
        editor
            .cx
            .simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
        editor.cx.update(|window, cx| {
            window.focus(&first.read(cx).focus_handle(cx), cx);
        });
        editor.keys("enter");
        assert_eq!(editor.text("search-value"), "draft", "{button}");
        editor
            .cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
        editor.cx.run_until_parked_with_frame();
    }
}

#[test]
fn enter_advances_and_row_entities_follow_strings_when_reordered() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.replace("search-string-input-0", "changed");
    editor.keys("enter");
    let second = editor.input("search-string-input-1");
    editor
        .cx
        .update(|window, cx| assert!(second.read(cx).focus_handle(cx).is_focused(window)));
    editor.keys("alt-up");
    assert_eq!(editor.input("search-string-input-0"), second);
    editor.replace("search-string-input-0", "moved");
    editor.click("search-string-input-1");
    editor.keys("enter");
    assert!(editor.shows("search-string-input-2"));
    editor.replace("search-string-input-2", "extra");
    editor.save();
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["moved".into(), "changed".into(), "extra".into()])
    );
}

#[test]
fn duplicate_list_skips_deleted_calibrations_even_before_attachment() {
    use exile_app::{
        calibration_store::{load_templates, save_template},
        omni::TemplateCache,
    };
    use exile_core::{
        detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
        geometry::PhysicalRect,
    };

    for attached in [false, true] {
        let mut editor = Editor::open(Some(SOURCE));
        let state = editor.path.parent().unwrap().join("state");
        let context = CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (1920, 1080),
            scale: 1.,
        };
        let entry = CalibrationEntry {
            id: "vendor_copy".into(),
            rect: PhysicalRect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            }
            .into(),
            saved_at: String::new(),
            context: context.clone(),
        };
        save_template(
            &state,
            entry,
            &Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap(),
        )
        .unwrap();
        let templates = TemplateCache(load_templates(&state).0);
        assert!(templates.get_for("vendor_copy", &context).is_some());
        if attached {
            let saved = editor.parsed_disk();
            editor.view.update(&mut editor.cx, |view, cx| {
                view.update_search_calibration(&saved, &templates, true, true, Some(&context), cx);
            });
        } else {
            editor.click("search-reload");
        }
        editor.cx.run_until_parked_with_frame();
        editor.right_click("search-list-0");
        editor.click("settings-menu-duplicate");
        assert_eq!(editor.text("search-new-id"), "vendor_copy2");
        editor.click("search-add-list-submit");
        editor.save();
        assert_eq!(editor.parsed_disk().lists[1].id, "vendor_copy2");
        assert_eq!(load_templates(&state).0, templates.0);
    }
}

#[test]
fn adding_a_string_keeps_the_input_visible_above_many_conditions() {
    let group = "[[list.entry.when]]\nlevel = { min = 1, max = 21 }\n";
    let source = CONDITIONS.replace(group, &group.repeat(12));
    let mut editor = Editor::open(Some(&source));
    editor.cx.simulate_resize(gpui::size(px(960.), px(620.)));
    editor.cx.run_until_parked_with_frame();
    assert!(editor.shows("search-condition-3"));

    editor.click("search-add-string");
    let viewport = editor.bounds("search-entries");
    let field = editor.bounds("search-string-input-1");
    assert!(field.top() >= viewport.top() && field.bottom() <= viewport.bottom());
}

fn vendor_calibration() -> (CaptureContext, TemplateCache) {
    use exile_app::calibration_store::Template;
    use exile_core::detect::{CalibrationEntry, CaptureMethod, Image};
    use exile_core::geometry::PhysicalRect;

    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.,
    };
    let templates = TemplateCache(
        [(
            "vendor".into(),
            vec![Ok(Template {
                entry: CalibrationEntry {
                    id: "vendor".into(),
                    rect: PhysicalRect {
                        x: 0,
                        y: 0,
                        width: 8,
                        height: 8,
                    }
                    .into(),
                    saved_at: String::new(),
                    context: context.clone(),
                },
                image: Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap().into(),
            })],
        )]
        .into(),
    );
    (context, templates)
}

const DISABLED_CALIBRATION: &str = "search-calibrate-editor:목록을 켜야 보정 가능";

#[test]
fn disabled_calibrated_list_does_not_report_missing_calibration() {
    let mut editor = Editor::open(Some(SOURCE));
    let (context, templates) = vendor_calibration();
    editor.refresh_calibration(&templates, &context);
    editor.click("search-list-0");
    assert!(editor.shows("search-calibration-Ready"));

    editor.click("search-list-0-enabled");
    assert!(!editor.shows("search-calibration-Ready"));
    assert!(editor.shows(DISABLED_CALIBRATION));
    editor.save();
    assert!(!editor.parsed_disk().lists[0].enabled);
    editor.refresh_calibration(&templates, &context);
    assert!(editor.shows(DISABLED_CALIBRATION));
    assert!(!editor.shows("search-calibration-NotCalibrated"));

    editor.click("search-list-0-enabled");
    editor.save();
    editor.refresh_calibration(&templates, &context);
    assert!(editor.shows("search-calibration-Ready"));
}

#[test]
fn conditional_duplicate_cannot_be_added_as_universal() {
    let (mixed, _) = TODAY.split_once("[[list]]\nid = \"universal\"").unwrap();
    for (source, enter) in [(default_toml(Game::Poe2), false), (mixed, true)] {
        let mut editor = Editor::open_for_game(Some(source), Game::Poe2);
        let original = editor.parsed_disk();
        editor.right_click("search-list-0");
        editor.click("settings-menu-duplicate");
        editor.replace("search-new-id", "universal");
        assert!(editor.shows("search-new-id-error"));
        if enter {
            editor.keys("enter");
        } else {
            editor.click("search-add-list-submit");
        }
        assert!(editor.shows("search-new-id"));
        assert_eq!(editor.text("search-new-id"), "universal");
        assert!(!editor.shows("search-list-1"));
        assert!(!editor.shows("search-dirty"));

        editor.replace("search-new-id", "custom");
        editor.click("search-add-list-submit");
        editor.save();
        let saved = editor.parsed_disk();
        assert_eq!(saved.lists.len(), 2);
        assert_eq!(saved.lists[0], original.lists[0]);
        assert_eq!(saved.lists[1].id, "custom");
        assert_eq!(saved.lists[1].entries, original.lists[0].entries);
    }

    let mut editor = Editor::open(Some(SOURCE));
    editor.right_click("search-list-0");
    editor.click("settings-menu-duplicate");
    editor.replace("search-new-id", "universal");
    editor.keys("enter");
    editor.save();
    let saved = editor.parsed_disk();
    assert_eq!(saved.lists[1].id, "universal");
    assert_eq!(saved.lists[1].entries, saved.lists[0].entries);
}

#[test]
fn list_duplication_uses_case_insensitive_id_and_keeps_source_entries() {
    let source = SOURCE.replace("backup", "VENDOR_copy");
    let mut editor = Editor::open(Some(&source));
    let (context, templates) = vendor_calibration();
    editor.refresh_calibration(&templates, &context);
    editor.click("search-list-0");
    assert!(editor.shows("search-calibration-Ready"));
    editor.right_click("search-list-0");
    editor.click("settings-menu-duplicate");
    assert_eq!(editor.text("search-new-id"), "vendor_copy2");
    assert_eq!(editor.text("search-new-name"), "상인 사본");
    editor.click("search-add-list-submit");
    editor.save();
    editor.refresh_calibration(&templates, &context);
    assert!(editor.shows("search-calibration-NotCalibrated"));
    editor.click("search-list-1-enabled");
    editor.save();
    let parsed = editor.parsed_disk();
    assert_eq!(parsed.lists[1].id, "vendor_copy2");
    assert_eq!(parsed.lists[1].entries, parsed.lists[0].entries);
    assert!(!parsed.lists[1].enabled);
    assert!(parsed.lists[0].enabled);
}

#[test]
fn calibration_requires_connection_and_saved_enabled_list() {
    let mut editor = Editor::open(Some(SOURCE));
    let saved = editor.parsed_disk();
    let events = Rc::new(RefCell::new(Vec::new()));
    let record = events.clone();
    let _subscription = editor.cx.update(|_, cx| {
        cx.subscribe(&editor.view, move |_, event: &SettingsEvent, _| {
            if let SettingsEvent::Calibrate {
                list_id,
                test: false,
            } = event
            {
                record.borrow_mut().push(list_id.clone());
            }
        })
    });
    editor.click("search-list-0");
    editor.click("search-calibrate-editor");
    assert!(events.borrow().is_empty());

    let view = editor.view.clone();
    view.update(&mut editor.cx, |view, cx| {
        view.update_search_calibration(&saved, &Default::default(), true, false, None, cx)
    });
    editor.cx.run_until_parked_with_frame();
    editor.click("search-calibrate-editor");
    assert!(events.borrow().is_empty());

    view.update(&mut editor.cx, |view, cx| {
        view.update_search_calibration(&saved, &Default::default(), true, true, None, cx)
    });
    editor.cx.run_until_parked_with_frame();
    editor.click("search-calibrate-editor");
    assert_eq!(*events.borrow(), ["vendor"]);
    editor.click("search-list-0-enabled");
    editor.click(DISABLED_CALIBRATION);
    assert_eq!(*events.borrow(), ["vendor"]);

    editor.right_click("search-list-0");
    editor.click("settings-menu-duplicate");
    editor.click("search-add-list-submit");
    editor.click(DISABLED_CALIBRATION);
    assert_eq!(*events.borrow(), ["vendor"]);
}

#[test]
fn changing_dpi_clears_the_previous_calibration_result() {
    use exile_app::ui::settings_window::CalibrationTestResult;

    let mut editor = Editor::open(Some(SOURCE));
    let (original, mut templates) = vendor_calibration();
    let (mut scaled, other) = vendor_calibration();
    scaled.scale = 1.5;
    let Some(Ok(mut second)) = other.0.into_values().flatten().next() else {
        panic!("보정 견본이 없다");
    };
    second.entry.context = scaled.clone();
    templates.0.get_mut("vendor").unwrap().push(Ok(second));
    editor.refresh_calibration(&templates, &original);
    editor.click("search-list-0");
    assert!(editor.shows("search-calibration-test"));
    let view = editor.view.clone();
    view.update(&mut editor.cx, |view, cx| {
        view.set_calibration_test("vendor".into(), CalibrationTestResult::Found, cx)
    });
    editor.refresh_calibration(&templates, &original);
    assert!(editor.shows("search-calibration-test-Found"));
    editor.refresh_calibration(&templates, &scaled);
    assert!(editor.shows("search-calibration-test"));
    assert!(!editor.shows("search-calibration-test-Found"));
}

#[test]
fn calibration_test_button_needs_a_ready_list_and_shows_the_result() {
    use exile_app::ui::settings_window::CalibrationTestResult;

    let mut editor = Editor::open(Some(SOURCE));
    let (context, templates) = vendor_calibration();
    let events = Rc::new(RefCell::new(Vec::new()));
    let record = events.clone();
    let _subscription = editor.cx.update(|_, cx| {
        cx.subscribe(&editor.view, move |_, event: &SettingsEvent, _| {
            if let SettingsEvent::Calibrate { list_id, test } = event {
                record.borrow_mut().push((list_id.clone(), *test));
            }
        })
    });
    let view = editor.view.clone();
    editor.refresh_calibration(&TemplateCache::default(), &context);
    editor.click("search-list-0");
    assert!(!editor.shows("search-calibration-test"));

    editor.refresh_calibration(&templates, &context);
    editor.click("search-calibration-test");
    assert_eq!(*events.borrow(), [("vendor".to_owned(), true)]);

    for (result, selector) in [
        (
            CalibrationTestResult::Found,
            "search-calibration-test-Found",
        ),
        (
            CalibrationTestResult::NotFound,
            "search-calibration-test-NotFound",
        ),
    ] {
        view.update(&mut editor.cx, |view, cx| {
            view.set_calibration_test("vendor".into(), result, cx)
        });
        editor.cx.run_until_parked_with_frame();
        assert!(editor.shows(selector));
    }
    view.update(&mut editor.cx, |view, cx| view.clear_calibration_test(cx));
    editor.cx.run_until_parked_with_frame();
    assert!(!editor.shows("search-calibration-test-NotFound"));

    view.update(&mut editor.cx, |view, cx| {
        view.set_calibration_test("vendor".into(), CalibrationTestResult::NotFound, cx)
    });
    editor.cx.run_until_parked();
    editor.refresh_calibration(&TemplateCache::default(), &context);
    assert!(!editor.shows("search-calibration-test-NotFound"));
}

const CONDITIONS: &str = r#"
[[list]]
id = "vendor"
name = "상인"

[[list.entry]]
name = "품질"
strings = ["quality"]

[[list.entry.when]]
level = { min = 1, max = 21 }

[[list]]
id = "universal"
name = "범용"

[[list.entry]]
name = "생명력"
strings = ["life"]
"#;

#[test]
fn a_click_outside_the_area_picker_only_closes_it() {
    let mut editor = Editor::open(Some(CONDITIONS));
    let row = "search-level-0-max-plus";
    let before = editor.cx.debug_bounds(row).unwrap();
    editor.click("search-condition-0-previous-add");
    assert!(editor.shows("search-area-picker"));
    assert_eq!(editor.cx.debug_bounds(row).unwrap(), before);

    let level = editor.text("search-level-0-max");
    editor.click("search-list-0");
    assert!(!editor.shows("search-area-picker"));
    assert_eq!(editor.text("search-level-0-max"), level);
    editor.click("search-level-0-max-plus");
    assert_eq!(editor.text("search-level-0-max"), "22");
}

#[test]
fn poe2_endgame_town_is_only_offered_as_a_town_without_the_pack_flag() {
    let mut editor = Editor::open_with_pack(Some(CONDITIONS), Game::Poe2, |pack| {
        pack.names.areas.insert(
            "G_Endgame_Town".into(),
            exile_core::datapack::AreaEntry {
                en: "Endgame Town".into(),
                ko: "엔드게임 마을".into(),
                act: 10,
                is_town: false,
                level: None,
            },
        );
    });
    editor.click("search-condition-0-town-add");
    assert!(editor.shows("search-area-엔드게임 마을"));
    editor.keys("escape");
    editor.click("search-condition-0-previous-add");
    assert!(editor.shows("search-area-picker"));
    assert!(!editor.shows("search-area-picker-act-10"));
}

#[test]
fn condition_chips_picker_and_level_edits_save_as_toml() {
    let mut editor = Editor::open(Some(CONDITIONS));
    assert!(editor.shows("search-condition-0"));

    editor.click("search-condition-0-town-add");
    assert!(!editor.shows("search-area-picker-act-1"));
    for town in ["라이온아이 초소", "숲 야영지", "라이온아이 초소"] {
        let chip = editor.cx.debug_bounds(format!("search-area-{town}").leak());
        editor
            .cx
            .simulate_click(chip.unwrap().center(), Modifiers::default());
        editor.cx.run_until_parked_with_frame();
    }
    editor.keys("escape");
    assert!(editor.shows("search-condition-0-town-0"));
    assert!(!editor.shows("search-condition-0-town-1"));

    editor.click("search-condition-0-previous-add");
    assert!(editor.shows("search-area-picker"));
    assert!(editor.shows("search-area-황혼의 해안"));
    assert!(!editor.shows("search-area-남쪽 숲"));
    assert!(
        !editor.shows("search-area-라이온아이 초소"),
        "towns are not previous areas"
    );
    editor.click("search-area-picker-act-2");
    assert!(!editor.shows("search-area-황혼의 해안"));
    editor.click("search-area-남쪽 숲");
    editor.click("search-area-picker-act-1");
    editor.click("search-area-황혼의 해안");
    assert!(editor.shows("search-condition-0-previous-0"));
    assert!(editor.shows("search-condition-0-previous-1"));

    editor.keys("escape");
    assert!(!editor.shows("search-area-picker"));
    assert!(editor.shows("search-editor"), "Esc closes only the picker");

    editor.click("search-condition-0-previous-add");
    assert!(editor.shows("search-area-남쪽 숲"));
    editor.click("search-strings");
    assert!(!editor.shows("search-area-picker"));
    editor.click("search-condition-0-previous-add");
    editor.click("search-area-picker-close");
    assert!(!editor.shows("search-area-picker"));

    editor.click("search-condition-0-previous-1-remove");
    assert!(!editor.shows("search-condition-0-previous-1"));

    editor.replace("search-level-0-min", "");
    editor.click("search-level-0-max-plus");
    assert_eq!(editor.text("search-level-0-max"), "22");
    editor.replace("search-level-0-max", "");
    assert!(!editor.shows("search-condition-issue"));
    editor.click("search-level-0-max-plus");
    assert_eq!(editor.text("search-level-0-max"), "1");
    editor.replace("search-level-0-max", "");

    editor.save();
    let saved = fs::read_to_string(&editor.path).unwrap();
    assert!(
        saved.contains("[[list.entry.when]]\ntown = [\"숲 야영지\"]\nprevious = [\"남쪽 숲\"]\n"),
        "{saved}"
    );
    let parsed = editor.parsed_disk();
    let when = &parsed.lists[0].entries[0].when;
    assert_eq!(
        when,
        &[Condition {
            town: Some(vec!["숲 야영지".into()]),
            level: None,
            previous: Some(vec!["남쪽 숲".into()]),
        }]
    );
    assert_eq!(
        SearchStrings::parse(&editor.path, &parsed.to_toml()).unwrap(),
        parsed
    );

    editor.click("search-list-1-entry-0");
    assert!(editor.shows("search-strings"));
    assert!(
        !editor.shows("search-add-condition"),
        "the universal list has no conditions"
    );
}

#[test]
fn empty_conditions_are_ignored_and_invalid_ones_block_saving() {
    let source = CONDITIONS.replace(
        "level = { min = 1, max = 21 }",
        "previous = [\"없는 지역\"]",
    );
    let mut editor = Editor::open(Some(&source));
    assert!(editor.shows("search-condition-0-previous-0"));
    assert!(
        editor.shows("search-next-issue"),
        "an unknown area name is a warning"
    );
    editor.click("search-condition-0-previous-0-remove");
    assert!(!editor.shows("search-condition-0-previous-0"));
    assert!(!editor.shows("search-next-issue"));
    assert!(editor.shows("search-always"));

    editor.click("search-add-condition");
    assert!(editor.shows("search-condition-1"));
    editor.click("search-condition-1-delete");
    editor.click("search-condition-0-delete");
    assert!(!editor.shows("settings-undo"));
    assert!(!editor.shows("search-condition-0"));
    assert!(!editor.shows("search-next-issue"));

    editor.click("search-add-condition");
    editor.replace("search-level-0-min", "abc");
    assert!(editor.shows("search-condition-issue"));
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), source);
    editor.replace("search-level-0-min", "46");
    assert!(!editor.shows("search-condition-issue"));
    editor.save();
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].when,
        [Condition {
            level: Some(LevelRange {
                min: Some(46),
                max: None
            }),
            ..Condition::default()
        }]
    );
}

#[test]
fn search_menu_shows_move_keys_only_for_the_keyboard_target() {
    const UP: &str = "settings-menu-move-up:Alt+↑";
    const DOWN: &str = "settings-menu-move-down:Alt+↓";
    let assert_no_keys = |editor: &mut Editor| {
        assert!(editor.shows("settings-menu-move-down"));
        assert!(!editor.shows(DOWN));
        assert!(!editor.shows(UP));
    };
    let mut editor = Editor::open(Some(&long_lists()));
    editor.right_click("search-entry-2");
    assert_no_keys(&mut editor);

    editor.keys("alt-down");
    editor.right_click("search-entry-1");
    assert!(editor.shows("settings-menu-title:Row 0"));
    assert!(editor.shows(UP));
    assert!(editor.shows(DOWN));
    editor.keys("escape");

    editor.click("search-entry-close");
    editor.right_click("search-list-1-entry-1");
    assert_no_keys(&mut editor);
    editor.keys("escape");

    editor.click("search-list-1");
    editor.right_click("search-list-0");
    assert_no_keys(&mut editor);
    editor.keys("escape");
    editor.right_click("search-list-1");
    assert!(editor.shows(UP));
    editor.keys("escape");

    editor.click("search-list-0-entry-0");
    editor.click("search-string-0");
    editor.right_click("search-entry-0");
    assert_no_keys(&mut editor);
}

#[test]
fn deleting_other_rows_keeps_the_selected_string_as_the_keyboard_target() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-0");
    editor.click("search-string-0");
    let first = editor.input("search-string-input-0");
    for row in ["search-entry-1", "search-list-1"] {
        editor.right_click(row);
        editor.hold_menu_delete(500);
        assert_eq!(editor.input("search-string-input-0"), first);
    }
    editor.keys("alt-down");
    editor.save();
    assert_eq!(strings_on_disk(&editor, 0, 0), ["level", "quality"]);
    assert_eq!(editor.input("search-string-input-1"), first);
}

#[test]
fn search_menu_deletes_inactive_rows_without_rebinding_the_editor() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-list-0");
    editor.click("search-entry-1");
    editor.replace("search-entry-name", "Edited tier");
    editor.right_click("search-entry-0");
    editor.hold_menu_delete(500);
    assert_eq!(editor.text("search-entry-name"), "Edited tier");
    assert_eq!(editor.text("search-value"), "tier:{n}");
    editor.save();
    assert_eq!(editor.parsed_disk().lists[0].entries.len(), 1);

    editor.click("search-list-1");
    editor.replace("search-list-name", "Edited backup");
    editor.right_click("search-list-0");
    editor.hold_menu_delete(500);
    assert_eq!(editor.text("search-list-name"), "Edited backup");
    editor.save();
    let saved = editor.parsed_disk();
    assert_eq!(saved.lists.len(), 1);
    assert_eq!(saved.lists[0].id, "backup");
    assert_eq!(saved.lists[0].name, "Edited backup");
}

#[test]
fn search_right_click_commits_preedit_before_opening_menu() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-value");
    let input = editor.input("search-value");
    input.update_in(&mut editor.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..7), "검", None, window, cx);
    });
    editor.cx.run_until_parked_with_frame();
    editor.right_click("search-list-1");
    assert!(editor.shows("settings-menu-title:예비"));
    assert!(!input.read_with(&editor.cx, |input, _| input.is_composing()));
    assert_eq!(editor.text("search-value"), "검");
}

/// 앱이 저장한 형식과 같아서 저장해도 잃는 주석이 없는 파일.
fn formatted() -> String {
    SearchStrings::parse(std::path::Path::new("search_strings.toml"), SOURCE)
        .unwrap()
        .to_toml()
}

#[test]
fn edits_are_saved_without_a_save_button() {
    let mut editor = Editor::open(Some(&formatted()));
    assert!(!editor.shows("search-save"));

    editor.replace("search-value", "typed");
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), formatted());
    editor
        .cx
        .advance_clock(std::time::Duration::from_millis(500));
    editor.cx.run_until_parked();
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["typed".into(), "level".into()])
    );

    editor.click("search-string-1-delete");
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["typed".into()]),
        "버튼으로 바꾼 값은 기다리지 않고 저장한다"
    );

    editor.click("search-revert");
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), formatted());
    assert_eq!(editor.text("search-value"), "quality");
}

#[test]
fn an_edit_with_an_error_is_saved_once_it_is_corrected() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.click("search-entry-1");
    editor.replace("search-value", "tier");
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), formatted());
    editor.click("settings-close");
    assert!(editor.shows("settings-close-warning"));

    editor.replace("search-value", "min:{n}");
    editor.save();
    assert!(matches!(
        &editor.parsed_disk().lists[0].entries[1].body,
        EntryBody::Template { template, .. } if template == "min:{n}"
    ));
}

fn editor_after_failed_save() -> Editor {
    let original = formatted();
    let mut editor = Editor::open(Some(&original));
    fs::remove_file(&editor.path).unwrap();
    fs::create_dir(&editor.path).unwrap();
    editor.click("search-string-1-delete");
    assert!(editor.shows("search-save-error"));
    fs::remove_dir(&editor.path).unwrap();
    fs::write(&editor.path, original).unwrap();
    editor
}

#[test]
fn a_failed_save_shows_how_to_resume_autosave() {
    let mut editor = editor_after_failed_save();
    assert!(editor.shows("search-save"));
    assert!(editor.shows("search-autosave:자동 저장 중단 | 다시 저장을 누르세요"));

    editor.replace("search-value", "edited");
    editor
        .cx
        .advance_clock(std::time::Duration::from_millis(500));
    editor.cx.run_until_parked_with_frame();
    assert!(!editor.shows("search-save-error"));
    assert_eq!(strings_on_disk(&editor, 0, 0), ["edited"]);
}

#[test]
fn search_navigation_does_not_retry_a_failed_save() {
    let mut editor = editor_after_failed_save();
    for target in ["search-entry-close", "search-list-1", "search-add-list"] {
        editor.click(target);
        assert_eq!(
            strings_on_disk(&editor, 0, 0),
            ["quality", "level"],
            "{target}"
        );
        assert!(editor.shows("search-save-error"), "{target}");
        assert!(editor.shows("search-save"), "{target}");
    }
    editor.click("search-save");
    assert!(!editor.shows("search-save-error"));
    assert_eq!(strings_on_disk(&editor, 0, 0), ["quality"]);
}

#[test]
fn an_external_change_stops_saving_until_the_user_chooses() {
    const SAVING: &str = "search-autosave:바꾸면 바로 저장됩니다.";
    const PAUSED: &str = "search-autosave:자동 저장 중단 | 다시 읽기 또는 덮어쓰기";

    let mut editor = Editor::open(Some(&formatted()));
    assert!(editor.shows(SAVING));
    let external = formatted().replace("quality", "external");
    fs::write(&editor.path, &external).unwrap();
    editor.click("search-string-1-delete");
    assert!(editor.shows("search-stale"));
    assert!(editor.shows(PAUSED));
    assert!(!editor.shows(SAVING));
    editor.replace("search-value", "mine");
    editor.save();
    assert!(editor.shows(PAUSED));
    assert!(!editor.shows(SAVING));
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), external);
    editor.click("search-overwrite");
    assert!(!editor.shows("search-stale"));
    assert!(!editor.shows(PAUSED));
    assert!(editor.shows(SAVING));
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["mine".into()])
    );
    editor.replace("search-value", "next");
    editor.save();
    assert_eq!(
        editor.parsed_disk().lists[0].entries[0].body,
        EntryBody::Strings(vec!["next".into()])
    );
}

#[test]
fn reloading_right_after_typing_shows_what_was_saved() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.replace("search-value", "typed");
    editor.click("search-reload");
    editor.save();
    let expected = EntryBody::Strings(vec!["typed".into(), "level".into()]);
    assert_eq!(editor.parsed_disk().lists[0].entries[0].body, expected);
    assert_eq!(editor.text("search-value"), "typed");
}

#[test]
fn composition_keeps_invalid_number_quiet_and_blocks_saving_until_corrected() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.click("search-entry-1");
    editor.click("search-n-start");
    let input = editor.input("search-n-start");
    input.update_in(&mut editor.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..1), "한", None, window, cx);
    });
    editor.cx.run_until_parked_with_frame();
    assert!(!editor.shows("search-value-issue"));
    editor.click("search-entry-0");
    assert!(editor.shows("search-value-issue"));
    editor.replace("search-entry-name", "새 이름");
    editor.save();
    assert_eq!(fs::read_to_string(&editor.path).unwrap(), formatted());
    editor.replace("search-n-start", "3");
    editor.save();
    assert_eq!(editor.parsed_disk().lists[0].entries[1].name, "새 이름");
}

fn strings_on_disk(editor: &Editor, list: usize, entry: usize) -> Vec<String> {
    match &editor.parsed_disk().lists[list].entries[entry].body {
        EntryBody::Strings(strings) => strings.clone(),
        EntryBody::Template { .. } => panic!("not strings"),
    }
}

#[test]
fn a_deleted_string_leaves_an_undo_row_and_returns_to_its_place() {
    let source = formatted().replace("\"level\"", "\"level\", \"extra\"");
    assert_ne!(source, formatted());
    let mut editor = Editor::open(Some(&source));
    let below = editor.bounds("search-string-input-2");
    editor.click("search-string-1-delete");
    assert!(editor.shows("settings-deleted:level"));
    assert_eq!(editor.bounds("search-string-input-1"), below);
    assert_eq!(strings_on_disk(&editor, 0, 0), ["quality", "extra"]);

    // 같은 글을 다시 적는 동안에도 되돌리기 줄은 그대로 있다.
    editor.replace("search-string-input-1", "level");
    assert!(editor.shows("settings-deleted:level"));
    editor.click("settings-undo");
    editor.save();
    assert!(!editor.shows("settings-undo"));
    assert_eq!(editor.text("search-string-input-1"), "level");
    assert_eq!(
        strings_on_disk(&editor, 0, 0),
        ["quality", "level", "level"]
    );
}

#[test]
fn a_deleted_string_follows_its_entry_and_its_list() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.click("search-string-0-delete");
    assert!(editor.shows("settings-deleted:quality"));

    // 다른 항목에서는 보이지 않고, 돌아오면 다시 보인다.
    editor.click("search-entry-1");
    assert!(!editor.shows("settings-undo"));
    editor.click("search-entry-0");
    assert!(editor.shows("settings-undo"));

    editor.right_click("search-entry-0");
    editor.click("settings-menu-move-down");
    assert!(editor.shows("settings-undo"));
    editor.right_click("search-list-0");
    editor.click("settings-menu-move-down");
    editor.right_click("search-entry-0");
    editor.click("settings-menu-duplicate");
    editor.click("search-entry-2");
    assert!(editor.shows("settings-undo"));
    editor.click("settings-undo");
    assert_eq!(strings_on_disk(&editor, 1, 2), ["quality", "level"]);
}

#[test]
fn moving_strings_keeps_the_undo_row_between_its_neighbors() {
    let source = formatted().replace("\"level\"", "\"level\", \"extra\"");
    let mut editor = Editor::open(Some(&source));
    editor.click("search-string-1-delete");
    editor.click("search-string-0");
    editor.keys("alt-down");
    editor.click("settings-undo");
    assert_eq!(
        strings_on_disk(&editor, 0, 0),
        ["level", "extra", "quality"]
    );
}

#[test]
fn a_later_delete_or_a_reload_drops_the_deleted_string() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.click("search-string-0-delete");
    editor.right_click("search-entry-1");
    editor.hold_menu_delete(500);
    assert!(!editor.shows("settings-undo"));

    editor.click("search-add-string");
    editor.replace("search-value", "new");
    editor.save();
    editor.click("search-string-0-delete");
    assert!(editor.shows("settings-undo"));
    editor.click("search-reload");
    assert!(!editor.shows("settings-undo"));
}

#[test]
fn calibration_state_opens_the_list_settings_without_calibrating() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-calibrate-0");
    assert_eq!(editor.text("search-list-name"), "상인");
    assert!(editor.shows("search-calibrate-editor"));
    editor.click("search-list-0");
    assert!(!editor.shows("search-list-name"));
}

#[test]
fn search_right_click_opens_disabled_actions_for_an_invalid_number() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-1");
    editor.replace("search-n-start", "9999999999999");
    editor.right_click("search-entry-1");
    assert!(editor.shows("settings-menu-duplicate-disabled"));
    assert!(editor.shows("settings-menu-delete-disabled"));
    assert_eq!(editor.text("search-n-start"), "9999999999999");
}

#[test]
fn search_tree_actions_allow_scrolling_the_list_underneath() {
    for id in ["search-list-0", "search-calibrate-0"] {
        let mut editor = Editor::open_scrollable(&long_lists());
        editor.click("search-list-0");
        let before = editor.bounds("search-list-0");
        let position = editor.bounds(id).center();
        editor.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..Default::default()
        });
        editor.cx.run_until_parked_with_frame();
        assert!(editor.bounds("search-list-0").top() < before.top(), "{id}");
    }
}

#[test]
fn layout_shift_search_header_keeps_its_targets_fixed_when_calibration_hides() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-list-0");
    let before = editor.bounds("search-list-0");
    let toggle = editor.bounds("search-list-0-enabled");
    for enabled in [false, true] {
        editor.click("search-list-0-enabled");
        assert_eq!(editor.shows("search-calibrate-0"), enabled);
        assert_eq!(editor.bounds("search-list-0"), before);
        assert_eq!(editor.bounds("search-list-0-enabled"), toggle);
    }
}

#[test]
fn search_lists_and_items_open_their_menus_on_right_click() {
    let items = |editor: &mut Editor| {
        let found = [
            "toggle",
            "duplicate",
            "move-up",
            "move-up-disabled",
            "move-down",
            "move-down-disabled",
            "delete-hold",
            "delete-disabled",
        ]
        .into_iter()
        .filter(|item| editor.shows(Box::leak(format!("settings-menu-{item}").into_boxed_str())))
        .collect::<Vec<_>>();
        editor.click("settings-layer-backdrop");
        found
    };
    let source = format!(
        "{}\n[[list]]\nid = \"universal\"\nname = \"범용\"\n",
        formatted()
    );
    let mut editor = Editor::open(Some(&source));
    let last = [
        "toggle",
        "duplicate",
        "move-up",
        "move-down-disabled",
        "delete-hold",
    ];
    for (thing, expected) in [
        (
            "search-entry-0",
            &["duplicate", "move-up-disabled", "move-down", "delete-hold"][..],
        ),
        ("search-list-1", &last),
        (
            "search-list-2",
            &[
                "toggle",
                "duplicate",
                "move-up-disabled",
                "move-down-disabled",
                "delete-disabled",
            ],
        ),
    ] {
        editor.click(thing);
        assert!(!editor.shows("search-menu"));
        editor.right_click(thing);
        assert_eq!(items(&mut editor), expected, "{thing} 우클릭");
    }
}

#[test]
fn condition_card_and_area_tabs_keep_inner_padding() {
    let mut editor = Editor::open(Some(CONDITIONS));
    let card = editor.bounds("search-condition-0");
    let label = editor.bounds("search-condition-0-town-add");
    let delete = editor.bounds("search-condition-0-delete");
    let (side, vertical) = editor.cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        (theme.px(10., scale), theme.px(8., scale))
    });
    assert!(card.right() > delete.right() && card.top() < delete.top());
    assert!(label.left() - card.left() > side);

    editor.click("search-condition-0-previous-add");
    let panel = editor.bounds("search-area-picker");
    let tab = editor.bounds("search-area-picker-act-1");
    assert!((tab.left() - panel.left() - vertical).abs() <= px(1.));
    assert!(tab.top() - panel.top() > px(1.));
}

#[test]
fn area_picker_keeps_close_and_choices_inside_a_small_window() {
    let mut editor = Editor::open_with_pack(Some(CONDITIONS), Game::Poe1, |pack| {
        for act in 3..=10 {
            let mut area = pack
                .names
                .areas
                .values()
                .find(|area| !area.is_town)
                .unwrap()
                .clone();
            area.act = act;
            area.ko = format!("{act}막 지역");
            pack.names
                .areas
                .insert(exile_core::ids::AreaId(format!("act-{act}")), area);
        }
    });
    editor.click("search-condition-0-previous-add");
    editor.click("search-area-picker-act-2");
    editor.cx.simulate_scale_factor_change(1.);
    editor
        .cx
        .update(|_, cx| cx.global_mut::<Theme>().font_size = 48);
    for (width, height) in [(1152., 768.), (780., 500.), (800., 320.)] {
        let viewport = gpui::size(px(width), px(height));
        editor.cx.simulate_resize(viewport);
        editor.cx.run_until_parked_with_frame();
        let panel = editor.bounds("search-area-picker");
        let close = editor.bounds("search-area-picker-close");
        let area = editor.bounds("search-area-남쪽 숲");
        let choices = editor.bounds("search-area-choices");
        assert!(
            choices.top() <= area.top() && choices.bottom() >= area.bottom(),
            "{choices:?} {area:?}"
        );
        for rect in [
            panel,
            close,
            area,
            editor.bounds("search-area-picker-act-10"),
        ] {
            assert!(
                rect.left() >= px(0.) && rect.right() <= viewport.width,
                "{rect:?}"
            );
            assert!(
                rect.top() >= px(0.) && rect.bottom() <= viewport.height,
                "{rect:?}"
            );
        }
        editor.cx.simulate_event(ScrollEvent {
            position: area.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-1500.))),
            ..Default::default()
        });
        editor.cx.run_until_parked_with_frame();
        assert_eq!(editor.bounds("search-area-picker-close"), close);
        let last = editor.bounds("search-area-몰락한 성소 유적");
        assert!(last.bottom() <= choices.bottom(), "{last:?} {choices:?}");
        assert!(last.top() >= choices.top(), "{last:?} {choices:?}");
        editor.click("search-area-picker-act-10");
        assert!(editor.shows("search-area-10막 지역"));
        editor.click("search-area-picker-act-2");
        assert_eq!(editor.bounds("search-area-남쪽 숲"), area);
    }
    editor.click("search-area-남쪽 숲");
    assert!(editor.shows("search-condition-0-previous-0"));
    editor.click("search-area-picker-close");
    assert!(!editor.shows("search-area-picker"));
}

#[test]
fn the_page_opens_closed_and_each_row_shows_its_expression() {
    let mut editor = Editor::open(Some(SOURCE));
    editor.click("search-entry-close");
    for hidden in [
        "search-entry-name",
        "search-list-name",
        "search-string-input-0",
    ] {
        assert!(!editor.shows(hidden), "{hidden}");
    }
    editor.click("search-list-0-entry-1-copy");
    assert_eq!(editor.clipboard_text().as_deref(), Some("tier:2"));
    assert!(!editor.shows("search-entry-name"));
}

#[test]
fn blank_strings_and_conditions_do_not_block_saving_and_are_not_saved() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.click("search-add-string");
    editor.click("search-add-condition");
    assert!(!editor.shows("input-invalid"));
    assert!(!editor.shows("search-next-issue"));
    assert!(!editor.shows("search-dirty"));
    editor.replace("search-string-input-0", "changed");
    editor.save();
    let saved = editor.parsed_disk().lists[0].entries[0].clone();
    assert_eq!(
        saved.body,
        EntryBody::Strings(vec!["changed".into(), "level".into()])
    );
    assert!(saved.when.is_empty());
    assert!(editor.shows("search-string-input-2"));
    assert!(editor.shows("search-condition-0"));

    editor.replace("search-string-input-2", "third");
    editor.save();
    assert_eq!(
        strings_on_disk(&editor, 0, 0),
        ["changed", "level", "third"]
    );
}

#[test]
fn switching_the_kind_back_restores_the_numbers() {
    let mut editor = Editor::open(Some(&formatted()));
    let before = editor.parsed_disk();
    editor.click("search-kind-number");
    assert!(
        !editor.shows("search-template"),
        "문자열이 둘이면 바꾸지 않는다"
    );

    editor.click("search-entry-1");
    editor.click("search-kind-strings");
    assert_eq!(editor.text("search-string-input-0"), "tier:2");
    editor.click("search-add-list");
    editor.click("search-new-id");
    editor.keys("enter");
    editor.click("search-add-list-cancel");
    editor.click("search-kind-number");
    assert_eq!(editor.text("search-n-max"), "10");
    editor.save();
    assert_eq!(editor.parsed_disk(), before);
}

#[test]
fn a_deleted_condition_returns_to_its_place() {
    let mut editor = Editor::open(Some(CONDITIONS));
    let before = editor.parsed_disk();
    editor.click("search-condition-0-delete");
    assert!(editor.shows("search-always"));
    editor.click("settings-undo");
    assert_eq!(editor.text("search-level-0-max"), "21");
    editor.save();
    assert_eq!(editor.parsed_disk(), before);
}

#[test]
fn a_long_expression_wraps_instead_of_being_cut() {
    let mut editor = Editor::open(Some(SOURCE));
    let one = editor.bounds("search-string-input-0").size.height;
    editor.replace("search-string-input-0", &"가".repeat(1000));
    assert!(editor.bounds("search-string-input-0").size.height > one);
}

#[test]
fn an_earlier_number_range_is_not_given_to_another_entry() {
    let source = SOURCE.replace(
        "[[list]]\nid = \"backup\"",
        "[[list.entry]]\nname = \"같은 글\"\nstrings = [\"tier:2\"]\n\n[[list]]\nid = \"backup\"",
    );
    let mut editor = Editor::open(Some(&source));
    editor.click("search-entry-1");
    editor.click("search-kind-strings");
    editor.drag("search-entry-2", "search-entry-close");
    editor.click("search-entry-1");
    assert_eq!(editor.text("search-entry-name"), "같은 글");
    editor.click("search-kind-number");
    assert_eq!(editor.text("search-value"), "tier:2");
}

#[test]
fn the_page_follows_the_caret_of_a_wrapped_expression() {
    let mut editor = Editor::open_scrollable(SOURCE);
    editor.click("search-string-0");
    editor.replace("search-value", &"가".repeat(3000));
    let caret_row = |editor: &mut Editor, bottom: bool| {
        editor.cx.run_until_parked_with_frame();
        let field = editor.bounds("search-string-input-0");
        let view = editor.bounds("search-entries");
        let edge = if bottom { field.bottom() } else { field.top() };
        assert!(field.size.height > view.size.height);
        assert!(
            edge >= view.top() - px(8.) && edge <= view.bottom() + px(8.),
            "{field:?} {view:?}"
        );
    };
    caret_row(&mut editor, true);
    editor.keys("home");
    caret_row(&mut editor, false);
    editor.keys("end");
    caret_row(&mut editor, true);
}

#[test]
fn the_caret_of_a_wrapped_expression_stays_above_the_message_band() {
    let mut editor = Editor::open(Some(&formatted()));
    editor.cx.simulate_resize(gpui::size(px(780.), px(360.)));
    editor.cx.run_until_parked_with_frame();
    editor.click("search-string-0");
    let source = fs::read_to_string(&editor.path).unwrap();
    fs::write(&editor.path, source.replace("level", "external")).unwrap();
    for text in ["가".repeat(3000), "나".repeat(3000)] {
        editor.replace("search-value", &text);
        editor.cx.advance_clock(std::time::Duration::from_secs(5));
        for _ in 0..3 {
            editor.cx.run_until_parked_with_frame();
        }
        let field = editor.bounds("search-string-input-0");
        let band = editor.bounds("settings-message-band");
        assert!(field.bottom() <= band.top() + px(8.), "{field:?} {band:?}");
    }
}
