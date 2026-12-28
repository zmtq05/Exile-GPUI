use super::{FinderLive, Hit, SettingKey, SettingsSection};

pub(super) fn former_name(hit: Hit) -> Option<&'static str> {
    Some(match hit {
        Hit::Key(SettingKey::Omni) => "만능 키",
        Hit::Live(FinderLive::Hold) | Hit::Key(SettingKey::GuideHint) => "모아 보기",
        Hit::Key(SettingKey::MenuWidget) => "빠른 메뉴",
        Hit::Key(SettingKey::QuickNote) => "빠른 메모",
        Hit::Key(SettingKey::HoldViewGuideHint) => "그림 힌트",
        Hit::Section(SettingsSection::RuneNinja) | Hit::Key(SettingKey::RuneNinjaEnabled) => {
            "룬형성 시세"
        }
        _ => return None,
    })
}
