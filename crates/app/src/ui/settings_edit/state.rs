use std::{path::Path, time::Duration};

use exile_core::{
    game::Game,
    settings::{Hotkey, SettingKey, SettingKey::*, Settings},
};
use gpui::{Context, Entity, Subscription, Task, prelude::*};

use super::{
    super::{ApplyResult, SettingsWindow, TextInput, UiSettings},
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
        GameExeNames => paths.game_exe_names.join(", "),
        _ => unreachable!("경로 설정이 아닙니다"),
    }
}

pub(super) struct EditInput {
    pub(super) key: SettingKey,
    pub(super) entity: Entity<TextInput>,
    committed: String,
    composing: bool,
    path_probe: PathProbe,
    _observer: Subscription,
}

#[derive(Default)]
struct PathProbe {
    timer: Option<Task<()>>,
    running: Option<Task<()>>,
    ready: bool,
}

impl EditInput {
    fn new(key: SettingKey, text: String, numeric: bool, cx: &mut Context<SettingsWindow>) -> Self {
        let entity = cx.new(|cx| TextInput::new(text, cx));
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
                } else if key != CustomMacroCommands {
                    view.edits.set(key, PendingValue::Text(text.to_owned()));
                    view.edits.probe_path(key, true, cx);
                }
                cx.notify();
            } else if composition_changed {
                cx.notify();
            }
        });
        Self {
            key,
            entity,
            committed,
            composing: false,
            path_probe: PathProbe::default(),
            _observer: observer,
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
    pub(super) key: SettingKey,
    pub(super) unsupported: bool,
}

pub(in crate::ui::settings_window) struct SettingsEdits {
    pub(super) pending: PendingSettings,
    paths: [EditInput; PATHS.len()],
    macro_draft: EditInput,
    timings: [EditInput; TIMINGS.len()],
    other_numbers: [EditInput; OTHER_NUMBERS.len()],
    pub(super) changed: usize,
    pub(super) recording: Option<Recording>,
    pub(super) saving: bool,
    pub(super) save_error: Option<String>,
}

impl SettingsEdits {
    pub(in crate::ui::settings_window) fn new(
        base: Settings,
        game: Game,
        saving: bool,
        apply_error: Option<String>,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let paths = PATHS.map(|(key, _, _)| EditInput::new(key, path_text(&base, key), false, cx));
        let macro_draft = EditInput::new(CustomMacroCommands, String::new(), false, cx);
        let mut numbers = |field: NumberField| {
            EditInput::new(field.key, (field.value)(&base).to_string(), true, cx)
        };
        let timings = TIMINGS.map(&mut numbers);
        let other_numbers = OTHER_NUMBERS.map(numbers);
        let mut edits = Self {
            pending: PendingSettings::new_for_game(base, game),
            paths,
            macro_draft,
            timings,
            other_numbers,
            changed: 0,
            recording: None,
            saving,
            save_error: apply_error,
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
            .chain(std::iter::once(&self.macro_draft))
            .chain(&self.timings)
            .chain(&self.other_numbers)
    }

    pub(super) fn field_mut(&mut self, key: SettingKey) -> &mut EditInput {
        self.paths
            .iter_mut()
            .chain(std::iter::once(&mut self.macro_draft))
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

    pub(super) fn cycle_map_mod_danger(&mut self, rule_id: &str) {
        if !self.is_saving() && self.pending.pending().map_info.enabled {
            self.pending.cycle_map_mod_danger(rule_id);
            self.after_edit();
        }
    }

    pub(super) fn reset_map_mod_overrides(&mut self) {
        if !self.is_saving() {
            self.pending.reset_map_mod_overrides();
            self.after_edit();
        }
    }

    pub(super) fn edit_chat_list(&mut self, key: SettingKey, edit: impl FnOnce(&mut Vec<String>)) {
        if self.is_saving() {
            return;
        }
        self.pending.edit_chat_list(key, edit);
        self.after_edit();
    }

    pub(super) fn revert(&mut self, cx: &mut Context<SettingsWindow>) {
        self.pending.revert();
        self.after_edit();
        self.cancel_recording();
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

    pub(super) fn is_saving(&self) -> bool {
        self.saving
    }

    pub(in crate::ui::settings_window) fn apply_finished(
        &mut self,
        model: &Entity<UiSettings>,
        result: &ApplyResult,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.saving = model.read(cx).applying;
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
        }
    }

    pub(in crate::ui::settings_window) fn recorded(&mut self, key: SettingKey, hotkey: Hotkey) {
        self.cancel_recording();
        self.set(key, PendingValue::Hotkey(Some(hotkey)));
    }
}
