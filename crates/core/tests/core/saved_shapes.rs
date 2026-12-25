use std::{fs, path::Path};

use exile_core::{
    chat_macros::default_fast_travel_group,
    colored_text::ColoredText,
    input::build_tables,
    notepad::{self, MAX_SAVED_TIMERS, NotepadStore, SavedTimer},
    settings::{
        DEFAULT_SETTINGS_TOML, Draft, Hotkey, ListConflict, ParsedSettings, SettingKey, Settings,
        SettingsSaveError, save_settings, validate,
    },
};

use crate::settings::resolve;

fn parse(text: &str) -> ParsedSettings {
    Settings::parse_reporting(Path::new("settings.toml"), text).unwrap()
}

#[test]
fn existing_shape_notepad_and_settings_load_without_breaking() {
    let dir = tempfile::tempdir().unwrap();
    let note_path = dir.path().join(notepad::FILE);
    let old_notepad = r#"{
  "version": 1,
  "tabs": [
    {
      "title": "견본 메모",
      "lines": [
        [
          { "text": "저항", "color": "FF5555" },
          { "text": " 챙기기" }
        ],
        "둘째 줄"
      ],
      "pinned": true,
      "text_color": "FFCC00",
      "background": "112233"
    }
  ],
  "active_tab": 0,
  "alarm_presets_mins": [2, 7, 15],
  "alarms": [
    {
      "label": "기록용",
      "kind": "stopwatch",
      "at_unix_secs": 100,
      "notified": false
    },
    {
      "label": "물약",
      "kind": "countdown",
      "total_secs": 45,
      "repeat": true,
      "at_unix_secs": 4000000000,
      "notified": false,
      "timer": "물약"
    }
  ],
  "timers": [
    { "name": "물약", "total_secs": 45 },
    { "name": "지도", "total_secs": 180 }
  ]
}"#;
    fs::write(&note_path, old_notepad).unwrap();

    let loaded = NotepadStore::load(&note_path);
    assert!(
        loaded.notices.is_empty(),
        "unexpected notices: {:?}",
        loaded.notices
    );
    let broken = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().contains(".broken"));
    assert!(!broken, "notepad file must not be moved to .broken");

    let notes = loaded.value;
    assert_eq!(notes.tabs.len(), 1);
    assert_eq!(notes.tabs[0].title, "견본 메모");
    let mut expected_line = ColoredText::from("저항 챙기기");
    expected_line.set_color(0..6, Some(0xFF5555));
    assert_eq!(notes.tabs[0].lines[0], expected_line);
    assert_eq!(notes.tabs[0].lines[1].text(), "둘째 줄");
    assert!(notes.tabs[0].pinned);
    assert_eq!(notes.tabs[0].background.as_deref(), Some("112233"));
    assert_eq!(
        notes.timers,
        [
            SavedTimer {
                name: "물약".into(),
                total_secs: 45,
            },
            SavedTimer {
                name: "지도".into(),
                total_secs: 180,
            },
        ]
    );
    assert_eq!(notes.alarms.len(), 2);
    assert_eq!(notes.alarms[1].timer.as_deref(), Some("물약"));
    assert_eq!(notes.alarms[1].at_unix_secs, 4_000_000_000);

    fs::write(&note_path, notes.to_file_bytes()).unwrap();
    let resaved = fs::read_to_string(&note_path).unwrap();
    assert!(
        !resaved.contains("alarm_presets_mins"),
        "alarm_presets_mins must be gone from saved shape"
    );
    assert!(
        !resaved.contains("text_color"),
        "note-wide text_color must be gone from saved shape"
    );

    let reloaded = NotepadStore::load(&note_path);
    assert!(reloaded.notices.is_empty());
    assert_eq!(reloaded.value, notes);

    let settings_path = dir.path().join("settings.toml");
    let old_settings = r#"
vendor_alert = "level_up"
vendor_alert_max_level = 70

[hotkeys]
guide_prev = "F2"
guide_next = "F4"
guide_hint = "Tab"
zone_layout = "Tab"
omni = "CapsLock"
toggle_notepad = "F8"
fast_travel = "F6"
custom_macros = "F9"

[chat_macros]
enabled = true
fast_travel = ["guild"]
custom = ["/exit", "/dnd"]

[hold_view]
notepad = false
alarm = true
map_info = false
map_tracker = true

[timing]
copy_wait_ms = 250

