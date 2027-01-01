use exile_app::ui::pending_settings::{PendingSettings, PendingValue};
use exile_core::{
    input::ResolvedKey,
    settings::{FieldError, Hotkey, KeyName, SettingKey, Settings, save_settings},
};

fn resolve(hotkey: &Hotkey) -> Result<ResolvedKey, String> {
    let scan = match hotkey.key {
        KeyName::F(n) => 0x3A + u16::from(n),
        KeyName::CapsLock => 0x3A,
        KeyName::Tab => 0x0F,
        KeyName::Letter(b'P') => 0x19,
        KeyName::Esc => 0x01,
        other @ (KeyName::Letter(_)
        | KeyName::Digit(_)
        | KeyName::Space
        | KeyName::Enter
        | KeyName::Symbol(_)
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

fn model() -> PendingSettings {
    PendingSettings::new_with(Settings::default(), resolve)
}

#[test]
fn theme_colors_accept_the_same_text_in_files_and_edits() {
    use SettingKey::*;
    for key in [
        RuneNinjaColorHigh,
        RuneNinjaColorStack,
        RuneNinjaColorUnknown,
        StashNinjaTextColor,
        StashNinjaBackgroundColor,
        StashNinjaBookmarkTextColor,
        StashNinjaBookmarkBackgroundColor,
    ] {
        let mut model = model();
        for (value, valid) in [
            ("aB1234", true),
            ("123", false),
            ("#abcdef", true),
            (" ", false),
            ("", true),
        ] {
            let text = format!("[{}]\n{} = '{value}'", key.section(), key.name());
            assert_eq!(
                Settings::parse("settings.toml".as_ref(), &text).is_ok(),
                valid
            );
            let previous = key.text(model.pending()).to_owned();
            model.set(key, PendingValue::Text(value.into()));
            assert_eq!(model.has_errors(), !valid, "{key:?} = {value:?}");
            assert_eq!(
                key.text(model.pending()),
                if valid { value } else { &previous }
            );
            assert_eq!(
                key.text(&model.committable()),
                if valid { value } else { "" }
            );
        }
    }
}

#[test]
fn price_font_sizes_use_the_same_bounds_for_files_numbers_and_text() {
    use SettingKey::{RuneNinjaFontSize, StashNinjaFontSize};

    for (key, min) in [(RuneNinjaFontSize, 10), (StashNinjaFontSize, 8)] {
        for value in [0, 1, min - 1, min, 48, 49] {
            let valid = (min..=48).contains(&value) || (key == StashNinjaFontSize && value == 0);
            let text = format!("[{}]\nfont_size = {value}", key.section());
            assert_eq!(
                Settings::parse("settings.toml".as_ref(), &text).is_ok(),
                valid
            );

            let mut model = model();
            model.set(key, PendingValue::Number(value));
            assert_eq!(model.has_errors(), !valid, "{key:?} = {value}");
            if !valid {
                assert_eq!(model.committable(), *model.base());
            }

            model.set_number_text(key, "24");
            assert!(!model.has_errors());
            model.set_number_text(key, &value.to_string());
            assert_eq!(model.has_errors(), !valid, "{key:?} = {value}");
            assert_eq!(key.number(model.pending()), if valid { value } else { 24 });
        }
    }
}

#[test]
fn invalid_number_text_keeps_the_last_valid_preview_and_blocks_only_its_field() {
    use SettingKey::*;
    for (key, min, max) in [
        (LookaheadSteps, 0, 20),
        (MapEventNoticeSecs, 3, 10),
        (MapInfoMinQuantity, 0, 999),
        (MapInfoMinRarity, 0, 999),
        (MapInfoMinPackSize, 0, 999),
    ] {
        assert_eq!(key.stepper_range(), Some(&(min..=max)));
        let mut pending = model();
        pending.set(Panel, PendingValue::Bool(true));
        let file = |value| {
            let text = format!("[{}]\n{} = {value}", key.section(), key.name());
            Settings::parse("settings.toml".as_ref(), &text)
        };
        for valid in [min, max] {
            assert_eq!(key.number(&file(valid).unwrap()), valid);
            pending.set_number_text(key, &format!(" {valid} "));
            assert!(!pending.has_errors());
            assert_eq!(key.number(&pending.committable()), valid);
            for invalid in [min.checked_sub(1), Some(max + 1)].into_iter().flatten() {
                pending.set_number_text(key, &invalid.to_string());
                assert_eq!(key.number(pending.pending()), valid);
                let next = pending.committable();
                assert_eq!(key.number(&next), key.number(pending.base()));
                assert!(Panel.flag(&next));
                let message = format!("{min}~{max} 사이여야 합니다");
                assert_eq!(file(invalid).unwrap_err().message, message);
                assert_eq!(pending.errors()[0].message, message);
                let mut direct = model();
                direct.set(key, PendingValue::Number(invalid));
                assert_eq!(direct.errors(), pending.errors());
            }
        }
    }
}

#[test]
fn timing_text_keeps_an_out_of_range_number_in_the_draft() {
    let mut model = model();
    let key = SettingKey::CopyWaitMs;
    model.set_number_text(key, "2001");
    assert!(model.has_errors());
    assert!(!model.has_invalid_text());
    assert_eq!(key.number(model.pending()), 2001);
    assert_eq!(model.committable(), *model.base());
}

#[test]
fn vendor_alert_changes_validate_and_revert() {
    use exile_core::settings::VendorAlert;

    let mut model = model();
    model.set(
        SettingKey::VendorAlert,
        PendingValue::VendorMode(VendorAlert::Off),
    );
    for (level, has_error) in [("0", true), ("1", false), ("101", true), ("100", false)] {
        model.set_number_text(SettingKey::VendorAlertMaxLevel, level);
        assert_eq!(model.changed_count(), 2);
        assert_eq!(
            model
                .errors()
                .iter()
                .any(|error| error.key == Some(SettingKey::VendorAlertMaxLevel)),
            has_error
        );
    }
    assert_eq!(model.pending().vendor_alert, VendorAlert::Off);
    model.revert();
    assert_eq!(model.changed_count(), 0);
    assert_eq!(model.pending().vendor_alert, VendorAlert::Town);
    assert_eq!(model.pending().vendor_alert_max_level, 65);
}

#[test]
fn hideout_alerts_default_to_tier_one_when_reenabled_after_clearing_all_tiers() {
    let mut model = model();
    model.set(SettingKey::MapEventHideout, PendingValue::Bool(true));
    model.set(SettingKey::MapEventHideoutT1, PendingValue::Bool(false));
    model.set(SettingKey::MapEventHideoutT2, PendingValue::Bool(false));
    model.set(SettingKey::MapEventHideoutT3, PendingValue::Bool(false));
    let events = &model.pending().map_events;
    assert!(!events.hideout);
    assert_eq!([1, 2, 3].map(|tier| events.tier(tier)), [false; 3]);

    model.set(SettingKey::MapEventHideout, PendingValue::Bool(true));
    let events = &model.pending().map_events;
    assert!(events.hideout);
    assert_eq!(
        [1, 2, 3].map(|tier| events.tier(tier)),
        [true, false, false]
    );
}

#[test]
fn turning_on_all_events_restores_only_tier_one_if_no_tier_is_selected() {
    let mut model = model();
    for key in [
        SettingKey::MapEventHideoutT1,
        SettingKey::MapEventHideoutT2,
        SettingKey::MapEventHideoutT3,
    ] {
        model.set(key, PendingValue::Bool(false));
    }
    model.set(SettingKey::MapEventsEnabled, PendingValue::Bool(true));
    let events = &model.pending().map_events;
    assert!(events.hideout && events.infamous && events.graftblood);
    assert_eq!(
        [1, 2, 3].map(|tier| events.tier(tier)),
        [true, false, false]
    );
}

#[test]
fn turning_on_map_events_picks_every_notice_only_when_none_is_picked() {
    let mut model = model();
    model.set(SettingKey::MapEventsEnabled, PendingValue::Bool(true));
    let events = &model.pending().map_events;
    assert!(events.hideout && events.infamous && events.graftblood);

    model.set(SettingKey::MapEventHideout, PendingValue::Bool(false));
    model.set(SettingKey::MapEventInfamous, PendingValue::Bool(false));
    model.set(SettingKey::MapEventsEnabled, PendingValue::Bool(false));
    assert!(model.pending().map_events.graftblood);
    model.set(SettingKey::MapEventsEnabled, PendingValue::Bool(true));
    let events = &model.pending().map_events;
    assert!(!events.hideout && !events.infamous && events.graftblood);
}

#[test]
fn toggling_hideout_alerts_preserves_the_selected_tier_until_it_is_cleared() {
    let mut model = model();
    model.set(SettingKey::MapEventHideout, PendingValue::Bool(true));
    model.set(SettingKey::MapEventHideoutT1, PendingValue::Bool(false));
    model.set(SettingKey::MapEventHideoutT3, PendingValue::Bool(false));
    assert!(model.pending().map_events.hideout);

    model.set(SettingKey::MapEventHideout, PendingValue::Bool(false));
    assert!(!model.pending().map_events.hideout);
    model.set(SettingKey::MapEventHideout, PendingValue::Bool(true));
    let events = &model.pending().map_events;
    assert!(events.hideout);
    assert_eq!(
        [1, 2, 3].map(|tier| events.tier(tier)),
        [false, true, false]
    );

    model.set(SettingKey::MapEventHideoutT2, PendingValue::Bool(false));
    assert!(!model.pending().map_events.hideout);
}

#[test]
fn changed_count_counts_and_uncounts() {
    let mut model = model();
    let original = model.base().timing.copy_wait_ms;
    model.set(SettingKey::CopyWaitMs, PendingValue::Number(original + 1));
    model.set(SettingKey::Panel, PendingValue::Bool(true));
    assert_eq!(model.changed_count(), 2);
    assert_eq!(model.base().timing.copy_wait_ms, original);
    model.set(SettingKey::CopyWaitMs, PendingValue::Number(original));
    model.set(SettingKey::Panel, PendingValue::Bool(false));
    assert_eq!(model.changed_count(), 0);
}

#[test]
fn revert_clears_changes_and_errors() {
    let mut model = model();
    model.set(SettingKey::LongPressMs, PendingValue::Number(0));
    model.set_number_text(SettingKey::CopyWaitMs, "문자");
    assert!(model.has_errors());
    assert_eq!(model.changed_count(), 1);
    model.revert();
    assert_eq!(model.base(), model.pending());
    assert_eq!(model.changed_count(), 0);
    assert!(model.errors().is_empty());
    model.set(SettingKey::Panel, PendingValue::Bool(true));
    assert!(model.errors().is_empty());
}

#[test]
fn conflict_error_follows_last_edit() {
    let mut model = model();
    let f4 = Hotkey::parse("F4").unwrap();
    model.set(SettingKey::GuidePrev, PendingValue::Hotkey(Some(f4)));
    assert_eq!(
        model.errors(),
        &[FieldError {
            key: Some(SettingKey::GuidePrev),
            message: "다음 단계와 같은 키입니다".into(),
            warning: false,
        }]
    );
    model.set(SettingKey::GuideNext, PendingValue::Hotkey(Some(f4)));
    assert_eq!(
        model.errors(),
        &[FieldError {
            key: Some(SettingKey::GuideNext),
            message: "이전 단계와 같은 키입니다".into(),
            warning: false,
        }]
    );
    assert!(model.has_errors());
}

#[test]
fn optional_hotkey_can_be_cleared() {
    let mut model = model();
    let f6 = Hotkey::parse("F6").unwrap();
    model.set(SettingKey::ToggleSettings, PendingValue::Hotkey(Some(f6)));
    assert_eq!(model.pending().hotkeys.toggle_settings, Some(f6));
    model.set(SettingKey::ToggleSettings, PendingValue::Hotkey(None));
    assert_eq!(model.pending().hotkeys.toggle_settings, None);
    assert_eq!(model.changed_count(), 0);
}

#[test]
fn adding_an_executable_trims_whitespace_and_preserves_a_literal_comma_on_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    std::fs::write(&path, source).unwrap();
    let mut model = PendingSettings::new_with(Settings::parse(&path, source).unwrap(), resolve);
    assert!(!model.add_game_exe_name("  \t "));
    assert_eq!(model.changed_count(), 0);
    assert!(model.add_game_exe_name("  게임,테스트.exe  "));
    assert_eq!(
        model.pending().paths.game_exe_names,
        ["first.exe", "게임,테스트.exe"]
    );
    assert!(!model.has_errors());
    assert_eq!(model.changed_count(), 1);
    save_settings(&path, model.base(), model.pending(), resolve).unwrap();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["first.exe", "게임,테스트.exe"]);
}

#[test]
fn deleting_a_middle_executable_preserves_crlf_and_survivor_comments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = concat!(
        "[paths]\r\ngame_exe_names = [\r\n",
        "  'first.exe', # first\r\n",
        "  'middle.exe', # middle\r\n",
        "  'last.exe', # last\r\n",
        "]\r\n",
    );
    std::fs::write(&path, source).unwrap();
    let mut model = PendingSettings::new_with(Settings::parse(&path, source).unwrap(), resolve);
    model.edit_string_list(SettingKey::GameExeNames, |names| {
        names.remove(1);
    });
    save_settings(&path, model.base(), model.pending(), resolve).unwrap();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "[paths]\r\ngame_exe_names = [\r\n  'first.exe', # first\r\n  'last.exe', # last\r\n]\r\n",
    );
}

