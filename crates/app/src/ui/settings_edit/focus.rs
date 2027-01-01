use exile_core::settings::SettingKey;
use gpui::{App, Context, Entity, Focusable as _, Window};

use super::super::{SettingsWindow, TextInput};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn text_inputs<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = &'a Entity<TextInput>> {
        [
            &self.input,
            &self.size_input,
            &self.map_mod_search,
            &self.finder.input,
        ]
        .into_iter()
        .chain(self.number_inputs.iter().map(|input| &input.entity))
        .chain(self.edits.inputs.iter().map(|field| &field.entity))
        .chain(
            self.edits
                .chat_group_inputs
                .iter()
                .flat_map(|group| [&group.name, &group.command_draft]),
        )
        .chain(
            self.edits
                .unassigned_commands
                .iter()
                .map(|group| &group.command_draft),
        )
        .chain(self.search.inputs())
        .chain(self.notes.read(cx).inputs())
        .chain([
            &self.note_color_input,
            self.quick_note.read(cx).input(),
            &self.preset_name,
        ])
        .chain(self.timers.read(cx).inputs())
        .chain(self.map_notes.read(cx).inputs())
        .chain(self.stash.read(cx).inputs())
        .chain([self.character.read(cx).tracked_input()])
        .chain(self.character.read(cx).rename_input())
    }

    pub(in crate::ui::settings_window) fn cancel_text_selections(&self, cx: &mut Context<Self>) {
        for input in self.text_inputs(cx).cloned().collect::<Vec<_>>() {
            input.update(cx, |input, _| input.cancel_mouse_selection());
        }
    }

    pub(in crate::ui::settings_window) fn update_rendered_input_focus(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self
            .text_inputs(cx)
            .find(|input| input.read(cx).focus_handle(cx).is_focused(window))
            .cloned();
        if self.rendered_text_input == focused {
            return;
        }
        let Some(blurred) = std::mem::replace(&mut self.rendered_text_input, focused) else {
            return;
        };
        blurred.update(cx, |input, _| input.cancel_mouse_selection());
    }

    /// `group`번째 채팅 그룹의 새 명령 입력 칸.
    pub fn chat_command_input(&self, group: usize) -> Option<&Entity<TextInput>> {
        self.edits
            .chat_group_inputs
            .get(group)
            .map(|inputs| &inputs.command_draft)
    }

    pub fn edit_input(&self, key: SettingKey) -> Option<&Entity<TextInput>> {
        self.edits
            .inputs
            .iter()
            .find(|field| field.key == key)
            .map(|field| &field.entity)
    }
}
