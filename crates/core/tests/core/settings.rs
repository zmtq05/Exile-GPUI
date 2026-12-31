use exile_core::game::Game;
use exile_core::input::bindings::{BindingError, Mode, ResolvedKey, build_tables};
use exile_core::input::machine::ActionKey;
use exile_core::settings::*;
use exile_core::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn stash_colors_follow_the_theme_without_overwriting_custom_pairs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let old = r#"[stash_ninja]
text_color = "000000"
background_color = "00CC00" # keep
bookmark_text_color = "000000"
bookmark_background_color = "00CCCC"
"#;
    let defaults = StashNinjaSettings::default();
    assert!(defaults.text_color.is_empty() && defaults.background_color.is_empty());
    assert!(
        defaults.bookmark_text_color.is_empty() && defaults.bookmark_background_color.is_empty()
    );
    for source in ["", DEFAULT_SETTINGS_TOML, old] {
        assert_eq!(
            Settings::parse(&path, source).unwrap().stash_ninja,
            defaults
        );
    }
    for (value, custom) in [("00CC00", "#00cc00"), ("00CCCC", "012ABC")] {
        let s = Settings::parse(&path, &old.replace(value, custom))
            .unwrap()
            .stash_ninja;
        if value == "00CC00" {
            assert_eq!(
                (s.text_color.as_str(), s.background_color.as_str()),
                ("000000", custom)
            );
            assert!(s.bookmark_background_color.is_empty());
        } else {
            assert_eq!(
                (
                    s.bookmark_text_color.as_str(),
                    s.bookmark_background_color.as_str()
                ),
                ("000000", custom)
            );
            assert!(s.background_color.is_empty());
        }
    }
    fs::write(&path, old).unwrap();
    let base = Settings::parse(&path, old).unwrap();
    let mut next = base.clone();
    next.stash_ninja.text_color = "123456".into();
    let saved = save_settings(&path, &base, &next, resolve).unwrap();
    assert_eq!(saved.stash_ninja, next.stash_ninja);
    assert!(fs::read_to_string(&path).unwrap().contains("# keep"));
    next.stash_ninja.text_color = "000000".into();
    next.stash_ninja.background_color = "00CC00".into();
    let custom = save_settings(&path, &saved, &next, resolve).unwrap();
    assert_eq!(custom.stash_ninja, next.stash_ninja);
    assert_eq!(
        save_settings(&path, &custom, &base, resolve)
            .unwrap()
            .stash_ninja,
        defaults
    );
    assert!(Settings::parse(&path, "[stash_ninja]\ntext_color = 'zz'").is_err());
}

#[test]
fn rune_colors_follow_the_theme_only_for_exact_legacy_defaults() {
    let path = Path::new("settings.toml");
    let defaults = RuneNinjaSettings::default();
    assert!(defaults.color_high.is_empty());
    assert!(defaults.color_stack.is_empty());
    assert!(defaults.color_unknown.is_empty());
    let old = r#"[rune_ninja]
color_high = "00FF00"
color_stack = "FFFF00"
color_unknown = "FF8000"
"#;
    for source in ["", DEFAULT_SETTINGS_TOML, old] {
        assert_eq!(Settings::parse(path, source).unwrap().rune_ninja, defaults);
    }
    for (key, custom) in [
        (SettingKey::RuneNinjaColorHigh, "00ff00"),
        (SettingKey::RuneNinjaColorStack, "#FFFF00"),
        (SettingKey::RuneNinjaColorUnknown, "00FF00"),
    ] {
        let parse = |value: &str| {
            Settings::parse(path, &format!("[rune_ninja]\n{} = '{value}'", key.name()))
        };
        assert_eq!(parse("").unwrap().rune_ninja, defaults);
        assert_eq!(key.text(&parse(custom).unwrap()), custom);
        assert!(parse("zzzzzz").is_err());
    }
}

#[test]
fn rune_colors_keep_an_explicit_legacy_rgb_after_a_partial_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let old = r##"[rune_ninja]
color_high = "00FF00"
color_stack = "FFFF00" # keep
color_unknown = "#FF8000"
"##;
    fs::write(&path, old).unwrap();
    let base = Settings::parse(&path, old).unwrap();
    assert!(base.rune_ninja.color_high.is_empty());
    assert!(base.rune_ninja.color_stack.is_empty());
    assert_eq!(base.rune_ninja.color_unknown, "#FF8000");
    let mut next = base.clone();
    next.rune_ninja.color_high = "00FF00".into();
    let saved = save_settings(&path, &base, &next, resolve).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("# keep"));
    assert_eq!(
        Settings::parse(&path, &text).unwrap().rune_ninja,
        next.rune_ninja
    );
    let reset = save_settings(&path, &saved, &base, resolve).unwrap();
    assert_eq!(reset.rune_ninja, base.rune_ninja);
}

#[test]
fn guide_picture_scales_default_validate_and_save_independently() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let legacy = "[guide]\nenabled = true\n";
    fs::write(&path, legacy).unwrap();
    let base = Settings::parse(&path, legacy).unwrap();
    assert_eq!((base.guide.layout_scale, base.guide.hint_scale), (70, 70));
    let mut pending = base.clone();
    for value in [40, 50, 60, 70, 75, 80, 90, 100, 110] {
        let valid = matches!(value, 50 | 60 | 70 | 80 | 90 | 100);
        pending.guide.layout_scale = value;
        pending.guide.hint_scale = value;
        let errors = validate(&pending, None, resolve);
        for key in [SettingKey::LayoutScale, SettingKey::HintScale] {
            let text = format!("{legacy}{} = {value}", key.name());
            assert_eq!(Settings::parse(&path, &text).is_ok(), valid);
            assert_eq!(errors.iter().any(|e| e.key == Some(key)), !valid);
        }
    }
    pending.guide.layout_scale = 50;
    pending.guide.hint_scale = 100;
    save_settings(&path, &base, &pending, resolve).unwrap();
    let saved = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.guide, pending.guide);
}

#[test]
fn guide_xp_penalty_and_datapack_auto_restart_default_on_and_round_trip() {
    let legacy = "[ui]\nfont_size = 14 # keep\n";
    let path = Path::new("settings.toml");
    let base = Settings::parse(path, legacy).unwrap().live_settings();
    assert!(base.guide.guide_xp_penalty);
    assert!(
        Settings::parse(path, DEFAULT_SETTINGS_TOML)
            .unwrap()
            .app
            .datapack_auto_restart
    );
    assert!(base.app.datapack_auto_restart);
    let mut no_penalty = base.clone();
    no_penalty.guide.guide_xp_penalty = false;
    let mut no_restart = base.clone();
    no_restart.app.datapack_auto_restart = false;
    for off in [no_penalty, no_restart] {
        let dir = TestDir::new();
        let path = dir.file();
        fs::write(&path, legacy).unwrap();
        save_live_settings(&path, &base, &off).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("font_size = 14 # keep"));
        assert_eq!(Settings::parse(&path, &saved).unwrap().live_settings(), off);
        save_live_settings(&path, &off, &base).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(
            Settings::parse(&path, &saved).unwrap().live_settings(),
            base
        );
    }
}

#[test]
fn essence_setting_round_trips_from_settings_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let legacy = "[ui]
font_size = 14 # keep
[cheatsheets]
enabled = true
";
    fs::write(&path, legacy).unwrap();
    let base = Settings::parse(&path, legacy).unwrap();
    assert!(base.cheatsheets.essence_tooltip);
    let mut pending = base.clone();
    pending.cheatsheets.essence_tooltip = false;
    save_settings(&path, &base, &pending, resolve).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("font_size = 14 # keep"));
    let loaded = Settings::parse(&path, &saved).unwrap();
    assert!(!loaded.cheatsheets.essence_tooltip);
}

#[test]
fn vendor_alert_root_edits_preserve_comments_and_sections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let base = Settings::default();
    let pending = Settings {
        vendor_alert: VendorAlert::LevelUp,
        vendor_alert_max_level: 100,
        ..base.clone()
    };
    assert_eq!(changed_count(&base, &pending), 2);

    for (before, expected) in [
        (
            "\u{feff}[ui]\nfont_size = 14\n",
            "\u{feff}vendor_alert = \"level_up\"\nvendor_alert_max_level = 100\n[ui]\nfont_size = 14\n",
        ),
        (
            "# UI\r\n[ui]\r\nfont_size = 14 # size",
            "vendor_alert = \"level_up\"\r\nvendor_alert_max_level = 100\r\n# UI\r\n[ui]\r\nfont_size = 14 # size",
        ),
        (
            "vendor_alert  = 'town' # mode\n# UI\n[ui]\nfont_size = 14\n",
            "vendor_alert  = \"level_up\" # mode\nvendor_alert_max_level = 100\n# UI\n[ui]\nfont_size = 14\n",
        ),
    ] {
        fs::write(&path, before).unwrap();
        let saved = save_settings(&path, &base, &pending, resolve).unwrap();
        assert_eq!(saved.vendor_alert, VendorAlert::LevelUp);
        assert_eq!(saved.vendor_alert_max_level, 100);
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn vendor_alert_level_bounds_apply_to_parse_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let base = Settings::parse(&path, "").unwrap();
    assert_eq!(base.vendor_alert, VendorAlert::Town);
    assert_eq!(base.vendor_alert_max_level, 65);
    for level in [0, 1, 100, 101] {
        let valid = (1..=100).contains(&level);
        assert_eq!(
            Settings::parse(&path, &format!("vendor_alert_max_level = {level}")).is_ok(),
            valid
        );
        let before = "vendor_alert_max_level = 65 # cap\n";
        fs::write(&path, before).unwrap();
        let pending = Settings {
            vendor_alert_max_level: level,
            ..base.clone()
        };
        assert_eq!(
            save_settings(&path, &base, &pending, resolve).is_ok(),
            valid
        );
        if !valid {
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
    }
}

#[test]
fn qol_hotkeys_round_trip_and_each_disabled_module_omits_its_binding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "").unwrap();
    let base = Settings::parse(&path, "").unwrap();
    assert!(base.qol.notepad_enabled && base.qol.alarm_enabled);
    assert!(!base.qol.stash_wheel);
    assert!(!base.qol.stash_wheel_reverse);
    assert!(base.hotkeys.toggle_notepad.is_none() && base.hotkeys.toggle_alarm.is_none());
    let mut pending = base.clone();
    pending.qol.stash_wheel = true;
    pending.qol.stash_wheel_reverse = true;
    pending.hotkeys.toggle_notepad = Some(Hotkey::parse("F11").unwrap());
    pending.hotkeys.toggle_alarm = Some(Hotkey::parse("F12").unwrap());
    pending.hotkeys.quick_note = Some(Hotkey::parse("F7").unwrap());
    save_settings(&path, &base, &pending, resolve).unwrap();
    let loaded = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        loaded.hotkeys.toggle_notepad,
        pending.hotkeys.toggle_notepad
    );
    assert_eq!(loaded.hotkeys.toggle_alarm, pending.hotkeys.toggle_alarm);
    assert!(loaded.qol.stash_wheel);
    assert!(loaded.qol.stash_wheel_reverse);
    let note = resolve(&loaded.hotkeys.toggle_notepad.unwrap()).unwrap();
    let alarm = resolve(&loaded.hotkeys.toggle_alarm.unwrap()).unwrap();
    let quick = resolve(&loaded.hotkeys.quick_note.unwrap()).unwrap();
    for (notepad_enabled, alarm_enabled) in
        [(true, true), (false, true), (true, false), (false, false)]
    {
        let mut settings = loaded.clone();
        settings.qol.notepad_enabled = notepad_enabled;
        settings.qol.alarm_enabled = alarm_enabled;
        let tables = build_tables(&settings, resolve).unwrap();
        let table = &tables[Mode::Default as usize];
        assert_eq!(
            table.get(note.index(), note.modifiers).map(|b| b.action),
            notepad_enabled.then_some(ActionKey::ToggleNotepad)
        );
        assert_eq!(
            table.get(quick.index(), quick.modifiers).map(|b| b.action),
            notepad_enabled.then_some(ActionKey::QuickNote)
        );
        assert_eq!(
            table.get(alarm.index(), alarm.modifiers).map(|b| b.action),
            alarm_enabled.then_some(ActionKey::ToggleAlarm)
        );
        settings.hotkeys.toggle_notepad = Some(settings.hotkeys.omni);
        let errors = validate(&settings, Some(SettingKey::ToggleNotepad), resolve);
        assert_eq!(!errors.is_empty(), notepad_enabled);
        settings.hotkeys.toggle_notepad = loaded.hotkeys.toggle_notepad;
        settings.hotkeys.quick_note = Some(settings.hotkeys.omni);
        let errors = validate(&settings, Some(SettingKey::QuickNote), resolve);
        assert_eq!(!errors.is_empty(), notepad_enabled);
        settings.hotkeys.quick_note = loaded.hotkeys.quick_note;
        settings.hotkeys.toggle_alarm = Some(settings.hotkeys.omni);
        let errors = validate(&settings, Some(SettingKey::ToggleAlarm), resolve);
        assert_eq!(!errors.is_empty(), alarm_enabled);
    }
    pending.qol.notepad_enabled = false;
    pending.qol.alarm_enabled = false;
    save_settings(&path, &loaded, &pending, resolve).unwrap();
    let disabled = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(disabled.qol, pending.qol);
}

#[test]
fn anoints_settings_round_trip_and_disabled_hotkeys_are_omitted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "").unwrap();
    let base = Settings::parse(&path, "").unwrap();
    assert!(base.anoints.enabled);
    assert!(base.hotkeys.toggle_anoints.is_none());

    let mut pending = base.clone();
    pending.hotkeys.toggle_anoints = Some(Hotkey::parse("F11").unwrap());
    save_settings(&path, &base, &pending, resolve).unwrap();
    let loaded = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        loaded.hotkeys.toggle_anoints,
        pending.hotkeys.toggle_anoints
    );
    let key = resolve(&loaded.hotkeys.toggle_anoints.unwrap()).unwrap();
    let tables = build_tables(&loaded, resolve).unwrap();
    assert_eq!(
        tables[Mode::Default as usize]
            .get(key.index(), key.modifiers)
            .unwrap()
            .action,
        ActionKey::ToggleAnoints
    );
    pending.anoints.enabled = false;
    save_settings(&path, &loaded, &pending, resolve).unwrap();
    let disabled = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!disabled.anoints.enabled);
    assert!(
        build_tables(&disabled, resolve).unwrap()[Mode::Default as usize]
            .get(key.index(), key.modifiers)
            .is_none()
    );
    pending.hotkeys.toggle_anoints = Some(pending.hotkeys.omni);
    assert!(validate(&pending, None, resolve).is_empty());
    pending.anoints.enabled = true;
    assert!(!validate(&pending, Some(SettingKey::ToggleAnoints), resolve).is_empty());
}

