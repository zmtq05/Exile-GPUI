use std::{path::Path, sync::Arc, time::Duration};

use exile_core::{
    chat_macros::{ChatGroup, normalize_command},
    game::Game,
    rune_ninja::AutocorrectRule,
    settings::{
        FieldError, Hotkey, HotkeyConflict, HotkeyTarget, Hotkeys, SettingKey, SettingKey::*,
        Settings,
    },
};
use gpui::{Context, Entity, Subscription, Task, prelude::*};

use super::{
    super::{Commit, SettingsStore, SettingsWindow, TextInput, TextInputEvent},
    HOLD_TIMES, OTHER_NUMBERS, PATHS, TIMINGS,
};
use crate::ui::{
    pending_settings::{PendingSettings, PendingValue},
    text_input::FieldNote,
};

/// 목록에 한 줄을 더하는 입력 칸.
#[derive(Clone, Copy)]
pub(super) enum ListDraft {
    GameExeNames,
    RuneRules,
}

impl ListDraft {
    const ALL: [Self; 2] = [Self::GameExeNames, Self::RuneRules];

    pub(super) fn key(self) -> SettingKey {
        match self {
            Self::GameExeNames => GameExeNames,
            Self::RuneRules => RuneNinjaAutocorrect,
        }
    }

    fn of(key: SettingKey) -> Option<Self> {
        Self::ALL.into_iter().find(|draft| draft.key() == key)
    }
}

