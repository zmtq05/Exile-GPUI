use exile_core::{
    chat_macros::{
        FAST_TRAVEL_DESTINATIONS, MAX_CUSTOM_COMMANDS, fast_travel_available, fast_travel_short,
        normalize_command,
    },
    game::Game,
    game_config::GameKey,
    settings::{Hotkey, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, MouseButton, MouseDownEvent, div, prelude::*};

use super::{
    super::SettingsWindow,
    CUSTOM_MACRO_LABEL, FAST_TRAVEL_LABEL, issue,
    reorder::DraggedRow,
    rows::{bind_edit_button, edit_button},
};
use crate::copy::action;
use crate::ui::{
    icon_set::IconSet,
    settings_window::context_menu::MenuTarget,
    theme::{self, Theme},
    widgets,
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn chat_macros_missing_hotkey(&self) -> bool {
        let settings = self.edits.pending.pending();
        settings.chat_macros.enabled
            && settings.hotkeys.fast_travel.is_none()
            && settings.hotkeys.custom_macros.is_none()
    }

    pub(in crate::ui::settings_window) fn chat_macro_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let enabled = settings.chat_macros.enabled;
        let keys = &settings.hotkeys;
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(ChatMacrosEnabled, scale, cx))
            .when(self.chat_macros_missing_hotkey(), |section| {
                section.child(
                    widgets::settings_secondary(theme, scale)
                        .text_color(theme::WARNING_TEXT)
                        .debug_selector(|| "settings-chat-macros-no-hotkey".into())
                        .child("단축키가 없어 채팅 매크로가 동작하지 않습니다. 아래에서 단축키를 지정하세요."),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
                    .when(!enabled, |group| group.opacity(0.55))
                    .child(widgets::settings_card_rows(
                            [self.key_row(FastTravel, scale, cx)]
                                .into_iter()
                                .chain(self.game_key_clash_row(FastTravel, keys.fast_travel, scale, cx))
                                .chain([self.fast_travel_row(scale, cx)]),
                            theme,
                            scale,
                        ))
                    .child(widgets::settings_card_rows(
                            [self.key_row(CustomMacros, scale, cx)]
                                .into_iter()
                                .chain(self.game_key_clash_row(CustomMacros, keys.custom_macros, scale, cx))
                                .chain([self.custom_macro_row(scale, cx)]),
                            theme,
                            scale,
                        )),
            )
    }

    /// 게임 키와 같아 실행 중에 빠지는 매크로 키를 알린다.
    fn game_key_clash_row(
        &self,
        key: SettingKey,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let clash = self.game_ini?.keys.clash(value)?;
        let theme = cx.global::<Theme>();
        let game_key = match clash {
            GameKey::Portal => "포털 주문서",
            GameKey::PassiveTree => "패시브 트리",
        };
        Some(
            widgets::settings_card_row(theme, scale)
                .debug_selector(move || format!("settings-{}-game-key-clash", key.name()))
                .text_size(theme.px(theme::TEXT_MD, scale))
                .text_color(theme::WARNING_TEXT)
                .child(format!(
                    "게임의 ‘{game_key}’ 키와 같아 이 단축키는 동작하지 않습니다. 다른 키를 지정하세요."
                )),
        )
    }

    fn fast_travel_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let icons = cx.try_global::<IconSet>();
        let game = if self.poe1 { Game::Poe1 } else { Game::Poe2 };
        let list = &self.edits.pending.pending().chat_macros.fast_travel;
        let ready = !self.is_applying(cx);
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(4., scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(
                        widgets::settings_secondary(theme, scale)
                            .debug_selector(|| "settings-fast_travel-hideout-role:짧게 누름".into())
                            .child("짧게 누름"),
                    )
                    .children(travel_icon(icons, fast_travel_short(), true, theme, scale))
                    .child("/hideout (고정)"),
            )
            .children(
                list.iter()
                    .enumerate()
                    .filter(|(_, dest)| fast_travel_available(dest, game))
                    .map(|(i, dest)| {
                        let prefix = format!("settings-fast_travel-{i}");
                        let selector = format!("{prefix}:{dest}");
                        let role = format!("{prefix}-role:메뉴");
                        let row = div()
                            .flex()
                            .w_full()
                            .min_h(theme.px(32., scale))
                            .items_center()
                            .gap(theme.px(4., scale))
                            .child(
                                widgets::settings_secondary(theme, scale)
                                    .flex_shrink_0()
                                    .debug_selector(move || role)
                                    .child("메뉴"),
                            )
                            .children(travel_icon(icons, dest, true, theme, scale))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(move || selector)
                                    .child(format!("/{dest}")),
                            );
                        if self.poe1 {
                            let dragged =
                                DraggedRow::new("settings-fast_travel", i, format!("/{dest}"))
                                    .prefix("메뉴");
                            self.reorder_row(row, dragged, FastTravelDestinations, scale, cx)
                        } else {
                            row.capture_any_mouse_down(cx.listener(Self::block_composing_press))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        this.open_menu(
                                            MenuTarget::ListRow {
                                                key: FastTravelDestinations,
                                                index: i,
                                            },
                                            event.position,
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                        }
                    }),
            )
            .child(
                div().flex().flex_wrap().gap(theme.px(4., scale)).children(
                    FAST_TRAVEL_DESTINATIONS
                        .into_iter()
                        .filter(|dest| {
                            fast_travel_available(dest, game)
                                && !list.iter().any(|item| item == dest)
                        })
                        .map(|dest| {
                            bind_edit_button(
                                widgets::settings_control(
                                    "+",
                                    super::button_kind(ready, false),
                                    theme,
                                    scale,
                                )
                                .gap(theme.px(4., scale))
                                .children(travel_icon(icons, dest, ready, theme, scale))
                                .child(format!("/{dest}")),
                                format!("settings-fast_travel-add-{dest}"),
                                ready,
                                cx,
                                move |this, cx| {
                                    this.edits.edit_string_list(FastTravelDestinations, |list| {
                                        if !list.iter().any(|item| item == dest) {
                                            list.push(dest.into());
                                        }
                                    });
                                    cx.notify();
                                },
                            )
                        }),
                ),
            )
            .children(self.undo_delete_row(
                FastTravelDestinations,
                "settings-fast_travel",
                scale,
                cx,
            ))
            .when(!self.poe1, |column| {
                column.child(
                    widgets::settings_secondary(theme, scale)
                        .debug_selector(|| "settings-fast_travel-poe2-note".into())
                        .child("PoE2에서는 /guild만 메뉴에 나옵니다"),
                )
            });
        self.field_row(
            FastTravelDestinations,
            Some(FAST_TRAVEL_LABEL),
            column,
            scale,
            cx,
        )
    }

    fn custom_macro_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let list = &self.edits.pending.pending().chat_macros.custom;
        let ready = !self.is_applying(cx);
        let draft = self
            .edit_input(CustomMacroCommands)
            .expect("사용자 명령 입력 칸");
        let draft = draft.read(cx);
        let text = if draft.is_composing() {
            ""
        } else {
            draft.text()
        };
        let command = normalize_command(text);
        let at_limit = list.len() >= MAX_CUSTOM_COMMANDS;
        let enabled = ready && command.is_ok() && !at_limit;
        let error = if at_limit {
            Some("사용자 명령은 최대 9개입니다")
        } else if !text.trim().is_empty() {
            command.err()
        } else {
            None
        };
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(4., scale))
            .children(list.iter().enumerate().map(|(i, cmd)| {
                let prefix = format!("settings-custom-{i}");
                let selector = format!("{prefix}:{cmd}");
                let label = if i == 0 { "짧게 누름" } else { "메뉴" };
                let role = format!("{prefix}-role:{label}");
                let dragged = DraggedRow::new("settings-custom", i, cmd.clone()).prefix(label);
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(32., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        widgets::settings_secondary(theme, scale)
                            .flex_shrink_0()
                            .debug_selector(move || role)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .debug_selector(move || selector)
                            .child(cmd.clone()),
                    );
                self.reorder_row(row, dragged, CustomMacroCommands, scale, cx)
            }))
            .children(self.undo_delete_row(CustomMacroCommands, "settings-custom", scale, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(self.text_field(CustomMacroCommands, Some("/명령"), scale, cx))
                    .child(edit_button(
                        action::ADD,
                        if enabled {
                            "settings-custom-add"
                        } else {
                            "settings-custom-add-disabled"
                        }
                        .into(),
                        enabled,
                        theme,
                        scale,
                        cx,
                        |this, cx| this.add_list_draft(CustomMacroCommands, cx),
                    )),
            )
            .when_some(error, |column, message| {
                column.child(
                    issue(message.into(), false)
                        .debug_selector(|| "settings-custom-add-error".into()),
                )
            });
        self.field_row(
            CustomMacroCommands,
            Some(CUSTOM_MACRO_LABEL),
            column,
            scale,
            cx,
        )
    }

    fn undo_delete_row(
        &self,
        key: SettingKey,
        prefix: &'static str,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        self.edits
            .deleted_macro
            .as_ref()
            .filter(|row| row.key == key)?;
        let theme = cx.global::<Theme>();
        Some(
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .debug_selector(move || format!("{prefix}-deleted"))
                .child(widgets::settings_secondary(theme, scale).child("행 삭제됨 |"))
                .child(edit_button(
                    "실행 취소",
                    format!("{prefix}-undo"),
                    !self.is_applying(cx),
                    theme,
                    scale,
                    cx,
                    move |this, cx| {
                        this.edits.undo_macro_delete(key);
                        cx.notify();
                    },
                )),
        )
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "추가 입력 칸이 있는 설정은 이 셋뿐이다"
    )]
    pub(super) fn add_list_draft(&mut self, key: SettingKey, cx: &mut Context<Self>) {
        match key {
            GameExeNames => {
                if !self.is_applying(cx) && self.edits.add_game_exe_name(cx) {
                    cx.notify();
                }
            }
            CustomMacroCommands => self.add_custom_macro(cx),
            RuneNinjaAutocorrect => self.add_rune_rule(cx),
            _ => unreachable!("추가 입력 칸이 아닙니다"),
        }
    }

    fn add_custom_macro(&mut self, cx: &mut Context<Self>) {
        let input = self
            .edit_input(CustomMacroCommands)
            .expect("사용자 명령 입력 칸");
        let input = input.read(cx);
        if self.is_applying(cx)
            || input.is_composing()
            || self.edits.pending.pending().chat_macros.custom.len() >= MAX_CUSTOM_COMMANDS
        {
            return;
        }
        let Ok(command) = normalize_command(input.text()) else {
            return;
        };
        let command = command.to_owned();
        self.edits
            .edit_string_list(CustomMacroCommands, |list| list.push(command));
        self.edits
            .field_mut(CustomMacroCommands)
            .reset(String::new(), cx);
        cx.notify();
    }
}

fn travel_icon(
    icons: Option<&IconSet>,
    destination: &str,
    active: bool,
    theme: &Theme,
    scale: f32,
) -> Option<gpui::Img> {
    icons?
        .travel(destination, theme.px(18., scale))
        .map(|icon| icon.when(!active, |icon| icon.opacity(0.45)))
}