#[test]
fn regex_switch_defaults_on_for_todays_file_and_blocks_only_its_own_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let today = "[hotkeys]\nuniversal = \"F11\" # keep\n\n[anoints]\nenabled = true\n";
    fs::write(&path, today).unwrap();
    let base = Settings::parse(&path, today).unwrap();
    assert!(base.search_strings.enabled);
    let bound = |settings: &Settings| {
        build_tables(settings, resolve).unwrap()[Mode::Default as usize]
            .assigned()
            .map(|binding| binding.action)
            .collect::<Vec<_>>()
    };
    assert!(bound(&base).contains(&ActionKey::Universal));

    let mut pending = base.clone();
    pending.search_strings.enabled = false;
    save_settings(&path, &base, &pending, resolve).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains(today.trim_end()), "{saved}");
    let off = Settings::parse(&path, &saved).unwrap();
    assert_eq!(off, pending);
    assert!(!bound(&off).contains(&ActionKey::Universal));
    // 스마트키는 아이템 정보와 화면 감지도 열므로 그대로 둔다.
    assert!(bound(&off).contains(&ActionKey::Omni));
    assert!(!ActionKey::Universal.enabled(&off));
}

#[test]
fn disabled_module_tab_keeps_the_implicit_guide_hint_until_reenabled() {
    let ParsedSettings {
        mut settings,
        hint_warning: warning,
        ..
    } = Settings::parse_reporting(
        Path::new("settings.toml"),
        "[cheatsheets]\nenabled = false\n[hotkeys]\ntoggle_cheatsheet = 'Tab'\n",
    )
    .unwrap();
    assert_eq!(warning, None);
    assert_eq!(settings.hotkeys.guide_hint, Hotkey::parse("Tab").ok());
    assert!(validate(&settings, None, resolve).is_empty());
    settings.cheatsheets.enabled = true;
    let errors = validate(&settings, Some(SettingKey::ToggleCheatSheet), resolve);
    assert!(errors.iter().any(|error| {
        error.key == Some(SettingKey::ToggleCheatSheet) && error.message.contains("퀵뷰")
    }));
}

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
fn new_settings_use_pretendard_without_changing_legacy_defaults() {
    let dir = TestDir::new();
    let file = dir.file();
    let mut expected = Settings::default();
    assert_eq!(expected.ui.font_family, "Malgun Gothic");
    expected.ui.font_family = "Pretendard".into();
    assert_eq!(
        Settings::parse(&file, DEFAULT_SETTINGS_TOML).unwrap(),
        expected
    );
    assert_eq!(save_edits(&file, &[]).unwrap(), expected);
    assert_eq!(fs::read_to_string(&file).unwrap(), DEFAULT_SETTINGS_TOML);
}

#[test]
fn legacy_settings_enable_modules_without_explicit_flags() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[hotkeys]\nguide_next = 'F8'\n[chat_macros]\ngroups = [{ name = '테스트', key = 'F9', commands = ['/hideout'] }]\n",
    )
    .unwrap();
    assert!(settings.guide.enabled);
    assert!(settings.map_tracker.enabled);
    assert!(settings.cheatsheets.enabled);
    assert!(settings.chat_macros.enabled);
    assert_eq!(settings.hotkeys.guide_next, Hotkey::parse("F8").unwrap());
    assert_eq!(settings.chat_macros.groups[0].commands, ["/hideout"]);
}

#[test]
fn module_switches_round_trip_through_save_settings() {
    let dir = TestDir::new();
    let path = dir.file();
    let before =
        "[chat_macros]\ngroups = [{ name = '이동', key = 'F5', commands = ['/hideout'] }] # keep\n";
    fs::write(&path, before).unwrap();
    let base = Settings::parse(&path, before).unwrap();
    let mut disabled = base.clone();
    disabled.guide.enabled = false;
    disabled.map_tracker.enabled = false;
    disabled.cheatsheets.enabled = false;
    disabled.chat_macros.enabled = false;
    assert_eq!(changed_count(&base, &disabled), 4);

    for (previous, next) in [(&base, &disabled), (&disabled, &base)] {
        assert_eq!(
            save_settings(&path, previous, next, resolve).unwrap(),
            *next
        );
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(Settings::parse(&path, &saved).unwrap(), *next);
        assert!(saved.contains(before));
    }
}

#[test]
fn settings_and_hotkeys_share_feature_names() {
    for (key, label) in [
        (SettingKey::GuideEnabled, "액트 가이드"),
        (SettingKey::MapInfoEnabled, "모드 위험도"),
        (SettingKey::MapTrackerEnabled, "맵 기록"),
        (SettingKey::CheatSheetsEnabled, "치트시트"),
        (SettingKey::ChatMacrosEnabled, "채팅 명령"),
        (SettingKey::ChatMacroGroups, "채팅 명령 묶음"),
        (SettingKey::NotepadEnabled, "메모"),
        (SettingKey::ToggleNotepad, "스티커 메모"),
        (SettingKey::QuickNote, "퀵메모"),
        (SettingKey::Omni, "스마트키"),
        (SettingKey::Universal, "범용 정규식"),
        (SettingKey::MapInfoRecall, "마지막 맵 다시 보기"),
        (SettingKey::HoldViewNotepad, "퀵뷰: 스티커 메모"),
    ] {
        assert_eq!(key.label(Game::Poe1), label);
    }
    for (enabled, hotkey) in [
        (SettingKey::MapTrackerEnabled, SettingKey::ToggleMapTracker),
        (SettingKey::CheatSheetsEnabled, SettingKey::ToggleCheatSheet),
        (SettingKey::AnointsEnabled, SettingKey::ToggleAnoints),
        (SettingKey::AlarmEnabled, SettingKey::ToggleAlarm),
    ] {
        for game in [Game::Poe1, Game::Poe2] {
            assert_eq!(enabled.label(game), binding_label(hotkey.name(), game));
        }
    }
    assert_eq!(SettingKey::AnointsEnabled.label(Game::Poe1), "성유 조합");
    assert_eq!(SettingKey::AnointsEnabled.label(Game::Poe2), "감정 조합");
    assert_eq!(binding_label("enabled", Game::Poe1), "enabled");
}

#[test]
fn every_setting_has_a_korean_label() {
    for key in SettingKey::ALL {
        for game in [Game::Poe1, Game::Poe2] {
            let label = key.label(game);
            assert!(
                label.chars().any(|c| ('가'..='힣').contains(&c)) && !label.contains('_'),
                "{}: {label}",
                key.name()
            );
        }
    }
}

#[test]
fn chat_macros_default_and_group_parsing() {
    let defaults = Settings::parse(Path::new("settings.toml"), "").unwrap();
    assert_eq!(defaults.chat_macros.groups.len(), 1);
    assert_eq!(defaults.chat_macros.groups[0].name, "빠른 이동");
    assert_eq!(
        defaults.chat_macros.groups[0].key,
        Some(Hotkey::parse("F5").unwrap())
    );
    assert_eq!(
        defaults.chat_macros.groups[0].commands,
        [
            "/hideout",
            "/kingsmarch",
            "/monastery",
            "/menagerie",
            "/heist",
            "/sanctum",
            "/delve",
            "/guild",
        ]
    );

    let parsed = Settings::parse(
        Path::new("settings.toml"),
        "[chat_macros]\ngroups = [\n  { name = '이동', key = 'Ctrl+F6', commands = ['/hideout', '/guild'] },\n  { name = '기타', key = 'Alt+F7', commands = ['/exit', '/dnd'] },\n]\n",
    )
    .unwrap();
    assert_eq!(parsed.chat_macros.groups.len(), 2);
    assert_eq!(
        parsed.chat_macros.groups[0].key,
        Some(Hotkey::parse("Ctrl+F6").unwrap())
    );
    assert_eq!(
        parsed.chat_macros.groups[1].key,
        Some(Hotkey::parse("Alt+F7").unwrap())
    );
}

#[test]
fn chat_macros_reject_invalid_groups_and_commands() {
    let ten_groups = (0..10)
        .map(|i| format!("{{ name = 'g{i}', key = '', commands = [] }}"))
        .collect::<Vec<_>>()
        .join(", ");
    for invalid in [
        format!("groups = [{ten_groups}]"),
        "groups = [{ name = 'a', key = '', commands = ['  '] }]".into(),
        r#"groups = [{ name = "a", key = "", commands = ["/dnd\n/exit"] }]"#.into(),
        r#"groups = [{ name = "a", key = "", commands = ["/dnd\r"] }]"#.into(),
        r#"groups = [{ name = "a\nb", key = "", commands = ["/dnd"] }]"#.into(),
        "groups = [{ name = 'a', key = '', commands = ['/a', '/b', '/c', '/d', '/e', '/f', '/g', '/h', '/i', '/j'] }]".into(),
    ] {
        let error = Settings::parse(
            Path::new("settings.toml"),
            &format!("[chat_macros]\n{invalid}"),
        )
        .unwrap_err();
        assert_eq!(
            (error.line, error.kind),
            (2, DiagnosticKind::Parse),
            "{invalid}"
        );
    }
}

#[test]
fn bad_hotkey_reports_line() {
    let text = "[hotkeys]\nguide_prev = \"F3\"\nguide_next = \"F99\"\n";
    let d = Settings::parse(Path::new("settings.toml"), text).unwrap_err();
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
}

fn ignored_keys(text: &str) -> Vec<String> {
    Settings::parse_reporting(Path::new("settings.toml"), text)
        .unwrap()
        .ignored_keys
}

#[test]
fn unknown_keys_are_skipped_and_reported_while_the_rest_is_kept() {
    let text = "retired = 1\n[timing]\nlong_pres_ms = 900\nlong_press_ms = 700\n\
        [ui.overlay_opacities]\nretired = 50\n[map_info]\nretired = true\nmin_quantity = 80\n\
        [chat_macros]\nretired = []\n[retired_section]\nkey = 1\n";
    let parsed = Settings::parse_reporting(Path::new("settings.toml"), text).unwrap();
    let mut ignored = parsed.ignored_keys;
    ignored.sort_unstable();
    assert_eq!(
        ignored,
        [
            "chat_macros.retired",
            "map_info.retired",
            "retired",
            "retired_section",
            "timing.long_pres_ms",
            "ui.overlay_opacities.retired",
        ]
    );
    assert_eq!(parsed.settings.timing.long_press_ms, 700);
    assert_eq!(parsed.settings.map_info.min_quantity, 80);
}

#[test]
fn saving_keeps_unknown_keys_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "[qol]\nretired = 1\nalarm_enabled = false\n").unwrap();
    let base = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    let mut pending = base.clone();
    pending.qol.notepad_enabled = false;
    let saved = save_settings(&path, &base, &pending, resolve).unwrap();
    assert!(!saved.qol.notepad_enabled && !saved.qol.alarm_enabled);
    assert!(fs::read_to_string(&path).unwrap().contains("retired = 1"));
}

#[test]
fn qol_and_anoints_default_to_enabled_unless_disabled() {
    let path = Path::new("settings.toml");
    let defaults = Settings::parse(path, "[qol]\n[anoints]\n").unwrap();
    assert!(defaults.qol.alarm_enabled && defaults.anoints.enabled);

    let text = "[qol]\nalarm_enabled = false\n[anoints]\nenabled = false\n";
    let disabled = Settings::parse(path, text).unwrap();
    assert!(!disabled.qol.alarm_enabled && !disabled.anoints.enabled);
}

fn timing_error(line_text: &str) -> Diagnostic {
    let text = format!("[timing]\ncopy_wait_ms = 100\n{line_text}\n");
    Settings::parse(Path::new("settings.toml"), &text).unwrap_err()
}

#[test]
fn long_press_zero_is_rejected_at_its_line() {
    let d = timing_error("long_press_ms = 0");
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
    assert!(d.message.contains("0은 허용 범위"), "{}", d.message);
}

#[test]
fn long_press_above_limit_is_rejected_at_its_line() {
    let d = timing_error("long_press_ms = 60001");
    assert_eq!((d.line, d.kind), (3, DiagnosticKind::Parse));
    assert!(d.message.contains("60001은 허용 범위"), "{}", d.message);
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
fn copy_wait_ms_out_of_range_is_parse_error_with_line() {
    for (section, assignment) in [
        ("timing", "copy_wait_ms = 5000"),
        ("timing", "paste_delay_ms = 2001"),
        ("timing", "wheel_throttle_ms = 5001"),
        ("progress", "lookahead_steps = 21"),
        ("capture", "tolerance = 256"),
    ] {
        let text = format!("[{section}]\n{assignment}\n");
        let d = Settings::parse(Path::new("settings.toml"), &text).unwrap_err();
        assert_eq!((d.line, d.kind), (2, DiagnosticKind::Parse), "{assignment}");
    }
}

#[test]
fn general_numeric_bounds_are_inclusive() {
    for (copy, paste, wheel, steps, tolerance) in [(0, 0, 0, 0, 0), (2000, 2000, 5000, 20, 255)] {
        let text = format!(
            "[timing]\ncopy_wait_ms = {copy}\npaste_delay_ms = {paste}\nwheel_throttle_ms = {wheel}\n\
             [progress]\nlookahead_steps = {steps}\n[capture]\ntolerance = {tolerance}\n"
        );
        let settings = Settings::parse(Path::new("settings.toml"), &text).unwrap();
        assert_eq!(
            (
                settings.timing.copy_wait_ms,
                settings.timing.paste_delay_ms,
                settings.timing.wheel_throttle_ms,
                settings.progress.lookahead_steps,
                settings.capture.tolerance,
            ),
            (copy, paste, wheel, steps, tolerance)
        );
    }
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
fn theme_preset_defaults_to_carbon_and_reports_invalid_values_at_their_line() {
    let file = Path::new("settings.toml");
    let legacy = Settings::parse(file, "[ui]\nfont_size = 14\n").unwrap();
    assert_eq!(legacy.ui.theme_preset, ThemePreset::Carbon);
    assert!(DEFAULT_SETTINGS_TOML.contains("theme_preset = \"carbon\""));
    let error =
        Settings::parse(file, "[ui]\nfont_size = 14\ntheme_preset = 'obsidan'\n").unwrap_err();
    assert_eq!((error.line, error.kind), (3, DiagnosticKind::Parse));
}

#[test]
fn theme_preset_live_changes_preserve_comments_and_line_endings() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[ui]\r\ntheme_preset = \"carbon\" # 테마\r\nfont_size = 21 # 유지\r\n";
    let after = before.replace("carbon", "obsidian");
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap().live_settings();
    let mut next = base.clone();
    next.ui.theme_preset = ThemePreset::Obsidian;
    save_live_settings(&file, &base, &next).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), after);
    assert_eq!(
        Settings::parse(&file, &after).unwrap().live_settings(),
        next
    );
    save_live_settings(&file, &next, &base).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn missing_ui_fields_use_physical_font_defaults() {
    let path = Path::new("settings.toml");
    let legacy_text = "[debug]\npanel = true\n";
    let settings = Settings::parse(path, legacy_text).unwrap();
    assert_eq!(
        settings.live_settings(),
        LiveSettings {
            ui: DisplaySettings {
                theme_preset: ThemePreset::Carbon,
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: OverlayOpacities::default(),
                overlay_font_sizes: Default::default(),
            },
            app: AppSettings {
                auto_close_minutes: 0,
                datapack_auto_restart: true
            },
            guide: LiveGuideSettings {
                guide_fade_seconds: 0,
                campaign_timer: false,
                guide_xp_penalty: true,
                zone_layouts: true,
                lab_layout: false,
                slot_switch: true,
            }
        }
    );
    let settings = Settings::parse(path, "[ui]\nfont_family = 'Malgun Gothic'\n").unwrap();
    assert_eq!(settings.ui.font_family, "Malgun Gothic");
    assert_eq!(settings.ui.font_size, 14);
    assert!(settings.guide.zone_layouts);
    assert!(!settings.guide.lab_layout);

    assert_eq!(settings.guide.guide_fade_seconds, 0);
    assert!(!settings.guide.campaign_timer);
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
    for seconds in [0, 1, 60] {
        let text = format!("[guide]\nguide_fade_seconds = {seconds}\n");
        assert_eq!(
            Settings::parse(path, &text)
                .unwrap()
                .guide
                .guide_fade_seconds,
            seconds
        );
    }
    for seconds in [-1, 61] {
        let text = format!("[guide]\nguide_fade_seconds = {seconds}\n");
        let err = Settings::parse(path, &text).unwrap_err();
        assert_eq!((err.line, err.kind), (2, DiagnosticKind::Parse));
    }
}