fn input_keys() -> impl Iterator<Item = (SettingKey, bool)> {
    PATHS
        .map(|(key, ..)| key)
        .into_iter()
        .chain(
            SettingKey::THEME_COLOR_GROUPS
                .into_iter()
                .flatten()
                .copied(),
        )
        .chain(ListDraft::ALL.map(ListDraft::key))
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
    } else if ListDraft::of(key).is_some() {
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

fn rune_rule_note(text: &str) -> Option<FieldNote> {
    (!text.is_empty() && AutocorrectRule::parse(text).is_none())
        .then(|| FieldNote::error("원문=>치환문 형식"))
}

/// 줄바꿈과 NUL은 눈에 보이지 않으므로 까닭을 글로 적는다.
fn command_note(text: &str) -> Option<FieldNote> {
    (!text.trim().is_empty() && normalize_command(text).is_err())
        .then(|| FieldNote::error("쓸 수 없는 문자가 있습니다"))
}

impl EditInput {
    fn new(key: SettingKey, text: String, numeric: bool, cx: &mut Context<SettingsWindow>) -> Self {
        let note: fn(&str) -> Option<FieldNote> = if key == RuneNinjaAutocorrect {
            rune_rule_note
        } else {
            |_| None
        };
        let entity = cx.new(|cx| {
            TextInput::new(text, cx)
                .with_stepper_style(numeric)
                .with_note(note)
        });
        let committed = entity.read(cx).text().to_owned();
        let observer = cx.observe(&entity, move |view, entity, cx| {
            let text = entity.read(cx);
            let composing = text.is_composing();
            let field = view.edits.field_mut(key);
            let composition_changed =
                std::mem::replace(&mut field.composing, composing) != composing;
            if field.committed != text.text() && !view.is_applying(cx) {
                let text = text.text();
                let field = view.edits.field_mut(key);
                field.committed.clear();
                field.committed.push_str(text);
                if numeric {
                    view.edits.pending.set_number_text(key, text);
                } else if ListDraft::of(key).is_none() {
                    view.edits.set(key, PendingValue::Text(text.to_owned()));
                    if view.edits.pending.path(key).is_some() {
                        view.edits.probe_path(key, true, cx);
                    }
                }
                if view.edits.pending.has_error_for(key) {
                    view.settings
                        .update(cx, |store, cx| store.withdraw_typing(key, cx));
                    view.edits
                        .pending
                        .rebase(view.settings.read(cx).wanted().clone());
                }
                view.edits.typing = true;
                cx.notify();
            } else if composition_changed {
                cx.notify();
            }
        });
        let submit = ListDraft::of(key).map(|draft| {
            cx.subscribe(&entity, move |view, _, event, cx| match event {
                TextInputEvent::Submit => view.add_list_draft(draft, cx),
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
    pub(super) target: HotkeyTarget,
    /// 방금 누른 키를 받지 않은 이유. 기록은 이어진다.
    pub(super) refused: Option<RefusedKey>,
}

pub(super) enum RefusedKey {
    Unsupported,
    Conflict {
        pressed: String,
        conflict: HotkeyConflict,
    },
}

pub(super) struct ChatGroupInputs {
    pub(super) name: Entity<TextInput>,
    pub(super) command_draft: Entity<TextInput>,
    _name_observer: Subscription,
    _draft_observer: Subscription,
    _draft_submit: Subscription,
}

impl ChatGroupInputs {
    pub(super) fn new(name: String, cx: &mut Context<SettingsWindow>) -> Self {
        let name_entity = cx.new(|cx| TextInput::new(name, cx));
        let name_observer = cx.observe(&name_entity, |view, entity, cx| {
            let Some(index) = view
                .edits
                .chat_group_inputs
                .iter()
                .position(|group| group.name == entity)
            else {
                return;
            };
            let text = entity.read(cx).text().to_owned();
            if !view.is_applying(cx)
                && view
                    .edits
                    .pending
                    .pending()
                    .chat_macros
                    .groups
                    .get(index)
                    .is_some_and(|group| group.name != text)
            {
                view.edits.edit_chat_groups(|groups| {
                    if let Some(group) = groups.get_mut(index) {
                        group.name = text;
                    }
                });
                view.edits.typing = true;
                cx.notify();
            }
        });
        let draft_entity = cx.new(|cx| TextInput::new("", cx).with_note(command_note));
        let draft_observer = cx.observe(&draft_entity, |view, entity, cx| {
            let draft = entity.read(cx);
            if draft.text().is_empty() && !draft.is_composing() {
                view.edits
                    .unassigned_commands
                    .retain(|group| group.command_draft != entity);
            }
            cx.notify();
        });
        let draft_submit = cx.subscribe(&draft_entity, |view, entity, event, cx| match event {
            TextInputEvent::Submit => {
                if let Some(index) = view
                    .edits
                    .chat_group_inputs
                    .iter()
                    .position(|group| group.command_draft == entity)
                {
                    view.add_chat_group_command(index, cx);
                }
            }
        });
        Self {
            name: name_entity,
            command_draft: draft_entity,
            _name_observer: name_observer,
            _draft_observer: draft_observer,
            _draft_submit: draft_submit,
        }
    }
}

pub(in crate::ui::settings_window) struct SettingsEdits {
    pub(in crate::ui::settings_window) pending: PendingSettings,
    pub(super) inputs: Vec<EditInput>,
    pub(super) chat_group_inputs: Vec<ChatGroupInputs>,
    pub(super) unassigned_commands: Vec<ChatGroupInputs>,
    pub(super) recording: Option<Recording>,
    /// 마지막 편집이 입력칸의 글인지. 글이 멈춘 뒤 저장한다.
    typing: bool,
}

impl SettingsEdits {
    pub(super) fn visible_errors(&self) -> impl Iterator<Item = &FieldError> {
        self.pending.errors().iter().filter(|error| {
            !self
                .inputs
                .iter()
                .any(|field| field.composing && error.key == Some(field.key))
        })
    }

    pub(super) fn has_visible_errors(&self) -> bool {
        self.visible_errors().any(|error| !error.warning)
    }

    pub(in crate::ui::settings_window) fn new(
        settings: &Entity<SettingsStore>,
        game: Game,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let store = settings.read(cx);
        let mut pending = PendingSettings::new_for_game(store.wanted().clone(), game);
        if let Some(draft) = store.restart_draft() {
            pending.restore_restart_values(draft);
        }
        let inputs = input_keys()
            .map(|(key, numeric)| {
                let text = input_text(key, numeric, pending.pending());
                EditInput::new(key, text, numeric, cx)
            })
            .collect();
        let mut edits = Self {
            pending,
            inputs,
            chat_group_inputs: Vec::new(),
            unassigned_commands: Vec::new(),
            recording: None,
            typing: false,
        };
        edits.sync_chat_group_inputs(&[], cx);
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

    pub(in crate::ui::settings_window) fn set(&mut self, key: SettingKey, value: PendingValue) {
        self.pending.set(key, value);
        self.typing = false;
    }

    pub(in crate::ui) fn edit_string_list(
        &mut self,
        key: SettingKey,
        edit: impl FnOnce(&mut Vec<String>),
    ) {
        self.pending.edit_string_list(key, edit);
        self.typing = false;
    }

    pub(in crate::ui::settings_window) fn edit_chat_groups(
        &mut self,
        edit: impl FnOnce(&mut Vec<ChatGroup>),
    ) {
        self.pending.edit_chat_groups(edit);
        self.typing = false;
    }

    pub(in crate::ui::settings_window) fn sync_chat_group_inputs(
        &mut self,
        previous: &[ChatGroup],
        cx: &mut Context<SettingsWindow>,
    ) {
        let groups = &self.pending.pending().chat_macros.groups;
        if let Some(HotkeyTarget::ChatGroup(index)) = self.recording_target()
            && previous.get(index) != groups.get(index)
        {
            self.recording = None;
        }
        let mut inputs: Vec<_> = previous
            .iter()
            .zip(self.chat_group_inputs.drain(..))
            .collect();
        for group in groups {
            // 그룹에 영구 ID가 없어 양쪽에서 하나씩만 일치할 때 입력과 구독을 이어 쓴다.
            let unique = |matches: &dyn Fn(&ChatGroup) -> bool| {
                [previous, groups]
                    .into_iter()
                    .all(|list| list.iter().filter(|g| matches(g)).count() == 1)
            };
            let same_name = |g: &ChatGroup| !group.name.is_empty() && g.name == group.name;
            let by_name = unique(&same_name);
            let input = if (by_name || unique(&|g| g == group))
                && let Some(index) = inputs
                    .iter()
                    .position(|(g, _)| *g == group || (by_name && same_name(g)))
            {
                inputs.swap_remove(index).1
            } else {
                ChatGroupInputs::new(group.name.clone(), cx)
            };
            self.chat_group_inputs.push(input);
        }
        self.unassigned_commands
            .extend(inputs.into_iter().map(|(_, input)| input).filter(|input| {
                let draft = input.command_draft.read(cx);
                draft.is_composing() || !draft.text().trim().is_empty()
            }));
    }

    pub(super) fn add_game_exe_name(&mut self, cx: &mut Context<SettingsWindow>) -> bool {
        let field = self.field_mut(GameExeNames);
        let text = field.entity.read(cx).text().to_owned();
        if !self.pending.add_game_exe_name(&text) {
            return false;
        }
        self.field_mut(GameExeNames).reset(String::new(), cx);
        self.typing = false;
        true
    }

    pub(super) fn can_restore_hotkey_defaults(&self) -> bool {
        let settings = self.pending.pending();
        settings.hotkeys != Hotkeys::default()
            || settings
                .chat_macros
                .groups
                .iter()
                .enumerate()
                .any(|(index, group)| group.key != settings.chat_macros.default_key(index))
    }

    pub(super) fn restore_hotkey_defaults(&mut self) -> bool {
        if !self.can_restore_hotkey_defaults() {
            return false;
        }
        self.cancel_recording();
        self.pending.restore_hotkey_defaults();
        self.typing = false;
        true
    }

    fn reset_invalid_numbers(&mut self, switch: SettingKey, cx: &mut Context<SettingsWindow>) {
        for field in OTHER_NUMBERS {
            let key = field.key;
            if SettingsWindow::section_switch(super::key_section(key), self.pending.game())
                == Some(switch)
                && self.pending.has_error_for(key)
            {
                let value = key.number(self.pending.pending());
                self.set(key, PendingValue::Number(value));
                self.field_mut(key).reset(value.to_string(), cx);
            }
        }
    }

    pub(super) fn reset_disabled_inputs(
        &mut self,
        switch: SettingKey,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.reset_invalid_numbers(switch, cx);
        if switch == RuneNinjaEnabled {
            self.field_mut(RuneNinjaAutocorrect)
                .reset(String::new(), cx);
            self.reset_texts(&SettingKey::RUNE_NINJA_COLORS, cx);
        } else if switch == StashNinjaEnabled {
            self.reset_texts(&SettingKey::STASH_NINJA_COLORS, cx);
        }
    }

    /// 북마크를 켠 탭이 없어져 감춰지는 북마크 색 입력을 마지막 유효값으로 되돌린다.
    pub(super) fn reset_stash_bookmark_colors(&mut self, cx: &mut Context<SettingsWindow>) {
        self.reset_texts(&SettingKey::STASH_BOOKMARK_COLORS, cx);
    }

    fn reset_texts(&mut self, keys: &[SettingKey], cx: &mut Context<SettingsWindow>) {
        for &key in keys {
            let text = key.text(self.pending.pending()).to_owned();
            self.set(key, PendingValue::Text(text.clone()));
            self.field_mut(key).reset(text, cx);
        }
    }

    pub(super) fn revert(&mut self, cx: &mut Context<SettingsWindow>) {
        self.pending.revert();
        self.unassigned_commands.clear();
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
        self.sync_chat_group_inputs(&[], cx);
    }

    /// 저장을 맡은 값에 창을 맞춘다. 맡기지 않은 편집은 남기고, 편집 중인 값이 달라졌으면 `true`.
    pub(in crate::ui::settings_window) fn sync(
        &mut self,
        model: &Entity<SettingsStore>,
        cx: &mut Context<SettingsWindow>,
    ) -> bool {
        let before = self.pending.snapshot();
        let store = model.read(cx);
        self.pending.rebase(store.wanted().clone());
        if let Some(draft) = store.restart_draft() {
            self.pending.restore_restart_values(draft);
        }
        let after = self.pending.snapshot();
        if before == after {
            return false;
        }
        for (key, numeric) in input_keys() {
            let text = input_text(key, numeric, &after);
            if text != input_text(key, numeric, &before) {
                self.field_mut(key).reset(text, cx);
                if self.pending.path(key).is_some() {
                    self.probe_path(key, false, cx);
                }
            }
        }
        if before.chat_macros.groups != after.chat_macros.groups {
            self.sync_chat_group_inputs(&before.chat_macros.groups, cx);
        }
        true
    }

    pub(in crate::ui::settings_window) fn recording_target(&self) -> Option<HotkeyTarget> {
        self.recording.as_ref().map(|recording| recording.target)
    }

    pub(in crate::ui::settings_window) fn cancel_recording(&mut self) -> bool {
        self.recording.take().is_some()
    }

    pub(in crate::ui::settings_window) fn unsupported_key(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.refused = Some(RefusedKey::Unsupported);
        }
    }

    pub(in crate::ui::settings_window) fn recorded(
        &mut self,
        target: HotkeyTarget,
        hotkey: Hotkey,
    ) {
        if let Some(conflict) = self.pending.hotkey_conflict(target, hotkey)
            && let Some(recording) = &mut self.recording
        {
            recording.refused = Some(RefusedKey::Conflict {
                pressed: hotkey.label(),
                conflict,
            });
            return;
        }
        self.cancel_recording();
        self.set_hotkey(target, Some(hotkey));
    }

    pub(super) fn set_hotkey(&mut self, target: HotkeyTarget, hotkey: Option<Hotkey>) {
        match target {
            HotkeyTarget::Setting(key) => self.set(key, PendingValue::Hotkey(hotkey)),
            HotkeyTarget::ChatGroup(index) => self.edit_chat_groups(|groups| {
                if let Some(group) = groups.get_mut(index) {
                    group.key = hotkey;
                }
            }),
        }
    }
}

impl SettingsWindow {
    /// 바꾼 값 가운데 지금 저장할 수 있는 것을 저장소에 맡긴다. 오류가 있는 칸과 재시작이 필요한
    /// 칸은 이 창에 남는다.
    pub(in crate::ui::settings_window) fn commit_edits(&mut self, cx: &mut Context<Self>) {
        self.commit_search_edits(cx);
        // 저장하지 못한 폴더를 고쳤으면 이전 오류는 더는 맞지 않는다.
        if self
            .settings
            .read(cx)
            .restart_draft()
            .is_some_and(|draft| draft.needs_restart(self.edits.pending.pending()))
        {
            self.settings
                .update(cx, |store, cx| store.forget_restart_draft(cx));
        }
        let next = self.edits.pending.committable();
        if next == *self.edits.pending.base() {
            // 막혀 있던 목록을 처음 값으로 되돌리면 맡길 편집이 없다. 그사이 읽은 파일의 값을 보인다.
            if next != **self.settings.read(cx).wanted() {
                let before = self.edits.pending.snapshot();
                self.edits.sync(&self.settings, cx);
                self.drop_stale_undo(&before);
            }
            return;
        }
        let kind = if self.edits.typing {
            Commit::Typing
        } else {
            Commit::Now
        };
        self.commit(next, kind, cx);
    }

    pub(super) fn commit(&mut self, next: Settings, kind: Commit, cx: &mut Context<Self>) {
        let pack = self.session.read(cx).session.pack().clone();
        let base = self.edits.pending.base();
        if self
            .settings
            .update(cx, |store, cx| store.commit(base, &next, kind, pack, cx))
        {
            self.edits.pending.rebase(Arc::new(next));
        }
    }

    /// 바로 저장하지 못한 값이 남았을 때만 하단 막대를 보인다.
    pub(in crate::ui::settings_window) fn show_apply_band(&self, cx: &gpui::App) -> bool {
        self.needs_restart(cx)
            || self.edits.has_visible_errors()
            || self.apply_save_error(cx).is_some()
            || self.is_applying(cx)
    }

    pub(super) fn needs_restart(&self, cx: &gpui::App) -> bool {
        self.settings
            .read(cx)
            .running()
            .needs_restart(self.edits.pending.pending())
    }

    pub(in crate::ui::settings_window) fn has_unsaved_settings(&self, cx: &gpui::App) -> bool {
        !self.is_applying(cx)
            && (self.edits.pending.changed_count() != 0
                || self.edits.pending.has_invalid_text()
                || self.settings.read(cx).save_failed())
    }

    pub(in crate::ui::settings_window) fn list_draft_key(
        &self,
        cx: &gpui::App,
    ) -> Option<SettingKey> {
        self.edits
            .inputs
            .iter()
            .filter(|input| ListDraft::of(input.key).is_some())
            .find(|input| !input.entity.read(cx).text().trim().is_empty())
            .map(|input| input.key)
            .or_else(|| {
                self.edits
                    .chat_group_inputs
                    .iter()
                    .chain(&self.edits.unassigned_commands)
                    .any(|group| !group.command_draft.read(cx).text().trim().is_empty())
                    .then_some(ChatMacroGroups)
            })
            .or_else(|| {
                (self.feature_on(exile_core::settings::Feature::Alarm)
                    && (self.timers.read(cx).inputs().into_iter())
                        .any(|input| !input.read(cx).text().trim().is_empty()))
                .then_some(ToggleAlarm)
            })
            .or_else(|| {
                let input = self.quick_note.read(cx).input();
                (self.feature_on(exile_core::settings::Feature::Notepad)
                    && !input.read(cx).text().trim().is_empty())
                .then_some(QuickNote)
            })
    }
}

#[cfg(test)]
#[test]
fn focus_input_order_is_unique() {
    let keys: Vec<_> = input_keys().map(|(key, _)| key).collect();
    assert_eq!(
        keys,
        [
            DatapackDir,
            GuideDir,
            GameDir,
            LogFile,
            RuneNinjaColorHigh,
            RuneNinjaColorStack,
            RuneNinjaColorUnknown,
            StashNinjaTextColor,
            StashNinjaBackgroundColor,
            StashNinjaBookmarkTextColor,
            StashNinjaBookmarkBackgroundColor,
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
            MapEventNoticeSecs,
        ]
    );
    assert_eq!(
        keys.iter().collect::<std::collections::HashSet<_>>().len(),
        keys.len()
    );
}
