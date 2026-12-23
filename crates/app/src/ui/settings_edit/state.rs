use std::{path::Path, time::Duration};

use exile_core::{
    game::Game,
    settings::{Hotkey, HotkeyConflict, Hotkeys, SettingKey, SettingKey::*, Settings},
};
use gpui::{Context, Entity, Subscription, Task, prelude::*};

use super::{
    super::{ApplyResult, SettingsStore, SettingsWindow, TextInput, TextInputEvent},
    HOLD_TIMES, OTHER_NUMBERS, PATHS, TIMINGS,
};
use crate::ui::pending_settings::{PendingSettings, PendingValue};

const LIST_DRAFTS: [SettingKey; 3] = [CustomMacroCommands, GameExeNames, RuneNinjaAutocorrect];

fn input_keys() -> impl Iterator<Item = (SettingKey, bool)> {
    PATHS
        .map(|(key, ..)| key)
        .into_iter()
        .chain([
            RuneNinjaLeague,
            StashNinjaLeague,
            StashNinjaLeaguePoe1,
            RuneNinjaColorHigh,
            RuneNinjaColorStack,
            RuneNinjaColorUnknown,
            StashNinjaTextColor,
            StashNinjaBackgroundColor,
            StashNinjaBookmarkTextColor,
            StashNinjaBookmarkBackgroundColor,
        ])
        .chain(LIST_DRAFTS)
        .map(|key| (key, false))
        .chain(
            HOLD_TIMES
                .into_iter()
                .chain(TIMINGS)
                .chain(OTHER_NUMBERS)
                .map(|field| (field.key, true)),
        )
}