[ui]
font_size = 16
"#;
    fs::write(&settings_path, old_settings).unwrap();
    let parsed = Settings::parse_reporting(&settings_path, old_settings).unwrap();
    assert!(parsed.hint_warning.is_none());
    for removed in [
        "hotkeys.fast_travel",
        "hotkeys.custom_macros",
        "chat_macros.fast_travel",
        "chat_macros.custom",
    ] {
        assert!(
            parsed.ignored_keys.iter().any(|k| k == removed),
            "expected removed key {removed} in ignored_keys: {:?}",
            parsed.ignored_keys
        );
    }
    let settings = parsed.settings;
    assert_eq!(settings.hotkeys.guide_prev, Hotkey::parse("F2").unwrap());
    assert_eq!(
        settings.hotkeys.guide_hint,
        Some(Hotkey::parse("Tab").unwrap())
    );
    assert_eq!(settings.hotkeys.zone_layout, None);
    assert_eq!(
        settings.hotkeys.toggle_notepad,
        Some(Hotkey::parse("F8").unwrap())
    );
    assert!(!settings.hold_view.notepad);
    assert!(settings.hold_view.alarm);
    assert!(!settings.hold_view.map_info);
    assert!(settings.hold_view.map_tracker);
    assert_eq!(settings.timing.copy_wait_ms, 250);
    assert_eq!(settings.ui.font_size, 16);
}

#[test]
fn w6_09_zone_layout_defaults_unset_and_template_omits_it() {
    assert_eq!(Settings::default().hotkeys.zone_layout, None);
    let hotkeys_section = DEFAULT_SETTINGS_TOML
        .split("[hotkeys]")
        .nth(1)
        .unwrap()
        .split("[guide]")
        .next()
        .unwrap();
    assert!(!hotkeys_section.contains("zone_layout ="));
    let parsed = Settings::parse(Path::new("settings.toml"), DEFAULT_SETTINGS_TOML).unwrap();
    assert_eq!(parsed.hotkeys.zone_layout, None);
    assert_eq!(
        parsed.hotkeys.guide_hint,
        Some(Hotkey::parse("Tab").unwrap())
    );
    assert!(parsed.hold_view.guide_hint);
    assert!(parsed.hold_view.zone_layout);
    assert!(parsed.hold_view.faded_guide);
}

#[test]
fn w6_11_single_timer_list_allows_unnamed_and_caps_at_twelve() {
    assert_eq!(MAX_SAVED_TIMERS, 12);
    let defaults = NotepadStore::default();
    assert_eq!(
        defaults.timers,
        [60, 300, 600, 1800].map(|total_secs| SavedTimer {
            name: String::new(),
            total_secs,
        })
    );
    let mut store = NotepadStore::default();
    assert!(store.save_timer("", 120));
    assert!(!store.save_timer("", 120));
    store.normalize();
    assert!(
        store
            .timers
            .iter()
            .any(|t| t.name.is_empty() && t.total_secs == 120)
    );
}

#[test]
fn default_group_gets_no_key_when_an_existing_file_already_uses_f5() {
    // 이전 파일에는 [chat_macros] groups가 없다.
    for hotkeys in [
        "guide_prev = 'F5'",
        "toggle_notepad = 'F5'",
        "guide_hint = 'F5'",
        "game_passive_tree = 'F5'",
        // 꺼 둔 기능의 키도 나중에 켤 때 부딪히지 않게 지킨다.
        "toggle_alarm = 'F5'\n[qol]\nalarm_enabled = false",
        "fast_travel = ''\nguide_next = 'F5'",
    ] {
        let parsed = parse(&format!("[hotkeys]\n{hotkeys}\n"));
        let group = &parsed.settings.chat_macros.groups[0];
        assert_eq!(group.key, None, "{hotkeys}");
        assert_eq!(group.commands, default_fast_travel_group().commands);
        assert_eq!(
            parsed.group_warning,
            Some("기존 F5 단축키를 유지하기 위해 빠른 이동에는 키를 배정하지 않았습니다"),
            "{hotkeys}"
        );
        assert!(
            validate(&parsed.settings, None, resolve).is_empty(),
            "{hotkeys}"
        );
        build_tables(&parsed.settings, resolve).unwrap();
    }
}

#[test]
fn default_group_keeps_f5_when_free_and_written_groups_are_left_alone() {
    let free = parse("[hotkeys]\nguide_prev = 'F2'\n");
    assert_eq!(
        free.settings.chat_macros.groups,
        [default_fast_travel_group()]
    );
    assert_eq!(free.group_warning, None);

    let written = parse(
        "[hotkeys]\nguide_prev = 'F5'\n[chat_macros]\ngroups = [{ name = 'a', key = 'F5' }]\n",
    );
    assert_eq!(
        written.settings.chat_macros.groups[0].key,
        Hotkey::parse("F5").ok()
    );
    assert_eq!(written.group_warning, None);
    assert!(!validate(&written.settings, None, resolve).is_empty());

    let off = parse("[hotkeys]\nguide_prev = 'F5'\n[chat_macros]\nenabled = false\n");
    assert_eq!(off.settings.chat_macros.groups[0].key, None);
    assert_eq!(off.group_warning, None);
}

