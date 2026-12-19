use std::{path::Path, time::Duration};

use exile_core::{
    game::Game,
    settings::{Hotkey, HotkeyConflict, Hotkeys, SettingKey, SettingKey::*, Settings},
};
use gpui::{Context, Entity, Subscription, Task, prelude::*};

use super::{
    super::{ApplyResult, SettingsStore, SettingsWindow, TextInput, TextInputEvent},
    NumberField, OTHER_NUMBERS, PATHS, TIMINGS,
};
use crate::ui::pending_settings::{PendingSettings, PendingValue};

fn path_text(settings: &Settings, key: SettingKey) -> String {
    let paths = &settings.paths;
    match key {
        LogFile => paths.log_file.clone(),
        GameDir => paths.game_dir.clone(),
        DatapackDir => paths.datapack_dir.clone(),
        GuideDir => paths.guide_dir.clone(),
        _ => unreachable!("경로 설정이 아닙니다"),
    }
}

fn ninja_texts(s: &Settings) -> [(SettingKey, String); 10] {
    let r = &s.rune_ninja;
    [
        (RuneNinjaLeague, r.league.clone()),
        (StashNinjaLeague, s.stash_ninja.league.clone()),
        (StashNinjaLeaguePoe1, s.stash_ninja.league_poe1.clone()),
        (RuneNinjaColorHigh, r.color_high.clone()),
        (RuneNinjaColorStack, r.color_stack.clone()),
        (RuneNinjaColorUnknown, r.color_unknown.clone()),
        (StashNinjaTextColor, s.stash_ninja.text_color.clone()),
        (
            StashNinjaBackgroundColor,
            s.stash_ninja.background_color.clone(),
        ),
        (
            StashNinjaBookmarkTextColor,
            s.stash_ninja.bookmark_text_color.clone(),
        ),
        (
            StashNinjaBookmarkBackgroundColor,
            s.stash_ninja.bookmark_background_color.clone(),
        ),
    ]
}

pub(super) struct EditInput {
    pub(super) key: SettingKey,
    pub(super) entity: Entity<TextInput>,
    committed: String,
    composing: bool,
    path_probe: PathProbe,
    _observer: Subscription,
    _submit: Option<Subscription>,
}

#[derive(Default)]
struct PathProbe {
    timer: Option<Task<()>>,
    running: Option<Task<()>>,
    ready: bool,
}

impl EditInput {
    fn new(key: SettingKey, text: String, numeric: bool, cx: &mut Context<SettingsWindow>) -> Self {
        let entity = cx.new(|cx| TextInput::new(text, cx).with_stepper_style(numeric));
        let committed = entity.read(cx).text().to_owned();
        let observer = cx.observe(&entity, move |view, entity, cx| {
            let text = entity.read(cx);
            let composing = text.is_composing();
            let field = view.edits.field_mut(key);
            let composition_changed =
                std::mem::replace(&mut field.composing, composing) != composing;
            if !composing && field.committed != text.text() && !view.edits.is_saving() {
                let text = text.text();
                let field = view.edits.field_mut(key);
                field.committed.clear();
                field.committed.push_str(text);
                if numeric {
                    view.edits.pending.set_number_text(key, text);
                    view.edits.after_edit();
                } else if !matches!(
                    key,
                    CustomMacroCommands | GameExeNames | RuneNinjaAutocorrect
                ) {
                    view.edits.set(key, PendingValue::Text(text.to_owned()));
                    if view.edits.pending.path(key).is_some() {
                        view.edits.probe_path(key, true, cx);
                    }
                }
                cx.notify();
            } else if composition_changed {
                cx.notify();
            }
        });
        let submit = matches!(
            key,
            CustomMacroCommands | GameExeNames | RuneNinjaAutocorrect
        )
        .then(|| {
            cx.subscribe(&entity, move |view, _, event, cx| match event {
                TextInputEvent::Submit => view.add_list_draft(key, cx),
            })
        });
        Self {
            key,
            entity,
            committed,
            composing: false,
            path_probe: PathProbe::default(),
            _observer: observer,
            _submit: submit,
        }
    }

