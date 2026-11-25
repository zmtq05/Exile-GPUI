use exile_core::settings::*;
use exile_core::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn hotkey_plain_and_case_insensitive() {
    assert_eq!(Hotkey::parse("F4").unwrap().key, KeyName::F(4));
    let h = Hotkey::parse("ctrl+shift+q").unwrap();
    assert_eq!(h.modifiers.0, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(h.key, KeyName::Letter(b'Q'));
    assert_eq!(Hotkey::parse("capslock").unwrap().key, KeyName::CapsLock);
}

#[test]
fn hotkey_errors() {
    assert!(matches!(
        Hotkey::parse("F25"),
        Err(HotkeyError::UnknownName(_))
    ));
    assert!(matches!(
        Hotkey::parse("Ctrl+Ctrl+Q"),
        Err(HotkeyError::DuplicateModifier(_))
    ));
    assert!(matches!(
        Hotkey::parse("Ctrl"),
        Err(HotkeyError::ModifierOnly)
    ));
    assert!(matches!(
        Hotkey::parse("Q+W"),
        Err(HotkeyError::MultipleKeys)
    ));
    assert!(matches!(Hotkey::parse("Ctrl+"), Err(HotkeyError::Empty)));
    assert!(matches!(Hotkey::parse(""), Err(HotkeyError::Empty)));
}

#[test]
fn default_text_equals_default_struct() {
    assert_eq!(
        Settings::parse(Path::new("settings.toml"), DEFAULT_SETTINGS_TOML).unwrap(),
        Settings::default()
    );
}

#[test]
fn bad_hotkey_reports_line() {
    let text = "[hotkeys]\nguide_prev = \"F3\"\nguide_next = \"F99\"\n";
    let d = Settings::parse(Path::new("settings.toml"), text).unwrap_err();
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
}

#[test]
fn unknown_field_is_error() {
    assert!(Settings::parse(Path::new("s.toml"), "[timing]\nlong_pres_ms = 900\n").is_err());
}

fn timing_error(line_text: &str) -> Diagnostic {
    let text = format!("[timing]\ncopy_wait_ms = 100\n{line_text}\n");
    Settings::parse(Path::new("settings.toml"), &text).unwrap_err()
}

#[test]
fn long_press_zero_is_rejected_at_its_line() {
    let d = timing_error("long_press_ms = 0");
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
}

#[test]
fn long_press_above_limit_is_rejected_at_its_line() {
    let d = timing_error("long_press_ms = 60001");
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
}

#[test]
fn omni_long_press_u32_max_is_rejected() {
    let d = timing_error("omni_long_press_ms = 4294967295");
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
}

#[test]
fn long_press_upper_bound_is_accepted() {
    let s = Settings::parse(
        Path::new("settings.toml"),
        "[timing]\nlong_press_ms = 60000\nomni_long_press_ms = 1\n",
    )
    .unwrap();
    assert_eq!(
        (s.timing.long_press_ms, s.timing.omni_long_press_ms),
        (60000, 1)
    );
}

#[test]
fn universal_empty_string_is_none() {
    let s = Settings::parse(Path::new("settings.toml"), "[hotkeys]\nuniversal = \"\"\n").unwrap();
    assert_eq!(s.hotkeys.universal, None);
}

#[test]
fn universal_parses_f2() {
    let s = Settings::parse(
        Path::new("settings.toml"),
        "[hotkeys]\nuniversal = \"F2\"\n",
    )
    .unwrap();
    assert_eq!(
        s.hotkeys.universal,
        Some(Hotkey {
            modifiers: Modifiers(0),
            key: KeyName::F(2)
        })
    );
}

#[test]
fn default_settings_has_no_universal() {
    let s = Settings::parse(Path::new("settings.toml"), DEFAULT_SETTINGS_TOML).unwrap();
    assert_eq!(s.hotkeys.universal, None);
    assert_eq!(Settings::default().hotkeys.universal, None);
}

#[test]
fn missing_universal_is_none() {
    let s = Settings::parse(
        Path::new("settings.toml"),
        "[hotkeys]\nomni = \"CapsLock\"\n",
    )
    .unwrap();
    assert_eq!(s.hotkeys.universal, None);
}

#[test]
fn invalid_universal_reports_line() {
    let d = Settings::parse(
        Path::new("settings.toml"),
        "[hotkeys]\nuniversal = \"F99\"\n",
    )
    .unwrap_err();
    assert_eq!((d.line, d.kind), (2, DiagnosticKind::Parse));
}

#[test]
fn missing_ui_fields_use_physical_font_defaults() {
    let path = Path::new("settings.toml");
    let legacy_text = "[debug]\npanel = true\n";
    let settings = Settings::parse(path, legacy_text).unwrap();
    assert_eq!(
        settings.ui,
        Ui {
            font_family: "Spoqa Han Sans Neo".into(),
            font_size: 14,
            guide_fade: false,
            guide_fade_seconds: 5,
        }
    );
    let settings = Settings::parse(path, "[ui]\nfont_family = 'Malgun Gothic'\n").unwrap();
    assert_eq!(settings.ui.font_family, "Malgun Gothic");
    assert_eq!(settings.ui.font_size, 14);
    assert!(!settings.ui.guide_fade);
    assert_eq!(settings.ui.guide_fade_seconds, 5);
}

#[test]
fn font_size_bounds_are_inclusive() {
    let path = Path::new("settings.toml");
    for size in [8, 48] {
        let text = format!("[ui]\nfont_size = {size}\n");
        assert_eq!(Settings::parse(path, &text).unwrap().ui.font_size, size);
    }
    for size in [7, 49] {
        let text = format!("[ui]\nfont_size = {size}\n");
        let err = Settings::parse(path, &text).unwrap_err();
        assert_eq!((err.line, err.kind), (2, DiagnosticKind::Parse));
    }
}

#[test]
fn guide_fade_seconds_bounds_are_inclusive() {
    let path = Path::new("settings.toml");
    for seconds in [1, 60] {
        let text = format!("[ui]\nguide_fade = true\nguide_fade_seconds = {seconds}\n");
        let ui = Settings::parse(path, &text).unwrap().ui;
        assert!(ui.guide_fade);
        assert_eq!(ui.guide_fade_seconds, seconds);
    }
    for seconds in [0, 61] {
        let text = format!("[ui]\nguide_fade_seconds = {seconds}\n");
        let err = Settings::parse(path, &text).unwrap_err();
        assert_eq!((err.line, err.kind), (2, DiagnosticKind::Parse));
    }
}

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exile-settings-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self) -> PathBuf {
        self.0.join("settings.toml")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn custom_ui() -> Ui {
    Ui {
        font_family: "Malgun Gothic".into(),
        font_size: 21,
        guide_fade: true,
        guide_fade_seconds: 12,
    }
}

#[test]
fn save_ui_preserves_comments_order_and_other_settings() {
    let dir = TestDir::new("preserves");
    let file = dir.file();
    let before = r#"# 사용자 설정
[debug] # 진단 설정
panel = true

[ui] # 화면 설정
  font_size  =  17 # 물리 px
# 글꼴 주석
font_family = "Original" # 글꼴 이름
guide_fade = false # 자동 숨김
guide_fade_seconds = 5 # 표시 시간

[hotkeys]
omni = "`" # 변경하지 않음
# 마지막 주석
"#;
    fs::write(&file, before).unwrap();
    let ui = custom_ui();
    save_ui(&file, &ui).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(
        saved,
        before
            .replace("=  17", "=  21")
            .replace("\"Original\"", "\"Malgun Gothic\"")
            .replace("guide_fade = false", "guide_fade = true")
            .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12")
    );
    let parsed = Settings::parse(&file, &saved).unwrap();
    assert_eq!(parsed.ui, ui);
    assert!(parsed.debug.panel);
}

#[test]
fn save_ui_adds_missing_section_without_replacing_legacy_settings() {
    let dir = TestDir::new("legacy");
    let file = dir.file();
    let before = "# 사용자 설정\n[debug]\npanel = true # 표시\n";
    fs::write(&file, before).unwrap();
    let ui = custom_ui();
    save_ui(&file, &ui).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with(before));
    let parsed = Settings::parse(&file, &saved).unwrap();
    assert_eq!(parsed.ui, ui);
    assert!(parsed.debug.panel);
}