#[test]
fn number_text_not_a_number_is_error() {
    let mut model = model();
    let original = model.base().timing.copy_wait_ms;
    model.set_number_text(SettingKey::CopyWaitMs, "문자");
    assert_eq!(model.pending().timing.copy_wait_ms, original);
    assert_eq!(model.changed_count(), 0);
    assert!(model.has_errors());
    assert_eq!(
        model.errors(),
        &[FieldError {
            key: Some(SettingKey::CopyWaitMs),
            message: "숫자를 입력하세요".into(),
            warning: false,
        }]
    );
}

#[test]
fn invalid_number_text_persists_until_that_field_is_corrected() {
    let mut model = model();
    model.set_number_text(SettingKey::CopyWaitMs, "");
    model.set_number_text(SettingKey::PasteDelayMs, "문자");
    model.set(SettingKey::Panel, PendingValue::Bool(true));
    assert_eq!(model.errors().len(), 2);
    model.set_number_text(SettingKey::CopyWaitMs, "42");
    assert_eq!(model.pending().timing.copy_wait_ms, 42);
    assert!(model.has_errors());
    assert_eq!(model.errors().len(), 1);
    assert_eq!(model.errors()[0].key, Some(SettingKey::PasteDelayMs));
    model.set(SettingKey::PasteDelayMs, PendingValue::Number(20));
    assert!(!model.has_errors());
}

