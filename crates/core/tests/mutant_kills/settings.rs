use std::{fs, path::Path};

use exile_core::settings::{
    Draft, Hotkey, HotkeyError, KeyName, SettingKey, Settings, changed_count,
};

#[test]
fn reloading_keeps_the_original_list_for_conflicts_and_refreshes_other_defaults() {
    let base = Settings::default();
    let mut mine = base.clone();
    *SettingKey::GameExeNames.strings_mut(&mut mine) = vec!["Mine.exe".into()];
    mine.timing.copy_wait_ms = 170;
    let mut draft = Draft::clean(base.clone().into());
    draft.edit(&base, &mine);

    let mut disk = base.clone();
    disk.paths.game_exe_names = vec!["External.exe".into()];
    disk.timing.copy_wait_ms = 150;
    disk.debug.panel = true;
    draft.rebase(disk.into());

    assert!(!SettingKey::Panel.flag(&base));
    assert!(SettingKey::Panel.flag(&draft.to));
    assert_eq!(draft.seen.paths.game_exe_names, base.paths.game_exe_names);
    assert_eq!(draft.to.paths.game_exe_names, ["Mine.exe"]);
    assert_eq!(draft.to.timing.copy_wait_ms, 170);
    assert_eq!(changed_count(&draft.seen, &draft.to), 2);

    draft.discard(SettingKey::CopyWaitMs);
    assert_eq!(draft.to.timing.copy_wait_ms, 150);
    assert_eq!(changed_count(&draft.seen, &draft.to), 1);
}

#[test]
fn function_and_number_keys_round_trip_at_their_virtual_key_boundaries() {
    for (name, code) in [("F1", 0x70), ("F24", 0x87), ("0", 0x30), ("9", 0x39)] {
        let key = Hotkey::parse(name).unwrap().key;
        assert_eq!(key.virtual_key(), Some(code), "{name}");
        assert_eq!(KeyName::from_virtual_key(code), Some(key), "{name}");
    }
    assert_eq!(KeyName::Digit(10).virtual_key(), None);
    assert_eq!(KeyName::F(25).virtual_key(), None);
}

#[test]
fn invalid_hotkey_names_do_not_alias_digits_or_function_keys() {
    for name in ["?", "F01", "Q1", "한"] {
        assert_eq!(
            Hotkey::parse(name),
            Err(HotkeyError::UnknownName(name.into()))
        );
    }
}

#[test]
fn any_one_selected_window_can_activate_hold_view() {
    use exile_core::settings::PendingValue;

    let windows = [
        SettingKey::HoldViewGuideHint,
        SettingKey::HoldViewZoneLayout,
        SettingKey::HoldViewFadedGuide,
        SettingKey::HoldViewNotepad,
        SettingKey::HoldViewAlarm,
        SettingKey::HoldViewMapInfo,
        SettingKey::HoldViewMapTracker,
    ];
    let mut settings = Settings::default();
    for key in windows {
        key.assign(&mut settings, PendingValue::Bool(false));
    }
    assert!(!settings.hold_views().any());
    for key in windows {
        key.assign(&mut settings, PendingValue::Bool(true));
        assert!(settings.hold_views().any(), "{key:?}");
        key.assign(&mut settings, PendingValue::Bool(false));
    }
}

#[test]
fn a_shared_fragment_opens_only_its_enabled_dedicated_tab() {
    use exile_core::stash_ninja::Tab;

    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[stash_ninja]\nopen_breach_tab = true\nopen_ritual_tab = true\n",
    )
    .unwrap();
    let stash = &settings.stash_ninja;
    assert!(stash.opens_dedicated_tab(Tab::Breach));
    assert!(stash.opens_dedicated_tab(Tab::Ritual));
    assert!(!stash.opens_dedicated_tab(Tab::Delirium));
    assert!(!stash.opens_dedicated_tab(Tab::Abyss));
    assert!(!stash.opens_dedicated_tab(Tab::Fragments));
}

#[test]
fn map_event_notifications_require_poe1_and_the_main_switch() {
    use exile_core::{game::Game, settings::Feature};

    let mut settings = Settings::default();
    settings.map_events.hideout = true;
    assert!(!Feature::MapEvents.is_on(&settings));
    settings.map_events.enabled = true;
    assert!(Feature::MapEvents.is_on(&settings));

    settings.game = Game::Poe2;
    assert!(!Feature::MapEvents.is_on(&settings));
    assert!(Feature::MapEvents.is_on_for(&settings, Game::Poe1));
}

