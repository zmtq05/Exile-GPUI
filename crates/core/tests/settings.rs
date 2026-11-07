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
