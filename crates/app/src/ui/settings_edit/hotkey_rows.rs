use exile_core::{
    game_config::{GameKey, GameKeys},
    input::build_tables_with_game_key_fallback,
    settings::{Feature, Hotkey, HotkeyTarget, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, div, prelude::*};

use super::{
    super::{SettingsSection, SettingsWindow},
    APP_HOTKEYS, HOLD_TIMES,
    apply::key_section,
    state::RefusedKey,
};
use crate::session::NoticeLevel;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Disable},
};

impl SettingsWindow {
    /// 모든 단축키를 기능별로 모은 화면. 기능 화면과 같은 행을 그리므로 값과 오류가 늘 같다.
    pub(in crate::ui::settings_window) fn hotkeys_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let app = widgets::settings_key_section(
            "앱",
            APP_HOTKEYS
                .into_iter()
                .flat_map(|key| {
                    [
                        Some(self.key_row(key, scale, cx)),
                        (key == Omni).then(|| self.omni_guide(scale, cx).mx(theme.px(14., scale))),
                    ]
                    .into_iter()
                    .flatten()
                })
                .chain([
                    self.toggle_row(StashWheel, StashWheel.label(self.game()), scale, cx),
                    self.toggle_row_enabled(
                        StashWheelReverse,
                        StashWheelReverse.label(self.game()),
                        self.edits.pending.pending().qol.stash_wheel,
                        scale,
                        cx,
                    ),
                ]),
            theme,
            scale,
        )
        .debug_selector(|| "settings-hotkeys-app".into());
        let section_card = |section: SettingsSection| {
            let rows: Vec<Div> = if section == SettingsSection::ChatMacros {
                (0..self.edits.pending.pending().chat_macros.groups.len())
                    .map(|index| self.chat_group_key_row(index, scale, cx))
                    .collect()
            } else {
                SettingKey::ALL
                    .into_iter()
                    .filter(|key| key.section() == "hotkeys" && !APP_HOTKEYS.contains(key))
                    .filter(|&key| key_section(key) == section)
                    .filter(|&key| super::super::finder_routes::shown_in_game(self.game(), key))
                    .map(|key| self.key_row(key, scale, cx))
                    .collect()
            };
            if rows.is_empty() {
                return None;
            }
            let off = self.feature_is_off(section);
            Some(
                div().child(
                    widgets::settings_key_section(section.label(self.game()), rows, theme, scale)
                        .debug_selector(move || format!("settings-hotkeys-{}", section.token()))
                        .disabled(off),
                ),
            )
        };
        let features = SettingsSection::GROUPS
            .into_iter()
            .flat_map(|(_, sections)| sections.iter().copied())
            .filter(|&section| section != SettingsSection::Advanced)
            .filter_map(section_card);
        let hold_times = widgets::settings_card_section(
            "길게 누르는 시간",
            HOLD_TIMES
                .iter()
                .map(|field| self.number_row(field, scale, cx)),
            theme,
            scale,
        );
        widgets::settings_groups(
            [app]
                .into_iter()
                .chain(features)
                .chain([hold_times])
                // 고급의 디버그 패널 키는 거의 쓰지 않으므로 기능 단축키보다 아래에 둔다.
                .chain(section_card(SettingsSection::Advanced))
                .chain([self.reset_hotkeys_row(scale, cx)]),
            theme,
            scale,
        )
    }

    /// 게임 설정 파일에서 읽은 키가 이 단축키에 미치는 영향. 파일을 읽지 못했으면 알리지 않는다.
    pub(super) fn game_key_note(
        &self,
        key: SettingKey,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let game = self.game_ini?.keys;
        let settings = self.edits.pending.pending();
        let value = key.hotkey(settings);
        let effective = || {
            build_tables_with_game_key_fallback(
                settings,
                game,
                exile_platform::keys::resolve,
                |_| {},
            )
            .map_or_else(|_| GameKeys::default(), |(keys, _)| keys)
        };
        let (read, missing_level, missing) = if key == GamePassiveTree {
            (
                game.passive_tree.and_then(|_| effective().passive_tree),
                NoticeLevel::Info,
                "게임 설정에서 쓸 수 있는 키를 찾지 못해 이 키를 씁니다.",
            )
        } else if key == PortalReminder && value.is_none() && self.feature_on(Feature::MapTracker) {
            (
                game.portal.and_then(|_| effective().portal),
                NoticeLevel::Warning,
                "게임 설정에서 쓸 수 있는 포털 주문서 키를 찾지 못했습니다. 포털 리마인더를 쓰려면 키를 지정하세요.",
            )
        } else {
            return None;
        };
        let theme = cx.global::<Theme>();
        let kind = if read.is_some() { "used" } else { "missing" };
        let id = format!("settings-{}-game-key-{kind}", key.name());
        let message_id = gpui::SharedString::from(id.clone());
        let message = if let Some(read) = read {
            let label = read.label();
            let (caption, action) = if key == GamePassiveTree {
                ("게임 키 우선", "대신 씁니다.")
            } else {
                ("게임 키 사용", "씁니다.")
            };
            widgets::settings_key_field_message(
                message_id,
                format!("게임 설정에서 읽은 키({label})를 {action}").into(),
                caption,
                &label,
                theme,
                scale,
            )
        } else {
            widgets::settings_field_message(message_id, missing_level, missing, theme, scale)
        };
        Some(message.debug_selector(move || id))
    }

    /// 기록 중에는 툴팁을 열 수 없다. 다른 조작부가 있는 줄과 조합 키는 오류 띠를 쓴다.
    pub(in crate::ui::settings_window) fn refused_key_in_band(&self) -> Option<HotkeyTarget> {
        let recording = self.edits.recording.as_ref()?;
        let shared = matches!(
            (self.section.get(), recording.target),
            (
                SettingsSection::SearchStrings,
                HotkeyTarget::Setting(Universal)
            ) | (
                SettingsSection::MapInfo,
                HotkeyTarget::Setting(MapInfoRecall)
            ) | (SettingsSection::ChatMacros, HotkeyTarget::ChatGroup(_))
        );
        let combo = match recording.refused.as_ref()? {
            RefusedKey::Conflict { pressed, .. } => pressed.contains('+'),
            RefusedKey::Unsupported => false,
        };
        (shared || combo).then_some(recording.target)
    }

    pub(in crate::ui::settings_window) fn refused_key_band(
        &self,
        target: HotkeyTarget,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let look = widgets::notice_look(NoticeLevel::Error, theme);
        let refused = self
            .edits
            .recording
            .as_ref()
            .and_then(|r| r.refused.as_ref());
        div()
            .flex()
            .w_full()
            .items_center()
            .gap(theme.px(8., scale))
            .px(theme.px(20., scale))
            .py(theme.px(8., scale))
            .bg(look.bg)
            .border_t(theme::border_width(scale))
            .border_color(look.border)
            .child(widgets::notice_icon(
                NoticeLevel::Error,
                theme.px(14., scale),
                theme,
            ))
            .children(
                self.recording_message(target, scale, cx)
                    .map(|message| message.justify_start()),
            )
            .when_some(refused, |band, refused| match refused {
                RefusedKey::Conflict { pressed, .. } => band.child(
                    widgets::settings_key(widgets::KeyFace::Key(pressed), theme, scale)
                        .max_w(gpui::relative(0.65)),
                ),
                RefusedKey::Unsupported => band,
            })
    }

    /// 묶음 단축키 칸 왼쪽의 메시지.
    pub(super) fn chat_group_key_message(
        &self,
        index: usize,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let target = HotkeyTarget::ChatGroup(index);
        if self.refused_key_in_band() == Some(target) {
            return None;
        }
        self.recording_message(target, scale, cx)
            .or_else(|| self.chat_group_game_key_note(index, value, scale, cx))
    }

    fn chat_group_game_key_note(
        &self,
        index: usize,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let game = self.game_ini?.keys;
        let game_key = match game.clash(value)? {
            GameKey::Portal => "포털 주문서",
            GameKey::PassiveTree => "패시브 트리",
        };
        let text = format!(
            "게임의 ‘{game_key}’ 키와 같아 이 단축키는 동작하지 않습니다. 다른 키를 지정하세요."
        );
        let theme = cx.global::<Theme>();
        Some(
            widgets::settings_field_message(
                ("settings-chat-group-game-key-clash", index),
                crate::session::NoticeLevel::Warning,
                text,
                theme,
                scale,
            )
            .debug_selector(move || format!("settings-chat-group-{index}-game-key-clash")),
        )
    }
}