    pub(super) fn reset(&mut self, text: String, cx: &mut Context<SettingsWindow>) {
        if self.entity.read(cx).text() != text || self.composing {
            self.entity.update(cx, |input, cx| input.set_text(text, cx));
            self.committed.clear();
            self.committed.push_str(self.entity.read(cx).text());
            self.composing = false;
        }
    }
}

pub(super) struct Recording {
    pub(super) current: Option<String>,
    pub(super) key: SettingKey,
    pub(super) unsupported: bool,
    pub(super) conflict: Option<(String, HotkeyConflict)>,
}

pub(super) struct DeletedMacroRow {
    pub(super) key: SettingKey,
    index: usize,
    value: String,
}

pub(in crate::ui::settings_window) struct SettingsEdits {
    pub(in crate::ui::settings_window) pending: PendingSettings,
    paths: [EditInput; PATHS.len()],
    ninja_texts: [EditInput; 10],
    list_drafts: [EditInput; 3],
    timings: [EditInput; TIMINGS.len()],
    other_numbers: [EditInput; OTHER_NUMBERS.len()],
    pub(super) changed: usize,
    pub(super) recording: Option<Recording>,
    pub(super) saving: bool,
    pub(super) save_error: Option<String>,
    pub(super) deleted_macro: Option<DeletedMacroRow>,
}

impl SettingsEdits {
    pub(in crate::ui::settings_window) fn new(
        base: Settings,
        draft: Option<&Settings>,
        game: Game,
        saving: bool,
        apply_error: Option<String>,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let shown = draft.unwrap_or(&base);
        let paths = PATHS.map(|(key, _, _)| EditInput::new(key, path_text(shown, key), false, cx));
        let list_drafts = [CustomMacroCommands, GameExeNames, RuneNinjaAutocorrect]
            .map(|key| EditInput::new(key, String::new(), false, cx));
        let mut numbers = |field: NumberField| {
            EditInput::new(field.key, (field.value)(shown).to_string(), true, cx)
        };
        let timings = TIMINGS.map(&mut numbers);
        let other_numbers = OTHER_NUMBERS.map(numbers);
        let ninja_texts =
            ninja_texts(shown).map(|(key, value)| EditInput::new(key, value, false, cx));
        let mut pending = PendingSettings::new_for_game(base, game);
        if let Some(draft) = draft {
            pending.restore(draft);
        }
        let mut edits = Self {
            changed: pending.changed_count(),
            pending,
            paths,
            ninja_texts,
            list_drafts,
            timings,
            other_numbers,
            recording: None,
            saving,
            save_error: apply_error,
            deleted_macro: None,
        };
        for (key, ..) in PATHS {
            edits.probe_path(key, false, cx);
        }
        edits
    }

    fn probe_path(&mut self, key: SettingKey, debounce: bool, cx: &mut Context<SettingsWindow>) {
        let probe = &mut self.field_mut(key).path_probe;
        probe.timer = None;
        probe.ready = false;
        if self.pending.path(key).is_none_or(str::is_empty) {
            return;
        }
        if debounce {
            let timer = cx.background_executor().timer(Duration::from_millis(300));
            self.field_mut(key).path_probe.timer = Some(cx.spawn(async move |view, cx| {
                timer.await;
                let _ = view.update(cx, |view, cx| {
                    view.edits.field_mut(key).path_probe.timer = None;
                    view.edits.start_path_probe(key, cx);
                });
            }));
        } else {
            self.start_path_probe(key, cx);
        }
    }