#[test]
fn hold_view_shows_the_layout_only_when_the_old_file_shared_the_key() {
    for (hotkeys, expected) in [
        ("", true),
        ("guide_hint = 'Tab'\nzone_layout = 'Tab'", true),
        ("guide_hint = 'F6'", true),
        ("zone_layout = 'F8'", false),
        ("zone_layout = ''", false),
        ("guide_hint = ''\nzone_layout = ''", false),
    ] {
        let settings = parse(&format!("[hotkeys]\n{hotkeys}\n")).settings;
        assert_eq!(settings.hold_views().zone_layout, expected, "{hotkeys}");
        assert!(settings.hold_views().guide_hint);
        assert!(settings.hold_views().faded_guide);
    }
    // 새 파일 형식에서 고른 값은 그대로 따른다.
    let chosen = parse("[hotkeys]\nzone_layout = 'F8'\n[hold_view]\nzone_layout = true\n");
    assert!(chosen.settings.hold_view.zone_layout);
}

#[test]
fn editing_a_guide_key_keeps_what_the_hold_view_showed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    for (hotkeys, new_hint, new_layout, expected) in [
        // 같은 키를 쓰던 파일에서 모아 보기 키만 바꾼다.
        (
            "guide_hint = 'Tab'\nzone_layout = 'Tab'",
            Some("F7"),
            None,
            true,
        ),
        // 따로 쓰던 배치도 키를 나중에 해제해도 모아 보기에 끼어들지 않는다.
        ("zone_layout = 'F8'", None, Some(""), false),
        // 키를 적지 않은 파일에서 배치도 키를 따로 지정해도 모아 보기에 남는다.
        ("guide_hint = 'F6'", None, Some("F8"), true),
    ] {
        let source = format!("[hotkeys]\n{hotkeys}\n");
        fs::write(&path, &source).unwrap();
        let base = Settings::parse(&path, &source).unwrap();
        let mut pending = base.clone();
        if let Some(key) = new_hint {
            pending.hotkeys.guide_hint = Hotkey::parse(key).ok();
        }
        if let Some(key) = new_layout {
            pending.hotkeys.zone_layout = Hotkey::parse(key).ok();
        }
        save_settings(&path, &base, &pending, resolve).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let saved = Settings::parse(&path, &text).unwrap();
        assert_eq!(saved.hold_view.zone_layout, expected, "{text}");
        assert_eq!(saved.hotkeys, pending.hotkeys, "{text}");
    }
}

#[test]
fn changing_only_the_hint_key_does_not_wake_the_shared_layout_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[hotkeys]\nguide_hint = 'Tab'\nzone_layout = 'Tab'\n";
    fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    let mut pending = base.clone();
    pending.hotkeys.guide_hint = Hotkey::parse("F7").ok();
    save_settings(&path, &base, &pending, resolve).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("zone_layout = \"\""), "{text}");
    assert_eq!(
        Settings::parse(&path, &text).unwrap().hotkeys.zone_layout,
        None
    );
}

#[test]
fn saving_one_setting_leaves_the_removed_keys_and_comments_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "# 내 설정\r\n[hotkeys]\r\nguide_prev = 'F5'\r\nfast_travel = 'F6' # 옛 키\r\ncustom_macros = 'F9'\r\n\r\n[chat_macros]\r\n# 옛 목록\r\nfast_travel = ['guild']\r\ncustom = ['/exit'] # 옛 명령\r\n\r\n[timing]\r\ncopy_wait_ms = 250 # 복사\r\n";
    fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    let mut pending = base.clone();
    pending.timing.copy_wait_ms = 300;
    save_settings(&path, &base, &pending, resolve).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        source.replace("copy_wait_ms = 250", "copy_wait_ms = 300")
    );
}