struct TestDir(tempfile::TempDir);

impl TestDir {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn file(&self) -> PathBuf {
        self.0.path().join("settings.toml")
    }
}

#[test]
fn overlay_overrides_leave_the_global_opacity_unchanged() {
    let file = Path::new("settings.toml");
    let text = "[ui]\noverlay_opacity = 85\n[ui.overlay_opacities]\nguide = 60\nnotepad = 0\n";
    let ui = Settings::parse(file, text).unwrap().ui;
    assert_eq!(ui.overlay_opacity, 85);
    assert_eq!(ui.overlay_opacities.get(OverlayKind::Guide), Some(60));
    assert_eq!(ui.overlay_opacities.get(OverlayKind::Notepad), None);
    assert_eq!(ui.overlay_opacities.get(OverlayKind::Search), None);
}

#[test]
fn overlay_overrides_round_trip_from_legacy_settings_and_preserve_external_edits() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[ui]\r\noverlay_opacity = 75 # 유지\r\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap().live_settings();
    for &kind in OverlayOpacities::KINDS {
        assert_eq!(base.ui.overlay_opacities.get(kind), None);
    }
    let mut next = base.clone();
    next.ui.overlay_opacities.set(OverlayKind::Guide, Some(20));
    next.ui
        .overlay_opacities
        .set(OverlayKind::PobNotes, Some(100));
    save_live_settings(&file, &base, &next).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(
        saved,
        format!("{before}[ui.overlay_opacities]\r\nguide = 20\r\npob_notes = 100\r\n")
    );
    assert_eq!(
        Settings::parse(&file, &saved).unwrap().live_settings(),
        next
    );

    let external = saved.replace("pob_notes = 100", "pob_notes = 90 # 유지");
    fs::write(&file, &external).unwrap();
    let mut reset = next.clone();
    reset.ui.overlay_opacities.set(OverlayKind::Guide, None);
    save_live_settings(&file, &next, &reset).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(saved, external.replace("guide = 20", "guide = 0"));
    let ui = Settings::parse(&file, &saved).unwrap().ui;
    assert_eq!(ui.overlay_opacities.get(OverlayKind::Guide), None);
    assert_eq!(ui.overlay_opacities.get(OverlayKind::PobNotes), Some(90));
}

#[test]
fn overlay_overrides_and_missing_ui_keys_save_in_their_own_tables() {
    let dir = TestDir::new();
    let file = dir.file();
    for before in [
        "[ui.overlay_opacities]\nsearch = 80\n",
        "[ui]\n[ui.overlay_opacities]\nsearch = 80\n",
        "[ui]\noverlay_opacities.search = 80\n",
        "ui.overlay_opacities.search = 80\n",
        "ui = {}\n",
        "ui = { overlay_opacities = { search = 80 } }\n",
        "ui = { overlay_opacities.search = 80 }\n",
    ] {
        fs::write(&file, before).unwrap();
        let base = Settings::parse(&file, before).unwrap().live_settings();
        let mut next = base.clone();
        next.ui.overlay_opacity = 40;
        next.ui.overlay_opacities.set(OverlayKind::Guide, Some(60));
        save_live_settings(&file, &base, &next).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert_eq!(
            Settings::parse(&file, &saved).unwrap().live_settings(),
            next
        );
    }
}

#[test]
fn overlay_font_sizes_save_only_the_changed_overlay_and_can_follow_again() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[ui]\nfont_size = 18 # 유지\n[ui.overlay_font_sizes]\nnotepad = 24 # 유지\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap().live_settings();
    for &kind in OverlayFontSizes::KINDS {
        let expected = (kind == OverlayKind::Notepad).then_some(24);
        assert_eq!(base.ui.overlay_font_sizes.get(kind), expected, "{kind:?}");
    }
    let mut next = base.clone();
    next.ui.overlay_font_sizes.set(OverlayKind::Guide, Some(8));
    next.ui.overlay_font_sizes.set(OverlayKind::Lab, Some(48));
    save_live_settings(&file, &base, &next).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(saved, format!("{before}guide = 8\nlab = 48\n"));
    assert_eq!(
        Settings::parse(&file, &saved).unwrap().live_settings(),
        next
    );

    let mut reset = next.clone();
    reset.ui.overlay_font_sizes.set(OverlayKind::Guide, None);
    save_live_settings(&file, &next, &reset).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(saved, format!("{before}guide = 0\nlab = 48\n"));
    assert_eq!(
        Settings::parse(&file, &saved).unwrap().live_settings(),
        reset
    );
}

#[test]
fn overlay_font_sizes_reject_out_of_range_values_and_the_price_windows() {
    let dir = TestDir::new();
    let file = dir.file();
    let previous = LiveSettings::default();
    for size in [1, 7, 49] {
        let text = format!("[ui.overlay_font_sizes]\nguide = {size}\n");
        let err = Settings::parse(&file, &text).unwrap_err();
        assert_eq!((err.line, err.kind), (2, DiagnosticKind::Parse));
        let mut next = previous.clone();
        next.ui
            .overlay_font_sizes
            .set(OverlayKind::Guide, Some(size));
        assert!(matches!(save_live_settings(&file, &previous, &next),
            Err(SettingsSaveError::InvalidFontSize(value)) if value == size));
    }
    // 시세 창의 글자 크기는 룬 닌자·창고 시세 설정이 정한다.
    assert!(!OverlayFontSizes::KINDS.contains(&OverlayKind::PriceCheck));
    assert_eq!(
        ignored_keys("[ui.overlay_font_sizes]\nprice_check = 20\n"),
        ["ui.overlay_font_sizes.price_check"]
    );
}

#[test]
fn overlay_settings_round_trip_with_legacy_ui_sections() {
    let dir = TestDir::new();
    let file = dir.file();
    for section in ["", "[ui] # empty\n", "[ui]\nfont_size = 19 # keep\n"] {
        let before = format!("[debug]\npanel = true # keep\n{section}");
        fs::write(&file, &before).unwrap();
        let previous = Settings::parse(&file, &before).unwrap().live_settings();
        for (opacity, minutes) in [(20, 120), (100, 0)] {
            let mut next = previous.clone();
            next.ui.overlay_opacity = opacity;
            next.app.auto_close_minutes = minutes;
            let current = fs::read_to_string(&file).unwrap();
            save_live_settings(
                &file,
                &Settings::parse(&file, &current).unwrap().live_settings(),
                &next,
            )
            .unwrap();
            let saved = fs::read_to_string(&file).unwrap();
            assert!(saved.starts_with(&before));
            assert!(saved.contains(&format!("overlay_opacity = {opacity}")));
            assert!(saved.contains(&format!("auto_close_minutes = {minutes}")));
            let parsed = Settings::parse(&file, &saved).unwrap();
            assert_eq!(parsed.live_settings(), next);
            assert!(parsed.debug.panel);
        }
    }
}

#[test]
fn overlay_settings_reject_out_of_range_values_on_load_and_save() {
    let dir = TestDir::new();
    let file = dir.file();
    let previous = LiveSettings::default();
    for opacity in [10, 19, 101] {
        let mut next = previous.clone();
        next.ui.overlay_opacity = opacity;
        assert!(Settings::parse(&file, &format!("[ui]\noverlay_opacity = {opacity}")).is_err());
        assert!(matches!(save_live_settings(&file, &previous, &next),
            Err(SettingsSaveError::InvalidOverlayOpacity(value)) if value == opacity));

        let text = format!("[ui.overlay_opacities]\nguide = {opacity}\n");
        let err = Settings::parse(&file, &text).unwrap_err();
        assert_eq!((err.line, err.kind), (2, DiagnosticKind::Parse));
        let mut next = previous.clone();
        next.ui
            .overlay_opacities
            .set(OverlayKind::Guide, Some(opacity));
        assert!(matches!(save_live_settings(&file, &previous, &next),
            Err(SettingsSaveError::InvalidOverlayOpacity(value)) if value == opacity));
    }
    let mut next = previous.clone();
    next.app.auto_close_minutes = 121;
    for minutes in [-1, 121] {
        assert!(Settings::parse(&file, &format!("[app]\nauto_close_minutes = {minutes}")).is_err());
    }
    assert!(matches!(
        save_live_settings(&file, &previous, &next),
        Err(SettingsSaveError::InvalidAutoCloseMinutes(121))
    ));
    assert!(!file.exists());
}

#[test]
fn cheatsheet_tab_tokens_round_trip_and_restore_only_tabs_for_the_game() {
    use exile_core::{cheatsheets::SheetTab, state::app_state::AppState};

    let mut legacy = serde_json::to_value(AppState::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("cheatsheet_tab");
    let legacy = serde_json::from_value::<AppState>(legacy).unwrap();
    assert_eq!(legacy.cheatsheet_tab, None);

    for (game, other) in [(Game::Poe1, Game::Poe2), (Game::Poe2, Game::Poe1)] {
        let tabs = SheetTab::for_game(game);
        assert_eq!(legacy.restored_cheatsheet_tab(game), tabs[0]);
        for token in ["unknown", SheetTab::for_game(other)[0].token()] {
            let state = AppState {
                cheatsheet_tab: Some(token.into()),
                ..legacy.clone()
            };
            assert_eq!(state.restored_cheatsheet_tab(game), tabs[0]);
        }
        for &tab in tabs {
            assert_eq!(SheetTab::from_token(tab.token()), Some(tab));
            let state = AppState {
                cheatsheet_tab: Some(tab.token().into()),
                ..legacy.clone()
            };
            let loaded: AppState =
                serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
            assert_eq!(loaded.restored_cheatsheet_tab(game), tab);
        }
    }
    assert_eq!(SheetTab::from_token("unknown"), None);
}

fn custom_live() -> LiveSettings {
    LiveSettings {
        ui: DisplaySettings {
            theme_preset: ThemePreset::Carbon,
            font_family: "Malgun Gothic".into(),
            font_size: 21,
            overlay_opacity: 100,
            overlay_opacities: OverlayOpacities::default(),
            overlay_font_sizes: Default::default(),
        },
        app: AppSettings::default(),
        guide: LiveGuideSettings {
            guide_fade_seconds: 12,
            campaign_timer: true,
            guide_xp_penalty: true,
            zone_layouts: false,
            lab_layout: true,
            slot_switch: false,
        },
    }
}

#[test]
fn save_live_settings_preserves_comments_order_and_other_settings() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = r#"# 사용자 설정
[debug] # 진단 설정
panel = true

[ui] # 화면 설정
  font_size  =  17 # 물리 px
# 글꼴 주석
font_family = "Original" # 글꼴 이름
[guide]
guide_fade_seconds = 5 # 표시 시간
campaign_timer = false # 캠페인 타이머
zone_layouts = true
lab_layout = false # 미궁 배치 오버레이
slot_switch = true

[hotkeys]
omni = "`" # 변경하지 않음
# 마지막 주석
"#;
    fs::write(&file, before).unwrap();
    let live = custom_live();
    let previous = Settings::parse(&file, before).unwrap().live_settings();
    save_live_settings(&file, &previous, &live).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(
        saved,
        before
            .replace("=  17", "=  21")
            .replace("\"Original\"", "\"Malgun Gothic\"")
            .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12")
            .replace("campaign_timer = false", "campaign_timer = true")
            .replace("zone_layouts = true", "zone_layouts = false")
            .replace("lab_layout = false", "lab_layout = true")
            .replace("slot_switch = true", "slot_switch = false")
    );
    let parsed = Settings::parse(&file, &saved).unwrap();
    assert_eq!(parsed.live_settings(), live);
    assert!(parsed.debug.panel);
}

#[test]
fn save_live_settings_adds_missing_section_without_replacing_legacy_settings() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "# 사용자 설정\n[debug]\npanel = true # 표시\n";
    fs::write(&file, before).unwrap();
    let mut live = custom_live();
    live.app.auto_close_minutes = 15;
    live.app.datapack_auto_restart = false;
    live.ui.overlay_opacity = 80;
    live.ui.font_family = "Segoe UI".into();
    live.guide.guide_xp_penalty = false;
    save_live_settings(&file, &LiveSettings::default(), &live).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with(before));
    for section in ["[ui]", "[app]", "[guide]"] {
        assert_eq!(saved.matches(section).count(), 1);
    }
    let parsed = Settings::parse(&file, &saved).unwrap();
    assert_eq!(parsed.live_settings(), live);
    assert!(parsed.debug.panel);
}

