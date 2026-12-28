use exile_core::{
    chat_macros::{
        ChatGroup, MAX_CHAT_COMMANDS, MAX_CHAT_GROUPS, command_available, normalize_command,
    },
    game::Game,
    settings::{Feature, SettingKey::*},
};
use gpui::{Context, Div, MouseButton, SharedString, div, prelude::*};

use super::{
    super::{SettingsSection, SettingsWindow, context_menu::MenuTarget, undo::TextList},
    move_item,
    reorder::{self, DraggedRow},
    rows::{bind_edit_button, edit_button, field_issue},
    state::{ChatGroupInputs, ListDraft},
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
        let add = div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(bind_edit_button(
                widgets::settings_add("묶음 추가", can_add_group, theme, scale),
                if can_add_group {
                    "settings-chat-group-add"
                } else {
                    "settings-chat-group-add-disabled"
                }
                .into(),
                can_add_group,
                cx,
                Self::add_chat_group,
            ))
            .children(group_issue);
        let add = self.finder_row(ChatMacroGroups, add);
        let groups = (0..groups.len())
            .map(|index| self.chat_group_card(index, scale, cx))
            .chain([add]);
        let drafts = self.edits.unassigned_commands.iter().enumerate().map(|(index, input)| {
            let draft = &input.command_draft;
            let text = draft.read(cx).text();
            widgets::settings_box(theme, scale)
                .id(("unassigned-command", index))
                .child(self.setting_label(
                    "묶음을 찾지 못한 명령",
                    Some("묶음이 바뀌었습니다. 아래 명령을 잘라내 원하는 묶음으로 옮기거나 지우세요."),
                    theme,
                    scale,
                ))
                .child(
                    widgets::settings_card_row(theme, scale)
                        .child(widgets::input_with_placeholder(draft.clone(), None, theme, scale))
                        .debug_selector(|| format!("settings-unassigned-command:{text}")),
                )
        });
        div()
            .flex()
            .flex_col()
            .children(drafts)
            .child(self.feature_page(SettingsSection::ChatMacros, groups, scale, cx))
    }

    fn chat_group_card(&self, group_index: usize, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let icons = cx.try_global::<IconSet>();
        let game = if self.poe1 { Game::Poe1 } else { Game::Poe2 };
        let group = &self.edits.pending.pending().chat_macros.groups[group_index];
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
                .debug_selector(move || selector)
            });

        let drag_label = chat_group_title(group_index, group);
        let group_drag = DraggedRow::new("settings-chat-group", group_index, drag_label);
        let name_text = inputs.name.read(cx).text().to_owned();
        let name_field = div()
            .flex()
            .flex_1()
            .min_w_0()
            .debug_selector(move || format!("settings-chat-group-{group_index}-name"))
            .child(
                widgets::input_field(&inputs.name, Some("묶음 이름"), ready, scale, cx).when(
                    ready,
                    |field| {
                        field.debug_selector(move || {
                            format!("settings-chat-group-{group_index}-name-value:{name_text}")
                        })
                    },
                ),
            );

        let header = div()
            .flex()
            .w_full()
            .items_center()
            .gap(theme.px(6., scale))
            .child(name_field)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .gap(theme.px(6., scale))
                    .child(
                        group_drag.row(
                            reorder::drag_surface(ready, theme, scale)
                                .flex_1()
                                .min_w_0()
                                .px_0()
                                .debug_selector(move || {
                                    format!("settings-chat-group-{group_index}-heading")
                                }),
                            ready,
                        ),
                    )
                    .children(self.chat_group_key_message(group_index, group.key, scale, cx))
                    .child(self.chat_group_key_control(group_index, ready, scale, cx)),
            );
        let header_row = widgets::settings_card_row(theme, scale)
            .gap(theme.px(3., scale))
            .on_mouse_down(
                MouseButton::Right,
                Self::menu_on_right_click(MenuTarget::ChatGroup(group_index), cx),
            )
            .child(header);
        // 명령 줄의 받는 자리가 놓기를 가져가므로 그룹은 머리 줄에서만 받는다.
        let header_row = reorder::drop_target(
            header_row,
            "settings-chat-group",
            group_index,
            true,
            scale,
            cx,
            |this, from, to, _, cx| this.move_chat_group(from, to, cx),
        );

        let cmd_group = format!("settings-chat-cmd-{group_index}");
        let commands = TextList::ChatCommands { group: group_index };
        let mut command_rows: Vec<Div> = group.commands.iter().enumerate().map(|(cmd_index, cmd)| {
                let role_label = if cmd_index == 0 { "짧게 누름" } else { "메뉴" };
                let available = command_available(cmd, game);
                let cmd_drag = DraggedRow::new(cmd_group.clone(), cmd_index, cmd.clone())
                    .prefix(role_label);
                let content = reorder::drag_surface(ready, theme, scale)
                    .min_h_0()
                    .flex_1()
                    .min_w_0()
                    .self_stretch()
                    .gap(theme.px(4., scale))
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
                            .when(!available, |label| label.text_color(theme.colors.muted_text))
                            .debug_selector({
                                let cmd = cmd.clone();
                                move || {
                                    format!(
                                        "settings-chat-group-{group_index}-cmd-{cmd_index}:{cmd}"
                                    )
                                }
                            })
                            .child(cmd.clone()),
                    );
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(28., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(cmd_drag.row(content, ready))
                    .child(bind_edit_button(
                        widgets::trash_button(ready, theme, scale),
                        format!("settings-chat-group-{group_index}-cmd-{cmd_index}-delete"),
                        ready,
                        cx,
                        self.delete_text_row(commands, cmd_index),
                    ));
                reorder::drop_target(
                    row,
                    cmd_group.clone(),
                    cmd_index,
                    true,
                    scale,
                    cx,
                    move |this, from, to, _, cx| this.move_text_row(commands, from, to, cx),
                )
            })
            .collect();
        if let Some((at, undo)) = self.undo_text_row(commands, scale, cx) {
            let undo = reorder::reorder_frame(undo, scale);
            command_rows.insert(at.min(command_rows.len()), undo);
        }
        let commands_column = widgets::settings_sub_rows(command_rows, theme, scale)
            .gap(theme.px(4., scale))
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
                            .child(
                                widgets::invalid_frame(
                                    widgets::input_field(
                                        &inputs.command_draft,
                                        Some("/명령"),
                                        ready,
                                        scale,
                                        cx,
                                    ),
                                    cmd_error.is_some(),
                                    theme,
                                    scale,
                                )
                                .when(ready, |field| {
                                    field.debug_selector({
                                        let text = draft_text.to_owned();
                                        move || {
                                            format!(
                                                "settings-chat-group-{group_index}-cmd-value:{text}"
                                            )
                                        }
                                    })
                                }),
                            ),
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
        widgets::settings_box(theme, scale)
            .children([header_row, commands_row])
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

    pub(in crate::ui::settings_window) fn move_chat_group(
        &mut self,
        from: usize,
        to: usize,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) {
            return;
        }
        self.edits.cancel_recording();
        self.edits.edit_chat_groups(|groups| {
            move_item(groups, from, to);
        });
        move_item(&mut self.edits.chat_group_inputs, from, to);
        self.chat_group_moved(from, to);
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn delete_chat_group(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) || index >= self.edits.pending.pending().chat_macros.groups.len() {
            return;
        }
        self.edits.cancel_recording();
        self.edits.edit_chat_groups(|groups| {
            groups.remove(index);
        });
        if index < self.edits.chat_group_inputs.len() {
            self.edits.chat_group_inputs.remove(index);
        }
        self.deleted_row = None;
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

    pub(super) fn add_list_draft(&mut self, draft: ListDraft, cx: &mut Context<Self>) {
        match draft {
            ListDraft::GameExeNames => {
                if !self.is_applying(cx) && self.edits.add_game_exe_name(cx) {
                    cx.notify();
                }
            }
            ListDraft::RuneRules => self.add_rune_rule(cx),
        }
    }
}

/// 이름을 적지 않은 묶음은 차례 이름으로 부른다.
pub(in crate::ui::settings_window) fn chat_group_title(index: usize, group: &ChatGroup) -> String {
    match group.name.trim() {
        "" => crate::copy::feature::CHAT_GROUPS[index].to_owned(),
        name => name.to_owned(),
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
