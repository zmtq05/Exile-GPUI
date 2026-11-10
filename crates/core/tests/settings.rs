use exile_core::settings::*;
use exile_core::*;
use std::path::Path;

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