#[test]
fn save_live_settings_creates_full_default_file_with_selected_font() {
    let dir = TestDir::new();
    let file = dir.file();
    let mut live = custom_live();
    live.ui.font_family = "Spoqa Han Sans Neo".into();
    save_live_settings(&file, &LiveSettings::default(), &live).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(
        saved,
        DEFAULT_SETTINGS_TOML
            .replace(
                "font_family = \"Pretendard\"",
                "font_family = \"Spoqa Han Sans Neo\""
            )
            .replace("font_size = 14", "font_size = 21")
            .replace("guide_fade_seconds = 0", "guide_fade_seconds = 12")
            .replace("campaign_timer = false", "campaign_timer = true")
            .replace("zone_layouts = true", "zone_layouts = false")
            .replace("lab_layout = false", "lab_layout = true")
            .replace("slot_switch = true", "slot_switch = false")
    );
    assert_eq!(
        Settings::parse(&file, &saved).unwrap().live_settings(),
        live
    );
}

#[test]
fn save_live_settings_leaves_unreadable_or_unparseable_file_untouched() {
    let dir = TestDir::new();
    let file = dir.file();
    for before in [
        &b"# invalid UTF-8: \xFF\n"[..],
        b"[ui\nfont_size = 17\n",
        b"ui = 17\n",
    ] {
        fs::write(&file, before).unwrap();
        assert!(save_live_settings(&file, &LiveSettings::default(), &custom_live()).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}

#[test]
fn save_live_settings_preserves_crlf_and_every_byte_outside_the_live_values() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = concat!(
        "# 사용자 설정\r\n",
        "[ui] # 화면\r\n",
        "font_family  = \"Original\" # 글꼴\r\n",
        "# 물리 px\r\n",
        "font_size = 17 # 크기\r\n",
        "[guide]\r\n",
        "guide_fade_seconds = 5 # 표시 시간\r\n",
        "campaign_timer = false # 캠페인 타이머\r\n",
        "zone_layouts = true\r\n",
        "lab_layout = false\r\n",
        "slot_switch = true\r\n",
        "\r\n",
        "[debug]\r\n",
        "panel = true # 표시\r\n",
    );
    for before in [before, before.trim_end_matches("\r\n")] {
        fs::write(&file, before).unwrap();
        let previous = Settings::parse(&file, before).unwrap().live_settings();
        save_live_settings(&file, &previous, &custom_live()).unwrap();
        let expected = before
            .replace("\"Original\"", "\"Malgun Gothic\"")
            .replace("= 17", "= 21")
            .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12")
            .replace("campaign_timer = false", "campaign_timer = true")
            .replace("zone_layouts = true", "zone_layouts = false")
            .replace("lab_layout = false", "lab_layout = true")
            .replace("slot_switch = true", "slot_switch = false");
        assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
    }
}

#[test]
fn save_live_settings_replaces_only_the_live_values_with_mixed_line_endings() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = concat!(
        "[ui] # 화면\r\n",
        "font_size  = 8 # 크기\r\n",
        "# 글꼴\r\n",
        "font_family = 'Original'\r\n",
        "[guide]\r\n",
        "guide_fade_seconds = 5\r\n",
        "campaign_timer = false\r\n",
        "zone_layouts = true\r\n",
        "lab_layout = false\r\n",
        "slot_switch = true\r\n",
        "\r\n",
        "[debug] # 진단\n",
        "panel = true # 표시\n",
        "# 파일 끝",
    );
    fs::write(&file, before).unwrap();
    let previous = Settings::parse(&file, before).unwrap().live_settings();
    save_live_settings(&file, &previous, &custom_live()).unwrap();
    let expected = before
        .replace("= 8", "= 21")
        .replace("'Original'", "\"Malgun Gothic\"")
        .replace("guide_fade_seconds = 5", "guide_fade_seconds = 12")
        .replace("campaign_timer = false", "campaign_timer = true")
        .replace("zone_layouts = true", "zone_layouts = false")
        .replace("lab_layout = false", "lab_layout = true")
        .replace("slot_switch = true", "slot_switch = false");
    assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
}

#[test]
fn save_live_settings_preserves_external_font_edit_between_toggle_saves() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = concat!(
        "[ui]\r\n",
        "font_family = \"Original\"\r\n",
        "[guide]\r\n",
        "campaign_timer = false\r\n",
    );
    fs::write(&file, before).unwrap();
    let initial = Settings::parse(&file, before).unwrap().live_settings();
    let mut baseline = initial.clone();
    baseline.guide.campaign_timer = true;
    save_live_settings(&file, &initial, &baseline).unwrap();
    let external = fs::read_to_string(&file).unwrap().replace(
        "font_family = \"Original\"",
        "  font_family  =  'External Font'   # 사용자 글꼴",
    );
    fs::write(&file, &external).unwrap();
    let mut next = baseline.clone();
    next.guide.guide_fade_seconds = 5;
    save_live_settings(&file, &baseline, &next).unwrap();

    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(saved, format!("{external}guide_fade_seconds = 5\r\n"));
    let parsed = Settings::parse(&file, &saved).unwrap();
    assert_eq!(parsed.ui.font_family, "External Font");
    assert!(parsed.guide.campaign_timer);
    assert_eq!(parsed.guide.guide_fade_seconds, 5);
}

#[test]
fn save_live_settings_inserts_only_missing_entries_and_uses_the_adjacent_line_ending() {
    let dir = TestDir::new();
    let file = dir.file();
    let mut live = LiveSettings::default();
    live.ui.font_family = "Segoe UI".into();
    live.ui.font_size = 21;
    for (before, expected) in [
        (
            "[ui] # 화면\r\n[debug]\npanel = true\n",
            concat!(
                "[ui] # 화면\r\nfont_family = \"Segoe UI\"\r\nfont_size = 21\r\n",
                "[debug]\npanel = true\n",
            ),
        ),
        (
            "[ui]\nfont_family = 'Original' # 글꼴\r\n[debug]\npanel = true\n",
            concat!(
                "[ui]\nfont_family = \"Segoe UI\" # 글꼴\r\nfont_size = 21\r\n",
                "[debug]\npanel = true\n",
            ),
        ),
        (
            "[debug]\npanel = true\r\n",
            "[debug]\npanel = true\r\n[ui]\r\nfont_family = \"Segoe UI\"\r\nfont_size = 21\r\n",
        ),
        (
            "ui.font_size = 17 # 크기\r\n[debug]\npanel = true\n",
            concat!(
                "ui.font_size = 21 # 크기\r\nui.font_family = \"Segoe UI\"\r\n",
                "[debug]\npanel = true\n",
            ),
        ),
        (
            "ui = { font_size = 17 } # 화면\r\n[debug]\npanel = true\n",
            concat!(
                "ui = { font_size = 21, font_family = \"Segoe UI\" } # 화면\r\n",
                "[debug]\npanel = true\n",
            ),
        ),
        (
            "ui = {} # 화면\r\n[debug]\npanel = true\n",
            concat!(
                "ui = {font_family = \"Segoe UI\", font_size = 21} # 화면\r\n",
                "[debug]\npanel = true\n",
            ),
        ),
    ] {
        fs::write(&file, before).unwrap();
        let previous = Settings::parse(&file, before).unwrap().live_settings();
        save_live_settings(&file, &previous, &live).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert_eq!(saved, expected);
        assert_eq!(
            Settings::parse(&file, &saved).unwrap().live_settings(),
            live
        );
    }
}

#[test]
fn save_live_settings_leaves_settings_with_invalid_hotkey_untouched() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = b"[hotkeys]\nomni = 'F99'\n";
    fs::write(&file, before).unwrap();
    assert!(save_live_settings(&file, &LiveSettings::default(), &custom_live()).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn save_live_settings_rejects_invalid_font_size_without_creating_or_replacing_settings() {
    let dir = TestDir::new();
    let existing = dir.file();
    let missing = dir.0.path().join("missing.toml");
    let before = b"[ui]\nfont_size = 14\n";
    fs::write(&existing, before).unwrap();
    for font_size in [7, 49] {
        let mut live = custom_live();
        live.ui.font_size = font_size;
        assert!(
            save_live_settings(&existing, &LiveSettings::default(), &live).is_err(),
            "font size {font_size}"
        );
        assert_eq!(fs::read(&existing).unwrap(), before);
        assert!(
            save_live_settings(&missing, &LiveSettings::default(), &live).is_err(),
            "font size {font_size}"
        );
        assert!(!missing.try_exists().unwrap());
    }
}

#[test]
fn save_live_settings_rejects_invalid_guide_fade_seconds_without_replacing_settings() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = b"[guide]\nguide_fade_seconds = 0\n";
    fs::write(&file, before).unwrap();
    for guide_fade_seconds in [61, 255] {
        let mut live = custom_live();
        live.guide.guide_fade_seconds = guide_fade_seconds;
        assert!(matches!(
            save_live_settings(&file, &LiveSettings::default(), &live),
            Err(SettingsSaveError::InvalidGuideFadeSeconds(seconds)) if seconds == guide_fade_seconds
        ));
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}

#[test]
fn symbol_navigation_and_numpad_names_survive_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let base = Settings::parse(&path, "").unwrap();
    for name in [
        "`", "-", "=", "[", "]", "\\", ";", "'", ",", ".", "/", "Home", "End", "PageUp",
        "PageDown", "Insert", "Delete", "Up", "Down", "Left", "Right", "Num0", "Num1", "Num2",
        "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9", "NumDot", "NumAdd", "NumSub",
        "NumMul", "NumDiv",
    ] {
        let label = format!("Ctrl+{name}");
        let hotkey = Hotkey::parse(&label.to_ascii_lowercase()).unwrap();
        assert_eq!(hotkey.label(), label);
        let vk = hotkey.key.virtual_key().unwrap();
        assert_eq!(KeyName::from_virtual_key(vk), Some(hotkey.key), "{name}");

        let mut pending = base.clone();
        pending.hotkeys.toggle_notepad = Some(hotkey);
        fs::write(&path, "").unwrap();
        save_settings(&path, &base, &pending, |hotkey| {
            let vk = hotkey.key.virtual_key().unwrap();
            Ok(ResolvedKey {
                vk,
                scan: vk,
                extended: false,
                modifiers: hotkey.modifiers.0,
            })
        })
        .unwrap();
        let loaded = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.hotkeys.toggle_notepad, Some(hotkey), "{name}");
    }
    assert!(Hotkey::parse("Num10").is_err());
}

#[test]
fn backtick_parses_in_any_hotkey_and_uses_keycap_label() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[hotkeys]\nomni = \"`\"\nguide_prev = \"Ctrl+`\"\n",
    )
    .unwrap();
    assert_eq!(settings.hotkeys.omni.key, KeyName::Symbol(b'`'));
    assert_eq!(settings.hotkeys.guide_prev.key, KeyName::Symbol(b'`'));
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
            h.toggle_cheatsheet,
            h.toggle_map_tracker,
        ]
    };
    for text in [
        "",
        DEFAULT_SETTINGS_TOML,
        "[hotkeys]\ntoggle_guide = ''\ntoggle_guide_select = ''\ntoggle_settings = ''\ntoggle_debug = ''\ntoggle_cheatsheet = ''\ntoggle_map_tracker = ''\n",
    ] {
        let settings = Settings::parse(path, text).unwrap();
        assert_eq!(settings.hotkeys.omni.key, KeyName::CapsLock);
        assert_eq!(toggles(settings.hotkeys), [None; 6]);
    }
    let mixed = Settings::parse(
        path,
        "[hotkeys]\ntoggle_guide = ''\ntoggle_guide_select = 'Ctrl+F2'\ntoggle_settings = ''\ntoggle_debug = 'Shift+F8'\ntoggle_cheatsheet = 'Alt+F2'\ntoggle_map_tracker = 'Win+F2'\n",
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
            Some(Hotkey {
                modifiers: Modifiers(Modifiers::ALT),
                key: KeyName::F(2),
            }),
            Some(Hotkey {
                modifiers: Modifiers(Modifiers::WIN),
                key: KeyName::F(2),
            }),
        ]
    );
}

#[test]
fn map_tracker_hotkey_saves_and_clears_in_existing_settings() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[hotkeys]\r\ntoggle_cheatsheet = 'Alt+F2' # 보존\r\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    assert_eq!(base.hotkeys.toggle_map_tracker, None);
    assert!(Settings::parse(&file, "[hotkeys]\ntoggle_map_tracker = 'Ctrl'\n").is_err());
    assert_eq!(
        binding_label(SettingKey::ToggleMapTracker.name(), Game::Poe1),
        "맵 기록"
    );

    let mut pending = base.clone();
    pending.hotkeys.toggle_map_tracker = Some(Hotkey::parse("ctrl+f2").unwrap());
    assert_eq!(
        save_settings(&file, &base, &pending, resolve).unwrap(),
        pending
    );
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("toggle_map_tracker = \"Ctrl+F2\"\r\n"));

    assert_eq!(
        save_settings(&file, &pending, &base, resolve).unwrap(),
        base
    );
    let cleared = fs::read_to_string(&file).unwrap();
    assert!(cleared.contains("toggle_map_tracker = \"\"\r\n"));
    assert!(cleared.starts_with(before));
}

#[test]
fn map_roll_thresholds_and_tracker_options_round_trip_from_legacy_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(
        &path,
        "[map_info]\nenabled = true\n[map_tracker]\nenabled = true\n",
    )
    .unwrap();
    let base = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(base.map_info, Default::default());
    assert_eq!(base.map_tracker, Default::default());
    assert!(!base.map_tracker.hide_when_paused);
    assert!(base.map_tracker.track_side_areas);
    assert!(base.map_tracker.untracked_mechanics.is_empty());

    let mut pending = base.clone();
    pending.map_info.min_quantity = 999;
    pending.map_info.min_rarity = 1;
    pending.map_info.min_pack_size = 55;
    pending.map_tracker.hide_when_paused = true;
    pending.map_tracker.track_side_areas = false;
    pending.map_tracker.untracked_mechanics = vec!["blight".into(), "harvest".into()];
    assert_eq!(changed_count(&base, &pending), 6);
    assert_eq!(
        save_settings(&path, &base, &pending, resolve).unwrap(),
        pending
    );
    assert_eq!(
        Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap(),
        pending
    );
    assert_eq!(
        save_settings(&path, &pending, &base, resolve).unwrap(),
        base
    );
}

