use exile_app::ui::pending_settings::{PendingSettings, PendingValue};
use exile_core::{
    input::ResolvedKey,
    settings::{FieldError, Hotkey, KeyName, SettingKey, Settings},
};

fn resolve(hotkey: &Hotkey) -> Result<ResolvedKey, String> {
    let scan = match hotkey.key {
        KeyName::F(n) => 0x3A + u16::from(n),
        KeyName::CapsLock => 0x3A,
        KeyName::Letter(b'P') => 0x19,
        KeyName::Esc => 0x01,
        other => return Err(format!("해석할 수 없는 시험 키: {other:?}")),
    };
    Ok(ResolvedKey {
        vk: scan,
        scan,
        extended: false,
        modifiers: hotkey.modifiers.0,
    })
}

fn model() -> PendingSettings {
    PendingSettings::new_with(Settings::default(), |_, _| false, resolve)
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
            message: "다음 단계과(와) 같은 키입니다".into(),
            warning: false,
        }]
    );
    model.set(SettingKey::GuideNext, PendingValue::Hotkey(Some(f4)));
    assert_eq!(
        model.errors(),
        &[FieldError {
            key: Some(SettingKey::GuideNext),
            message: "이전 단계과(와) 같은 키입니다".into(),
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
fn exe_names_text_is_split_and_trimmed() {
    let mut model = model();
    model.set(
        SettingKey::GameExeNames,
        PendingValue::Text(" a.exe, ,b.exe ".into()),
    );
    assert_eq!(model.pending().paths.game_exe_names, ["a.exe", "b.exe"]);
    assert!(!model.has_errors());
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
            message: "숫자를 입력해 주세요".into(),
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
    let mut model = PendingSettings::new_with(Settings::default(), |_, is_file| is_file, resolve);
    model.set(SettingKey::LogFile, PendingValue::Text("client.txt".into()));
    assert!(model.errors().is_empty());
    model.set(SettingKey::GameDir, PendingValue::Text("없는 폴더".into()));
    assert_eq!(
        model.errors(),
        &[FieldError {
            key: Some(SettingKey::GameDir),
            message: "경로가 없습니다".into(),
            warning: true,
        }]
    );
    assert!(!model.has_errors());
}

#[test]
fn non_field_error_blocks_apply() {
    let mut model = PendingSettings::new_with(
        Settings::default(),
        |_, _| true,
        |hotkey| {
            if hotkey.key == KeyName::Esc {
                return Err("휠 종료 키를 찾지 못했습니다".into());
            }
            resolve(hotkey)
        },
    );
    model.set(SettingKey::Panel, PendingValue::Bool(true));
    assert!(
        model
            .errors()
            .iter()
            .any(|error| error.key.is_none() && !error.warning)
    );
    assert!(model.has_errors());
}
