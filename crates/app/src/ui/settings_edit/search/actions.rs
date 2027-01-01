use exile_core::search_strings::{
    Condition, Entry, EntryBody, List, MAX_NEW_LIST_ID_CHARS, NumberRange, UNIVERSAL_ID,
};
use gpui::{Context, FocusHandle, Focusable as _, Window};

use super::super::super::SettingsWindow;
use super::*;
use crate::ui::settings_window::{
    SettingsEvent,
    undo::{DeletedRow, moved_index, shift_deleted_search, shift_deleted_string},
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
            Action::CopyExpression(at) => {
                if let LoadState::Ready(ready) = &mut self.search.state
                    && let Some(text) = ready.copy_expression(at)
                {
                    ready.copy_feedback.clear();
                    ready.copied = Some(at);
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
            reveal: &self.search.reveal,
            page: &self.search.page,
            picker_scroll: &self.search.picker_scroll,
            pack: &pack,
            focus_handle: &self.focus_handle,
        };
        let rebind = match edit {
            Edit::Select(list, entry) => editor.select(list, entry, cx),
            Edit::Close => editor.close(),
            Edit::SetKind(kind) => editor.set_kind(kind),
            Edit::MoveEntry(list, from, to) => editor.move_other_entry(list, from, to, cx),
            Edit::ToggleEnabled(index) => editor.toggle_enabled(index),
            Edit::DuplicateList(index) => editor.duplicate_list(index, cx),
            Edit::DeleteList(index) => editor.change_lists(RowAction::Delete(index)),
            Edit::List(action) => {
                editor.ready.reorder = RowGroup::List;
                editor.change_lists(action)
            }
            Edit::Entry(action) => {
                editor.ready.reorder = RowGroup::Entry;
                editor.change_entries(action)
            }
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
            Edit::AddEntry(to) => editor.add_entry(to, cx),
            Edit::DeleteEntry(list_index, index) => editor.delete_entry(list_index, index),
            Edit::DuplicateEntry(list_index, index) => editor.duplicate_entry(list_index, index),
            Edit::AddString => editor.add_string(window, cx),
            Edit::AddCondition => editor.add_condition(cx),
            Edit::DeleteCondition(group, row) => editor.delete_condition(group, row, window, cx),
            Edit::ToggleArea(group, field, area) => editor.toggle_area(group, field, area),
            Edit::RemoveArea(group, field, index) => editor.remove_area(group, field, index),
            Edit::Picker(target) => editor.toggle_picker(target),
            Edit::PickerAct(act) => editor.pick_act(act),
            Edit::StepLevel(group, bound, delta) => editor.step_level(group, bound, delta, cx),
            Edit::Revert => editor.revert(cx),
        };
        let Some(rebind) = rebind else {
            return;
        };
        // 앞의 값은 자리로 찾으므로 줄의 자리를 바꿀 수 있는 편집 뒤에는 쓰지 않는다.
        if matches!(
            edit,
            Edit::List(RowAction::Move(..) | RowAction::Delete(_))
                | Edit::Entry(RowAction::Move(..) | RowAction::Delete(_))
                | Edit::MoveEntry(..)
                | Edit::DeleteList(_)
                | Edit::DeleteEntry(..)
                | Edit::DuplicateEntry(..)
                | Edit::AddList
                | Edit::Revert
        ) {
            editor.ready.swapped = None;
        }
        editor.ready.copy_feedback.clear();
        if !matches!(edit, Edit::AddList) || rebind {
            editor.ready.clamp_selection();
        }
        if matches!(edit, Edit::Select(..) | Edit::Entry(RowAction::Move(..)))
            || rebind
                && matches!(
                    edit,
                    Edit::AddEntry(..)
                        | Edit::DuplicateEntry(..)
                        | Edit::MoveEntry(..)
                        | Edit::AddList
                )
        {
            editor.reveal.set(Some(Reveal::Open));
        }
        if rebind {
            rebind_selection(editor.inputs, editor.ready, cx);
            let focused_string = editor
                .strings_ui
                .iter()
                .chain(editor.levels_ui.iter().flatten())
                .any(|field| field.entity.read(cx).focus_handle(cx).is_focused(window));
            *editor.strings_ui = string_inputs(editor.ready, editor.page, cx);
            *editor.levels_ui = level_inputs(editor.ready, cx);
            if matches!(edit, Edit::AddEntry(_))
                && let Some(input) = editor.strings_ui.first()
            {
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
    reveal: &'a Cell<Option<Reveal>>,
    page: &'a CaretScroll,
    picker_scroll: &'a ScrollHandle,
    pack: &'a DataPack,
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
        self.ready.draft.lists.get(list)?;
        hide_add(self.inputs, self.ready, cx);
        self.ready.reorder = if entry.is_some() {
            RowGroup::Entry
        } else {
            RowGroup::List
        };
        if self.ready.selected_list == Some(list) && self.ready.selected_entry == entry {
            self.reveal.set(Some(Reveal::Open));
            cx.notify();
            return None;
        }
        self.ready.selected_list = Some(list);
        self.ready.selected_entry = entry;
        self.ready.selected_string = None;
        Some(true)
    }

    fn close(&mut self) -> Option<bool> {
        self.ready.close();
        Some(true)
    }

    /// 문자열이 둘 이상이면 하나만 남길 수 없으므로 숫자로 바꾸지 않는다.
    fn set_kind(&mut self, kind: EntryKind) -> Option<bool> {
        let place = self.ready.selected_list.zip(self.ready.selected_entry)?;
        let swapped = self.ready.swapped.take();
        let body = &mut self.ready.entry_mut()?.body;
        let converted = match (&*body, kind) {
            (EntryBody::Strings(strings), EntryKind::Number) => {
                let mut filled = strings.iter().filter(|text| !text.is_empty());
                let template = filled.next().cloned().unwrap_or_else(|| "{n}".into());
                if filled.next().is_some() {
                    return None;
                }
                EntryBody::Template {
                    template,
                    n: NumberRange {
                        start: 1,
                        min: 1,
                        max: 10,
                    },
                }
            }
            (EntryBody::Template { template, n }, EntryKind::Strings) => EntryBody::Strings(vec![
                NumberTemplate::split(template)
                    .map_or_else(|_| template.clone(), |parts| parts.expand(n.start)),
            ]),
            (EntryBody::Strings(_), EntryKind::Strings)
            | (EntryBody::Template { .. }, EntryKind::Number) => return None,
        };
        let next = match swapped {
            Some((at, after, before)) if at == place && after == *body => before,
            _ => converted,
        };
        let before = std::mem::replace(body, next.clone());
        self.ready.swapped = Some((place, next, before));
        self.ready.selected_string = None;
        *self.deleted_row = None;
        Some(true)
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
            shift_deleted_search(self.deleted_row, |deleted_list, entry| {
                if *deleted_list == list {
                    *entry = moved_index(*entry, from, to);
                }
            });
            hide_add(self.inputs, self.ready, cx);
        }
        Some(false)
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
        self.reveal.set(Some(Reveal::AddList));
        self.ready.duplicate_list = Some(ListDuplicate {
            list,
            preserve_selection: self.ready.selected_list != Some(index),
        });
        Some(false)
    }

    fn change_lists(&mut self, action: RowAction) -> Option<bool> {
        if let RowAction::Delete(index) = action {
            self.ready
                .draft
                .lists
                .get(index)
                .filter(|list| list.id != UNIVERSAL_ID)?;
            *self.deleted_row = None;
        } else if let RowAction::Move(from, to) = action {
            shift_deleted_search(self.deleted_row, |list, _| {
                *list = moved_index(*list, from, to);
            });
        }
        let changed = change_rows(
            &mut self.ready.draft.lists,
            &mut self.ready.selected_list,
            action,
        );
        if changed && matches!(action, RowAction::Delete(_)) {
            self.ready.close();
        } else if changed {
            self.ready.selected_entry = None;
            self.ready.selected_string = None;
        }
        Some(changed)
    }

    fn change_entries(&mut self, action: RowAction) -> Option<bool> {
        let mut selected = self.ready.selected_entry;
        if let RowAction::Move(from, to) = action {
            shift_deleted_search(self.deleted_row, |list, entry| {
                if Some(*list) == self.ready.selected_list {
                    *entry = moved_index(*entry, from, to);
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
                shift_deleted_string(self.deleted_row, place, from, to);
                super::super::reorder::move_item(self.strings_ui, from, to);
            }
            RowAction::Delete(index) => {
                self.strings_ui.remove(index);
                if let (Some((list, entry)), Some(text)) = (place, removed) {
                    *self.deleted_row = Some(DeletedRow::search_string(list, entry, index, text));
                }
            }
            RowAction::Select(index) => {
                if let Some(field) = self.strings_ui.get(index) {
                    if field.read_only.is_some() {
                        window.focus(self.focus_handle, cx);
                    } else {
                        window.focus(&field.entity.read(cx).focus_handle(cx), cx);
                    }
                }
            }
        }
        self.ready.selected_string = selected;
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
        if adding {
            self.reveal.set(Some(Reveal::AddList));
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
        shift_deleted_search(self.deleted_row, |list, _| {
            *list += usize::from(index <= *list);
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
            Some(true)
        }
    }

    fn add_entry(&mut self, to: AddTo, cx: &mut Context<SettingsWindow>) -> Option<bool> {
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
        list.entries.push(Entry {
            name: "새 항목".into(),
            body: EntryBody::Strings(vec![String::new()]),
            when: Vec::new(),
        });
        self.ready.selected_list = Some(list_index);
        self.ready.selected_entry = Some(index);
        self.ready.selected_string = Some(0);
        self.ready.reorder = RowGroup::Entry;
        Some(true)
    }

    fn delete_entry(&mut self, list_index: usize, index: usize) -> Option<bool> {
        *self.deleted_row = None;
        if self.ready.selected_list == Some(list_index) {
            let changed = self.change_entries(RowAction::Delete(index))?;
            if changed {
                self.ready.close();
            }
            Some(changed)
        } else {
            let list = self.ready.draft.lists.get_mut(list_index)?;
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
        shift_deleted_search(self.deleted_row, |list, entry| {
            if *list == list_index {
                *entry += usize::from(*entry > index);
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
        self.reveal.set(Some(Reveal::String(index)));
        self.ready.selected_string = Some(index);
        self.ready.reorder = RowGroup::String;
        let input = SearchInput::expression(None, self.page, cx);
        window.focus(&input.entity.read(cx).focus_handle(cx), cx);
        self.strings_ui.push(input);
        Some(false)
    }

    fn add_condition(&mut self, cx: &mut Context<SettingsWindow>) -> Option<bool> {
        let entry = self.ready.entry_mut()?;
        self.reveal.set(Some(Reveal::Condition(entry.when.len())));
        entry.when.push(Condition::default());
        self.levels_ui
            .push([SearchInput::level("", cx), SearchInput::level("", cx)]);
        self.ready.picker = None;
        Some(false)
    }

    fn delete_condition(
        &mut self,
        group: usize,
        row: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Option<bool> {
        // 다시 그리기 전에는 다음 묶음이 같은 번호를 쓸 수 있다.
        self.levels_ui
            .get(group)
            .filter(|fields| fields[0].entity.entity_id() == row)?;
        let (list, entry) = self.ready.selected_list.zip(self.ready.selected_entry)?;
        let condition = self
            .ready
            .entry_mut()
            .filter(|entry| group < entry.when.len())?
            .when
            .remove(group);
        *self.deleted_row = (!condition.is_empty())
            .then(|| DeletedRow::search_condition(list, entry, group, condition));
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
            self.pack.names.areas.values().nth(area),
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

    fn toggle_picker(&mut self, target: Option<(usize, AreaField)>) -> Option<bool> {
        reset_scroll(self.picker_scroll);
        self.ready.picker = target.and_then(|(group, field)| {
            let row = self.levels_ui.get(group)?[0].entity.entity_id();
            if self
                .ready
                .picker
                .is_some_and(|open| open.row == row && open.field == field)
            {
                return None;
            }
            let condition = self.ready.entry()?.when.get(group)?;
            Some(Picker {
                row,
                field,
                act: ordered_areas(self.pack).first_act(condition),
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
        let list_id = |ready: &ReadyState| ready.list().map(|list| list.id.clone());
        let open = list_id(self.ready);
        self.ready.draft = (*self.ready.opened).clone();
        if list_id(self.ready) != open {
            self.ready.close();
        }
        *self.deleted_row = None;
        rebind_add(self.inputs, self.ready, false, cx);
        Some(true)
    }
}