#[test]
fn untracked_mechanics_reject_unknown_names() {
    let ok = Settings::parse(
        Path::new("settings.toml"),
        "[map_tracker]\nuntracked_mechanics = [\"harvest\", \"maven\"]\n",
    )
    .unwrap();
    assert_eq!(ok.map_tracker.untracked_mechanics, ["harvest", "maven"]);
    let d = Settings::parse(
        Path::new("settings.toml"),
        "[map_tracker]\nuntracked_mechanics = [\"수확\"]\n",
    )
    .unwrap_err();
    assert!(d.message.contains("`수확`"), "{}", d.message);
    assert!(d.message.contains("harvest"), "{}", d.message);
}

#[test]
fn map_roll_thresholds_enforce_inclusive_bounds_on_load_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let before = "[map_info]\nenabled = true\n";
    let base = Settings::parse(&path, before).unwrap();
    for (key, field) in [
        (
            SettingKey::MapInfoMinQuantity,
            (|s: &mut Settings| &mut s.map_info.min_quantity) as fn(&mut Settings) -> &mut u32,
        ),
        (SettingKey::MapInfoMinRarity, |s| &mut s.map_info.min_rarity),
        (SettingKey::MapInfoMinPackSize, |s| {
            &mut s.map_info.min_pack_size
        }),
    ] {
        for value in [0, 999, 1000] {
            let valid = value <= 999;
            assert_eq!(
                Settings::parse(&path, &format!("[map_info]\n{} = {value}", key.name())).is_ok(),
                valid
            );
            let mut pending = base.clone();
            *field(&mut pending) = value;
            fs::write(&path, before).unwrap();
            assert_eq!(
                save_settings(&path, &base, &pending, resolve).is_ok(),
                valid
            );
            if !valid {
                let errors = validate(&pending, None, resolve);
                assert_eq!(errors.len(), 1);
                assert_eq!(errors[0].key, Some(key));
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
            }
        }
    }
}

#[test]
fn map_info_defaults_and_rejects_bad_hotkeys() {
    let path = Path::new("settings.toml");
    for text in ["", DEFAULT_SETTINGS_TOML, "[map_info]\n"] {
        let settings = Settings::parse(path, text).unwrap();
        assert_eq!(
            settings.map_info,
            exile_core::map_info::MapInfoSettings::default()
        );
    }
    assert!(Settings::parse(path, "[hotkeys]\ntoggle_cheatsheet = 'Ctrl'\n").is_err());
}

#[test]
fn saves_new_settings_without_rewriting_map_thresholds() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[hotkeys]\r\ntoggle_cheatsheet = '' # 핫키\r\n\r\n[map_info]\r\nmin_quantity = 10 # 보존\r\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut pending = base.clone();
    pending.hotkeys.toggle_cheatsheet = Some(Hotkey::parse("ctrl+f2").unwrap());
    pending.map_info.enabled = false;

    assert_eq!(changed_count(&base, &pending), 2);
    assert_eq!(
        binding_label(SettingKey::ToggleCheatSheet.name(), Game::Poe1),
        "치트시트"
    );
    assert_eq!(SettingKey::MapInfoEnabled.label(Game::Poe1), "모드 위험도");
    assert_eq!(
        (
            SettingKey::MapInfoEnabled.section(),
            SettingKey::MapInfoEnabled.name()
        ),
        ("map_info", "enabled")
    );
    assert_eq!(
        save_settings(&file, &base, &pending, resolve).unwrap(),
        pending
    );
    let saved = fs::read_to_string(file).unwrap();
    assert!(saved.contains("toggle_cheatsheet = \"Ctrl+F2\" # 핫키\r\n"));
    assert!(saved.contains("enabled = false\r\n"));
    assert!(saved.contains("min_quantity = 10 # 보존\r\n"));
}

#[test]
fn explicit_game_controls_tree_binding_validation() {
    let mut pending = Settings::default();
    pending.hotkeys.toggle_debug = Some(Hotkey::parse("Q").unwrap());
    let errors = validate(&pending, None, resolve);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key, Some(SettingKey::ToggleDebug));
    assert!(
        pending
            .validate_for_game(Game::Poe2, None, resolve)
            .is_empty()
    );
}

#[test]
fn disabled_module_hotkeys_skip_registration_resolution_and_conflicts() {
    let file = Path::new("settings.toml");
    let hotkey = Hotkey::parse("F9").unwrap();
    let resolved = resolve(&hotkey).unwrap();
    let reject_hotkey = |candidate: &Hotkey| {
        if *candidate == hotkey {
            Err("unresolved test key".into())
        } else {
            resolve(candidate)
        }
    };
    for (module, key) in [
        (SettingKey::GuideEnabled, SettingKey::GuidePrev),
        (SettingKey::GuideEnabled, SettingKey::GuideNext),
        (SettingKey::GuideEnabled, SettingKey::ToggleGuide),
        (SettingKey::GuideEnabled, SettingKey::ToggleGuideSelect),
        (SettingKey::MapTrackerEnabled, SettingKey::ToggleMapTracker),
        (SettingKey::CheatSheetsEnabled, SettingKey::ToggleCheatSheet),
    ] {
        let text = format!(
            "[hotkeys]\n{} = 'F9'\n[{}]\nenabled = false\n",
            key.name(),
            module.section()
        );
        let mut disabled = Settings::parse(file, &text).unwrap();
        let mut enabled = Settings::parse(file, &text.replace("false", "true")).unwrap();
        for game in [Game::Poe1, Game::Poe2] {
            disabled.game = game;
            enabled.game = game;
            let tables = build_tables(&disabled, reject_hotkey).unwrap();
            assert!(
                tables
                    .iter()
                    .all(|table| table.get(resolved.index(), resolved.modifiers).is_none()),
                "{key:?}"
            );
            assert!(
                validate(&disabled, None, reject_hotkey).is_empty(),
                "{key:?}"
            );
            assert!(matches!(
                build_tables(&enabled, reject_hotkey),
                Err(BindingError::Resolve { setting, .. }) if setting == key.name()
            ));
            assert_eq!(validate(&enabled, None, reject_hotkey)[0].key, Some(key));

            let mut disabled_with_conflict = disabled.clone();
            disabled_with_conflict.hotkeys.toggle_settings = Some(hotkey);
            let mut enabled_with_conflict = enabled.clone();
            enabled_with_conflict.hotkeys.toggle_settings = Some(hotkey);
            assert!(
                build_tables(&disabled_with_conflict, resolve).is_ok(),
                "{key:?}"
            );
            assert!(
                validate(&disabled_with_conflict, None, resolve).is_empty(),
                "{key:?}"
            );
            assert!(matches!(
                build_tables(&enabled_with_conflict, resolve),
                Err(BindingError::Conflict { first, second })
                    if [first, second].contains(&key.name())
                        && [first, second].contains(&SettingKey::ToggleSettings.name())
            ));
            let errors = validate(&enabled_with_conflict, Some(key), resolve);
            assert_eq!(errors.len(), 1, "{key:?}");
            assert_eq!(errors[0].key, Some(key));
            assert!(!errors[0].warning);
        }
    }
}

#[test]
fn disabled_guide_keeps_omni_and_tree_bindings() {
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let tables = build_tables(&settings, resolve).unwrap();
    let passive_tree = resolve(&settings.hotkeys.game_passive_tree).unwrap();
    let omni = resolve(&settings.hotkeys.omni).unwrap();
    assert_eq!(
        tables[Mode::Default as usize]
            .get(omni.index(), omni.modifiers)
            .unwrap()
            .action,
        ActionKey::Omni
    );
    let tree = &tables[Mode::Tree as usize];
    for (index, action) in [
        (passive_tree.index(), ActionKey::TreeClose),
        (0x01, ActionKey::TreeClose),
        (0x10, ActionKey::TreePrev),
        (0x12, ActionKey::TreeNext),
        (0x11, ActionKey::TreeOverview),
        (0x02, ActionKey::TreeAscendancy(1)),
        (0x03, ActionKey::TreeAscendancy(2)),
        (0x04, ActionKey::TreeAscendancy(3)),
        (0x05, ActionKey::TreeAscendancy(4)),
        (0x38, ActionKey::TreeHide),
        (0x138, ActionKey::TreeHide),
    ] {
        assert_eq!(tree.get(index, 0).unwrap().action, action);
    }
}

pub(crate) fn resolve(hotkey: &Hotkey) -> Result<ResolvedKey, String> {
    let scan = match hotkey.key {
        KeyName::Letter(b'Q') => 0x10,
        KeyName::Letter(b'W') => 0x11,
        KeyName::Letter(b'E') => 0x12,
        KeyName::Letter(c) => 0x80 + u16::from(c - b'A'),
        KeyName::Digit(d @ 1..=4) => u16::from(d) + 1,
        KeyName::Digit(d) => 0xA0 + u16::from(d),
        KeyName::F(n) => 0xB0 + u16::from(n),
        KeyName::Esc => 0x01,
        KeyName::CapsLock => 0x3A,
        KeyName::Tab => 0x0F,
        KeyName::Space => 0x39,
        KeyName::Enter => 0x1C,
        KeyName::Symbol(b'`') => 0x29,
        other @ (KeyName::Symbol(_)
        | KeyName::Numpad(_)
        | KeyName::Home
        | KeyName::End
        | KeyName::PageUp
        | KeyName::PageDown
        | KeyName::Insert
        | KeyName::Delete
        | KeyName::Up
        | KeyName::Down
        | KeyName::Left
        | KeyName::Right) => return Err(format!("해석할 수 없는 시험 키: {other:?}")),
    };
    Ok(ResolvedKey {
        vk: scan,
        scan,
        extended: false,
        modifiers: hotkey.modifiers.0,
    })
}

#[test]
fn changed_edits_lists_only_differences_in_order() {
    let base = Settings::default();
    let mut pending = base.clone();
    pending.hotkeys.omni = Hotkey::parse("ctrl+q").unwrap();
    pending.hotkeys.toggle_debug = Some(Hotkey::parse("F9").unwrap());
    let edits = changed_edits(&base, &pending);
    assert_eq!(
        edits
            .iter()
            .map(|e| (e.section, e.key, e.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("hotkeys", "omni", Some("Ctrl+Q")),
            ("hotkeys", "toggle_debug", Some("F9"))
        ]
    );
}

fn edit(
    section: &'static str,
    key: &'static str,
    value: impl Into<toml_edit::Value>,
) -> SettingEdit {
    SettingEdit {
        section,
        key,
        value: value.into(),
    }
}

#[test]
fn save_edits_preserves_comments_crlf_and_other_values() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = DEFAULT_SETTINGS_TOML.replace('\n', "\r\n");
    fs::write(&file, &before).unwrap();
    let saved = save_edits(&file, &[edit("timing", "copy_wait_ms", 50)]).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 50);
    assert_eq!(
        fs::read(&file).unwrap(),
        before
            .replace("copy_wait_ms = 100", "copy_wait_ms = 50")
            .as_bytes()
    );
}

#[test]
fn save_edits_inline_and_dotted_tables() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "hotkeys = { omni = \"F2\" }\r\ntiming.copy_wait_ms = 50 # 보존\r\n";
    fs::write(&file, before).unwrap();
    let saved = save_edits(
        &file,
        &[
            edit("hotkeys", "omni", "F7"),
            edit("timing", "copy_wait_ms", 70),
            edit("hotkeys", "universal", "F6"),
        ],
    )
    .unwrap();
    assert_eq!(saved.hotkeys.omni, Hotkey::parse("F7").unwrap());
    assert_eq!(saved.hotkeys.universal, Some(Hotkey::parse("F6").unwrap()));
    assert_eq!(saved.timing.copy_wait_ms, 70);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "hotkeys = { omni = \"F7\", universal = \"F6\" }\r\ntiming.copy_wait_ms = 70 # 보존\r\n"
    );
}

#[test]
fn save_edits_inserts_after_trailing_comment_in_multiline_inline_table() {
    let dir = TestDir::new();
    let file = dir.file();
    for newline in ["\r\n", "\n"] {
        for comma in [",", ""] {
            let before = format!(
                "debug = {{{newline}    panel = true{comma} # 패널 설명{newline}}}{newline}"
            );
            fs::write(&file, before).unwrap();
            let saved = save_edits(&file, &[edit("debug", "force_redraw", true)]).unwrap();
            assert!(saved.debug.panel);
            assert!(saved.debug.force_redraw);
            let expected = format!(
                "debug = {{{newline}    panel = true, # 패널 설명{newline}    force_redraw = true{newline}}}{newline}"
            );
            assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
        }
    }
}

#[test]
fn save_edits_creates_missing_section() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "# 보존\r\n[timing]\r\ncopy_wait_ms = 50 # 주석\r\n";
    fs::write(&file, before).unwrap();
    let saved = save_edits(&file, &[edit("debug", "panel", true)]).unwrap();
    assert!(saved.debug.panel);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("{before}[debug]\r\npanel = true\r\n")
    );
}