#[test]
fn invalid_groups_fail_the_file_like_other_invalid_values() {
    for groups in [
        "[{ name = \"두\\n줄\" }]",
        "[{ key = 'NoSuchKey' }]",
        "[{ commands = [' '] }]",
        "[{ commands = ['/1','/2','/3','/4','/5','/6','/7','/8','/9','/10'] }]",
        "[{},{},{},{},{},{},{},{},{},{}]",
    ] {
        let text = format!("[chat_macros]\ngroups = {groups}\n");
        assert!(
            Settings::parse(Path::new("settings.toml"), &text).is_err(),
            "{groups}"
        );
    }
    let unknown = parse("[chat_macros]\ngroups = [{ name = 'a', nmae = 'b' }]\n");
    assert_eq!(unknown.ignored_keys, ["chat_macros.groups.0.nmae"]);
}

#[test]
fn groups_written_as_table_headers_are_refused_with_the_form_to_use() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[chat_macros]\n\n[[chat_macros.groups]]\nname = 'a'\ncommands = ['/exit']\n";
    fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups[0].commands.push("/dnd".into());
    let error = save_settings(&path, &base, &pending, resolve).unwrap_err();
    assert!(
        matches!(error, SettingsSaveError::ChatGroupTables),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
}

fn outside_list_item_survives(key: SettingKey, first: &str, outside: &str, mine: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = format!("[{}]\n{} = ['{first}']\n", key.section(), key.name());
    let base = Settings::parse(&path, &source).unwrap();
    let mut pending = base.clone();
    key.strings_mut(&mut pending).push(mine.into());
    let changed = source.replace("']\n", &format!("', '{outside}']\n"));
    fs::write(&path, &changed).unwrap();
    let result = save_settings(&path, &base, &pending, resolve);
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    assert!(
        matches!(result, Err(SettingsSaveError::ListChanged(conflict)) if conflict.key == key && *conflict.file == Settings::parse(&path, &changed).unwrap())
    );

    // 파일과 같은 목록은 충돌이 아니다. 함께 고친 숫자와 스위치는 앱의 값을 쓴다.
    let same = changed.replace(outside, mine);
    fs::write(
        &path,
        format!("{same}[timing]\ncopy_wait_ms = 150\n[debug]\npanel = false\n"),
    )
    .unwrap();
    pending.timing.copy_wait_ms = 170;
    pending.debug.panel = true;
    let saved = save_settings(&path, &base, &pending, resolve).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 170);
    assert!(saved.debug.panel);
}

#[test]
fn outside_untracked_mechanics_survive() {
    outside_list_item_survives(
        SettingKey::MapTrackerUntrackedMechanics,
        "blight",
        "delve",
        "harvest",
    );
}

#[test]
fn outside_autocorrect_rules_survive() {
    outside_list_item_survives(SettingKey::RuneNinjaAutocorrect, "a=>b", "c=>d", "e=>f");
}

#[test]
fn outside_game_exe_names_survive() {
    outside_list_item_survives(
        SettingKey::GameExeNames,
        "PathOfExile_KG.exe",
        "Outside.exe",
        "Mine.exe",
    );
}

/// 충돌한 목록이 여럿이어도 다른 설정은 저장한다. 파일의 그룹과 겹치는 단축키는 쓰지 않는다.
#[test]
fn conflicting_lists_hold_back_only_themselves_unless_a_hotkey_would_clash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[chat_macros]\ngroups = [{ name = 'a', key = 'F5', commands = ['/hideout'] }]\n[rune_ninja]\nautocorrect = []\n[timing]\ncopy_wait_ms = 100\n";
    let base = Settings::parse(&path, source).unwrap();
    let mut mine = base.clone();
    mine.chat_macros.groups[0].key = None;
    mine.rune_ninja.autocorrect.push("c=>d".into());
    let mut draft = Draft::clean(base.clone().into());
    draft.edit(&base, &mine);

    let outside = source
        .replace("'a'", "'outside'")
        .replace("[]\n[timing]", "['a=>b']\n[timing]");
    fs::write(&path, &outside).unwrap();
    let refused = |draft: &Draft, file: &str| {
        assert!(matches!(
            draft.save(&path, resolve),
            Err(SettingsSaveError::ListChanged(_))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), file);
    };
    refused(&draft, &outside);

    let before = mine.clone();
    mine.timing.copy_wait_ms = 170;
    draft.edit(&before, &mine);
    let saved = draft.save(&path, resolve).unwrap();
    assert!(saved.conflict.is_some());
    let file = outside.replace("100", "170");
    assert_eq!(fs::read_to_string(&path).unwrap(), file);
    // 쓰지 못한 편집은 처음 본 값과 함께 초안에 남는다.
    draft.settle(&saved.written, saved.settings.into());
    assert_eq!(*draft.to, mine);
    assert_eq!(draft.seen.chat_macros, base.chat_macros);
    assert_eq!(draft.seen.rune_ninja, base.rune_ninja);
    assert_eq!(draft.seen.timing, mine.timing);

    // 내 그룹에서 뗀 F5를 다른 단축키에 주었지만 파일의 그룹은 아직 F5를 쓴다.
    let before = mine.clone();
    mine.hotkeys.guide_prev = Hotkey::parse("F5").unwrap();
    draft.edit(&before, &mine);
    refused(&draft, &file);
}

