use exile_core::{
    datapack::Names,
    search_strings::{
        Condition, Entry, EntryBody, List, MAX_NEW_LIST_ID_CHARS, NumberRange, UNIVERSAL_ID,
    },
};
use gpui::{Context, FocusHandle, Focusable as _, Window};

use super::super::super::SettingsWindow;
use super::*;
use crate::ui::settings_window::{
    SettingsEvent,
    undo::{DeletedRow, moved_gap, moved_index, shift_deleted_string},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn search_action(
        &mut self,
        action: impl Into<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = action.into();
        if self.search_busy(cx)
            || (action.needs_valid_number() && self.search.has_number_parse_error())
        {
            return;
        }
        self.disarm_close(cx);
        match action {
            Action::Calibrate(index) | Action::TestCalibration(index) => {
                let test = matches!(action, Action::TestCalibration(_));
                if let LoadState::Ready(ready) = &self.search.state
                    && let Some(list) = ready.draft.lists.get(index)
                    && self.search.game_connected
                    && self.search.calibration_hook_ready
                    && list.enabled
                    && self
                        .search
                        .calibration
                        .get(&list.id)
                        .is_some_and(|(need, _)| !test || *need == CalibrationNeed::Ready)
                {
                    cx.emit(SettingsEvent::Calibrate {
                        list_id: list.id.clone(),
                        test,
                    });
                }
            }
            Action::CopyExpression(string) => {
                if let LoadState::Ready(ready) = &mut self.search.state
                    && let Some(text) = ready.copy_expression(string)
                {
                    ready.copy_feedback.clear();
                    ready.copied_string = string;
                    ready
                        .copy_feedback
                        .copy(text, cx, |view| match &mut view.search.state {
                            LoadState::Ready(ready) => Some(&mut ready.copy_feedback),
                            LoadState::Idle | LoadState::Loading(_) | LoadState::Broken { .. } => {
                                None
                            }
                        });
                }
            }
            Action::Reload => {
                window.focus(&self.focus_handle, cx);
                if matches!(self.search.state, LoadState::Ready(_)) {
                    self.settings
                        .update(cx, |settings, _| settings.search_failed = None);
                }
                self.deleted_row = None;
                self.search.reload(&self.settings, cx);
            }
            Action::Save => {
                self.save_search(false, window, cx);
            }
            Action::Overwrite => {
                if matches!(&self.search.state, LoadState::Ready(ready)
                    if matches!(ready.status, Some(SearchStatus::Stale)))
                {
                    self.save_search(true, window, cx);
                }
            }
            Action::Edit(edit) => self.edit_search(edit, window, cx),
        }
    }

    fn edit_search(&mut self, mut edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let pack = self.session.read(cx).session.pack().clone();
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        if let Edit::MoveEntry(list, from, to) = edit
            && ready.selected_list == Some(list)
        {
            edit = Edit::Entry(RowAction::Move(from, to));
        }
        let mut editor = DraftEditor {
            ready,
            inputs: &mut self.search.inputs,
            strings_ui: &mut self.search.string_inputs,
            levels_ui: &mut self.search.level_inputs,
            deleted_row: &mut self.deleted_row,
            editor_scroll: &self.search.editor_scroll,
            picker_scroll: &self.search.picker_scroll,
            names: &pack.names,
            focus_handle: &self.focus_handle,
        };
        let tree_scroll = &self.search.lists_scroll;
        let rebind = match edit {
            Edit::Select(list, entry) => editor.select(list, entry, cx),
            Edit::ToggleCollapsed(index) => editor.toggle_collapsed(index),
            Edit::MoveEntry(list, from, to) => editor.move_other_entry(list, from, to, cx),
            Edit::ToggleEnabled(index) => editor.toggle_enabled(index),
            Edit::DuplicateList(index) => editor.duplicate_list(index, cx),
            Edit::DeleteList(index) => editor.delete_list(index),
            Edit::List(action) => editor.change_lists(action),
            Edit::Entry(action) => editor.change_entries(action),
            Edit::String(action) => editor.change_strings(action, window, cx),
            Edit::DeleteString(index, row) => {
                // 다시 그리기 전에는 다음 줄이 같은 번호를 쓸 수 있다.
                if editor
                    .strings_ui
                    .get(index)
                    .is_none_or(|field| field.entity.entity_id() != row)
                {
                    return;
                }
                editor.change_strings(RowAction::Delete(index), window, cx)
            }
            Edit::AddForm(adding) => editor.show_add_form(adding, cx),
            Edit::AddList => editor.add_list(cx),
            Edit::AddEntry(to, kind) => editor.add_entry(to, kind, cx),
            Edit::DeleteEntry(list_index, index) => editor.delete_entry(list_index, index),
            Edit::DuplicateEntry(list_index, index) => editor.duplicate_entry(list_index, index),
            Edit::AddString => editor.add_string(window, cx),
            Edit::AddCondition => editor.add_condition(cx),
            Edit::DeleteCondition(group) => editor.delete_condition(group, window, cx),
            Edit::ToggleArea(group, field, area) => editor.toggle_area(group, field, area),
            Edit::RemoveArea(group, field, index) => editor.remove_area(group, field, index),
            Edit::Picker(group) => editor.toggle_picker(group),
            Edit::PickerAct(act) => editor.pick_act(act),
            Edit::StepLevel(group, bound, delta) => editor.step_level(group, bound, delta, cx),
            Edit::Revert => editor.revert(cx),
        };
        let Some(rebind) = rebind else {
            return;
        };
        // 범용에 더한 문자열은 바로 적을 수 있게 칸에 커서를 둔다.
        let add_universal = matches!(edit, Edit::AddEntry(AddTo::Universal, EntryKind::Strings));
        editor.ready.copy_feedback.clear();
        if !matches!(edit, Edit::AddList) || rebind {
            editor.ready.clamp_selection();
        }
        if matches!(
            edit,
            Edit::AddEntry(..)
                | Edit::DuplicateEntry(..)
                | Edit::Entry(RowAction::Move(..))
                | Edit::Select(..)
                | Edit::AddList
        ) && (!matches!(edit, Edit::DuplicateEntry(..) | Edit::AddList) || rebind)
            && let Some(list) = editor.ready.selected_list
        {
            let target = editor
                .ready
                .selected_entry
                .map_or(TreeRow::List(list), |entry| TreeRow::Entry(list, entry));
            if let Some(row) = editor
                .ready
                .tree_rows()
                .iter()
                .position(|row| *row == target)
            {
                tree_scroll.scroll_to_item(row);
            }
        }
        if rebind {
            rebind_selection(editor.inputs, editor.ready, cx);
            let focused_string = editor
                .strings_ui
                .iter()
                .chain(editor.levels_ui.iter().flatten())
                .any(|field| field.entity.read(cx).focus_handle(cx).is_focused(window));
            *editor.strings_ui = string_inputs(editor.ready, cx);
            *editor.levels_ui = level_inputs(editor.ready, cx);
            if add_universal && let Some(input) = editor.strings_ui.first() {
                window.focus(&input.entity.read(cx).focus_handle(cx), cx);
            } else if focused_string {
                window.focus(editor.focus_handle, cx);
            }
        }
        if FIELDS.into_iter().any(|field| {
            (!editor.ready.visible(field) || editor.inputs[field as usize].read_only.is_some())
                && editor.inputs[field as usize]
                    .entity
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
        }) {
            window.focus(editor.focus_handle, cx);
        }
        cx.notify();
    }
}