#[test]
fn save_edits_refuses_unparsable_file() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[timing]\ncopy_wait_ms = \"x\"\n";
    fs::write(&file, before).unwrap();
    let err = save_edits(&file, &[edit("timing", "copy_wait_ms", 50)]).unwrap_err();
    assert!(matches!(&err, SettingsSaveError::InvalidSettings(d) if d.line == 2));
    assert!(
        err.to_string()
            .starts_with("설정 파일을 해석하지 못했습니다 (2행 ")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn save_settings_rejects_conflict_from_external_edit() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[hotkeys]\nguide_next = \"F6\"\n";
    fs::write(&file, before).unwrap();
    let base = Settings::default();
    let mut pending = base.clone();
    pending.hotkeys.guide_prev = Hotkey::parse("F6").unwrap();
    assert!(validate(&pending, None, resolve).is_empty());
    assert!(matches!(
        save_settings(&file, &base, &pending, resolve),
        Err(SettingsSaveError::Binding(
            BindingError::Conflict {
                first: "guide_prev",
                second: "guide_next",
            },
            _
        ))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn save_settings_rejects_changed_key_that_does_not_round_trip() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[hotkeys]\nomni = \"F2\"\n";
    fs::write(&file, before).unwrap();
    let base = Settings::default();
    let mut pending = base.clone();
    pending.hotkeys.omni.key = KeyName::Letter(b'q');
    assert!(matches!(
        save_settings(&file, &base, &pending, resolve),
        Err(SettingsSaveError::Mismatch)
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn save_settings_merges_only_changed_keys_with_external_edits() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = concat!(
        "hotkeys = { toggle_debug = 'F9', guide_next = 'F10' } # 보존\r\n",
        "timing.copy_wait_ms = 150 # 외부 편집",
    );
    fs::write(&file, before).unwrap();
    let mut base = Settings::default();
    base.hotkeys.toggle_debug = Some(Hotkey::parse("F8").unwrap());
    let mut pending = base.clone();
    pending.paths.game_exe_names = vec!["게임.exe".into(), "Other.exe".into()];
    pending.hotkeys.toggle_debug = None;
    pending.timing.paste_delay_ms = 150;
    pending.debug.panel = true;
    save_settings(&file, &base, &pending, resolve).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        concat!(
            "hotkeys = { toggle_debug = \"\", guide_next = 'F10' } # 보존\r\n",
            "timing.copy_wait_ms = 150 # 외부 편집\r\n",
            "timing.paste_delay_ms = 150\r\n",
            "[paths]\r\n",
            "game_exe_names = [\"게임.exe\", \"Other.exe\"]\r\n",
            "[debug]\r\n",
            "panel = true",
        )
    );
}

#[test]
fn startup_settings_file_recovers_backup_before_creating_defaults() {
    let dir = TestDir::new();
    let file = dir.file();
    let backup = file.with_file_name("settings.toml.saving-backup");
    let contents = "[timing]\ncopy_wait_ms = 150 # 복구할 설정\n";
    fs::write(&backup, contents).unwrap();

    Settings::ensure_file_with_font_size(&file, DisplaySettings::default().font_size).unwrap();

    assert_eq!(fs::read_to_string(&file).unwrap(), contents);
    assert!(!backup.exists());
}

#[test]
fn save_settings_retries_and_preserves_a_concurrent_manual_edit() {
    let dir = TestDir::new();
    let file = dir.file();
    let base = Settings::default();
    let mut pending = base.clone();
    pending.timing.paste_delay_ms = 150;

    for existed in [false, true] {
        if existed {
            fs::write(&file, "[timing]\ncopy_wait_ms = 100\n").unwrap();
        }
        let edited = std::cell::Cell::new(false);
        let saved = save_settings(&file, &base, &pending, |hotkey| {
            if !edited.replace(true) {
                fs::write(&file, "[timing]\ncopy_wait_ms = 160 # 외부 편집\n").unwrap();
            }
            resolve(hotkey)
        })
        .unwrap();

        assert_eq!(saved.timing.copy_wait_ms, 160);
        assert_eq!(saved.timing.paste_delay_ms, 150);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "[timing]\ncopy_wait_ms = 160 # 외부 편집\npaste_delay_ms = 150\n"
        );
    }
}

#[test]
fn save_settings_reports_conflict_after_a_second_concurrent_edit() {
    let dir = TestDir::new();
    let file = dir.file();
    let base = Settings::default();
    let mut pending = base.clone();
    pending.timing.paste_delay_ms = 150;
    fs::write(&file, "[timing]\ncopy_wait_ms = 100\n").unwrap();

    let attempts = std::cell::Cell::new(0);
    let result = save_settings(&file, &base, &pending, |hotkey| {
        if *hotkey == base.hotkeys.guide_prev {
            let attempt = attempts.get() + 1;
            attempts.set(attempt);
            let copy_wait_ms = 100 + attempt;
            fs::write(&file, format!("[timing]\ncopy_wait_ms = {copy_wait_ms}\n")).unwrap();
        }
        resolve(hotkey)
    });

    assert!(matches!(result, Err(SettingsSaveError::ConcurrentEdit)));
    assert_eq!(attempts.get(), 2);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[timing]\ncopy_wait_ms = 102\n"
    );
}

#[test]
fn changed_duplicate_group_comments_block_only_the_group_edit() {
    let dir = TestDir::new();
    let file = dir.file();
    let before =
        "[timing]\ncopy_wait_ms = 100\n[chat_macros]\ngroups = [\n  {}, # A\n  {}, # B\n]\n";
    let base = Settings::parse(&file, before).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups.remove(0);
    pending.timing.copy_wait_ms = 170;
    let outside = before.replace("# B", "# edited");
    fs::write(&file, &outside).unwrap();
    let draft = Draft {
        seen: base.into(),
        to: pending.into(),
    };
    let saved = draft.save(&file, resolve).unwrap();
    assert_eq!(saved.conflict.unwrap().key, SettingKey::ChatMacroGroups);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        outside.replace("100", "170")
    );
}

#[test]
fn consecutive_chat_group_deletions_keep_the_surviving_source() {
    let dir = TestDir::new();
    let file = dir.file();
    let first = r#"  { name = "Travel", commands = ["/hideout"], owner = 1 }, # first"#;
    let middle = r#"  { name = "Travel", commands = ["/hideout"], owner = 2 }, # middle"#;
    let last = r#"  { name = "Travel", commands = [" /hideout "], owner = 3 }, # last"#;
    let groups = |rows: &[&str]| format!("[chat_macros]\ngroups = [\n{}\n]\n", rows.join("\n"));
    let before = groups(&[first, middle, last]);
    fs::write(&file, &before).unwrap();
    let base = Settings::parse(&file, &before).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups.remove(1);
    let saved = save_settings(&file, &base, &pending, resolve).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), groups(&[first, last]));

    pending.chat_macros.groups.remove(0);
    save_settings(&file, &saved, &pending, resolve).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), groups(&[last]));
}

#[test]
fn appending_chat_group_preserves_existing_entry_verbatim() {
    let dir = TestDir::new();
    let file = dir.file();
    let entry = concat!(
        "  # Keep this group first\r\n",
        "  { name = \"Travel\", key = \"F6\", commands = [\"/hideout\"], future_option = true }, # 유지\r\n",
    );
    let before = format!("[chat_macros]\r\ngroups = [\r\n{entry}]\r\n");
    fs::write(&file, &before).unwrap();
    let base = Settings::parse(&file, &before).unwrap();
    let mut pending = base.clone();
    pending
        .chat_macros
        .groups
        .push(chat_macros::ChatGroup::default());

    let appended = save_settings(&file, &base, &pending, resolve).unwrap();
    let check = |expected: &Settings| {
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains(entry), "{saved}");
        assert_eq!(&Settings::parse(&file, &saved).unwrap(), expected);
    };
    check(&pending);

    pending.chat_macros.groups[1].name = "Second".into();
    save_settings(&file, &appended, &pending, resolve).unwrap();
    check(&pending);
}

#[test]
fn chat_commands_round_trip_with_the_same_normalization_as_validation() {
    let dir = TestDir::new();
    let file = dir.file();
    let base = Settings::default();
    let mut pending = base.clone();
    pending.chat_macros.groups[0].commands[0] = " /exit ".into();
    assert!(
        pending
            .validate_edits_for_game(&base, base.game, None, resolve)
            .is_empty()
    );
    let saved = save_settings(&file, &base, &pending, resolve).unwrap();
    assert_eq!(saved.chat_macros.groups[0].commands[0], "/exit");
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains(" /exit "));
    assert_eq!(Settings::parse(&file, &text).unwrap(), saved);

    let mut invalid = saved.clone();
    invalid.chat_macros.groups[0].commands[0] = "/exit\n".into();
    assert!(
        !invalid
            .validate_edits_for_game(&saved, saved.game, None, resolve)
            .is_empty()
    );
    assert!(save_settings(&file, &saved, &invalid, resolve).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn chat_macro_settings_round_trip_preserves_comments() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = concat!(
        "[hotkeys]\nguide_prev = 'F3' # keep\n",
        "[chat_macros]\nenabled = true # macros\ngroups = [\n  { name = '빠른 이동', key = 'F5', commands = ['/hideout', '/guild'] },\n]\n",
    );
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups[0].key = Some(Hotkey::parse("Ctrl+F6").unwrap());
    pending.chat_macros.groups[0].commands.push("/heist".into());
    pending
        .chat_macros
        .groups
        .push(exile_core::chat_macros::ChatGroup {
            name: "인사".into(),
            key: Some(Hotkey::parse("Alt+F7").unwrap()),
            commands: vec!["/dnd".into(), "/afk 잠시, 곧 돌아옴".into()],
            ..Default::default()
        });

    assert_eq!(
        save_settings(&file, &base, &pending, resolve).unwrap(),
        pending
    );
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(Settings::parse(&file, &saved).unwrap(), pending);
    assert!(saved.contains("guide_prev = 'F3' # keep"));
    assert!(saved.contains("enabled = true # macros"));
}

#[test]
fn validate_conflict_marks_last_edited_only() {
    let mut pending = Settings::default();
    pending.hotkeys.omni = Hotkey::parse("Q").unwrap();
    let errors = validate(&pending, Some(SettingKey::Omni), resolve);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key, Some(SettingKey::Omni));
    assert_eq!(errors[0].message, "트리 도식의 Q과(와) 같은 키입니다");
    assert!(!errors[0].warning);
}

#[test]
fn tree_conflict_names_the_tree_key_past_a_default_only_shortcut() {
    let mut pending = Settings::default();
    pending.hotkeys.menu_widget = Some(Hotkey::parse("Q").unwrap());
    pending.hotkeys.game_passive_tree = Hotkey::parse("Q").unwrap();
    assert_eq!(
        validate(&pending, None, resolve)
            .iter()
            .map(|e| (e.key, e.message.as_str()))
            .collect::<Vec<_>>(),
        [(
            Some(SettingKey::GamePassiveTree),
            "트리 도식의 Q과(와) 같은 키입니다"
        )]
    );
    assert_eq!(
        pending.hotkey_conflict(
            Game::Poe1,
            HotkeyTarget::Setting(SettingKey::MenuWidget),
            resolve
        ),
        None
    );
    assert_eq!(
        pending
            .hotkey_conflict(
                Game::Poe1,
                HotkeyTarget::Setting(SettingKey::GamePassiveTree),
                resolve
            )
            .map(|conflict| conflict.label),
        Some("트리 도식의 Q".to_owned())
    );
}

#[test]
fn poe2_can_save_a_shortcut_using_a_poe1_tree_key() {
    let dir = TestDir::new();
    let file = dir.file();
    let game = exile_core::game::Game::Poe2;
    let base = Settings {
        game,
        ..Settings::default()
    };
    let mut pending = base.clone();
    pending.hotkeys.omni = Hotkey::parse("Q").unwrap();

    assert!(validate(&pending, Some(SettingKey::Omni), resolve).is_empty());
    let saved = save_settings(&file, &base, &pending, resolve).unwrap();
    assert_eq!(saved.game, game);
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(
        Settings::parse(&file, &text).unwrap().hotkeys.omni,
        pending.hotkeys.omni
    );
}

#[test]
fn poe1_saves_map_tracker_with_an_inherited_tree_shortcut() {
    for key in ["Q", "P"] {
        let dir = TestDir::new();
        let file = dir.file();
        let base = Settings {
            game: Game::Poe2,
            ..Settings::default()
        };
        let mut pending = base.clone();
        pending.hotkeys.omni = Hotkey::parse(key).unwrap();
        save_settings(&file, &base, &pending, resolve).unwrap();

        let base = Settings::parse(&file, &fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(base.game, Game::Poe1);
        let mut pending = base.clone();
        pending.map_tracker.enabled = !base.map_tracker.enabled;
        save_settings(&file, &base, &pending, resolve).unwrap();
        let saved = Settings::parse(&file, &fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved.map_tracker.enabled, pending.map_tracker.enabled);
        assert_eq!(saved.hotkeys.omni, Hotkey::parse(key).unwrap());

        pending.hotkeys.toggle_debug = Some(Hotkey::parse("E").unwrap());
        assert!(matches!(
            save_settings(&file, &saved, &pending, resolve),
            Err(SettingsSaveError::Binding(
                BindingError::Conflict {
                    second: "tree_e",
                    ..
                },
                Game::Poe1
            ))
        ));
        for external in [
            "omni = 'E'",
            "toggle_debug = 'Q'",
            "omni = 'Q'\ntoggle_debug = 'Q'",
            "game_passive_tree = 'F3'",
        ] {
            let text = format!("[hotkeys]\n{external}\n");
            fs::write(&file, &text).unwrap();
            assert!(matches!(
                save_settings(&file, &saved, &base, resolve),
                Err(SettingsSaveError::Binding(
                    BindingError::Conflict { .. },
                    Game::Poe1
                ))
            ));
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }
}

#[test]
fn validate_optional_hotkeys_conflict_both_fields() {
    let mut pending = Settings::default();
    pending.hotkeys.universal = Some(Hotkey::parse("F6").unwrap());
    pending.hotkeys.toggle_guide = pending.hotkeys.universal;
    let errors = validate(&pending, None, resolve);
    assert_eq!(
        errors
            .iter()
            .map(|e| (e.key, e.message.as_str(), e.warning))
            .collect::<Vec<_>>(),
        [
            (
                Some(SettingKey::Universal),
                "액트 가이드와 같은 키입니다",
                false
            ),
            (
                Some(SettingKey::ToggleGuide),
                "범용 정규식과 같은 키입니다",
                false
            ),
        ]
    );
}

#[test]
fn validate_marks_only_the_last_edited_optional_hotkey_in_a_conflict() {
    let mut pending = Settings::default();
    pending.hotkeys.universal = Some(Hotkey::parse("F6").unwrap());
    pending.hotkeys.toggle_guide = pending.hotkeys.universal;
    for (key, message) in [
        (SettingKey::Universal, "액트 가이드와 같은 키입니다"),
        (SettingKey::ToggleGuide, "범용 정규식과 같은 키입니다"),
    ] {
        let errors = validate(&pending, Some(key), resolve);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].key, Some(key));
        assert_eq!(errors[0].message, message);
        assert!(!errors[0].warning);
    }
}

#[test]
fn validate_allows_game_passive_tree_esc() {
    let mut pending = Settings::default();
    pending.hotkeys.game_passive_tree = Hotkey::parse("Esc").unwrap();
    assert!(validate(&pending, None, resolve).is_empty());
}

#[test]
fn validate_empty_exe_names() {
    let mut pending = Settings::default();
    pending.paths.game_exe_names.clear();
    let errors = validate(&pending, None, resolve);
    assert_eq!(errors.len(), 1);
    assert!(
        errors
            .iter()
            .any(|e| e.key == Some(SettingKey::GameExeNames)
                && e.message == "실행 파일 이름이 하나 이상 있어야 합니다"
                && !e.warning)
    );
}

