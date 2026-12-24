use exile_core::{
    game_config::{GameKey, GameKeys},
    input::build_tables_with_game_key_fallback,
    settings::{Feature, Hotkey, HotkeyTarget, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, div, prelude::*};

use super::{
    super::{SettingsSection, SettingsWindow},
    HOLD_TIMES,
    apply::key_section,
};
use crate::copy::status;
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
        let gap = theme.px(theme::SETTINGS_GROUP_GAP, scale);
        let title = |label: &'static str| {
            widgets::settings_secondary(label, theme, scale)
                .flex()
                .gap(theme.px(theme::SETTINGS_GAP, scale))
        };
        let group = || {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(theme.px(4., scale))
        };
        let sections = SettingsSection::GROUPS
            .into_iter()
            .flat_map(|(_, sections)| sections.iter().copied())
            .filter_map(|section| {
                let rows: Vec<Div> = if section == SettingsSection::ChatMacros {
                    (0..self.edits.pending.pending().chat_macros.groups.len())
                        .map(|index| self.chat_group_key_row(index, scale, cx))
                        .collect()
                } else {
                    SettingKey::ALL
                        .into_iter()
                        .filter(|&key| key.section() == "hotkeys" && key_section(key) == section)
                        .filter(|&key| self.poe1 || key != GamePassiveTree)
                        .map(|key| self.key_row(key, scale, cx))
                        .collect()
                };
                if rows.is_empty() {
                    return None;
                }
                let off = self.feature_is_off(section);
                Some(
                    group()
                        .debug_selector(move || format!("settings-hotkeys-{}", section.token()))
                        .child(
                            title(section.label(self.game()))
                                .when(off, |title| title.child(status::OFF)),
                        )
                        .child(widgets::settings_card_rows(rows, theme, scale))
                        .disabled(off),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .children(sections)
            .child(
                group()
                    .child(title("길게 누르는 시간"))
                    .child(widgets::settings_card_rows(
                        HOLD_TIMES
                            .iter()
                            .map(|field| self.number_row(field, scale, cx)),
                        theme,
                        scale,
                    )),
            )
            .child(widgets::settings_card_rows(
                [self.reset_hotkeys_row(scale, cx)],
                theme,
                scale,
            ))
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
        let (kind, warning, text) = if key == GamePassiveTree {
            match game.passive_tree.and_then(|_| effective().passive_tree) {
                Some(read) => {
                    let text = format!("게임 설정에서 읽은 키({})를 대신 씁니다.", read.label());
                    ("used", false, text)
                }
                None => {
                    let text = "게임 설정에서 쓸 수 있는 키를 찾지 못해 이 키를 씁니다.".into();
                    ("missing", false, text)
                }
            }
        } else if key == PortalReminder && value.is_none() && self.feature_on(Feature::MapTracker) {
            match game.portal.and_then(|_| effective().portal) {
                Some(read) => {
                    let text = format!("게임 설정에서 읽은 키({})를 씁니다.", read.label());
                    ("used", false, text)
                }
                None => {
                    let text = "게임 설정에서 쓸 수 있는 포털 주문서 키를 찾지 못했습니다. 포털 리마인더를 쓰려면 키를 지정하세요.".into();
                    ("missing", true, text)
                }
            }
        } else {
            return None;
        };
        let level = if warning {
            NoticeLevel::Warning
        } else {
            NoticeLevel::Info
        };
        let id = format!("settings-{}-game-key-{kind}", key.name());
        Some(
            widgets::settings_field_message(
                gpui::SharedString::from(id.clone()),
                level,
                text,
                cx.global::<Theme>(),
                scale,
            )
            .debug_selector(move || id.clone()),
        )
    }

    /// 묶음 단축키 칸 왼쪽의 메시지.
    pub(super) fn chat_group_key_message(
        &self,
        index: usize,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        self.recording_message(HotkeyTarget::ChatGroup(index), scale, cx)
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
