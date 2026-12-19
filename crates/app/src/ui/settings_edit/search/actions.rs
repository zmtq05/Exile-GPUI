use exile_core::{
    datapack::Names,
    search_strings::{
        Condition, Entry, EntryBody, List, MAX_NEW_LIST_ID_CHARS, NumberRange, UNIVERSAL_ID,
        new_list_id_error,
    },
};
use gpui::{Context, Focusable as _, Window};

use super::super::super::SettingsWindow;
use super::*;
use crate::ui::settings_window::SettingsEvent;

impl SettingsWindow {
    pub(super) fn search_button_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_saving(cx) || self.search.pending_button_action.is_some() {
            return;
        }
        if !self.any_composing(cx) {
            self.search_action(action, window, cx);
            return;
        }

        let action = Rc::new(action);
        let pending = Rc::downgrade(&action);
        self.search.pending_button_action = Some(action);
        self.pending_input_focus = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();

        // Frame callbacks run before drawing. Leave a frame for the root to draw without
        // a text handler and for Windows to finish the previous IME composition.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    let Some(action) = pending.upgrade() else {
                        return;
                    };
                    this.cancel_search_button_action();
                    if this.focus_handle.is_focused(window) {
                        this.search_action(*action, window, cx);
                    }
                    cx.notify();
                });
            });
        });
    }

    pub(in crate::ui::settings_window) fn search_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_blocked(cx)
            || (action.needs_valid_number() && self.search.has_number_parse_error())
        {
            return;
        }
        self.disarm_close(cx);
        if let LoadState::Ready(ready) = &mut self.search.state {
            let reload_disarmed =
                !matches!(action, Action::Reload) && std::mem::take(&mut ready.confirm_reload);
            let overwrite_disarmed = !matches!(action, Action::Overwrite)
                && std::mem::take(&mut ready.confirm_overwrite);
            if reload_disarmed || overwrite_disarmed {
                cx.notify();
            }
        }
        match action {
            Action::OpenMenu(target, position) => {
                self.open_menu(
                    crate::ui::settings_window::context_menu::MenuTarget::Search(target),
                    position,
                    window,
                    cx,
                );
                return;
            }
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
                return;
            }
            Action::CopyExpression => {
                if let LoadState::Ready(ready) = &mut self.search.state
                    && let Some(text) = ready.copy_expression()
                {
                    ready
                        .copy_feedback
                        .copy(text, cx, |view| match &mut view.search.state {
                            LoadState::Ready(ready) => Some(&mut ready.copy_feedback),
                            LoadState::Idle | LoadState::Loading | LoadState::Broken { .. } => None,
                        });
                }
                return;
            }
            Action::Reload => {
                if let LoadState::Ready(ready) = &mut self.search.state
                    && !std::mem::take(&mut ready.confirm_reload)
                    && ready.has_pending_discard()
                {
                    ready.confirm_reload = true;
                    cx.notify();
                    return;
                }
                if let Some(path) = self.search.path.clone() {
                    self.pending_input_focus = None;
                    window.focus(&self.focus_handle, cx);
                    self.search.load(path, cx);
                }
                return;
            }
            Action::Save => {
                self.save_search(false, window, cx);
                return;
            }
            Action::Overwrite => {
                let LoadState::Ready(ready) = &mut self.search.state else {
                    return;
                };
                if !matches!(ready.status, Some(SearchStatus::Stale)) {
                    return;
                }
                if std::mem::take(&mut ready.confirm_overwrite) {
                    self.save_search(true, window, cx);
                } else {
                    ready.confirm_overwrite = true;
                }
                cx.notify();
                return;
            }
            Action::List(_)
            | Action::Entry(_)
            | Action::String(_)
            | Action::Select(..)
            | Action::ToggleCollapsed(_)
            | Action::AddCondition
            | Action::DeleteCondition(_)
            | Action::ToggleArea(..)
            | Action::RemoveArea(..)
            | Action::Picker(_)
            | Action::PickerAct(_)
            | Action::StepLevel(..)
            | Action::MoveEntry(..)
            | Action::ToggleEnabled(_)
            | Action::DuplicateList(_)
            | Action::DeleteList(_)
            | Action::DeleteEntry(..)
            | Action::AddForm(_)
            | Action::AddList
            | Action::AddEntry(_)
            | Action::AddUniversalString
            | Action::DuplicateEntry(..)
            | Action::AddString
            | Action::Revert => {}
        }
        let pack = self.session.read(cx).session.pack().clone();
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        let inputs = &mut self.search.inputs;
        let strings_ui = &mut self.search.string_inputs;
        let levels_ui = &mut self.search.level_inputs;
        let editor_scroll = &self.search.editor_scroll;
        let tree_scroll = &self.search.lists_scroll;
        let add_universal = matches!(action, Action::AddUniversalString);
        let rebind = match action {
            Action::Select(list, entry) => {
                let Some(record) = ready.draft.lists.get(list) else {
                    return;
                };
                if entry.is_some() {
                    ready.collapsed.remove(&record.id);
                }
                hide_add(inputs, ready, cx);
                ready.reorder = if entry.is_some() {
                    RowGroup::Entry
                } else {
                    RowGroup::List
                };
                if ready.selected_list == Some(list) && ready.selected_entry == entry {
                    cx.notify();
                    return;
                }
                ready.selected_list = Some(list);
                ready.selected_entry = entry;
                ready.selected_string = None;
                reset_scroll(editor_scroll);
                Some(Field::ListName)
            }
            Action::ToggleCollapsed(index) => {
                let Some(list) = ready.draft.lists.get(index) else {
                    return;
                };
                if !ready.collapsed.remove(&list.id) {
                    ready.collapsed.insert(list.id.clone());
                }
                None
            }
            Action::MoveEntry(list, from, to) => {
                if ready.selected_list == Some(list) {
                    return self.search_action(
                        Action::Entry(RowAction::Move(from, to)),
                        window,
                        cx,
                    );
                }
                if let Some(record) = ready.draft.lists.get_mut(list)
                    && super::super::reorder::move_item(&mut record.entries, from, to)
                {
                    ready.selected_list = Some(list);
                    ready.selected_entry = Some(to);
                    ready.selected_string = None;
                    ready.reorder = RowGroup::Entry;
                    hide_add(inputs, ready, cx);
                    reset_scroll(editor_scroll);
                    Some(Field::ListName)
                } else {
                    None
                }
            }
            Action::ToggleEnabled(index) => {
                if let Some(list) = ready.draft.lists.get_mut(index) {
                    list.enabled = !list.enabled;
                }
                None
            }
            Action::DuplicateList(index) => {
                if ready.adding_list || ready.has_add_draft() {
                    return;
                }
                let Some(list) = ready.draft.lists.get(index).cloned() else {
                    return;
                };
                rebind_add(inputs, ready, true, cx);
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
                    if !ready
                        .draft
                        .lists
                        .iter()
                        .any(|list| list.id.eq_ignore_ascii_case(&id))
                    {
                        ready.new_id_text = id;
                        break;
                    }
                    suffix += 1;
                }
                ready.new_name_text = format!("{} 사본", list.name);
                inputs[Field::NewId as usize].rebind(&ready.new_id_text, cx);
                inputs[Field::NewName as usize].rebind(&ready.new_name_text, cx);
                ready.duplicate_list = Some(ListDuplicate {
                    list,
                    preserve_selection: ready.selected_list != Some(index),
                });
                None
            }
            Action::DeleteList(index) => {
                let Some(list) = ready
                    .draft
                    .lists
                    .get(index)
                    .filter(|list| list.id != UNIVERSAL_ID)
                else {
                    return;
                };
                ready.collapsed.remove(&list.id);
                if change_rows(
                    &mut ready.draft.lists,
                    &mut ready.selected_list,
                    RowAction::Delete(index),
                ) {
                    reset_scroll(editor_scroll);
                    ready.selected_entry = None;
                    ready.selected_string = None;
                    Some(Field::ListName)
                } else {
                    None
                }
            }
            Action::List(action) => {
                ready.reorder = RowGroup::List;
                if change_rows(&mut ready.draft.lists, &mut ready.selected_list, action) {
                    reset_scroll(editor_scroll);
                    ready.selected_entry = None;
                    ready.selected_string = None;
                    Some(Field::ListName)
                } else {
                    None
                }
            }
            Action::Entry(action) => {
                ready.reorder = RowGroup::Entry;
                let mut selected = ready.selected_entry;
                let Some(list) = ready.list_mut() else { return };
                let changed = change_rows(&mut list.entries, &mut selected, action);
                ready.selected_entry = selected;
                if changed {
                    ready.selected_string = None;
                }
                changed.then_some(Field::EntryName)
            }
            Action::String(action) => {
                ready.reorder = RowGroup::String;
                let mut selected = ready.selected_string;
                let Some(EntryBody::Strings(strings)) =
                    ready.entry_mut().map(|entry| &mut entry.body)
                else {
                    return;
                };
                if matches!(action, RowAction::Delete(_)) && strings.len() <= 1 {
                    return;
                }
                change_rows(strings, &mut selected, action);
                match action {
                    RowAction::Move(from, to) => {
                        super::super::reorder::move_item(strings_ui, from, to);
                    }
                    RowAction::Delete(index) => {
                        strings_ui.remove(index);
                    }
                    RowAction::Select(index) => {
                        if let Some(field) = strings_ui
                            .get(index)
                            .filter(|field| field.read_only.is_none())
                        {
                            window.focus(&field.entity.read(cx).focus_handle(cx), cx);
                        }
                    }
                }
                ready.selected_string = selected;
                if matches!(action, RowAction::Select(index) if strings_ui.get(index).is_some_and(|field| field.read_only.is_some()))
                {
                    window.focus(&self.focus_handle, cx);
                }
                None
            }
            Action::AddForm(adding) => {
                if adding && ready.adding_list {
                    return;
                }
                if adding && ready.has_add_draft() {
                    ready.adding_list = true;
                } else {
                    rebind_add(inputs, ready, adding, cx);
                }
                None
            }
            Action::AddList => {
                if !ready.adding_list
                    || new_list_id_error(&ready.new_id_text, &ready.draft).is_some()
                {
                    return;
                }
                let (index, mut list, preserve_selection) = match ready.duplicate_list.take() {
                    Some(ListDuplicate {
                        list,
                        preserve_selection,
                    }) => (
                        ready
                            .draft
                            .lists
                            .iter()
                            .position(|source| source.id == list.id)
                            .map_or(ready.draft.lists.len(), |index| index + 1),
                        list,
                        preserve_selection,
                    ),
                    None => (
                        ready.draft.lists.len(),
                        List {
                            enabled: true,
                            id: String::new(),
                            name: String::new(),
                            entries: Vec::new(),
                        },
                        false,
                    ),
                };
                list.id = std::mem::take(&mut ready.new_id_text);
                list.name = std::mem::take(&mut ready.new_name_text);
                ready.draft.lists.insert(index, list);
                rebind_add(inputs, ready, false, cx);
                if preserve_selection {
                    ready.selected_list = ready
                        .selected_list
                        .map(|selected| selected + usize::from(index <= selected));
                    None
                } else {
                    ready.selected_list = Some(index);
                    ready.selected_entry = None;
                    ready.selected_string = None;
                    ready.reorder = RowGroup::List;
                    reset_scroll(editor_scroll);
                    Some(Field::ListName)
                }
            }
            Action::AddEntry(_) | Action::AddUniversalString => {
                if ready.adding_list {
                    if add_universal {
                        return;
                    }
                    hide_add(inputs, ready, cx);
                }
                if add_universal {
                    let lists = &mut ready.draft.lists;
                    let index = lists
                        .iter()
                        .position(|list| list.id == UNIVERSAL_ID)
                        .unwrap_or_else(|| {
                            let index = lists.len();
                            lists.push(List {
                                id: UNIVERSAL_ID.into(),
                                name: "범용".into(),
                                enabled: true,
                                entries: Vec::new(),
                            });
                            index
                        });
                    ready.selected_list = Some(index);
                    reset_scroll(editor_scroll);
                }
                let Some(list) = ready.list_mut() else { return };
                let id = list.id.clone();
                let index = list.entries.len();
                list.entries
                    .push(if matches!(action, Action::AddEntry(true)) {
                        Entry {
                            name: "숫자 항목".into(),
                            body: EntryBody::Template {
                                template: "{n}".into(),
                                n: NumberRange {
                                    start: 1,
                                    min: 1,
                                    max: 10,
                                },
                            },
                            when: Vec::new(),
                        }
                    } else {
                        Entry {
                            name: "문자열 항목".into(),
                            body: EntryBody::Strings(vec![String::new()]),
                            when: Vec::new(),
                        }
                    });
                ready.collapsed.remove(&id);
                ready.selected_entry = Some(index);
                ready.selected_string = add_universal.then_some(0);
                ready.reorder = RowGroup::Entry;
                Some(Field::EntryName)
            }
            Action::DeleteEntry(list_index, index) => {
                let Some(list) = ready.draft.lists.get_mut(list_index) else {
                    return;
                };
                if ready.selected_list == Some(list_index) {
                    if change_rows(
                        &mut list.entries,
                        &mut ready.selected_entry,
                        RowAction::Delete(index),
                    ) {
                        ready.selected_string = None;
                        Some(Field::EntryName)
                    } else {
                        None
                    }
                } else {
                    if index < list.entries.len() {
                        list.entries.remove(index);
                    }
                    None
                }
            }
            Action::DuplicateEntry(list_index, index) => {
                let Some(list) = ready.draft.lists.get_mut(list_index) else {
                    return;
                };
                let Some(mut duplicate) = list.entries.get(index).cloned() else {
                    return;
                };
                duplicate.name.push_str(" (복사)");
                list.entries.insert(index + 1, duplicate);
                if ready.selected_list == Some(list_index) && ready.selected_entry == Some(index) {
                    ready.selected_entry = Some(index + 1);
                    ready.reorder = RowGroup::Entry;
                    Some(Field::EntryName)
                } else {
                    if ready.selected_list == Some(list_index) {
                        ready.selected_entry = ready
                            .selected_entry
                            .map(|selected| selected + usize::from(selected > index));
                    }
                    None
                }
            }
            Action::AddString => {
                let Some(EntryBody::Strings(strings)) =
                    ready.entry_mut().map(|entry| &mut entry.body)
                else {
                    return;
                };
                let index = strings.len();
                strings.push(String::new());
                ready.selected_string = Some(index);
                ready.reorder = RowGroup::String;
                let input = SearchInput::new(None, cx);
                window.focus(&input.entity.read(cx).focus_handle(cx), cx);
                strings_ui.push(input);
                editor_scroll.scroll_to_bottom();
                None
            }
            Action::AddCondition => {
                let Some(entry) = ready.entry_mut() else {
                    return;
                };
                entry.when.push(Condition::default());
                ready.level_text.push(Default::default());
                levels_ui.push([SearchInput::level("", cx), SearchInput::level("", cx)]);
                ready.picker = None;
                editor_scroll.scroll_to_bottom();
                None
            }
            Action::DeleteCondition(group) => {
                let Some(entry) = ready.entry_mut().filter(|entry| group < entry.when.len()) else {
                    return;
                };
                entry.when.remove(group);
                ready.level_text.remove(group);
                let removed = levels_ui.remove(group);
                if removed
                    .iter()
                    .any(|field| field.entity.read(cx).focus_handle(cx).is_focused(window))
                {
                    window.focus(&self.focus_handle, cx);
                }
                ready.picker = ready
                    .picker
                    .filter(|picker| picker.group != group)
                    .map(|picker| Picker {
                        group: picker.group - usize::from(picker.group > group),
                        ..picker
                    });
                None
            }
            Action::ToggleArea(group, field, area) => {
                let (Some(area), Some(condition)) = (
                    pack.names.areas.values().nth(area),
                    ready.condition_mut(group),
                ) else {
                    return;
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
                None
            }
            Action::RemoveArea(group, field, index) => {
                let Some(condition) = ready.condition_mut(group) else {
                    return;
                };
                let names = field.names_mut(condition);
                if let Some(list) = names.as_mut().filter(|list| index < list.len()) {
                    list.remove(index);
                    if list.is_empty() {
                        *names = None;
                    }
                }
                None
            }
            Action::Picker(group) => {
                ready.picker = group
                    .filter(|&group| ready.picker.is_none_or(|open| open.group != group))
                    .and_then(|group| {
                        let condition = ready.entry()?.when.get(group)?;
                        Some(Picker {
                            group,
                            act: first_act(&pack.names, condition),
                        })
                    });
                if let Some(picker) = ready.picker {
                    editor_scroll
                        .scroll_to_item(super::render::FIRST_CONDITION_CHILD + picker.group);
                }
                None
            }
            Action::PickerAct(act) => {
                if let Some(picker) = &mut ready.picker {
                    picker.act = act;
                }
                None
            }
            Action::StepLevel(group, bound, delta) => {
                let Some(range) = ready
                    .entry()
                    .and_then(|entry| entry.when.get(group))
                    .map(|condition| condition.level)
                else {
                    return;
                };
                let current = range.and_then(|range| [range.min, range.max][bound]);
                let value = match current {
                    Some(value) => value.saturating_add_signed(i32::from(delta)),
                    None => range
                        .and_then(|range| [range.max, range.min][bound])
                        .unwrap_or(1),
                }
                .clamp(1, MAX_LEVEL);
                ready.set_level(group, bound, Some(value));
                let text = value.to_string();
                levels_ui[group][bound].rebind(&text, cx);
                ready.level_text[group][bound] = text;
                None
            }
            Action::Revert => {
                let restored_list = clamp_index(ready.selected_list, ready.loaded.lists.len())
                    .map(|index| ready.loaded.lists[index].id.as_str());
                if ready.list().map(|list| list.id.as_str()) != restored_list {
                    reset_scroll(editor_scroll);
                }
                ready.draft = ready.loaded.clone();
                rebind_add(inputs, ready, false, cx);
                Some(Field::ListName)
            }
            Action::OpenMenu(..)
            | Action::Calibrate(_)
            | Action::TestCalibration(_)
            | Action::CopyExpression
            | Action::Save
            | Action::Reload
            | Action::Overwrite => {
                unreachable!()
            }
        };
        ready.clear_status();
        if matches!(action, Action::AddForm(_)) || rebind.is_some() {
            self.pending_input_focus = None;
        }
        if !matches!(action, Action::AddList) || rebind.is_some() {
            ready.clamp_selection();
        }
        if matches!(
            action,
            Action::AddEntry(_)
                | Action::AddUniversalString
                | Action::DuplicateEntry(..)
                | Action::Entry(RowAction::Move(..))
                | Action::Select(..)
                | Action::AddList
        ) && (!matches!(action, Action::DuplicateEntry(..) | Action::AddList)
            || rebind.is_some())
            && let Some(list) = ready.selected_list
        {
            let row = ready.draft.lists[..list]
                .iter()
                .map(|list| {
                    1 + if ready.collapsed.contains(&list.id) {
                        0
                    } else {
                        list.entries.len()
                    }
                })
                .sum::<usize>();
            tree_scroll.scroll_to_item(row + ready.selected_entry.map_or(0, |entry| entry + 1));
        }
        if let Some(field) = rebind {
            rebind_selection(inputs, ready, field, cx);
            let focused_string = strings_ui
                .iter()
                .chain(levels_ui.iter().flatten())
                .any(|field| field.entity.read(cx).focus_handle(cx).is_focused(window));
            *strings_ui = string_inputs(ready, cx);
            *levels_ui = level_inputs(ready, cx);
            if add_universal && let Some(input) = strings_ui.first() {
                window.focus(&input.entity.read(cx).focus_handle(cx), cx);
            } else if focused_string {
                window.focus(&self.focus_handle, cx);
            }
        }
        if FIELDS.into_iter().any(|field| {
            (!ready.visible(field) || inputs[field as usize].read_only.is_some())
                && inputs[field as usize]
                    .entity
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
        }) {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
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