/// 검색 목록 초안과 그 입력 칸을 함께 고친다.
struct DraftEditor<'a> {
    ready: &'a mut ReadyState,
    inputs: &'a mut [SearchInput; 8],
    strings_ui: &'a mut Vec<SearchInput>,
    levels_ui: &'a mut Vec<[SearchInput; 2]>,
    deleted_row: &'a mut Option<DeletedRow>,
    editor_scroll: &'a ScrollHandle,
    picker_scroll: &'a ScrollHandle,
    names: &'a Names,
    focus_handle: &'a FocusHandle,
}

/// 메서드는 바꾼 뒤 입력 칸을 다시 묶어야 하는지 돌려준다. `None`이면 더 할 일이 없다.
impl DraftEditor<'_> {
    fn select(
        &mut self,
        list: usize,
        entry: Option<usize>,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        let record = self.ready.draft.lists.get(list)?;
        if entry.is_some() {
            self.ready.collapsed.remove(&record.id);
        }
        hide_add(self.inputs, self.ready, cx);
        self.ready.reorder = if entry.is_some() {
            RowGroup::Entry
        } else {
            RowGroup::List
        };
        if self.ready.selected_list == Some(list) && self.ready.selected_entry == entry {
            cx.notify();
            return None;
        }
        self.ready.selected_list = Some(list);
        self.ready.selected_entry = entry;
        self.ready.selected_string = None;
        reset_scroll(self.editor_scroll);
        Some(true)
    }

    fn toggle_collapsed(&mut self, index: usize) -> Option<bool> {
        let list = self.ready.draft.lists.get(index)?;
        if !self.ready.collapsed.remove(&list.id) {
            self.ready.collapsed.insert(list.id.clone());
        }
        Some(false)
    }

    fn move_other_entry(
        &mut self,
        list: usize,
        from: usize,
        to: usize,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        if let Some(record) = self.ready.draft.lists.get_mut(list)
            && super::super::reorder::move_item(&mut record.entries, from, to)
        {
            shift_deleted_string(self.deleted_row, |place| {
                if place.list == list {
                    place.entry = moved_index(place.entry, from, to);
                }
            });
            self.ready.selected_list = Some(list);
            self.ready.selected_entry = Some(to);
            self.ready.selected_string = None;
            self.ready.reorder = RowGroup::Entry;
            hide_add(self.inputs, self.ready, cx);
            reset_scroll(self.editor_scroll);
            Some(true)
        } else {
            Some(false)
        }
    }

    fn toggle_enabled(&mut self, index: usize) -> Option<bool> {
        if let Some(list) = self.ready.draft.lists.get_mut(index) {
            list.enabled = !list.enabled;
        }
        Some(false)
    }

    fn duplicate_list(&mut self, index: usize, cx: &mut Context<SettingsWindow>) -> Option<bool> {
        if self.ready.adding_list || self.ready.has_add_draft() {
            return None;
        }
        let list = self.ready.draft.lists.get(index).cloned()?;
        rebind_add(self.inputs, self.ready, true, cx);
        let mut suffix = 1;
        loop {
            let ending = if suffix == 1 {
                "_copy".to_owned()
            } else {
                format!("_copy{suffix}")
            };
            let base = list
                .id
                .chars()
                .take(MAX_NEW_LIST_ID_CHARS - ending.len())
                .collect::<String>();
            let id = format!("{base}{ending}");
            if !self
                .ready
                .draft
                .lists
                .iter()
                .map(|list| &list.id)
                .chain(&self.ready.calibration_ids)
                .any(|reserved| reserved.eq_ignore_ascii_case(&id))
            {
                self.ready.new_id_text = id;
                break;
            }
            suffix += 1;
        }
        self.ready.new_name_text = format!("{} 사본", list.name);
        self.inputs[Field::NewId as usize].rebind(&self.ready.new_id_text, cx);
        self.inputs[Field::NewName as usize].rebind(&self.ready.new_name_text, cx);
        self.ready.duplicate_list = Some(ListDuplicate {
            list,
            preserve_selection: self.ready.selected_list != Some(index),
        });
        Some(false)
    }

    fn delete_list(&mut self, index: usize) -> Option<bool> {
        let list = self
            .ready
            .draft
            .lists
            .get(index)
            .filter(|list| list.id != UNIVERSAL_ID)?;
        self.ready.collapsed.remove(&list.id);
        *self.deleted_row = None;
        if change_rows(
            &mut self.ready.draft.lists,
            &mut self.ready.selected_list,
            RowAction::Delete(index),
        ) {
            reset_scroll(self.editor_scroll);
            self.ready.selected_entry = None;
            self.ready.selected_string = None;
            Some(true)
        } else {
            Some(false)
        }
    }

    fn change_lists(&mut self, action: RowAction) -> Option<bool> {
        self.ready.reorder = RowGroup::List;
        if let RowAction::Move(from, to) = action {
            shift_deleted_string(self.deleted_row, |place| {
                place.list = moved_index(place.list, from, to);
            });
        }
        if change_rows(
            &mut self.ready.draft.lists,
            &mut self.ready.selected_list,
            action,
        ) {
            reset_scroll(self.editor_scroll);
            self.ready.selected_entry = None;
            self.ready.selected_string = None;
            Some(true)
        } else {
            Some(false)
        }
    }

    fn change_entries(&mut self, action: RowAction) -> Option<bool> {
        self.ready.reorder = RowGroup::Entry;
        let mut selected = self.ready.selected_entry;
        if let RowAction::Move(from, to) = action {
            shift_deleted_string(self.deleted_row, |place| {
                if Some(place.list) == self.ready.selected_list {
                    place.entry = moved_index(place.entry, from, to);
                }
            });
        }
        let list = self.ready.list_mut()?;
        let changed = change_rows(&mut list.entries, &mut selected, action);
        self.ready.selected_entry = selected;
        if changed {
            self.ready.selected_string = None;
        }
        Some(changed)
    }

    fn change_strings(
        &mut self,
        action: RowAction,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        self.ready.reorder = RowGroup::String;
        let mut selected = self.ready.selected_string;
        let Some(EntryBody::Strings(strings)) = self.ready.entry_mut().map(|entry| &mut entry.body)
        else {
            return None;
        };
        if let RowAction::Delete(index) = action
            && (strings.len() <= 1 || index >= self.strings_ui.len())
        {
            return None;
        }
        let removed = match action {
            RowAction::Delete(index) => strings.get(index).cloned(),
            RowAction::Select(_) | RowAction::Move(..) => None,
        };
        change_rows(strings, &mut selected, action);
        let place = self.ready.selected_list.zip(self.ready.selected_entry);
        match action {
            RowAction::Move(from, to) => {
                shift_deleted_string(self.deleted_row, |deleted| {
                    if Some((deleted.list, deleted.entry)) == place {
                        deleted.index = moved_gap(deleted.index, from, to);
                    }
                });
                super::super::reorder::move_item(self.strings_ui, from, to);
            }
            RowAction::Delete(index) => {
                self.strings_ui.remove(index);
                if let (Some((list, entry)), Some(text)) = (place, removed) {
                    *self.deleted_row = Some(DeletedRow::search_string(list, entry, index, text));
                }
            }
            RowAction::Select(index) => {
                if let Some(field) = self
                    .strings_ui
                    .get(index)
                    .filter(|field| field.read_only.is_none())
                {
                    window.focus(&field.entity.read(cx).focus_handle(cx), cx);
                }
            }
        }
        self.ready.selected_string = selected;
        if matches!(action, RowAction::Select(index) if self.strings_ui.get(index).is_some_and(|field| field.read_only.is_some()))
        {
            window.focus(self.focus_handle, cx);
        }
        Some(false)
    }

    fn show_add_form(&mut self, adding: bool, cx: &mut Context<SettingsWindow>) -> Option<bool> {
        if adding && self.ready.adding_list {
            return None;
        }
        if adding && self.ready.has_add_draft() {
            self.ready.adding_list = true;
        } else {
            rebind_add(self.inputs, self.ready, adding, cx);
        }
        Some(false)
    }

    fn add_list(&mut self, cx: &mut Context<SettingsWindow>) -> Option<bool> {
        if !self.ready.adding_list || self.ready.new_list_id_error().is_some() {
            return None;
        }
        let (index, mut list, preserve_selection) = match self.ready.duplicate_list.take() {
            Some(ListDuplicate {
                list,
                preserve_selection,
            }) => (
                self.ready
                    .draft
                    .lists
                    .iter()
                    .position(|source| source.id == list.id)
                    .map_or(self.ready.draft.lists.len(), |index| index + 1),
                list,
                preserve_selection,
            ),
            None => (
                self.ready.draft.lists.len(),
                List {
                    enabled: true,
                    id: String::new(),
                    name: String::new(),
                    entries: Vec::new(),
                },
                false,
            ),
        };
        list.id = std::mem::take(&mut self.ready.new_id_text);
        list.name = std::mem::take(&mut self.ready.new_name_text);
        self.ready.draft.lists.insert(index, list);
        shift_deleted_string(self.deleted_row, |place| {
            place.list += usize::from(index <= place.list);
        });
        rebind_add(self.inputs, self.ready, false, cx);
        if preserve_selection {
            self.ready.selected_list = self
                .ready
                .selected_list
                .map(|selected| selected + usize::from(index <= selected));
            Some(false)
        } else {
            self.ready.selected_list = Some(index);
            self.ready.selected_entry = None;
            self.ready.selected_string = None;
            self.ready.reorder = RowGroup::List;
            reset_scroll(self.editor_scroll);
            Some(true)
        }
    }

    fn add_entry(
        &mut self,
        to: AddTo,
        kind: EntryKind,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        hide_add(self.inputs, self.ready, cx);
        let lists = &mut self.ready.draft.lists;
        let list_index = match to {
            AddTo::List(index) => index,
            AddTo::Universal => lists
                .iter()
                .position(|list| list.id == UNIVERSAL_ID)
                .unwrap_or_else(|| {
                    // 끝에 넣어 다른 목록의 번호와 파일 순서를 그대로 둔다.
                    lists.push(List {
                        id: UNIVERSAL_ID.into(),
                        name: "범용".into(),
                        enabled: true,
                        entries: Vec::new(),
                    });
                    lists.len() - 1
                }),
        };
        let list = lists.get_mut(list_index)?;
        let index = list.entries.len();
        let (name, body) = match kind {
            EntryKind::Strings => ("문자열 항목", EntryBody::Strings(vec![String::new()])),
            EntryKind::Number => (
                "숫자 항목",
                EntryBody::Template {
                    template: "{n}".into(),
                    n: NumberRange {
                        start: 1,
                        min: 1,
                        max: 10,
                    },
                },
            ),
        };
        list.entries.push(Entry {
            name: name.into(),
            body,
            when: Vec::new(),
        });
        self.ready.collapsed.remove(&list.id);
        self.ready.selected_list = Some(list_index);
        self.ready.selected_entry = Some(index);
        self.ready.selected_string =
            matches!((to, kind), (AddTo::Universal, EntryKind::Strings)).then_some(0);
        self.ready.reorder = RowGroup::Entry;
        reset_scroll(self.editor_scroll);
        Some(true)
    }

    fn delete_entry(&mut self, list_index: usize, index: usize) -> Option<bool> {
        *self.deleted_row = None;
        let list = self.ready.draft.lists.get_mut(list_index)?;
        if self.ready.selected_list == Some(list_index) {
            if change_rows(
                &mut list.entries,
                &mut self.ready.selected_entry,
                RowAction::Delete(index),
            ) {
                self.ready.selected_string = None;
                Some(true)
            } else {
                Some(false)
            }
        } else {
            if index < list.entries.len() {
                list.entries.remove(index);
            }
            Some(false)
        }
    }

    fn duplicate_entry(&mut self, list_index: usize, index: usize) -> Option<bool> {
        let list = self.ready.draft.lists.get_mut(list_index)?;
        let mut duplicate = list.entries.get(index).cloned()?;
        duplicate.name.push_str(" (복사)");
        list.entries.insert(index + 1, duplicate);
        shift_deleted_string(self.deleted_row, |place| {
            if place.list == list_index {
                place.entry += usize::from(place.entry > index);
            }
        });
        if self.ready.selected_list == Some(list_index) && self.ready.selected_entry == Some(index)
        {
            self.ready.selected_entry = Some(index + 1);
            self.ready.reorder = RowGroup::Entry;
            Some(true)
        } else {
            if self.ready.selected_list == Some(list_index) {
                self.ready.selected_entry = self
                    .ready
                    .selected_entry
                    .map(|selected| selected + usize::from(selected > index));
            }
            Some(false)
        }
    }

    fn add_string(
        &mut self,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        let entry = self.ready.entry_mut()?;
        let EntryBody::Strings(strings) = &mut entry.body else {
            return None;
        };
        let index = strings.len();
        strings.push(String::new());
        // 조건 묶음이 있으면 맨 아래로 내릴 때 새 입력칸이 화면 위로 밀려난다.
        if entry.when.is_empty() {
            self.editor_scroll.scroll_to_bottom();
        }
        self.ready.selected_string = Some(index);
        self.ready.reorder = RowGroup::String;
        let input = SearchInput::new(None, cx);
        window.focus(&input.entity.read(cx).focus_handle(cx), cx);
        self.strings_ui.push(input);
        Some(false)
    }

    fn add_condition(&mut self, cx: &mut Context<SettingsWindow>) -> Option<bool> {
        let entry = self.ready.entry_mut()?;
        entry.when.push(Condition::default());
        self.levels_ui
            .push([SearchInput::level("", cx), SearchInput::level("", cx)]);
        self.ready.picker = None;
        self.editor_scroll.scroll_to_bottom();
        Some(false)
    }

    fn delete_condition(
        &mut self,
        group: usize,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        let entry = self
            .ready
            .entry_mut()
            .filter(|entry| group < entry.when.len())?;
        entry.when.remove(group);
        let removed = self.levels_ui.remove(group);
        if removed
            .iter()
            .any(|field| field.entity.read(cx).focus_handle(cx).is_focused(window))
        {
            window.focus(self.focus_handle, cx);
        }
        self.ready.picker = self
            .ready
            .picker
            .filter(|picker| picker.row != removed[0].entity.entity_id());
        Some(false)
    }

    fn toggle_area(&mut self, group: usize, field: AreaField, area: usize) -> Option<bool> {
        let (Some(area), Some(condition)) = (
            self.names.areas.values().nth(area),
            self.ready.condition_mut(group),
        ) else {
            return None;
        };
        let names = field.names_mut(condition);
        let list = names.get_or_insert_default();
        if list.contains(&area.ko) {
            list.retain(|name| name != &area.ko);
        } else {
            list.push(area.ko.clone());
        }
        if list.is_empty() {
            *names = None;
        }
        Some(false)
    }

    fn remove_area(&mut self, group: usize, field: AreaField, index: usize) -> Option<bool> {
        let condition = self.ready.condition_mut(group)?;
        let names = field.names_mut(condition);
        if let Some(list) = names.as_mut().filter(|list| index < list.len()) {
            list.remove(index);
            if list.is_empty() {
                *names = None;
            }
        }
        Some(false)
    }

    fn toggle_picker(&mut self, group: Option<usize>) -> Option<bool> {
        reset_scroll(self.picker_scroll);
        self.ready.picker = group.and_then(|group| {
            let row = self.levels_ui.get(group)?[0].entity.entity_id();
            if self.ready.picker.is_some_and(|open| open.row == row) {
                return None;
            }
            let condition = self.ready.entry()?.when.get(group)?;
            Some(Picker {
                row,
                act: first_act(self.names, condition),
            })
        });
        Some(false)
    }

    fn pick_act(&mut self, act: u8) -> Option<bool> {
        if let Some(picker) = &mut self.ready.picker {
            picker.act = act;
            reset_scroll(self.picker_scroll);
        }
        Some(false)
    }

    fn step_level(
        &mut self,
        group: usize,
        bound: usize,
        delta: i8,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        let range = self
            .ready
            .entry()
            .and_then(|entry| entry.when.get(group))
            .map(|condition| condition.level)?;
        let current = range.and_then(|range| [range.min, range.max][bound]);
        let value = match current {
            Some(value) => value.saturating_add_signed(i32::from(delta)),
            None => range
                .and_then(|range| [range.max, range.min][bound])
                .unwrap_or(1),
        }
        .clamp(1, MAX_LEVEL);
        self.ready.set_level(group, bound, Some(value));
        let text = value.to_string();
        self.levels_ui[group][bound].rebind(&text, cx);
        Some(false)
    }

    fn revert(&mut self, cx: &mut Context<SettingsWindow>) -> Option<bool> {
        let restored_list = clamp_index(self.ready.selected_list, self.ready.opened.lists.len())
            .map(|index| self.ready.opened.lists[index].id.as_str());
        if self.ready.list().map(|list| list.id.as_str()) != restored_list {
            reset_scroll(self.editor_scroll);
        }
        self.ready.draft = (*self.ready.opened).clone();
        *self.deleted_row = None;
        rebind_add(self.inputs, self.ready, false, cx);
        Some(true)
    }
}

fn first_act(names: &Names, condition: &Condition) -> u8 {
    let acts = picker_acts(names);
    AreaField::Previous
        .names(condition)
        .iter()
        .find_map(|name| {
            names
                .areas
                .values()
                .find(|area| !area.is_town && &area.ko == name)
                .map(|area| area.act)
        })
        .or_else(|| acts.contains(&1).then_some(1))
        .or_else(|| acts.first().copied())
        .unwrap_or(1)
}

pub(super) fn picker_acts(names: &Names) -> Vec<u8> {
    let mut acts: Vec<u8> = names
        .areas
        .values()
        .filter(|area| !area.is_town)
        .map(|area| area.act)
        .collect();
    acts.sort_unstable();
    acts.dedup();
    acts
}