#[test]
fn validate_reports_numeric_range_and_unresolved_hotkey() {
    let mut pending = Settings::default();
    pending.timing.wheel_throttle_ms = 5001;
    let errors = validate(&pending, None, |hotkey| {
        if hotkey.key == KeyName::CapsLock {
            Err("해당 키가 없는 키보드".into())
        } else {
            resolve(hotkey)
        }
    });
    assert_eq!(errors.len(), 2);
    assert!(
        errors
            .iter()
            .any(|e| e.key == Some(SettingKey::WheelThrottleMs)
                && e.message == "0~5000 사이여야 합니다"
                && !e.warning)
    );
    assert!(errors.iter().any(|e| e.key == Some(SettingKey::Omni)
        && e.message == "이 키를 이 키보드에서 찾을 수 없습니다"
        && !e.warning));
}

#[test]
fn validate_and_save_both_reject_unresolved_fixed_wheel_binding() {
    let settings = Settings::default();
    let dir = TestDir::new();
    let file = dir.file();
    let resolve_without_esc = |hotkey: &Hotkey| {
        if hotkey.key == KeyName::Esc {
            Err("Esc가 없는 키보드".into())
        } else {
            resolve(hotkey)
        }
    };
    assert!(matches!(
        save_settings(&file, &settings, &settings, resolve_without_esc),
        Err(SettingsSaveError::Binding(
            BindingError::Resolve {
                setting: "wheel_exit",
                ..
            },
            _
        ))
    ));
    assert!(!file.exists());

    let errors = validate(&settings, None, resolve_without_esc);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key, None);
    assert_eq!(
        errors[0].message,
        "휠 넘기기의 ESC: 이 키를 이 키보드에서 찾을 수 없습니다"
    );
    assert!(!errors[0].warning);
}

#[test]
fn autocorrect_removing_either_equivalent_rule_keeps_ambiguous_comments() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[rune_ninja]\nautocorrect = [\n  'a§b', # first\n  'a=>b', # second\n  'c=>d', # third\n]\n";
    for index in [0, 1] {
        fs::write(&file, before).unwrap();
        let base = Settings::parse(&file, before).unwrap();
        let mut next = base.clone();
        next.rune_ninja.autocorrect.remove(index);
        save_settings(&file, &base, &next, resolve).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains("'c=>d', # third"), "{saved}");
        for comment in ["# first", "# second"] {
            assert_eq!(saved.matches(comment).count(), 1, "{saved}");
        }
        assert_eq!(
            Settings::parse(&file, &saved)
                .unwrap()
                .rune_ninja
                .autocorrect,
            next.rune_ninja.autocorrect
        );
    }
}

#[test]
fn autocorrect_append_preserves_commented_legacy_rule() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[rune_ninja]\nautocorrect = [\n  '쥬일러§쥬얼러', # first\n  '쥬일러=>쥬얼러', # second\n]\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut next = base.clone();
    next.rune_ninja.autocorrect.push("오부=>오브".into());
    save_settings(&file, &base, &next, resolve).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert_eq!(
        saved,
        before.replace("# second\n", "# second\n  \"오부=>오브\",\n")
    );
    assert_eq!(
        Settings::parse(&file, &saved)
            .unwrap()
            .rune_ninja
            .autocorrect,
        next.rune_ninja.autocorrect
    );
}

#[test]
fn exe_array_append_preserves_commented_crlf_slots() {
    let dir = TestDir::new();
    let file = dir.file();
    let before =
        "[paths]\r\ngame_exe_names = [\r\n  'a.exe', # first\r\n  \"b.exe\", # last\r\n]\r\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut next = base.clone();
    next.paths.game_exe_names.push("c.exe".into());
    save_settings(&file, &base, &next, resolve).unwrap();
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        before.replace("# last\r\n", "# last\r\n  \"c.exe\",\r\n")
    );
}

#[test]
fn blank_exe_name_is_not_a_game_executable() {
    let mut settings = Settings::default();
    settings.paths.game_exe_names = vec!["   ".into()];
    assert!(
        validate(&settings, None, resolve)
            .iter()
            .any(|e| e.key == Some(SettingKey::GameExeNames) && !e.warning)
    );
}

#[test]
fn change_count_includes_array_and_optional_key_without_toml_edits() {
    let base = Settings::default();
    let mut next = base.clone();
    next.paths.game_exe_names.push("second.exe".into());
    next.hotkeys.toggle_debug = Some(Hotkey::parse("F8").unwrap());
    assert_eq!(changed_count(&base, &next), 2);
}

#[test]
fn replacing_and_truncating_names_drops_removed_comments_and_keeps_array_footer() {
    let dir = TestDir::new();
    let file = dir.file();
    let before =
        "[paths]\r\ngame_exe_names = [\r\n  'a.exe', # first\r\n  'b.exe',\r\n  # footer\r\n]\r\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut next = base.clone();
    next.paths.game_exe_names = vec!["renamed.exe".into()];
    save_settings(&file, &base, &next, resolve).unwrap();
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        "[paths]\r\ngame_exe_names = [\r\n  \"renamed.exe\",\r\n  # footer\r\n]\r\n"
    );
}

#[test]
fn appending_without_trailing_comma_preserves_closing_line_and_inline_comment() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[paths]\ngame_exe_names = [\n\t'first.exe' # first\n]\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut next = base.clone();
    next.paths.game_exe_names.push("second.exe".into());
    save_settings(&file, &base, &next, resolve).unwrap();
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        "[paths]\ngame_exe_names = [\n\t'first.exe', # first\n\t\"second.exe\"\n]\n"
    );
}

#[test]
fn editing_array_round_trips_across_table_forms_and_line_endings() {
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        for (form, (prefix, suffix)) in [
            ("[paths]\ngame_exe_names = ", "\ngame_dir = ''"),
            ("paths = { game_dir = '', game_exe_names = ", " }"),
            ("paths.game_exe_names = ", "\npaths.game_dir = ''"),
        ]
        .into_iter()
        .enumerate()
        {
            for line_endings in 0..3 {
                for commented in [false, true] {
                    let case = (form * 3 + line_endings) * 2 + usize::from(commented);
                    let dir = TestDir::new();
                    let file = dir.file();
                    let comments = if commented {
                        " # 합성 주석 😀"
                    } else {
                        ""
                    };
                    let source = format!(
                        "debug.panel = true{comments}\n{prefix}['Game.exe']{suffix}{comments}\n"
                    );
                    let mut before = String::new();
                    for (line, text) in source.lines().enumerate() {
                        before.push_str(text);
                        before.push_str(
                            if line_endings == 1 || line_endings == 2 && line % 2 == 0 {
                                "\r\n"
                            } else {
                                "\n"
                            },
                        );
                    }
                    fs::write(&file, &before).unwrap();
                    let original = Settings::parse(&file, &before).unwrap();
                    let mut next = original.clone();
                    let count = 1 + super::xorshift64(&mut rng) % 5;
                    next.paths
                        .game_exe_names
                        .extend((0..count).map(|index| format!("Game{index}.exe")));
                    let mut current = original.clone();
                    for (step, (pending, len)) in
                        [(&next, count + 1), (&original, 1)].into_iter().enumerate()
                    {
                        let context = format!("seed={seed:#x} case={case} step={step}");
                        assert_eq!(
                            save_settings(&file, &current, pending, resolve).expect(&context),
                            *pending,
                            "{context}"
                        );
                        let saved = fs::read_to_string(&file).unwrap();
                        assert_eq!(
                            Settings::parse(&file, &saved).expect(&context),
                            *pending,
                            "{context}"
                        );
                        let start = before.find("['Game.exe']").unwrap();
                        let end = saved[start..].find(']').unwrap() + start + 1;
                        assert_eq!(&saved[..start], &before[..start], "{context}");
                        assert_eq!(
                            &saved[end..],
                            &before[start + "['Game.exe']".len()..],
                            "{context}"
                        );
                        assert_eq!(pending.paths.game_exe_names.len() as u64, len, "{context}");
                        save_settings(&file, pending, pending, resolve).expect(&context);
                        assert_eq!(fs::read(&file).unwrap(), saved.as_bytes(), "{context}");
                        let mut invalid = pending.clone();
                        invalid.paths.game_exe_names.clear();
                        assert!(
                            save_settings(&file, pending, &invalid, resolve).is_err(),
                            "{context}"
                        );
                        assert_eq!(fs::read(&file).unwrap(), saved.as_bytes(), "{context}");
                        current = pending.clone();
                    }
                }
            }
        }
    }
}

