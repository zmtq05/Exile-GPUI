use exile_core::{
    chat_macros::{
        ChatGroup, MAX_CHAT_COMMANDS, MAX_CHAT_GROUPS, command_available, normalize_command,
    },
    game::Game,
    settings::{Feature, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, SharedString, div, prelude::*};

use super::{
    super::SettingsWindow,
    move_item,
    reorder::{self, DraggedRow},
    rows::{edit_button, field_issue},
    state::{ChatGroupInputs, DeletedChat},
};
use crate::copy::action;
use crate::session::NoticeLevel;
use crate::ui::{
    icon_set::IconSet,
    theme::{self, Theme},
    widgets,
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn chat_macros_missing_hotkey(&self) -> bool {
        let settings = self.edits.pending.pending();
        self.feature_on(Feature::ChatMacros)
            && settings
                .chat_macros
                .groups
                .iter()
                .all(|group| group.key.is_none())
    }

    pub(in crate::ui::settings_window) fn chat_macro_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let ready = !self.is_applying(cx);
        let groups = &self.edits.pending.pending().chat_macros.groups;
        let can_add_group = ready && groups.len() < MAX_CHAT_GROUPS;
        let group_issue = self
            .edits
            .visible_errors()
            .find(|error| error.key == Some(ChatMacroGroups))
            .map(|error| field_issue(error, theme, scale));
        let body = div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .children(self.chat_group_cards(scale, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(8., scale))
                    .child(edit_button(
                        format!("{} 묶음 추가", theme::glyph::PLUS),
                        if can_add_group {
                            "settings-chat-group-add"
                        } else {
                            "settings-chat-group-add-disabled"
                        }
                        .into(),
                        can_add_group,
                        theme,
                        scale,
                        cx,
                        Self::add_chat_group,
                    ))
                    .children(group_issue),
            );
        self.feature_page(ChatMacrosEnabled, body, scale, cx)
    }

    /// 그룹 카드 목록. 방금 지운 그룹은 있던 자리에 되돌리기 줄을 남긴다.
    fn chat_group_cards(&self, scale: f32, cx: &Context<Self>) -> Vec<Div> {
        let count = self.edits.pending.pending().chat_macros.groups.len();
        let mut cards: Vec<Div> = (0..count)
            .map(|index| self.chat_group_card(index, scale, cx))
            .collect();
        if let Some(DeletedChat::Group { index, .. }) = &self.edits.deleted_chat {
            let row = self.undo_chat_delete_row("settings-chat-group", scale, cx);
            cards.insert((*index).min(cards.len()), row);
        }
        cards
    }

    fn undo_chat_delete_row(
        &self,
        prefix: impl Into<SharedString>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let prefix: SharedString = prefix.into();
        div()
            .flex()
            .w_full()
            .min_h(theme.px(28., scale))
            .items_center()
            .gap(theme.px(6., scale))
            .debug_selector({
                let prefix = prefix.clone();
                move || format!("{prefix}-deleted")
            })
            .child(widgets::settings_secondary("삭제됨 |", theme, scale))
            .child(edit_button(
                "실행 취소",
                format!("{prefix}-undo"),
                !self.is_applying(cx),
                theme,
                scale,
                cx,
                Self::undo_chat_delete,
            ))
    }

    fn undo_chat_delete(&mut self, cx: &mut Context<Self>) {
        if self.is_applying(cx) {
            return;
        }
        match self.edits.deleted_chat.take() {
            Some(DeletedChat::Group { index, group }) => {
                if self.edits.pending.pending().chat_macros.groups.len() >= MAX_CHAT_GROUPS {
                    return;
                }
                let inputs = ChatGroupInputs::new(group.name.clone(), cx);
                let at = index.min(self.edits.chat_group_inputs.len());
                self.edits.chat_group_inputs.insert(at, inputs);
                self.edits
                    .edit_chat_groups(|groups| groups.insert(index.min(groups.len()), group));
            }
            Some(DeletedChat::Command {
                group,
                index,
                command,
            }) => self.edits.edit_chat_groups(|groups| {
                if let Some(group) = groups.get_mut(group)
                    && group.commands.len() < MAX_CHAT_COMMANDS
                {
                    group
                        .commands
                        .insert(index.min(group.commands.len()), command);
                }
            }),
            None => {}
        }
        cx.notify();
    }

    fn chat_group_card(&self, group_index: usize, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let icons = cx.try_global::<IconSet>();
        let game = if self.poe1 { Game::Poe1 } else { Game::Poe2 };
        let group = &self.edits.pending.pending().chat_macros.groups[group_index];
        let group_len = group.commands.len();
        let ready = !self.is_applying(cx);
        let inputs = &self.edits.chat_group_inputs[group_index];
        let draft = inputs.command_draft.read(cx);
        let draft_text = draft.text();
        let command = normalize_command(draft_text);
        let at_limit = group.commands.len() >= MAX_CHAT_COMMANDS;
        let can_add_cmd = ready && command.is_ok() && !at_limit;
        let cmd_error = if at_limit {
            Some("묶음당 명령은 최대 9개입니다")
        } else if !draft.is_composing() && !draft_text.trim().is_empty() {
            command.err()
        } else {
            None
        };
        let has_hidden_poe2 = !self.poe1
            && group
                .commands
                .iter()
                .any(|cmd| !command_available(cmd, Game::Poe2));

        let command_message = cmd_error
            .map(|message| (NoticeLevel::Error, message, "cmd-error"))
            .or(has_hidden_poe2.then_some((
                NoticeLevel::Info,
                "PoE2에서는 /hideout과 /guild 외의 빠른 이동 목적지는 숨겨집니다",
                "poe2-note",
            )))
            .map(|(level, message, name)| {
                let selector = format!("settings-chat-group-{group_index}-{name}");
                widgets::settings_field_message(
                    SharedString::from(selector.clone()),
                    level,
                    message,
                    theme,
                    scale,
                )
                .debug_selector(move || selector.clone())
            });

        let drag_label = if group.name.trim().is_empty() {
            crate::copy::feature::CHAT_GROUPS[group_index].to_owned()
        } else {
            group.name.trim().to_owned()
        };
        let group_drag = DraggedRow::new("settings-chat-group", group_index, drag_label);
        let name_text = inputs.name.read(cx).text().to_owned();
        let name_field = div()
            .flex()
            .flex_1()
            .min_w_0()
            .debug_selector(move || format!("settings-chat-group-{group_index}-name"))
            .child(if ready {
                widgets::input_with_placeholder(
                    inputs.name.clone(),
                    name_text.is_empty().then_some("묶음 이름"),
                    theme,
                    scale,
                )
                .debug_selector(move || {
                    format!("settings-chat-group-{group_index}-name-value:{name_text}")
                })
            } else {
                widgets::read_only_field(group.name.clone(), theme, scale)
            });

        let header = div()
            .flex()
            .w_full()
            .items_center()
            .gap(theme.px(6., scale))
            .child(reorder::grip(
                group_drag.clone(),
                ready,
                false,
                theme,
                scale,
            ))
            .child(name_field)
            .children(self.chat_group_key_message(group_index, group.key, scale, cx))
            .child(self.chat_group_key_control(group_index, ready, scale, cx))
            .child(edit_button(
                action::DELETE,
                format!("settings-chat-group-{group_index}-delete"),
                ready,
                theme,
                scale,
                cx,
                move |this, cx| this.delete_chat_group(group_index, cx),
            ));
        let header_row = widgets::settings_card_row(theme, scale)
            .gap(theme.px(3., scale))
            .child(header);
        // 명령 줄의 받는 자리가 놓기를 가져가므로 그룹은 머리 줄에서만 받는다.
        let header_row = reorder::drop_target(
            group_drag.measure(header_row),
            "settings-chat-group",
            group_index,
            true,
            scale,
            cx,
            |this, from, to, _, cx| {
                this.edits.cancel_recording();
                this.edits.edit_chat_groups(|groups| {
                    move_item(groups, from, to);
                });
                move_item(&mut this.edits.chat_group_inputs, from, to);
                cx.notify();
            },
        );

        let cmd_group = format!("settings-chat-cmd-{group_index}");
        let deleted_command = match &self.edits.deleted_chat {
            Some(DeletedChat::Command { group, index, .. }) if *group == group_index => {
                Some((*index).min(group_len))
            }
            Some(DeletedChat::Command { .. } | DeletedChat::Group { .. }) | None => None,
        };
        let mut command_rows: Vec<Div> = group.commands.iter().enumerate().map(|(cmd_index, cmd)| {
                let role_label = if cmd_index == 0 { "짧게 누름" } else { "메뉴" };
                let available = command_available(cmd, game);
                let cmd_drag = DraggedRow::new(cmd_group.clone(), cmd_index, cmd.clone())
                    .prefix(role_label);
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(28., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(reorder::grip(cmd_drag.clone(), ready, false, theme, scale))
                    .child(
                        widgets::settings_secondary(role_label, theme, scale)
                            .flex_shrink_0()
                            .debug_selector(move || {
                                format!(
                                    "settings-chat-group-{group_index}-cmd-{cmd_index}-role:{role_label}"
                                )
                            }),
                    )
                    .children(travel_icon(icons, cmd, theme, scale).map(|icon| {
                        div()
                            .debug_selector(move || {
                                format!("settings-chat-group-{group_index}-cmd-{cmd_index}-icon")
                            })
                            .child(icon)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(!available, |label| label.text_color(theme::DIM_TEXT))
                            .debug_selector({
                                let cmd = cmd.clone();
                                move || {
                                    format!(
                                        "settings-chat-group-{group_index}-cmd-{cmd_index}:{cmd}"
                                    )
                                }
                            })
                            .child(cmd.clone()),
                    )
                    .child(edit_button(
                        action::DELETE,
                        format!("settings-chat-group-{group_index}-cmd-{cmd_index}-delete"),
                        ready,
                        theme,
                        scale,
                        cx,
                        move |this, cx| this.delete_chat_group_command(group_index, cmd_index, cx),
                    ));
                let row = cmd_drag.measure(row);
                reorder::drop_target(
                    row,
                    cmd_group.clone(),
                    cmd_index,
                    true,
                    scale,
                    cx,
                    move |this, from, to, _, cx| {
                        this.edits.edit_chat_groups(|groups| {
                            if let Some(group) = groups.get_mut(group_index) {
                                move_item(&mut group.commands, from, to);
                            }
                        });
                        cx.notify();
                    },
                )
            })
            .collect();
        if let Some(at) = deleted_command {
            let prefix = format!("settings-chat-group-{group_index}-cmd");
            command_rows.insert(at, self.undo_chat_delete_row(prefix, scale, cx));
        }
        let commands_column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(4., scale))
            .children(command_rows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(move || {
                                format!("settings-chat-group-{group_index}-cmd-input")
                            })
                            .child(if ready {
                                widgets::invalid_frame(
                                    widgets::input_with_placeholder(
                                        inputs.command_draft.clone(),
                                        draft_text.is_empty().then_some("/명령"),
                                        theme,
                                        scale,
                                    ),
                                    cmd_error.is_some(),
                                    scale,
                                )
                                .debug_selector({
                                    let text = draft_text.to_owned();
                                    move || {
                                        format!(
                                            "settings-chat-group-{group_index}-cmd-value:{text}"
                                        )
                                    }
                                })
                            } else {
                                widgets::read_only_field(draft_text.to_owned(), theme, scale)
                            }),
                    )
                    .children(command_message)
                    .child(edit_button(
                        action::ADD,
                        if can_add_cmd {
                            format!("settings-chat-group-{group_index}-cmd-add")
                        } else {
                            format!("settings-chat-group-{group_index}-cmd-add-disabled")
                        },
                        can_add_cmd,
                        theme,
                        scale,
                        cx,
                        move |this, cx| this.add_chat_group_command(group_index, cx),
                    )),
            );
        let commands_row = widgets::settings_card_row(theme, scale).child(commands_column);
        widgets::settings_card_rows([header_row, commands_row], theme, scale)
            .debug_selector(move || format!("settings-chat-group-{group_index}"))
    }

    fn add_chat_group(&mut self, cx: &mut Context<Self>) {
        if self.is_applying(cx)
            || self.edits.pending.pending().chat_macros.groups.len() >= MAX_CHAT_GROUPS
        {
            return;
        }
        self.edits.edit_chat_groups(|groups| {
            groups.push(ChatGroup::default());
        });
        self.edits
            .chat_group_inputs
            .push(ChatGroupInputs::new(String::new(), cx));
        cx.notify();
    }

    fn delete_chat_group(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.is_applying(cx) || index >= self.edits.pending.pending().chat_macros.groups.len() {
            return;
        }
        self.edits.cancel_recording();
        let group = self.edits.pending.pending().chat_macros.groups[index].clone();
        self.edits.edit_chat_groups(|groups| {
            groups.remove(index);
        });
        self.edits.deleted_chat = Some(DeletedChat::Group { index, group });
        if index < self.edits.chat_group_inputs.len() {
            self.edits.chat_group_inputs.remove(index);
        }
        cx.notify();
    }

    pub(super) fn add_chat_group_command(&mut self, group_index: usize, cx: &mut Context<Self>) {
        if self.is_applying(cx) {
            return;
        }
        let Some(inputs) = self.edits.chat_group_inputs.get(group_index) else {
            return;
        };
        let text = inputs.command_draft.read(cx).text().to_owned();
        if self
            .edits
            .pending
            .pending()
            .chat_macros
            .groups
            .get(group_index)
            .is_none_or(|group| group.commands.len() >= MAX_CHAT_COMMANDS)
        {
            return;
        }
        let Ok(command) = normalize_command(&text) else {
            return;
        };
        let command = command.to_owned();
        self.edits.edit_chat_groups(|groups| {
            if let Some(group) = groups.get_mut(group_index) {
                group.commands.push(command);
            }
        });
        if let Some(inputs) = self.edits.chat_group_inputs.get(group_index) {
            inputs
                .command_draft
                .update(cx, |input, cx| input.set_text("", cx));
        }
        cx.notify();
    }

    fn delete_chat_group_command(
        &mut self,
        group_index: usize,
        cmd_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) {
            return;
        }
        let Some(command) = self
            .edits
            .pending
            .pending()
            .chat_macros
            .groups
            .get(group_index)
            .and_then(|group| group.commands.get(cmd_index))
            .cloned()
        else {
            return;
        };
        self.edits.edit_chat_groups(|groups| {
            if let Some(group) = groups.get_mut(group_index) {
                group.commands.remove(cmd_index);
            }
        });
        self.edits.deleted_chat = Some(DeletedChat::Command {
            group: group_index,
            index: cmd_index,
            command,
        });
        cx.notify();
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "추가 입력 칸이 있는 설정은 이 둘뿐이다"
    )]
    pub(super) fn add_list_draft(&mut self, key: SettingKey, cx: &mut Context<Self>) {
        match key {
            GameExeNames => {
                if !self.is_applying(cx) && self.edits.add_game_exe_name(cx) {
                    cx.notify();
                }
            }
            RuneNinjaAutocorrect => self.add_rune_rule(cx),
            _ => unreachable!("추가 입력 칸이 아닙니다"),
        }
    }
}

fn travel_icon(
    icons: Option<&IconSet>,
    destination: &str,
    theme: &Theme,
    scale: f32,
) -> Option<gpui::Img> {
    icons?.travel(destination, theme.px(18., scale))
}