#[test]
fn warning_does_not_block() {
    let mut model = model();
    model.set(SettingKey::LogFile, PendingValue::Text("client.txt".into()));
    model.path_checked(SettingKey::LogFile, "client.txt", true);
    assert!(model.errors().is_empty());
    model.set(SettingKey::GameDir, PendingValue::Text("없는 폴더".into()));
    model.path_checked(SettingKey::GameDir, "없는 폴더", false);
    assert_eq!(
        model.errors(),
        &[FieldError {
            key: Some(SettingKey::GameDir),
            message: "경로 없음".into(),
            warning: true,
        }]
    );
    assert!(!model.has_errors());
}

#[test]
fn non_field_error_blocks_apply() {
    let mut model = PendingSettings::new_with(Settings::default(), |hotkey| {
        if hotkey.key == KeyName::Esc {
            return Err("휠 종료 키를 찾지 못했습니다".into());
        }
        resolve(hotkey)
    });
    model.set(SettingKey::Panel, PendingValue::Bool(true));
    assert!(
        model
            .errors()
            .iter()
            .any(|error| error.key.is_none() && !error.warning)
    );
    assert!(model.has_errors());
}

#[test]
fn initial_conflict_marks_both_fields_without_an_edit() {
    let mut base = Settings::default();
    base.hotkeys.guide_prev = base.hotkeys.guide_next;
    let model = PendingSettings::new_with(base, resolve);
    assert_eq!(
        model.errors().iter().map(|e| e.key).collect::<Vec<_>>(),
        [Some(SettingKey::GuidePrev), Some(SettingKey::GuideNext)]
    );
}