#[test]
fn save_ui_creates_full_default_file_with_selected_font() {
    let dir = TestDir::new("new");
    let file = dir.file();
    let ui = custom_ui();
    save_ui(&file, &ui).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(
        saved,
        DEFAULT_SETTINGS_TOML
            .replace(
                "font_family = \"Spoqa Han Sans Neo\"",
                "font_family = \"Malgun Gothic\""
            )
            .replace("font_size = 14", "font_size = 21")
            .replace("guide_fade = false", "guide_fade = true")
            .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12")
    );
    assert_eq!(
        Settings::parse(&file, &saved).unwrap(),
        Settings {
            ui,
            ..Settings::default()
        }
    );
}

#[test]
fn save_ui_leaves_unreadable_or_unparseable_file_untouched() {
    let dir = TestDir::new("errors");
    let file = dir.file();
    for before in [
        &b"# invalid UTF-8: \xFF\n"[..],
        b"[ui\nfont_size = 17\n",
        b"ui = 17\n",
    ] {
        fs::write(&file, before).unwrap();
        assert!(save_ui(&file, &custom_ui()).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}

#[test]
fn save_ui_preserves_crlf_and_every_byte_outside_the_four_values() {
    let dir = TestDir::new("crlf");
    let file = dir.file();
    let before = concat!(
        "# 사용자 설정\r\n",
        "[ui] # 화면\r\n",
        "font_family  = \"Original\" # 글꼴\r\n",
        "# 물리 px\r\n",
        "font_size = 17 # 크기\r\n",
        "guide_fade = false # 자동 숨김\r\n",
        "guide_fade_seconds = 5 # 표시 시간\r\n",
        "\r\n",
        "[debug]\r\n",
        "panel = true # 표시\r\n",
    );
    for before in [before, before.trim_end_matches("\r\n")] {
        fs::write(&file, before).unwrap();
        save_ui(&file, &custom_ui()).unwrap();
        let expected = before
            .replace("\"Original\"", "\"Malgun Gothic\"")
            .replace("= 17", "= 21")
            .replace("guide_fade = false", "guide_fade = true")
            .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12");
        assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
    }
}

#[test]
fn save_ui_replaces_only_the_four_values_with_mixed_line_endings() {
    let dir = TestDir::new("mixed-line-endings");
    let file = dir.file();
    let before = concat!(
        "[ui] # 화면\r\n",
        "font_size  = 8 # 크기\r\n",
        "# 글꼴\r\n",
        "font_family = 'Original'\r\n",
        "guide_fade = false\r\n",
        "guide_fade_seconds = 5\r\n",
        "\r\n",
        "[debug] # 진단\n",
        "panel = true # 표시\n",
        "# 파일 끝",
    );
    fs::write(&file, before).unwrap();
    save_ui(&file, &custom_ui()).unwrap();
    let expected = before
        .replace("= 8", "= 21")
        .replace("'Original'", "\"Malgun Gothic\"")
        .replace("guide_fade = false", "guide_fade = true")
        .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12");
    assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
}

#[test]
fn save_ui_inserts_only_missing_entries_and_uses_the_adjacent_line_ending() {
    let dir = TestDir::new("insert");
    let file = dir.file();
    let ui = custom_ui();
    for (before, expected) in [
        (
            "[ui] # 화면\r\n[debug]\npanel = true\n",
            concat!(
                "[ui] # 화면\r\nfont_family = \"Malgun Gothic\"\r\nfont_size = 21\r\n",
                "guide_fade = true\r\nguide_fade_seconds = 12\r\n[debug]\npanel = true\n",
            ),
        ),
        (
            "[ui]\nfont_family = 'Original' # 글꼴\r\n[debug]\npanel = true\n",
            concat!(
                "[ui]\nfont_family = \"Malgun Gothic\" # 글꼴\r\nfont_size = 21\r\n",
                "guide_fade = true\r\nguide_fade_seconds = 12\r\n[debug]\npanel = true\n",
            ),
        ),
        (
            "[debug]\npanel = true\r\n",
            concat!(
                "[debug]\npanel = true\r\n[ui]\r\nfont_family = \"Malgun Gothic\"\r\nfont_size = 21\r\n",
                "guide_fade = true\r\nguide_fade_seconds = 12\r\n",
            ),
        ),
        (
            "ui.font_size = 17 # 크기\r\n[debug]\npanel = true\n",
            concat!(
                "ui.font_size = 21 # 크기\r\nui.font_family = \"Malgun Gothic\"\r\n",
                "ui.guide_fade = true\r\nui.guide_fade_seconds = 12\r\n[debug]\npanel = true\n",
            ),
        ),
        (
            "ui = { font_size = 17 } # 화면\r\n[debug]\npanel = true\n",
            concat!(
                "ui = { font_size = 21, font_family = \"Malgun Gothic\", ",
                "guide_fade = true, guide_fade_seconds = 12 } # 화면\r\n[debug]\npanel = true\n",
            ),
        ),
        (
            "ui = {} # 화면\r\n[debug]\npanel = true\n",
            concat!(
                "ui = {font_family = \"Malgun Gothic\", font_size = 21, ",
                "guide_fade = true, guide_fade_seconds = 12} # 화면\r\n[debug]\npanel = true\n",
            ),
        ),
    ] {
        fs::write(&file, before).unwrap();
        save_ui(&file, &ui).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert_eq!(saved, expected);
        assert_eq!(Settings::parse(&file, &saved).unwrap().ui, ui);
    }
}

#[test]
fn save_ui_leaves_settings_with_invalid_hotkey_untouched() {
    let dir = TestDir::new("invalid-hotkey");
    let file = dir.file();
    let before = b"[hotkeys]\nomni = 'F99'\n";
    fs::write(&file, before).unwrap();
    assert!(save_ui(&file, &custom_ui()).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn save_ui_rejects_invalid_font_size_without_creating_or_replacing_settings() {
    let dir = TestDir::new("invalid-size");
    let existing = dir.file();
    let missing = dir.0.join("missing.toml");
    let before = b"[ui]\nfont_size = 14\n";
    fs::write(&existing, before).unwrap();
    for font_size in [7, 49] {
        let ui = Ui {
            font_size,
            ..custom_ui()
        };
        assert!(save_ui(&existing, &ui).is_err(), "font size {font_size}");
        assert_eq!(fs::read(&existing).unwrap(), before);
        assert!(save_ui(&missing, &ui).is_err(), "font size {font_size}");
        assert!(!missing.try_exists().unwrap());
    }
}

#[test]
fn save_ui_rejects_invalid_guide_fade_seconds_without_replacing_settings() {
    let dir = TestDir::new("invalid-fade-seconds");
    let file = dir.file();
    let before = b"[ui]\nguide_fade = false\n";
    fs::write(&file, before).unwrap();
    for guide_fade_seconds in [0, 61] {
        let ui = Ui {
            guide_fade_seconds,
            ..custom_ui()
        };
        assert!(save_ui(&file, &ui).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}

#[test]
fn backtick_parses_in_any_hotkey_and_uses_keycap_label() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[hotkeys]\nomni = \"`\"\nguide_prev = \"Ctrl+`\"\n",
    )
    .unwrap();
    assert_eq!(settings.hotkeys.omni.key, KeyName::Backtick);
    assert_eq!(settings.hotkeys.guide_prev.key, KeyName::Backtick);
    assert_eq!(settings.hotkeys.omni.label(), "`");
    assert_eq!(settings.hotkeys.guide_prev.label(), "Ctrl+`");
    for (text, label) in [
        ("ctrl+f2", "Ctrl+F2"),
        ("capslock", "CapsLock"),
        ("win+alt+shift+ctrl+q", "Ctrl+Shift+Alt+Win+Q"),
        ("alt+0", "Alt+0"),
    ] {
        assert_eq!(Hotkey::parse(text).unwrap().label(), label);
    }
}

#[test]
fn window_toggle_keys_are_optional_independently() {
    let path = Path::new("settings.toml");
    let toggles = |h: Hotkeys| {
        [
            h.toggle_guide,
            h.toggle_guide_select,
            h.toggle_settings,
            h.toggle_debug,
        ]
    };
    for text in [
        "",
        DEFAULT_SETTINGS_TOML,
        "[hotkeys]\ntoggle_guide = ''\ntoggle_guide_select = ''\ntoggle_settings = ''\ntoggle_debug = ''\n",
    ] {
        let settings = Settings::parse(path, text).unwrap();
        assert_eq!(settings.hotkeys.omni.key, KeyName::CapsLock);
        assert_eq!(toggles(settings.hotkeys), [None; 4]);
    }
    let mixed = Settings::parse(
        path,
        "[hotkeys]\ntoggle_guide = ''\ntoggle_guide_select = 'Ctrl+F2'\ntoggle_settings = ''\ntoggle_debug = 'Shift+F8'\n",
    )
    .unwrap();
    assert_eq!(
        toggles(mixed.hotkeys),
        [
            None,
            Some(Hotkey {
                modifiers: Modifiers(Modifiers::CTRL),
                key: KeyName::F(2),
            }),
            None,
            Some(Hotkey {
                modifiers: Modifiers(Modifiers::SHIFT),
                key: KeyName::F(8),
            }),
        ]
    );
}