/// 나머지를 저장하는 사이 파일이 다시 바뀌면, 처음 본 충돌이 아니라 저장한 파일을 기준으로 남긴다.
#[test]
fn a_list_conflict_follows_the_file_that_was_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = |rule: &str| {
        format!("[rune_ninja]\nautocorrect = ['{rule}']\n[timing]\ncopy_wait_ms = 100\n")
    };
    let base = Settings::parse(&path, &source("a=>a")).unwrap();
    let mut mine = base.clone();
    mine.rune_ninja.autocorrect = vec!["b=>b".into()];
    mine.timing.copy_wait_ms = 170;
    let mut draft = Draft::clean(base.clone().into());
    draft.edit(&base, &mine);

    for (later, conflicts) in [("b=>b", false), ("a=>a", true), ("d=>d", true)] {
        fs::write(&path, source("c=>c")).unwrap();
        // 단축키 검사는 충돌을 본 뒤, 파일을 쓰기 전에 돈다.
        let changed = std::cell::Cell::new(false);
        let saved = draft
            .save(&path, |key| {
                if !changed.replace(true) {
                    fs::write(&path, source(later)).unwrap();
                }
                resolve(key)
            })
            .unwrap();
        assert_eq!(saved.settings.rune_ninja.autocorrect, [later]);
        assert_eq!(saved.settings.timing.copy_wait_ms, 170);
        assert_eq!(saved.conflict.is_some(), conflicts, "{later}");
        if let Some(conflict) = &saved.conflict {
            assert_eq!(conflict.file.rune_ninja.autocorrect, [later]);
        }
        let mut settled = draft.clone();
        settled.settle(&saved.written, saved.settings.into());
        assert_eq!(settled.seen != settled.to, conflicts, "{later}");
    }
}

#[test]
fn a_group_edit_does_not_overwrite_groups_changed_outside_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let file = |b: &str| {
        format!(
            "[chat_macros]\ngroups = [\n  {{ name = 'a', commands = ['/one'] }},\n  {{ name = 'b', commands = ['{b}'] }},\n]\n"
        )
    };
    let base = Settings::parse(&path, &file("/two")).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups[0].commands = vec!["/hideout".into()];

    let outside = file("/changed");
    fs::write(&path, &outside).unwrap();
    assert!(matches!(
        save_settings(&path, &base, &pending, resolve),
        Err(SettingsSaveError::ListChanged(ListConflict {
            key: SettingKey::ChatMacroGroups,
            ..
        }))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), outside);

    // 다른 설정은 바깥에서 바뀐 그룹을 그대로 두고 저장한다.
    let mut other = base.clone();
    other.map_info.enabled = !base.map_info.enabled;
    let saved = save_settings(&path, &base, &other, resolve).unwrap();
    assert_eq!(saved.chat_macros.groups[1].commands, ["/changed"]);

    fs::write(&path, file("/two")).unwrap();
    let saved = save_settings(&path, &base, &pending, resolve).unwrap();
    assert_eq!(saved.chat_macros.groups, pending.chat_macros.groups);
}

/// 이전 버전은 이름 없는 타이머와 9번째부터의 타이머를 버리고 저장한다.
#[test]
fn an_older_app_treats_the_new_notepad_file_as_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(notepad::FILE);
    fs::write(&path, r#"{"format_version": 1}"#).unwrap();
    // 읽은 값을 다시 저장해도 새 형식이어야 한다.
    for store in [NotepadStore::default(), NotepadStore::load(&path).value] {
        fs::write(&path, store.to_file_bytes()).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(json["format_version"].as_u64() > Some(u64::from(exile_core::state::STATE_FORMAT)));
    }
    let loaded = NotepadStore::load(&path);
    assert!(loaded.writable && loaded.notices.is_empty());
}

#[test]
fn group_edits_keep_the_line_endings_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[chat_macros]\r\nenabled = true\r\ngroups = []\r\n";
    fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    let mut pending = base.clone();
    pending.chat_macros.groups = vec![default_fast_travel_group()];
    save_settings(&path, &base, &pending, resolve).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.matches('\n').count(),
        text.matches("\r\n").count(),
        "{text:?}"
    );
}