fn input_text(key: SettingKey, numeric: bool, settings: &Settings) -> String {
    if numeric {
        key.number(settings).to_string()
    } else if LIST_DRAFTS.contains(&key) {
        String::new()
    } else {
        key.text(settings).to_owned()
    }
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
            if !composing && field.committed != text.text() && !view.is_applying(cx) {
                let text = text.text();
                let field = view.edits.field_mut(key);
                field.committed.clear();
                field.committed.push_str(text);
                if numeric {
                    view.edits.pending.set_number_text(key, text);
                    view.edits.save_error = None;
                } else if !LIST_DRAFTS.contains(&key) {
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
        let submit = LIST_DRAFTS.contains(&key).then(|| {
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
    pub(super) inputs: Vec<EditInput>,
    pub(super) recording: Option<Recording>,
    pub(super) save_error: Option<String>,
    pub(super) deleted_macro: Option<DeletedMacroRow>,
}

impl SettingsEdits {
    pub(in crate::ui::settings_window) fn new(
        settings: &Entity<SettingsStore>,
        game: Game,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let store = settings.read(cx);
        let apply_error = store.apply_error().map(str::to_owned);
        let pending =
            PendingSettings::new_for_game(store.base.clone(), store.apply_draft().cloned(), game);
        let inputs = input_keys()
            .map(|(key, numeric)| {
                let text = input_text(key, numeric, pending.pending());
                EditInput::new(key, text, numeric, cx)
            })
            .collect();
        let mut edits = Self {
            pending,
            inputs,
            recording: None,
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

    pub(super) fn field_mut(&mut self, key: SettingKey) -> &mut EditInput {
        self.inputs
            .iter_mut()
            .find(|field| field.key == key)
            .expect("설정 입력 칸이 없습니다")
    }

    pub(super) fn set(&mut self, key: SettingKey, value: PendingValue) {
        self.pending.set(key, value);
        self.save_error = None;
    }

    pub(in crate::ui) fn edit_string_list(
        &mut self,
        key: SettingKey,
        edit: impl FnOnce(&mut Vec<String>),
    ) {
        self.deleted_macro.take_if(|row| row.key == key);
        self.pending.edit_string_list(key, edit);
        self.save_error = None;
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
        self.save_error = None;
        true
    }

    pub(super) fn can_restore_hotkey_defaults(&self) -> bool {
        self.pending.pending().hotkeys != Hotkeys::default()
    }

    pub(super) fn restore_hotkey_defaults(&mut self) -> bool {
        if !self.can_restore_hotkey_defaults() {
            return false;
        }
        self.cancel_recording();
        self.pending.restore_hotkey_defaults();
        self.save_error = None;
        true
    }

    /// 룬 시세를 끌 때 잠기는 글자 크기·색상 입력을 마지막 유효값으로 되돌리고, 추가 전 교정 규칙을 비운다.
    pub(super) fn reset_rune_display(&mut self, cx: &mut Context<SettingsWindow>) {
        self.field_mut(RuneNinjaAutocorrect)
            .reset(String::new(), cx);
        self.reset_number(RuneNinjaFontSize, cx);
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
        self.reset_number(StashNinjaFontSize, cx);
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

    pub(super) fn reset_number(&mut self, key: SettingKey, cx: &mut Context<SettingsWindow>) {
        let value = key.number(self.pending.pending());
        self.set(key, PendingValue::Number(value));
        self.field_mut(key).reset(value.to_string(), cx);
    }

    fn reset_texts(&mut self, keys: &[SettingKey], cx: &mut Context<SettingsWindow>) {
        for &key in keys {
            let text = key.text(self.pending.pending()).to_owned();
            self.set(key, PendingValue::Text(text.clone()));
            self.field_mut(key).reset(text, cx);
        }
    }

    pub(super) fn revert(&mut self, cx: &mut Context<SettingsWindow>) {
        self.deleted_macro = None;
        self.pending.revert();
        self.save_error = None;
        self.cancel_recording();
        for (key, numeric) in input_keys() {
            let text = input_text(key, numeric, self.pending.base());
            let path = self.pending.path(key).is_some();
            let field = self.field_mut(key);
            let needs_probe = path
                && (field.committed != text
                    || field.path_probe.timer.is_some()
                    || field.path_probe.ready);
            field.reset(text, cx);
            if needs_probe {
                self.probe_path(key, false, cx);
            }
        }
    }

    pub(in crate::ui::settings_window) fn apply_finished(
        &mut self,
        model: &Entity<SettingsStore>,
        result: &ApplyResult,
        cx: &mut Context<SettingsWindow>,
    ) {
        if !matches!(result, ApplyResult::SaveFailed(_)) {
            self.pending.set_base(&model.read(cx).base);
            self.revert(cx);
        }
        self.save_error = model.read(cx).apply_error().map(str::to_owned);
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

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn show_apply_band(&self, cx: &gpui::App) -> bool {
        self.edits.pending.changed_count() != 0
            || self.edits.pending.has_errors()
            || self.edits.save_error.is_some()
            || self.is_applying(cx)
            // 저장에 실패한 초안은 [되돌리기]로 버려야 재시작을 막지 않는다.
            || self.settings.read(cx).apply_draft().is_some()
    }

    pub(in crate::ui::settings_window) fn has_unsaved_settings(&self, cx: &gpui::App) -> bool {
        !self.is_applying(cx)
            && (self.edits.pending.changed_count() != 0 || self.edits.pending.has_invalid_text())
    }

    pub(in crate::ui::settings_window) fn list_draft_key(
        &self,
        cx: &gpui::App,
    ) -> Option<SettingKey> {
        self.edits
            .inputs
            .iter()
            .filter(|input| LIST_DRAFTS.contains(&input.key))
            .find(|input| !input.entity.read(cx).text().trim().is_empty())
            .map(|input| input.key)
    }
}

#[cfg(test)]
#[test]
fn focus_input_order_is_unique() {
    let keys: Vec<_> = input_keys().map(|(key, _)| key).collect();
    assert_eq!(
        keys,
        [
            LogFile,
            GameDir,
            DatapackDir,
            GuideDir,
            RuneNinjaLeague,
            StashNinjaLeague,
            StashNinjaLeaguePoe1,
            RuneNinjaColorHigh,
            RuneNinjaColorStack,
            RuneNinjaColorUnknown,
            StashNinjaTextColor,
            StashNinjaBackgroundColor,
            StashNinjaBookmarkTextColor,
            StashNinjaBookmarkBackgroundColor,
            CustomMacroCommands,
            GameExeNames,
            RuneNinjaAutocorrect,
            OmniLongPressMs,
            GuideHintHoldMs,
            LongPressMs,
            CopyWaitMs,
            PasteDelayMs,
            WheelThrottleMs,
            LookaheadSteps,
            Tolerance,
            MapInfoMinQuantity,
            MapInfoMinRarity,
            MapInfoMinPackSize,
            RuneNinjaFontSize,
            StashNinjaFontSize,
        ]
    );
    assert_eq!(
        keys.iter().collect::<std::collections::HashSet<_>>().len(),
        keys.len()
    );
}