    fn start_path_probe(&mut self, key: SettingKey, cx: &mut Context<SettingsWindow>) {
        let state = &mut self.field_mut(key).path_probe;
        if state.running.is_some() {
            state.ready = true;
            return;
        }
        state.ready = false;
        let Some(path) = self.pending.path(key).filter(|s| !s.is_empty()) else {
            return;
        };
        let path = path.to_owned();
        let probe = cx.background_executor().spawn(async move {
            let exists = if key == LogFile {
                Path::new(&path).is_file()
            } else {
                Path::new(&path).is_dir()
            };
            (path, exists)
        });
        self.field_mut(key).path_probe.running = Some(cx.spawn(async move |view, cx| {
            let (path, exists) = probe.await;
            let _ = view.update(cx, |view, cx| {
                let state = &mut view.edits.field_mut(key).path_probe;
                state.running = None;
                if state.ready {
                    view.edits.start_path_probe(key, cx);
                } else if state.timer.is_none() {
                    view.edits.pending.path_checked(key, &path, exists);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn fields(&self) -> impl Iterator<Item = &EditInput> {
        self.paths
            .iter()
            .chain(&self.ninja_texts)
            .chain(&self.list_drafts)
            .chain(&self.timings)
            .chain(&self.other_numbers)
    }

    pub(super) fn field_mut(&mut self, key: SettingKey) -> &mut EditInput {
        self.paths
            .iter_mut()
            .chain(&mut self.ninja_texts)
            .chain(&mut self.list_drafts)
            .chain(&mut self.timings)
            .chain(&mut self.other_numbers)
            .find(|field| field.key == key)
            .expect("설정 입력 칸이 없습니다")
    }

    fn after_edit(&mut self) {
        self.changed = self.pending.changed_count();
        self.save_error = None;
    }

    pub(super) fn set(&mut self, key: SettingKey, value: PendingValue) {
        self.pending.set(key, value);
        self.after_edit();
    }

    pub(in crate::ui) fn edit_string_list(
        &mut self,
        key: SettingKey,
        edit: impl FnOnce(&mut Vec<String>),
    ) {
        if self.is_saving() {
            return;
        }
        self.deleted_macro.take_if(|row| row.key == key);
        self.pending.edit_string_list(key, edit);
        self.after_edit();
    }

    pub(in crate::ui::settings_window) fn remove_list_item(
        &mut self,
        key: SettingKey,
        index: usize,
    ) {
        let mut removed = None;
        self.edit_string_list(key, |list| {
            if index < list.len() {
                removed = Some(list.remove(index));
            }
        });
        if let Some(value) = removed
            && matches!(key, FastTravelDestinations | CustomMacroCommands)
        {
            self.deleted_macro = Some(DeletedMacroRow { key, index, value });
        }
    }

    pub(super) fn undo_macro_delete(&mut self, key: SettingKey) {
        if let Some(row) = self.deleted_macro.take_if(|row| row.key == key) {
            self.edit_string_list(key, |list| {
                list.insert(row.index.min(list.len()), row.value);
            });
        }
    }

    pub(super) fn add_game_exe_name(&mut self, cx: &mut Context<SettingsWindow>) -> bool {
        let field = self.field_mut(GameExeNames);
        let text = field.entity.read(cx).text().to_owned();
        if !self.pending.add_game_exe_name(&text) {
            return false;
        }
        self.field_mut(GameExeNames).reset(String::new(), cx);
        self.after_edit();
        true
    }

    pub(super) fn can_restore_hotkey_defaults(&self) -> bool {
        !self.is_saving() && self.pending.pending().hotkeys != Hotkeys::default()
    }

    pub(super) fn restore_hotkey_defaults(&mut self) -> bool {
        if !self.can_restore_hotkey_defaults() {
            return false;
        }
        self.cancel_recording();
        self.pending.restore_hotkey_defaults();
        self.after_edit();
        true
    }

    /// 룬 시세를 끌 때 잠기는 글자 크기·색상 입력을 마지막 유효값으로 되돌린다.
    pub(super) fn reset_rune_display(&mut self, cx: &mut Context<SettingsWindow>) {
        let font_size = self.pending.pending().rune_ninja.font_size;
        self.reset_number(RuneNinjaFontSize, font_size, cx);
        self.reset_texts(
            &[
                RuneNinjaColorHigh,
                RuneNinjaColorStack,
                RuneNinjaColorUnknown,
            ],
            cx,
        );
    }

    /// 창고 시세를 끌 때 잠기는 글자 크기·색상 입력을 마지막 유효값으로 되돌린다.
    pub(super) fn reset_stash_display(&mut self, cx: &mut Context<SettingsWindow>) {
        let font_size = self.pending.pending().stash_ninja.font_size;
        self.reset_number(StashNinjaFontSize, font_size, cx);
        self.reset_texts(&[StashNinjaTextColor, StashNinjaBackgroundColor], cx);
        self.reset_stash_bookmark_colors(cx);
    }

    /// 북마크를 켠 탭이 없어져 감춰지는 북마크 색 입력을 마지막 유효값으로 되돌린다.
    pub(super) fn reset_stash_bookmark_colors(&mut self, cx: &mut Context<SettingsWindow>) {
        self.reset_texts(
            &[
                StashNinjaBookmarkTextColor,
                StashNinjaBookmarkBackgroundColor,
            ],
            cx,
        );
    }

    fn reset_number(&mut self, key: SettingKey, value: u32, cx: &mut Context<SettingsWindow>) {
        self.set(key, PendingValue::Number(value));
        self.field_mut(key).reset(value.to_string(), cx);
    }

    fn reset_texts(&mut self, keys: &[SettingKey], cx: &mut Context<SettingsWindow>) {
        for (key, text) in ninja_texts(self.pending.pending()) {
            if keys.contains(&key) {
                self.set(key, PendingValue::Text(text.clone()));
                self.field_mut(key).reset(text, cx);
            }
        }
    }

    pub(super) fn revert(&mut self, cx: &mut Context<SettingsWindow>) {
        self.deleted_macro = None;
        self.pending.revert();
        self.after_edit();
        self.cancel_recording();
        for (key, value) in ninja_texts(self.pending.base()) {
            self.field_mut(key).reset(value, cx);
        }
        for input in &mut self.list_drafts {
            input.reset(String::new(), cx);
        }
        for (key, ..) in PATHS {
            let text = path_text(self.pending.base(), key);
            let field = self.field_mut(key);
            let needs_probe = field.committed != text
                || field.path_probe.timer.is_some()
                || field.path_probe.ready;
            field.reset(text, cx);
            if needs_probe {
                self.probe_path(key, false, cx);
            }
        }
        let base = self.pending.base();
        for (input, field) in self
            .timings
            .iter_mut()
            .zip(TIMINGS)
            .chain(self.other_numbers.iter_mut().zip(OTHER_NUMBERS))
        {
            input.reset((field.value)(base).to_string(), cx);
        }
    }

    pub(in crate::ui::settings_window) fn show_band(&self) -> bool {
        self.changed != 0 || self.pending.has_errors() || self.save_error.is_some() || self.saving
    }

    pub(in crate::ui::settings_window) fn has_unsaved_changes(&self, cx: &gpui::App) -> bool {
        (!self.saving && (self.changed != 0 || self.pending.has_invalid_text()))
            || self
                .list_drafts
                .iter()
                .any(|input| !input.entity.read(cx).text().trim().is_empty())
    }

    pub(in crate::ui::settings_window) fn is_saving(&self) -> bool {
        self.saving
    }

    pub(in crate::ui::settings_window) fn apply_finished(
        &mut self,
        model: &Entity<SettingsStore>,
        result: &ApplyResult,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.saving = model.read(cx).is_applying();
        if !matches!(result, ApplyResult::SaveFailed(_)) {
            self.pending.set_base(&model.read(cx).base);
            self.revert(cx);
        }
        self.save_error = result.error_message().map(str::to_owned);
    }

    pub(in crate::ui::settings_window) fn recording_key(&self) -> Option<SettingKey> {
        self.recording.as_ref().map(|recording| recording.key)
    }

    pub(in crate::ui::settings_window) fn cancel_recording(&mut self) -> bool {
        self.recording.take().is_some()
    }

    pub(in crate::ui::settings_window) fn unsupported_key(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.unsupported = true;
            recording.conflict = None;
        }
    }

    pub(in crate::ui::settings_window) fn recorded(&mut self, key: SettingKey, hotkey: Hotkey) {
        if let Some(conflict) = self.pending.hotkey_conflict(key, hotkey)
            && let Some(recording) = &mut self.recording
        {
            recording.unsupported = false;
            recording.conflict = Some((hotkey.label(), conflict));
            return;
        }
        self.cancel_recording();
        self.set(key, PendingValue::Hotkey(Some(hotkey)));
    }
}