#[test]
fn legacy_shortcut_warning_identifies_a_non_tab_conflict() {
    let source = "[guide]\nenabled = false\n[hotkeys]\nguide_hint = 'F7'\ntoggle_settings = 'F7'\n";
    let parsed = Settings::parse_reporting(Path::new("settings.toml"), source).unwrap();
    assert_eq!(parsed.settings.hotkeys.guide_hint, None);
    assert_eq!(
        parsed.settings.hotkeys.toggle_settings,
        Some(Hotkey::parse("F7").unwrap())
    );
    assert!(!parsed.hint_warning.unwrap().contains("Tab"));
}

fn save_changes(source: &str, edit: impl FnOnce(&mut Settings)) -> String {
    use exile_core::settings::{changed_edits, save_edits};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, source).unwrap();
    let original = Settings::parse(&path, source).unwrap();
    let mut expected = original.clone();
    edit(&mut expected);
    let saved = save_edits(&path, &changed_edits(&original, &expected)).unwrap();
    assert_eq!(saved, expected);
    fs::read_to_string(path).unwrap()
}

#[test]
fn extending_an_inline_table_keeps_the_last_comment_and_crlf_separators() {
    let source = "timing = {\r\n  copy_wait_ms = 120 # copy\r\n}\r\n";
    let text = save_changes(source, |settings| {
        settings.timing.paste_delay_ms = 180;
        settings.timing.wheel_throttle_ms = 450;
    });
    assert!(text.contains("copy_wait_ms = 120, # copy\r\n"), "{text:?}");
    assert!(!text.replace("\r\n", "").contains('\n'), "{text:?}");
}

#[test]
fn deleting_a_duplicate_name_keeps_the_remaining_groups_metadata() {
    let source = "[chat_macros]\ngroups = [
        { name = '여행', key = 'F6', commands = ['/hideout'], extra = 1 }, # first
        { name = '여행', key = 'F7', commands = ['/dnd'], extra = 2 }, # second
    ]\n";
    let text = save_changes(source, |settings| {
        settings.chat_macros.groups.remove(0);
    });
    assert!(text.contains("extra = 2 }, # second"), "{text}");
    assert!(!text.contains("extra = 1"), "{text}");
}

#[test]
fn reusing_a_shortcut_does_not_inherit_the_removed_groups_metadata() {
    use exile_core::chat_macros::ChatGroup;

    let source = "[chat_macros]\ngroups = [{ name = '여행', key = 'F6', commands = ['/hideout'], extra = 1 }]\n";
    let text = save_changes(source, |settings| {
        settings.chat_macros.groups = vec![ChatGroup {
            name: "상태".into(),
            key: Some(Hotkey::parse("F6").unwrap()),
            commands: vec!["/dnd".into()],
        }];
    });
    assert!(!text.contains("extra"), "{text}");
}

#[test]
fn reordering_executable_names_preserves_the_inline_lists_spacing_and_quotes() {
    let source = "[paths]\ngame_exe_names = ['First.exe',  'Second.exe',\t'Third.exe']\n";
    let saved = save_changes(source, |settings| settings.paths.game_exe_names.swap(0, 1));
    assert_eq!(
        saved,
        "[paths]\ngame_exe_names = ['Second.exe',  'First.exe',\t'Third.exe']\n"
    );
}

#[test]
fn filling_an_empty_multiline_list_keeps_each_entry_on_its_own_crlf_line() {
    let saved = save_changes("[paths]\r\ngame_exe_names = [\r\n]\r\n", |settings| {
        settings.paths.game_exe_names = vec!["First.exe".into(), "Second.exe".into()];
    });
    assert_eq!(
        saved.lines().map(str::trim).collect::<Vec<_>>(),
        [
            "[paths]",
            "game_exe_names = [",
            "\"First.exe\",",
            "\"Second.exe\"",
            "]"
        ]
    );
    assert!(!saved.replace("\r\n", "").contains('\n'), "{saved:?}");
}

#[test]
fn appending_an_executable_keeps_comments_on_both_sides_of_the_first_name() {
    let source = "[paths]\ngame_exe_names = [ # launchers\n  # primary\n  'First.exe' # keep\n  , 'Second.exe'\n]\n";
    let saved = save_changes(source, |settings| {
        settings.paths.game_exe_names.push("Third.exe".into());
    });
    assert!(
        saved.contains("# launchers\n  # primary\n  'First.exe' # keep\n"),
        "{saved}"
    );
}

#[test]
fn toggling_the_guide_does_not_enable_old_map_notifications() {
    let text = save_changes(
        "[map_events]\nhideout = false\n[guide]\nenabled = true\n",
        |settings| {
            settings.map_events.hideout = true;
            settings.guide.enabled = false;
        },
    );
    let settings = Settings::parse(Path::new("settings.toml"), &text).unwrap();
    assert!(settings.map_events.hideout);
    assert!(!settings.map_events.enabled);
}