#[test]
fn first_run_dpi_default_font_size_scales_and_preserves_existing_file() {
    use exile_core::settings::{default_font_size_for_dpi, default_settings_toml};

    assert_eq!(default_font_size_for_dpi(1.0), 14);
    assert_eq!(default_font_size_for_dpi(1.25), 18);
    assert_eq!(default_font_size_for_dpi(1.5), 21);
    assert_eq!(default_font_size_for_dpi(2.0), 28);
    assert_eq!(default_font_size_for_dpi(0.0), 14);
    assert_eq!(default_font_size_for_dpi(-1.5), 14);
    assert_eq!(default_font_size_for_dpi(f32::NAN), 14);
    assert_eq!(default_font_size_for_dpi(5.0), 48);

    let toml_21 = default_settings_toml(21);
    let parsed = Settings::parse(Path::new("settings.toml"), &toml_21).unwrap();
    assert_eq!(parsed.ui.font_size, 21);

    let dir = TestDir::new();
    let file = dir.file();
    Settings::ensure_file_with_font_size(&file, 21).unwrap();
    let created = Settings::parse(&file, &fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(created.ui.font_size, 21);
    assert_eq!(created.ui.font_family, "Pretendard");

    Settings::ensure_file_with_font_size(&file, 28).unwrap();
    let preserved = Settings::parse(&file, &fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(preserved.ui.font_size, 21);
}

#[test]
fn range_messages_pick_the_particle_for_the_number() {
    assert_eq!(
        SettingsSaveError::InvalidFontSize(5).to_string(),
        "5는 허용 범위 8~48px 밖입니다"
    );
    assert_eq!(
        SettingsSaveError::InvalidFontSize(50).to_string(),
        "50은 허용 범위 8~48px 밖입니다"
    );
    let d = Settings::parse(Path::new("settings.toml"), "[ui]\nfont_size = 7\n").unwrap_err();
    assert!(d.message.contains("7은 허용 범위 8~48px"), "{}", d.message);
    let d = timing_error("long_press_ms = 60002");
    assert!(d.message.contains("60002는 허용 범위"), "{}", d.message);
}

#[test]
fn guide_options_and_bounds() {
    let parse = |text: &str| Settings::parse(Path::new("settings.toml"), text);

    for ms in [0, 1, 60000, 60001] {
        assert_eq!(
            parse(&format!("[timing]\nguide_hint_hold_ms={ms}")).is_ok(),
            (1..=60000).contains(&ms)
        );
    }
    let shared = parse("[hotkeys]\nguide_hint='F6'\nzone_layout='F6'").unwrap();
    assert_eq!(
        shared.hotkeys.guide_hint,
        Some(Hotkey::parse("F6").unwrap())
    );
    assert_eq!(shared.hotkeys.zone_layout, None);
    assert!(validate(&shared, None, resolve).is_empty());
    assert_eq!(
        build_tables(&shared, resolve).unwrap()[0]
            .get(0xb6, 0)
            .unwrap()
            .action,
        ActionKey::GuideHint
    );
}

#[test]
fn disabled_guide_preserves_dormant_layout_shortcut() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = concat!(
        "[guide]\nenabled = false\n",
        "[hotkeys]\nguide_hint = 'Tab'\nzone_layout = 'F6'\n",
        "[hold_view]\nzone_layout = false\n",
    );
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut pending = base.clone();
    pending.hotkeys.guide_hint = Some(Hotkey::parse("F6").unwrap());
    let key = SettingKey::GuideHint;
    let conflict = pending
        .hotkey_conflict(base.game, HotkeyTarget::Setting(key), resolve)
        .unwrap();
    assert_eq!(conflict.label, names::ZONE_LAYOUT);
    assert!(
        validate(&pending, Some(key), resolve)
            .iter()
            .any(|error| error.key == Some(key) && !error.warning)
    );
    assert!(matches!(
        save_settings(&file, &base, &pending, resolve),
        Err(SettingsSaveError::Binding(BindingError::Conflict { .. }, _))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn hold_view_cannot_take_a_layout_key_added_on_disk() {
    let dir = TestDir::new();
    let file = dir.file();
    let base = Settings::default();
    let mut pending = base.clone();
    pending.hotkeys.guide_hint = Some(Hotkey::parse("F6").unwrap());
    let outside = "[hotkeys]\nzone_layout = 'F6'\n";
    fs::write(&file, outside).unwrap();

    assert!(matches!(
        save_settings(&file, &base, &pending, resolve),
        Err(SettingsSaveError::Binding(BindingError::Conflict { .. }, _))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), outside);
    assert!(matches!(
        save_edits(&file, &changed_edits(&base, &pending)),
        Err(SettingsSaveError::Binding(BindingError::Conflict { .. }, _))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), outside);
}

#[test]
fn guide_hint_edit_preserves_or_updates_layout() {
    for (layout, edit, keep_layout_line) in [
        ("", None, true),
        ("zone_layout = 'F6'\n", None, false),
        ("zone_layout = 'F8' # keep\n", None, true),
        ("", Some("F8"), true),
        ("", Some(""), true),
    ] {
        let dir = TestDir::new();
        let path = dir.file();
        let source = format!("[hotkeys]\nguide_hint = 'F6'\n{layout}");
        fs::write(&path, &source).unwrap();
        let base = Settings::parse(&path, &source).unwrap();
        let mut pending = base.clone();
        pending.hotkeys.guide_hint = Some(Hotkey::parse("F7").unwrap());
        if let Some(key) = edit {
            pending.hotkeys.zone_layout = (!key.is_empty()).then(|| Hotkey::parse(key).unwrap());
        }
        save_settings(&path, &base, &pending, resolve).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        if keep_layout_line {
            assert!(text.contains(layout));
        }
        assert_eq!(Settings::parse(&path, &text).unwrap(), pending);
    }
}

#[test]
fn map_events_without_a_main_switch_stay_on_until_it_is_turned_off() {
    for (source, on) in [
        ("", false),
        ("[map_events]\nhideout = false\ninfamous = false\n", false),
        ("[map_events]\ninfamous = true\n", true),
        ("[map_events]\nenabled = false\ninfamous = true\n", false),
    ] {
        let parsed = Settings::parse(std::path::Path::new("settings.toml"), source).unwrap();
        assert_eq!(parsed.map_events.enabled, on, "{source}");
    }

    let dir = TestDir::new();
    let path = dir.file();
    let source = "[map_events]\ninfamous = true # keep\n";
    fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    let mut pending = base.clone();
    pending.map_events.infamous = false;
    let saved = save_settings(&path, &base, &pending, resolve).unwrap();
    assert_eq!(saved, pending);
    assert!(saved.map_events.enabled);
}

#[test]
fn legacy_hint_and_layout_can_be_edited_independently() {
    let dir = TestDir::new();
    let path = dir.file();
    let source = "[hotkeys]\nguide_hint = 'F6' # keep\n";
    fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    assert_eq!(base.timing.guide_hint_hold_ms, 200);
    assert_eq!(base.hotkeys.zone_layout, None);
    let mut pending = base.clone();
    pending.hotkeys.guide_hint = Hotkey::parse("F7").ok();
    pending.timing.guide_hint_hold_ms = 0;
    assert!(
        validate(&pending, None, resolve)
            .iter()
            .any(|e| e.key == Some(SettingKey::GuideHintHoldMs))
    );
    pending.timing.guide_hint_hold_ms = 350;
    let saved = save_settings(&path, &base, &pending, resolve).unwrap();
    assert_eq!(saved, pending);
    assert!(fs::read_to_string(&path).unwrap().contains("# keep"));
    pending.hotkeys.zone_layout = Some(pending.hotkeys.guide_next);
    assert!(
        validate(&pending, Some(SettingKey::ZoneLayout), resolve)
            .iter()
            .any(|e| e.key == Some(SettingKey::ZoneLayout))
    );
    pending.hotkeys.zone_layout = None;
    let cleared = save_settings(&path, &saved, &pending, resolve).unwrap();
    assert_eq!(cleared.hotkeys.zone_layout, None);
    let tables = build_tables(&cleared, resolve).unwrap();
    assert!(tables[0].get(0xb6, 0).is_none());
    assert_eq!(tables[0].get(0xb7, 0).unwrap().action, ActionKey::GuideHint);
}

#[test]
fn hotkey_conflict_names_the_other_binding_with_its_particle() {
    let mut settings = Settings::default();
    settings.hotkeys.toggle_guide = Some(settings.hotkeys.guide_next);
    assert_eq!(
        settings.hotkey_conflict(
            Game::Poe1,
            HotkeyTarget::Setting(SettingKey::ToggleGuide),
            resolve
        ),
        Some(HotkeyConflict {
            label: "다음 단계".to_owned(),
            particle: "와",
        })
    );
    settings.hotkeys.toggle_guide = None;
    settings.hotkeys.omni = Hotkey::parse("Q").unwrap();
    assert_eq!(
        settings
            .hotkey_conflict(Game::Poe1, HotkeyTarget::Setting(SettingKey::Omni), resolve)
            .map(|conflict| (conflict.label, conflict.particle)),
        Some(("트리 도식의 Q".to_owned(), "과(와)"))
    );
    let mut shared = Settings::default();
    shared.hotkeys.zone_layout = shared.hotkeys.guide_hint;
    assert_eq!(
        shared
            .hotkey_conflict(
                Game::Poe1,
                HotkeyTarget::Setting(SettingKey::ZoneLayout),
                resolve
            )
            .map(|conflict| conflict.label),
        Some("퀵뷰".to_owned())
    );
}

#[test]
fn hotkey_conflict_finds_the_recorded_key_past_an_earlier_conflict() {
    let mut settings = Settings::default();
    settings.hotkeys.omni = settings.hotkeys.guide_prev;
    settings.hotkeys.toggle_guide = Some(settings.hotkeys.guide_next);
    assert_eq!(
        settings
            .hotkey_conflict(
                Game::Poe1,
                HotkeyTarget::Setting(SettingKey::ToggleGuide),
                resolve
            )
            .map(|conflict| conflict.label),
        Some("다음 단계".to_owned())
    );
    settings.hotkeys.toggle_guide = None;
    assert_eq!(
        settings.hotkey_conflict(
            Game::Poe1,
            HotkeyTarget::Setting(SettingKey::ToggleGuide),
            resolve
        ),
        None
    );
}

#[test]
fn reports_removed_and_misplaced_live_keys() {
    for (section, entry) in [
        ("guide", "guide_fade = true"),
        ("ui", "guide_fade = false"),
        ("ui", "auto_close_minutes = 10"),
        ("ui", "datapack_auto_restart = true"),
        ("ui", "lab_layout = true"),
        ("ui", "guide_fade_seconds = 5"),
        ("ui", "campaign_timer = true"),
        ("ui", "guide_xp_penalty = true"),
        ("ui", "zone_layouts = true"),
    ] {
        let text = format!("[{section}]\n{entry}");
        let (key, _) = entry.split_once(' ').unwrap();
        assert_eq!(ignored_keys(&text), [format!("{section}.{key}")]);
    }
}

#[test]
fn guide_live_and_restart_edits_preserve_each_other_in_both_orders() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[guide] # keep\nenabled = true # module\nlayout_scale = 70 # scale\nhint_scale = 90\ncampaign_timer = false # timer\n";
    let base = Settings::parse(&file, before).unwrap();
    let mut restart = base.clone();
    restart.guide.enabled = false;
    restart.guide.layout_scale = 80;
    let mut live = base.live_settings();
    live.guide.campaign_timer = true;
    live.guide.guide_fade_seconds = 12;
    let save_live = || save_live_settings(&file, &base.live_settings(), &live).unwrap();
    let save_restart = || save_settings(&file, &base, &restart, resolve).unwrap();
    for live_first in [true, false] {
        fs::write(&file, before).unwrap();
        if live_first {
            save_live();
            save_restart();
        } else {
            save_restart();
            save_live();
        }
        let saved = fs::read_to_string(&file).unwrap();
        assert_eq!(
            saved,
            "[guide] # keep\nenabled = false # module\nlayout_scale = 80 # scale\nhint_scale = 90\ncampaign_timer = true # timer\nguide_fade_seconds = 12\n"
        );
        assert_eq!(
            Settings::parse(&file, &saved).unwrap().live_settings(),
            live
        );
    }
}

#[test]
fn poe1_only_recall_key_conflicts_are_checked_when_saving_from_poe2() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "[hotkeys]\nmap_info_recall = 'F2'\n").unwrap();
    let mut base = Settings::parse(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    base.game = Game::Poe2;
    let mut pending = base.clone();
    pending.hotkeys.universal = pending.hotkeys.map_info_recall;

    let errors = validate(&pending, Some(SettingKey::Universal), resolve);
    assert_eq!(
        errors.iter().map(|error| error.key).collect::<Vec<_>>(),
        [Some(SettingKey::Universal)],
        "PoE1로 돌아가면 충돌하는 키다"
    );
    assert!(matches!(
        save_settings(&path, &base, &pending, resolve),
        Err(SettingsSaveError::Binding(BindingError::Conflict { .. }, _))
    ));
}

#[test]
fn legacy_map_info_danger_keys_are_ignored_on_load_and_unrelated_save() {
    let dir = TestDir::new();
    let file = dir.file();
    let legacy = DEFAULT_SETTINGS_TOML
        .replace(
            "[map_info]\nenabled = true",
            "[map_info]\nenabled = true\ncritical = [\"poe1.reflect_ele\"]\nwarn = []\nignored = []",
        )
        .replace("font_size = 14", "font_size = 18")
        .replace("omni = \"CapsLock\"", "omni = \"F2\"");
    fs::write(&file, &legacy).unwrap();

    let parsed = Settings::parse(&file, &legacy).unwrap();
    assert_eq!(parsed.ui.font_size, 18);
    assert_eq!(parsed.hotkeys.omni.label(), "F2");

    let mut live = parsed.live_settings();
    live.ui.font_size = 20;
    save_live_settings(&file, &parsed.live_settings(), &live).unwrap();

    let mut next = Settings::parse(&file, &fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(next.ui.font_size, 20);
    let base = next.clone();
    next.map_info.min_quantity = 75;
    save_settings(&file, &base, &next, resolve).unwrap();

    let reloaded = Settings::parse(&file, &fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(reloaded.ui.font_size, 20);
    assert_eq!(reloaded.hotkeys.omni.label(), "F2");
    assert_eq!(reloaded.map_info.min_quantity, 75);
}

#[test]
fn only_game_and_data_folders_need_restart() {
    let base = Settings::default();
    let restart = |edit: fn(&mut Settings)| {
        let mut next = base.clone();
        edit(&mut next);
        base.needs_restart(&next)
    };
    assert!(!restart(|_| {}));
    assert!(restart(|s| s.paths.guide_dir = "x".into()));
    assert!(restart(|s| s.paths.datapack_dir = "x".into()));
    assert!(restart(|s| s.game = Game::Poe2));
    assert!(!restart(|s| s.paths.log_file = "x".into()));
    assert!(!restart(|s| s.paths.game_dir = "x".into()));
    assert!(!restart(|s| s.paths.game_exe_names = vec!["x.exe".into()]));
    assert!(!restart(|s| s.guide.enabled = !s.guide.enabled));
    assert!(!restart(|s| s.map_tracker.enabled = !s.map_tracker.enabled));
    assert!(!restart(|s| s.rune_ninja.enabled = !s.rune_ninja.enabled));
    assert!(!restart(|s| s.prices.league = "x".into()));
    assert!(!restart(
        |s| s.rune_ninja.hold_ctrl = !s.rune_ninja.hold_ctrl
    ));
    assert!(!restart(|s| s.hotkeys.toggle_settings = None));
    assert!(!restart(|s| s.timing.long_press_ms = 500));
    assert!(!restart(|s| s.progress.lookahead_steps = 5));
    assert!(!restart(|s| s.guide.layout_scale = 50));
    assert!(!restart(|s| s.map_tracker.track_side_areas = false));
    assert!(!restart(
        |s| s.map_info.recall_hold = !s.map_info.recall_hold
    ));
    assert!(!restart(|s| s.cheatsheets.enabled = false));
    assert!(!restart(|s| s.qol.alarm_enabled = false));
    assert!(!restart(|s| s.hold_view.alarm = false));
    assert!(!restart(|s| s.chat_macros.enabled = !s.chat_macros.enabled));
    assert!(!restart(|s| s.debug.force_redraw = true));
    assert!(!restart(|s| s.vendor_alert = VendorAlert::Off));
}
/// 화면을 다시 만들기 전(PR 273 전)의 기본 템플릿 모양. 저장 형식이 바뀐 채팅 명령만 옮기지 않는다.
#[test]
fn a_file_from_before_the_redesign_loses_only_its_chat_commands() {
    let text = "[hotkeys]\nguide_hint = \"Tab\"\nzone_layout = \"Tab\"\nfast_travel = \"F6\"\ncustom_macros = \"F9\"\n\
        [chat_macros]\nenabled = false\nfast_travel = [\"delve\"]\ncustom = [\"/dnd\"]\n\
        [prices]\nleague = \"Runes\"\nleague_poe1 = \"Mirage\"\ncontroller_mode = true\n\
        [map_info]\nmin_quantity = 80\nrecall_hold = false\n\
        [ui.overlay_font_sizes]\nnotepad = 20\n";
    let parsed = Settings::parse_reporting(Path::new("settings.toml"), text).unwrap();
    let mut ignored = parsed.ignored_keys;
    ignored.sort_unstable();
    assert_eq!(
        ignored,
        [
            "chat_macros.custom",
            "chat_macros.fast_travel",
            "hotkeys.custom_macros",
            "hotkeys.fast_travel",
        ]
    );
    let settings = parsed.settings;
    assert_eq!(settings.prices.league(Game::Poe2), "Runes");
    assert_eq!(settings.prices.league(Game::Poe1), "Mirage");
    assert!(settings.prices.controller_mode);
    assert!(!settings.chat_macros.enabled);
    assert_eq!(settings.map_info.min_quantity, 80);
    assert!(!settings.map_info.recall_hold);
    assert_eq!(
        settings.ui.overlay_font_sizes.get(OverlayKind::Notepad),
        Some(20)
    );
    assert_eq!(settings.hotkeys.zone_layout, None);
}

#[test]
fn editing_a_chat_group_keeps_its_extension_and_comments() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[chat_macros]\r\ngroups = [\r\n  # Travel\r\n  { name = 'A', key = 'F6', commands = ['/hideout'], future_option = true }, # keep\r\n]\r\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups[0].name = "B".into();
    let saved = save_settings(&file, &base, &pending, resolve).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        before.replace("'A'", "\"B\"")
    );
    pending.chat_macros.groups[0].commands.push("/oos".into());
    save_settings(&file, &saved, &pending, resolve).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("future_option = true }, # keep"));
    assert_eq!(Settings::parse(&file, &text).unwrap(), pending);
}

#[test]
fn moving_an_inherited_tree_shortcut_keeps_it_with_the_same_chat_group() {
    let dir = TestDir::new();
    let file = dir.file();
    let before = "[chat_macros]\ngroups = [{name='A', commands=['/dnd']}, {name='B', key='Q', commands=['/hideout']}]\n";
    fs::write(&file, before).unwrap();
    let base = Settings::parse(&file, before).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups.swap(0, 1);
    let saved = save_settings(&file, &base, &pending, resolve).unwrap();
    assert_eq!(saved, pending);
    pending.chat_macros.groups[0].key = None;
    pending.chat_macros.groups[1].key = Some(Hotkey::parse("Q").unwrap());
    assert!(save_settings(&file, &saved, &pending, resolve).is_err());
    // 키를 다른 묶음으로 옮긴 뒤 그 묶음을 원래 키의 자리로 옮겨도 새 충돌이다.
    pending.chat_macros.groups.swap(0, 1);
    assert!(save_settings(&file, &saved, &pending, resolve).is_err());
}

#[test]
fn editing_a_keyed_group_with_a_duplicate_name_keeps_its_own_metadata() {
    let dir = TestDir::new();
    let file = dir.file();
    let text = "[chat_macros]\ngroups = [\n  { name = 'A', key = 'F6', extra = 1 }, # first\n  { name = 'A', key = 'F7', extra = 2 }, # second\n]\n";
    fs::write(&file, text).unwrap();
    let base = Settings::parse(&file, text).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups[1].commands.push("/dnd".into());
    pending.chat_macros.groups.swap(0, 1);
    save_settings(&file, &base, &pending, resolve).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    let first = saved.lines().nth(2).unwrap();
    assert!(
        first.contains("extra = 2") && first.ends_with("# second"),
        "{saved}"
    );
    assert!(saved.contains("extra = 1 }, # first"));
}
