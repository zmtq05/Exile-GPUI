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
