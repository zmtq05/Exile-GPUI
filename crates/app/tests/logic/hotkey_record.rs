use exile_app::ui::{
    hotkey_record::{RecordOutcome, record_key},
    settings_window::{LocalKey, closes_settings},
};
use exile_core::settings::Hotkey;
use gpui::{Capslock, Keystroke, Modifiers, ModifiersChangedEvent};

fn us_layout(mut keystroke: Keystroke) -> Keystroke {
    if keystroke.modifiers.shift {
        let shifted = match keystroke.key.as_str() {
            "1" => Some("!"),
            "`" => Some("~"),
            "[" => Some("{"),
            "=" => Some("+"),
            _ => None,
        };
        if let Some(shifted) = shifted {
            keystroke.modifiers.shift = false;
            keystroke.key = shifted.into();
        }
    }
    keystroke
}

fn keystroke(key: &str, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        key: key.into(),
        modifiers,
        key_char: None,
    }
}

fn down(key: &Keystroke) -> LocalKey<'_> {
    LocalKey::Down {
        keystroke: key,
        is_held: false,
        numpad: false,
    }
}

fn record(key: &str, modifiers: Modifiers, allow_esc: bool) -> RecordOutcome {
    record_key(down(&keystroke(key, modifiers)), &us_layout, allow_esc)
}

fn assert_label(outcome: RecordOutcome, expected: &str) {
    let RecordOutcome::Recorded(hotkey) = outcome else {
        panic!("expected a recorded hotkey, got {outcome:?}");
    };
    assert_eq!(hotkey.label(), expected);
}

#[test]
fn letter_with_modifiers_records_normalized() {
    assert_label(
        record("f5", Modifiers::control_shift(), false),
        "Ctrl+Shift+F5",
    );
    assert_label(
        record("q", Modifiers::control_shift(), false),
        "Ctrl+Shift+Q",
    );
}

#[test]
fn modifier_only_is_pending() {
    let event = ModifiersChangedEvent {
        modifiers: Modifiers::control(),
        capslock: Capslock { on: true },
    };
    assert_eq!(
        record_key(
            LocalKey::Capslock {
                was_on: true,
                event: &event
            },
            &us_layout,
            false
        ),
        RecordOutcome::Pending
    );
    assert_eq!(
        record("shift", Modifiers::shift(), false),
        RecordOutcome::Pending
    );
}

#[test]
fn held_repeat_is_pending() {
    let keystroke = keystroke("escape", Modifiers::none());
    assert_eq!(
        record_key(
            LocalKey::Down {
                keystroke: &keystroke,
                is_held: true,
                numpad: false,
            },
            &us_layout,
            false
        ),
        RecordOutcome::Pending
    );
}

#[test]
fn shifted_digit_records_shift_digit() {
    assert_label(record("!", Modifiers::none(), false), "Shift+1");
    assert_label(record("!", Modifiers::control(), false), "Ctrl+Shift+1");
}

#[test]
fn shifted_backtick_records_shift_backtick() {
    assert_label(record("~", Modifiers::none(), false), "Shift+`");
}

#[test]
fn shifted_symbols_record_the_key_they_are_printed_on() {
    assert_label(record("{", Modifiers::none(), false), "Shift+[");
    assert_label(record("+", Modifiers::control(), false), "Ctrl+Shift+=");
}

#[test]
fn numpad_and_main_keys_with_the_same_character_stay_apart() {
    for (key, main, numpad) in [
        ("7", Some("7"), "Num7"),
        ("-", Some("-"), "NumSub"),
        (".", Some("."), "NumDot"),
        ("*", None, "NumMul"),
    ] {
        let keystroke = keystroke(key, Modifiers::none());
        let on_numpad = || LocalKey::Down {
            keystroke: &keystroke,
            is_held: false,
            numpad: true,
        };
        assert_label(record_key(on_numpad(), &us_layout, false), numpad);
        let closes = |name: &str, local| {
            let hotkey = Hotkey::parse(name).unwrap();
            closes_settings(Some(&hotkey), true, local, &us_layout)
        };
        assert!(closes(numpad, on_numpad()), "{numpad}");
        assert!(!closes(numpad, down(&keystroke)), "{numpad}");
        if let Some(main) = main {
            assert_label(record_key(down(&keystroke), &us_layout, false), main);
            assert!(!closes(main, on_numpad()), "{main}");
        }
    }
}

#[test]
fn escape_cancels_unless_allowed() {
    assert_eq!(
        record("escape", Modifiers::none(), false),
        RecordOutcome::Cancel
    );
    assert_label(record("escape", Modifiers::none(), true), "ESC");
}

#[test]
fn ctrl_escape_records_even_when_not_allowed() {
    assert_label(record("escape", Modifiers::control(), false), "Ctrl+ESC");
}

#[test]
fn capslock_change_records_capslock() {
    for was_on in [false, true] {
        let event = ModifiersChangedEvent {
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::none()
            },
            capslock: Capslock { on: !was_on },
        };
        assert_label(
            record_key(
                LocalKey::Capslock {
                    was_on,
                    event: &event,
                },
                &us_layout,
                false,
            ),
            "Alt+CapsLock",
        );
    }
}

#[test]
fn unsupported_key_is_unsupported() {
    for key in ["menu", "f25", "f01", "%"] {
        assert_eq!(
            record(key, Modifiers::none(), false),
            RecordOutcome::Unsupported
        );
    }
}

#[test]
fn win_modifier_maps_to_win() {
    let modifiers = Modifiers {
        platform: true,
        function: true,
        ..Modifiers::none()
    };
    assert_label(record("f1", modifiers, false), "Win+F1");
}

#[test]
fn all_plain_key_names_record_and_match_settings_close() {
    let names = (1..=24)
        .map(|n| (format!("f{n}"), format!("F{n}")))
        .chain(('a'..='z').map(|c| (c.to_string(), c.to_ascii_uppercase().to_string())))
        .chain(("0123456789`-=[]\\;',./".chars()).map(|c| (c.to_string(), c.to_string())))
        .chain(
            [
                ("home", "Home"),
                ("end", "End"),
                ("pageup", "PageUp"),
                ("pagedown", "PageDown"),
                ("insert", "Insert"),
                ("delete", "Delete"),
                ("up", "Up"),
                ("down", "Down"),
                ("left", "Left"),
                ("right", "Right"),
                ("tab", "Tab"),
                ("space", "Space"),
                ("enter", "Enter"),
                ("escape", "ESC"),
            ]
            .map(|(key, label)| (key.to_owned(), label.to_owned())),
        );
    for (key, label) in names {
        let keystroke = keystroke(&key, Modifiers::none());
        let RecordOutcome::Recorded(hotkey) = record_key(down(&keystroke), &us_layout, true) else {
            panic!("failed to record {key}");
        };
        assert_eq!(hotkey.label(), label);
        assert!(
            closes_settings(Some(&hotkey), true, down(&keystroke), &us_layout),
            "{key}"
        );
    }
}