#[test]
fn a_shortcut_change_keeps_quick_view_disabled_until_explicitly_rebound() {
    let source = "[guide]\nenabled = false\n[hotkeys]\nguide_hint = 'F7'\ntoggle_settings = 'F7'\n";
    let saved = save_changes(source, |settings| {
        settings.hotkeys.toggle_settings = Some(Hotkey::parse("F8").unwrap());
    });
    let rebound = save_changes(&saved, |settings| {
        assert!(settings.hotkeys.guide_hint.is_none());
        settings.hotkeys.guide_hint = Some(Hotkey::parse("F7").unwrap());
    });
    let settings = Settings::parse(Path::new("settings.toml"), &rebound).unwrap();
    assert_eq!(
        settings.hotkeys.guide_hint,
        Some(Hotkey::parse("F7").unwrap())
    );
}

#[test]
fn invalid_utf8_is_reported_as_a_read_error_and_preserved() {
    use exile_core::settings::{SettingsSaveError, save_edits};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, [0xff]).unwrap();
    assert!(matches!(
        save_edits(&path, &[]),
        Err(SettingsSaveError::Read(error)) if error.kind() == std::io::ErrorKind::InvalidData
    ));
    assert_eq!(fs::read(path).unwrap(), [0xff]);
}

#[test]
fn only_rune_autocorrect_treats_legacy_separators_as_equivalent() {
    use exile_core::settings::{SettingEdit, save_edits};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "[extension]\nautocorrect = ['a§b']\n").unwrap();
    let edit = SettingEdit {
        section: "extension",
        key: "autocorrect",
        value: toml_edit::Value::Array(["a=>b"].into_iter().collect()),
    };
    save_edits(&path, &[edit]).unwrap();
    let saved: toml::Table = fs::read_to_string(path).unwrap().parse().unwrap();
    assert_eq!(saved["extension"]["autocorrect"][0].as_str(), Some("a=>b"));
}

#[test]
fn repeated_edits_use_the_last_value_for_both_existing_and_missing_keys() {
    use exile_core::settings::{SettingEdit, save_edits};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let edits = [150, 170].map(|value| SettingEdit {
        section: "timing",
        key: "copy_wait_ms",
        value: value.into(),
    });
    for source in ["[timing]\ncopy_wait_ms = 100\n", "[timing]\n", ""] {
        fs::write(&path, source).unwrap();
        let saved = save_edits(&path, &edits).unwrap();
        assert_eq!(saved.timing.copy_wait_ms, 170);
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .matches("copy_wait_ms")
                .count(),
            1
        );
    }
}

#[test]
fn stash_font_size_accepts_inheritance_and_explicit_boundary_sizes() {
    let read = |size| {
        Settings::parse(
            Path::new("settings.toml"),
            &format!("[stash_ninja]\nfont_size = {size}\n"),
        )
    };

    for size in [0, 8, 48] {
        assert_eq!(read(size).unwrap().stash_ninja.font_size, size);
    }
    for invalid in [7, 49] {
        assert!(read(invalid).is_err());
    }
}

#[test]
fn tree_shortcuts_have_distinct_localized_labels_in_conflict_reports() {
    use exile_core::{game::Game, settings::binding_label};
    use std::collections::HashSet;

    let mut labels = HashSet::new();
    for binding in [
        "tree_q",
        "tree_e",
        "tree_w",
        "tree_1",
        "tree_2",
        "tree_3",
        "tree_4",
        "tree_esc",
        "tree_lalt",
        "tree_ralt",
    ] {
        let label = binding_label(binding, Game::Poe1);
        assert!(label.contains("트리"), "{binding} → {label}");
        assert!(labels.insert(label), "{binding} → {label}");
    }
}

#[test]
fn the_tenth_command_in_a_chat_group_is_rejected_when_validating_edits() {
    use exile_core::input::ResolvedKey;

    let base = Settings::default();
    let mut pending = base.clone();
    let validate = |settings: &Settings| {
        settings.validate_edits_for_game(
            &base,
            base.game,
            Some(SettingKey::ChatMacroGroups),
            |hotkey| {
                let vk = hotkey.key.virtual_key().unwrap();
                Ok(ResolvedKey {
                    vk,
                    scan: vk,
                    extended: false,
                    modifiers: hotkey.modifiers.0,
                })
            },
        )
    };
    pending.chat_macros.groups[0].commands = (1..=9).map(|i| format!("/test {i}")).collect();
    assert!(validate(&pending).is_empty());

    pending.chat_macros.groups[0]
        .commands
        .push("/test 10".into());
    let errors = validate(&pending);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].key, Some(SettingKey::ChatMacroGroups));
    assert!(!errors[0].warning);
}