#[test]
fn rebase_clears_warning_only_for_changed_paths() {
    let mut base = Settings::default();
    base.paths.log_file = "missing.log".into();
    base.paths.game_dir = "missing".into();
    let mut model = PendingSettings::new_with(base.clone(), resolve);
    model.path_checked(SettingKey::LogFile, "missing.log", false);
    model.path_checked(SettingKey::GameDir, "missing", false);
    assert_eq!(model.errors().len(), 2);
    base.paths.log_file = Default::default();
    model.rebase(std::sync::Arc::new(base));
    assert_eq!(model.errors().len(), 1);
    assert_eq!(model.errors()[0].key, Some(SettingKey::GameDir));
}

#[test]
fn revert_keeps_warnings_only_for_unchanged_paths() {
    let mut base = Settings::default();
    base.paths.guide_dir = "guide".into();
    base.paths.datapack_dir = "pack".into();
    let mut model = PendingSettings::new_with(base, resolve);
    model.path_checked(SettingKey::GuideDir, "guide", false);
    model.set(SettingKey::DatapackDir, PendingValue::Text("other".into()));
    model.path_checked(SettingKey::DatapackDir, "other", false);
    model.set_number_text(SettingKey::CopyWaitMs, "");
    model.revert();
    assert_eq!(model.errors().len(), 1);
    assert!(model.errors()[0].warning);
    assert_eq!(model.errors()[0].key, Some(SettingKey::GuideDir));
}

#[test]
fn late_missing_path_result_cannot_warn_for_new_value() {
    let mut model = model();
    model.set(SettingKey::LogFile, PendingValue::Text("old.log".into()));
    model.set(SettingKey::LogFile, PendingValue::Text("new.log".into()));
    model.path_checked(SettingKey::LogFile, "new.log", true);
    model.path_checked(SettingKey::LogFile, "old.log", false);
    assert!(model.errors().is_empty());
}

#[test]
fn committable_leaves_out_restart_values_and_values_with_errors() {
    let mut model = model();
    model.set(SettingKey::Panel, PendingValue::Bool(true));
    model.set(SettingKey::LongPressMs, PendingValue::Number(0));
    model.set(
        SettingKey::DatapackDir,
        PendingValue::Text("other-pack".into()),
    );
    let committed = model.committable();
    let mut expected = Settings::default();
    expected.debug.panel = true;
    assert_eq!(committed, expected);

    model.rebase(std::sync::Arc::new(committed));
    assert_eq!(model.changed_count(), 2);
    assert_eq!(model.pending().paths.datapack_dir, "other-pack");
    assert!(model.has_errors());
}
