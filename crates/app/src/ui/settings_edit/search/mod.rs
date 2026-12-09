mod render;

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use exile_core::search_strings::{
    DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, List, MAX_NEW_LIST_ID_CHARS, NumberRange,
    SearchStrings, new_list_id_error,
};
use gpui::{
    App, Context, Entity, Focusable as _, Point, ScrollHandle, Subscription, Task, Window,
    prelude::*,
};

use super::super::{SearchSaveResult, SettingsWindow, TextInput};
use crate::{
    omni::{CalibrationNeed, TemplateCache},
    ui::{settings_window::SettingsEvent, text_input::TextInputClipboard},
};

pub(in crate::ui::settings_window) struct SearchEdits {
    inputs: [SearchInput; 8],
    lists_scroll: ScrollHandle,
    editor_scroll: ScrollHandle,
    string_inputs: Vec<SearchInput>,
    pub(in crate::ui::settings_window) calibration_loaded: bool,
    pub(in crate::ui::settings_window) calibration:
        HashMap<String, (CalibrationNeed, Option<(u32, u32)>)>,
    game_connected: bool,
    calibration_hook_ready: bool,
    issues_scroll: ScrollHandle,
    path: Option<PathBuf>,
    state: LoadState,
    load_task: Option<Task<()>>,
}

#[derive(Clone, Copy)]
enum Field {
    NewId,
    NewName,
    ListName,
    EntryName,
    Value,
    Start,
    Min,
    Max,
}

const FIELDS: [Field; 8] = [
    Field::NewId,
    Field::NewName,
    Field::ListName,
    Field::EntryName,
    Field::Value,
    Field::Start,
    Field::Min,
    Field::Max,
];

impl Field {
    fn id(self) -> &'static str {
        match self {
            Self::NewId => "search-new-id",
            Self::NewName => "search-new-name",
            Self::ListName => "search-list-name",
            Self::EntryName => "search-entry-name",
            Self::Value => "search-value",
            Self::Start => "search-n-start",
            Self::Min => "search-n-min",
            Self::Max => "search-n-max",
        }
    }
}

struct SearchInput {
    entity: Entity<TextInput>,
    committed: String,
    read_only: Option<String>,
    composing: bool,
    _observer: Subscription,
}

impl SearchInput {
    fn new(key: Option<Field>, cx: &mut Context<SettingsWindow>) -> Self {
        let entity = cx.new(|cx| TextInput::new("", cx));
        let observer = cx.observe(&entity, move |view, entity, cx| {
            view.disarm_close(cx);
            let input = entity.read(cx);
            let composing = input.is_composing();
            let saving = view.search_saving(cx);
            let index = if key.is_none() {
                view.search
                    .string_inputs
                    .iter()
                    .position(|input| input.entity == entity)
            } else {
                None
            };
            let field = match (key, index) {
                (Some(key), _) => &mut view.search.inputs[key as usize],
                (None, Some(index)) => &mut view.search.string_inputs[index],
                _ => return,
            };
            let composition_changed =
                std::mem::replace(&mut field.composing, composing) != composing;
            let edited = !composing
                && !saving
                && field.read_only.is_none()
                && field.committed != input.text();
            if edited {
                field.committed = input.text().to_owned();
                if let LoadState::Ready(ready) = &mut view.search.state {
                    if let Some(key) = key {
                        ready.edit(key, input.text());
                    } else if let Some(index) = index
                        && let Some(EntryBody::Strings(strings)) =
                            ready.entry_mut().map(|entry| &mut entry.body)
                        && let Some(value) = strings.get_mut(index)
                    {
                        *value = input.text().to_owned();
                        ready.confirm_reload = false;
                        ready.confirm_overwrite = false;
                        ready.clear_status();
                    }
                }
            }
            if composition_changed
                && composing
                && let LoadState::Ready(ready) = &mut view.search.state
            {
                ready.confirm_reload = false;
                ready.confirm_overwrite = false;
            }
            if edited || composition_changed {
                cx.notify();
            }
        });
        Self {
            entity,
            committed: String::new(),
            read_only: None,
            composing: false,
            _observer: observer,
        }
    }

    fn rebind(&mut self, text: &str, cx: &mut Context<SettingsWindow>) {
        self.read_only = text.chars().any(char::is_control).then(|| text.to_owned());
        let display = if self.read_only.is_some() { "" } else { text };
        self.entity
            .update(cx, |input, cx| input.set_text(display, cx));
        self.committed = display.to_owned();
        self.composing = false;
    }
}

enum LoadState {
    Idle,
    Loading,
    Ready(Box<ReadyState>),
    Broken { message: String },
}

struct ReadyState {
    loaded: SearchStrings,
    draft: SearchStrings,
    disk: Option<Vec<u8>>,
    drops_comments: bool,
    selected_list: Option<usize>,
    selected_entry: Option<usize>,
    selected_string: Option<usize>,
    reorder: RowGroup,
    adding_list: bool,
    collapsed: HashSet<String>,
    duplicate_list: Option<List>,
    confirm_delete_entry: bool,
    new_id_text: String,
    new_name_text: String,
    confirm_delete_list: bool,
    confirm_reload: bool,
    confirm_overwrite: bool,
    n_text: [String; 3],
    saving: bool,
    status: Option<SearchStatus>,
    copy_error: bool,
    copy_task: Option<Task<()>>,
}

enum SearchStatus {
    Stale,
    Error(String),
    Saved,
}

impl ReadyState {
    fn new(loaded: SearchStrings, disk: Option<Vec<u8>>) -> Self {
        let drops_comments = disk
            .as_deref()
            .is_some_and(|bytes| bytes != loaded.to_toml().as_bytes());
        let mut ready = Self {
            draft: loaded.clone(),
            loaded,
            disk,
            drops_comments,
            selected_list: None,
            selected_entry: None,
            selected_string: None,
            reorder: RowGroup::default(),
            adding_list: false,
            collapsed: HashSet::new(),
            duplicate_list: None,
            confirm_delete_entry: false,
            new_id_text: String::new(),
            new_name_text: String::new(),
            confirm_delete_list: false,
            confirm_reload: false,
            confirm_overwrite: false,
            n_text: Default::default(),
            saving: false,
            status: None,
            copy_error: false,
            copy_task: None,
        };
        ready.clamp_selection();
        ready.selected_entry = ready
            .list()
            .and_then(|list| (!list.entries.is_empty()).then_some(0));
        ready.clamp_selection();
        ready
    }

    fn dirty(&self) -> bool {
        self.draft != self.loaded
    }

    fn invalid_number(&self, index: usize) -> bool {
        matches!(
            self.entry().map(|entry| &entry.body),
            Some(EntryBody::Template { .. })
        ) && self.n_text[index].parse::<i32>().is_err()
    }

    fn has_invalid_numbers(&self) -> bool {
        (0..self.n_text.len()).any(|index| self.invalid_number(index))
    }

    fn has_pending_discard(&self) -> bool {
        self.dirty()
            || self.has_invalid_numbers()
            || (self.adding_list
                && (!self.new_id_text.is_empty() || !self.new_name_text.is_empty()))
    }

    fn list(&self) -> Option<&List> {
        self.selected_list
            .and_then(|index| self.draft.lists.get(index))
    }

    fn entry(&self) -> Option<&Entry> {
        self.list()?.entries.get(self.selected_entry?)
    }

    fn copy_expression(&self) -> Option<String> {
        let entry = self.entry()?;
        let mut cursor = entry.first();
        match &entry.body {
            EntryBody::Strings(strings) => {
                cursor.index = self.selected_string?;
                strings.get(cursor.index)?;
            }
            EntryBody::Template { template, n } => {
                if template.matches("{n}").count() != 1 || !(n.min..=n.max).contains(&n.start) {
                    return None;
                }
            }
        }
        entry
            .render(cursor)
            .ok()
            .filter(|text| !text.is_empty() && !text.contains('\0'))
    }

    fn list_mut(&mut self) -> Option<&mut List> {
        self.draft.lists.get_mut(self.selected_list?)
    }

    fn entry_mut(&mut self) -> Option<&mut Entry> {
        let index = self.selected_entry?;
        self.list_mut()?.entries.get_mut(index)
    }

    fn clamp_selection(&mut self) {
        self.selected_list = clamp_index(self.selected_list, self.draft.lists.len());
        self.selected_entry = self.selected_entry.and_then(|selected| {
            clamp_index(
                Some(selected),
                self.list().map_or(0, |list| list.entries.len()),
            )
        });
        let string_count = match self.entry().map(|entry| &entry.body) {
            Some(EntryBody::Strings(strings)) => strings.len(),
            _ => 0,
        };
        self.selected_string = clamp_index(self.selected_string, string_count);
    }

    fn visible(&self, field: Field) -> bool {
        match field {
            Field::NewId | Field::NewName => self.adding_list,
            Field::ListName => !self.adding_list && self.entry().is_none() && self.list().is_some(),
            Field::EntryName => !self.adding_list && self.entry().is_some(),
            Field::Value => {
                !self.adding_list
                    && matches!(
                        self.entry().map(|entry| &entry.body),
                        Some(EntryBody::Template { .. })
                    )
            }
            Field::Start | Field::Min | Field::Max => {
                matches!(
                    self.entry().map(|entry| &entry.body),
                    Some(EntryBody::Template { .. })
                )
            }
        }
    }

    fn edit(&mut self, key: Field, text: &str) {
        self.confirm_reload = false;
        self.confirm_overwrite = false;
        match key {
            Field::NewId => self.new_id_text = text.to_owned(),
            Field::NewName => self.new_name_text = text.to_owned(),
            Field::ListName => {
                if let Some(list) = self.list_mut() {
                    list.name = text.to_owned();
                }
            }
            Field::EntryName => {
                if let Some(entry) = self.entry_mut() {
                    entry.name = text.to_owned();
                }
            }
            Field::Value => {
                if let Some(EntryBody::Template { template, .. }) =
                    self.entry_mut().map(|entry| &mut entry.body)
                {
                    *template = text.to_owned();
                }
            }
            Field::Start | Field::Min | Field::Max => {
                let index = key as usize - Field::Start as usize;
                self.n_text[index] = text.to_owned();
                if let (Ok(value), Some(EntryBody::Template { n, .. })) = (
                    text.parse::<i32>(),
                    self.entry_mut().map(|entry| &mut entry.body),
                ) {
                    let [start, min, max] = [&mut n.start, &mut n.min, &mut n.max];
                    *[start, min, max][index] = value;
                }
            }
        }
        self.clear_status();
    }

    fn clear_status(&mut self) {
        self.clear_copy_feedback();
        if !matches!(self.status, Some(SearchStatus::Stale)) {
            self.status = None;
        }
    }

    fn clear_copy_feedback(&mut self) {
        self.copy_error = false;
        self.copy_task = None;
    }
}

fn clamp_index(index: Option<usize>, len: usize) -> Option<usize> {
    len.checked_sub(1).map(|last| index.unwrap_or(0).min(last))
}

/// A reorderable row group; `Alt+↑/↓` moves the selected row of the last group used.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum RowGroup {
    List,
    #[default]
    Entry,
    String,
}

impl RowGroup {
    fn token(self) -> &'static str {
        match self {
            Self::List => "search-list",
            Self::Entry => "search-entry",
            Self::String => "search-string",
        }
    }

    fn wrap(self, action: RowAction) -> Action {
        match self {
            Self::List => Action::List(action),
            Self::Entry => Action::Entry(action),
            Self::String => Action::String(action),
        }
    }
}

#[derive(Clone, Copy)]
enum RowAction {
    Select(usize),
    Move(usize, usize),
    Delete(usize),
}

#[derive(Clone, Copy)]
enum Action {
    List(RowAction),
    Entry(RowAction),
    String(RowAction),
    Select(usize, Option<usize>),
    ToggleCollapsed(usize),
    MoveEntry(usize, usize, usize),
    ToggleEnabled,
    Calibrate(usize),
    DuplicateList,
    ConfirmEntryDelete(bool),
    AddForm(bool),
    AddList,
    ConfirmListDelete(bool),
    AddEntry(bool),
    DuplicateEntry,
    AddString,
    CopyExpression,
    Revert,
    Reload,
    Save,
    Overwrite,
}

impl Action {
    fn needs_valid_number(self) -> bool {
        !matches!(self, Self::Revert | Self::Reload)
    }
}

// Return whether the selected record itself changed, so reordering keeps its active text buffers.
fn change_rows<T>(rows: &mut Vec<T>, selected: &mut Option<usize>, action: RowAction) -> bool {
    match action {
        RowAction::Select(index) if index < rows.len() && *selected != Some(index) => {
            *selected = Some(index);
            true
        }
        RowAction::Move(from, to) if from < rows.len() && to < rows.len() => {
            let row = rows.remove(from);
            rows.insert(to, row);
            *selected = selected.map(|index| {
                if index == from {
                    to
                } else if from < index && index <= to {
                    index - 1
                } else if to <= index && index < from {
                    index + 1
                } else {
                    index
                }
            });
            false
        }
        RowAction::Delete(removed) if removed < rows.len() => {
            rows.remove(removed);
            let changed = *selected == Some(removed);
            *selected = clamp_index(
                selected.map(|index| index - usize::from(removed < index)),
                rows.len(),
            );
            changed
        }
        _ => false,
    }
}

impl SearchEdits {
    pub(in crate::ui::settings_window) fn new(cx: &mut Context<SettingsWindow>) -> Self {
        Self {
            inputs: FIELDS.map(|key| SearchInput::new(Some(key), cx)),
            lists_scroll: ScrollHandle::new(),
            editor_scroll: ScrollHandle::new(),
            string_inputs: Vec::new(),
            calibration_loaded: false,
            calibration: HashMap::new(),
            game_connected: false,
            calibration_hook_ready: false,
            issues_scroll: ScrollHandle::new(),
            path: None,
            state: LoadState::Idle,
            load_task: None,
        }
    }

    pub(in crate::ui::settings_window) fn inputs(
        &self,
    ) -> impl Iterator<Item = &Entity<TextInput>> {
        self.inputs
            .iter()
            .chain(&self.string_inputs)
            .map(|field| &field.entity)
    }

    fn saving(&self) -> bool {
        matches!(&self.state, LoadState::Ready(ready) if ready.saving)
    }

    pub(in crate::ui::settings_window) fn has_unsaved_changes(&self) -> bool {
        matches!(&self.state, LoadState::Ready(ready)
            if ready.has_pending_discard() || ready.saving)
    }

    fn has_number_parse_error(&self) -> bool {
        matches!(&self.state, LoadState::Ready(ready) if ready.has_invalid_numbers())
    }

    pub(in crate::ui::settings_window) fn enter(
        &mut self,
        path: PathBuf,
        saving: bool,
        cx: &mut Context<SettingsWindow>,
    ) {
        if let LoadState::Ready(ready) = &mut self.state {
            ready.clear_copy_feedback();
        }
        if self.path.as_ref() != Some(&path) {
            if saving {
                self.path = Some(path);
                self.state = LoadState::Loading;
            } else {
                self.load(path, cx);
            }
        }
    }

    fn load(&mut self, path: PathBuf, cx: &mut Context<SettingsWindow>) {
        reset_scroll(&self.editor_scroll);
        reset_scroll(&self.lists_scroll);
        self.string_inputs.clear();
        self.path = Some(path.clone());
        self.state = LoadState::Loading;
        let load = cx
            .background_executor()
            .spawn(async move { load_file(&path) });
        self.load_task = Some(cx.spawn(async move |view, cx| {
            let result = load.await;
            let _ = view.update(cx, |view, cx| {
                let search = &mut view.search;
                search.load_task = None;
                search.state = match result {
                    Ok(ready) => LoadState::Ready(Box::new(ready)),
                    Err(message) => LoadState::Broken { message },
                };
                if let LoadState::Ready(ready) = &mut search.state {
                    rebind_add(&mut search.inputs, ready, false, cx);
                    rebind_selection(&mut search.inputs, ready, Field::ListName, cx);
                    search.string_inputs = string_inputs(ready, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn save_finished(
        &mut self,
        result: &SearchSaveResult,
        cx: &mut Context<SettingsWindow>,
    ) {
        match &mut self.state {
            LoadState::Ready(ready) if ready.saving => {
                ready.saving = false;
                ready.status = Some(match result {
                    SearchSaveResult::Saved(bytes) => {
                        ready.loaded = ready.draft.clone();
                        ready.disk = Some(bytes.clone());
                        ready.drops_comments = false;
                        SearchStatus::Saved
                    }
                    SearchSaveResult::Stale => SearchStatus::Stale,
                    SearchSaveResult::Error(message) => SearchStatus::Error(message.clone()),
                });
                cx.notify();
            }
            LoadState::Loading if self.load_task.is_none() => {
                // A reopened window waits for the writer before reading its baseline.
                if let Some(path) = self.path.clone() {
                    self.load(path, cx);
                }
            }
            _ => {}
        }
    }
}

fn reset_scroll(scroll: &ScrollHandle) {
    scroll.set_offset(Point::default());
    // A reveal requested before this frame must not carry over to the next list.
    scroll.scroll_to_top_of_item(0);
}

fn read_disk(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn load_file(path: &Path) -> Result<ReadyState, String> {
    let disk = read_disk(path).map_err(|error| format!("검색 목록 읽기 실패: {error}"))?;
    let source = disk
        .as_deref()
        .map_or(Ok(DEFAULT_SEARCH_STRINGS_TOML), std::str::from_utf8)
        .map_err(|error| format!("검색 목록 UTF-8 읽기 실패: {error}"))?;
    let loaded = SearchStrings::parse(path, source).map_err(|diag| {
        let file = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        format!("{file}:{}:{} {}", diag.line, diag.column, diag.message)
    })?;
    Ok(ReadyState::new(loaded, disk))
}

fn rebind_add(
    inputs: &mut [SearchInput; 8],
    ready: &mut ReadyState,
    adding: bool,
    cx: &mut Context<SettingsWindow>,
) {
    ready.adding_list = adding;
    ready.duplicate_list = None;
    ready.new_id_text.clear();
    ready.new_name_text.clear();
    for key in [Field::NewId, Field::NewName] {
        inputs[key as usize].rebind("", cx);
    }
}

fn rebind_selection(
    inputs: &mut [SearchInput; 8],
    ready: &mut ReadyState,
    from: Field,
    cx: &mut Context<SettingsWindow>,
) {
    ready.confirm_delete_list = false;
    ready.confirm_delete_entry = false;
    if matches!(from, Field::ListName) {
        inputs[Field::ListName as usize].rebind(ready.list().map_or("", |list| &list.name), cx);
    }
    if matches!(from, Field::ListName | Field::EntryName) {
        inputs[Field::EntryName as usize].rebind(ready.entry().map_or("", |entry| &entry.name), cx);
        ready.n_text = match ready.entry().map(|entry| &entry.body) {
            Some(EntryBody::Template { n, .. }) => [n.start, n.min, n.max].map(|n| n.to_string()),
            _ => Default::default(),
        };
        for (key, text) in [Field::Start, Field::Min, Field::Max]
            .into_iter()
            .zip(&ready.n_text)
        {
            inputs[key as usize].rebind(text, cx);
        }
    }
    let value = match ready.entry().map(|entry| &entry.body) {
        Some(EntryBody::Template { template, .. }) => template,
        _ => "",
    };
    inputs[Field::Value as usize].rebind(value, cx);
}

fn string_inputs(ready: &ReadyState, cx: &mut Context<SettingsWindow>) -> Vec<SearchInput> {
    let Some(EntryBody::Strings(strings)) = ready.entry().map(|entry| &entry.body) else {
        return Vec::new();
    };
    strings
        .iter()
        .map(|text| {
            let mut field = SearchInput::new(None, cx);
            field.rebind(text, cx);
            field
        })
        .collect()
}

impl SettingsWindow {
    pub fn update_search_calibration(
        &mut self,
        saved: &SearchStrings,
        templates: &TemplateCache,
        connected: bool,
        keyboard_ready: bool,
        context: Option<&exile_core::detect::CaptureContext>,
        cx: &mut Context<Self>,
    ) {
        let statuses = saved
            .detect_lists()
            .map(|list| {
                let status = match context {
                    Some(context) => templates.calibration_need(&list.id, context),
                    None if templates.needs_calibration(&list.id, None) => {
                        CalibrationNeed::NotCalibrated
                    }
                    None => CalibrationNeed::Ready,
                };
                let size = (status == CalibrationNeed::Ready)
                    .then(|| context.map(|context| context.client_size))
                    .flatten();
                (list.id.clone(), (status, size))
            })
            .collect();
        if !self.search.calibration_loaded
            || self.search.game_connected != connected
            || self.search.calibration_hook_ready != keyboard_ready
            || self.search.calibration != statuses
        {
            self.search.calibration_loaded = true;
            self.search.calibration_hook_ready = keyboard_ready;
            self.search.game_connected = connected;
            self.search.calibration = statuses;
            cx.notify();
        }
    }

    pub(in crate::ui::settings_window) fn update_search_focus(
        &mut self,
        window: &Window,
        cx: &App,
    ) {
        if let Some(index) = self
            .search
            .string_inputs
            .iter()
            .position(|input| input.entity.read(cx).focus_handle(cx).is_focused(window))
            && let LoadState::Ready(ready) = &mut self.search.state
        {
            ready.selected_string = Some(index);
            ready.reorder = RowGroup::String;
        }
    }

    pub(in crate::ui::settings_window) fn search_enter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.search_blocked(cx) {
            return false;
        }
        let Some(index) = self
            .search
            .string_inputs
            .iter()
            .position(|input| input.entity.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        if let Some(input) = self.search.string_inputs[index + 1..]
            .iter()
            .find(|input| input.read_only.is_none())
        {
            window.focus(&input.entity.read(cx).focus_handle(cx), cx);
            cx.notify();
        } else {
            self.search_action(Action::AddString, window, cx);
        }
        true
    }
    pub fn search_input(&self, id: &str) -> Option<&Entity<TextInput>> {
        if let Some(index) = id
            .strip_prefix("search-string-input-")
            .and_then(|index| index.parse::<usize>().ok())
        {
            return self
                .search
                .string_inputs
                .get(index)
                .map(|field| &field.entity);
        }
        if id == Field::Value.id()
            && let LoadState::Ready(ready) = &self.search.state
            && let Some(field) = ready
                .selected_string
                .and_then(|index| self.search.string_inputs.get(index))
        {
            return Some(&field.entity);
        }
        FIELDS
            .into_iter()
            .find(|field| field.id() == id)
            .map(|field| &self.search.inputs[field as usize].entity)
    }

    pub fn search_load_error(&self) -> Option<&str> {
        match &self.search.state {
            LoadState::Broken { message } => Some(message),
            _ => None,
        }
    }

    pub fn rendered_text_input(&self) -> Option<&Entity<TextInput>> {
        self.rendered_text_input.as_ref()
    }

    fn search_saving(&self, cx: &App) -> bool {
        self.search.saving() || self.settings.read(cx).is_search_saving()
    }

    fn search_blocked(&self, cx: &App) -> bool {
        self.search_saving(cx) || self.any_composing(cx)
    }

    fn save_search(&mut self, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        if !ready.dirty() || ready.draft.issues().iter().any(|issue| !issue.warning) {
            return;
        }
        let expected = if overwrite {
            None
        } else {
            Some(ready.disk.clone())
        };
        if self.settings.update(cx, |settings, cx| {
            settings.submit_search_save(ready.draft.clone(), expected, cx)
        }) {
            self.pending_input_focus = None;
            window.focus(&self.focus_handle, cx);
            ready.saving = true;
            cx.notify();
        }
    }

    /// `Alt+↑/↓`: move the selected row of the active group.
    pub(in crate::ui::settings_window) fn search_reorder_key(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let LoadState::Ready(ready) = &self.search.state else {
            return;
        };
        let group = ready.reorder;
        let (selected, len) = match group {
            RowGroup::List => (ready.selected_list, ready.draft.lists.len()),
            RowGroup::Entry => (
                ready.selected_entry,
                ready.list().map_or(0, |list| list.entries.len()),
            ),
            RowGroup::String => (
                ready.selected_string,
                match ready.entry().map(|entry| &entry.body) {
                    Some(EntryBody::Strings(strings)) => strings.len(),
                    _ => 0,
                },
            ),
        };
        let Some(from) = selected else { return };
        let to = if down { from + 1 } else { from.wrapping_sub(1) };
        if to < len {
            self.search_action(group.wrap(RowAction::Move(from, to)), window, cx);
        }
    }

    fn search_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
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
            Action::Calibrate(index) => {
                if let LoadState::Ready(ready) = &self.search.state
                    && let Some(list) = ready.draft.lists.get(index)
                    && self.search.game_connected
                    && self.search.calibration_hook_ready
                    && list.enabled
                    && self.search.calibration.contains_key(&list.id)
                {
                    cx.emit(SettingsEvent::Calibrate {
                        list_id: list.id.clone(),
                    });
                }
                return;
            }
            Action::CopyExpression => {
                if let LoadState::Ready(ready) = &mut self.search.state
                    && let Some(text) = ready.copy_expression()
                {
                    let written = TextInputClipboard::copy_text(text, cx);
                    ready.copy_task = Some(cx.spawn(async move |view, cx| {
                        let failed = !written.await;
                        let _ = view.update(cx, |view, cx| {
                            if let LoadState::Ready(ready) = &mut view.search.state {
                                ready.copy_task = None;
                                ready.copy_error = failed;
                                cx.notify();
                            }
                        });
                    }));
                }
                return;
            }
            Action::Reload => {
                if let LoadState::Ready(ready) = &mut self.search.state
                    && !std::mem::take(&mut ready.confirm_reload)
                    && ready.has_pending_discard()
                {
                    ready.confirm_reload = true;
                    ready.confirm_delete_list = false;
                    ready.confirm_delete_entry = false;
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
                    ready.confirm_delete_list = false;
                    ready.confirm_delete_entry = false;
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        match action {
            Action::List(_) => ready.reorder = RowGroup::List,
            Action::Entry(_) => ready.reorder = RowGroup::Entry,
            Action::String(_) => ready.reorder = RowGroup::String,
            _ => {}
        }
        let inputs = &mut self.search.inputs;
        let strings_ui = &mut self.search.string_inputs;
        let editor_scroll = &self.search.editor_scroll;
        let tree_scroll = &self.search.lists_scroll;
        let rebind = match action {
            Action::Select(list, entry) => {
                let Some(record) = ready.draft.lists.get(list) else {
                    return;
                };
                if entry.is_some() {
                    ready.collapsed.remove(&record.id);
                }
                rebind_add(inputs, ready, false, cx);
                ready.reorder = if entry.is_some() {
                    RowGroup::Entry
                } else {
                    RowGroup::List
                };
                if ready.selected_list == Some(list) && ready.selected_entry == entry {
                    ready.confirm_delete_list = false;
                    ready.confirm_delete_entry = false;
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
                    && super::reorder::move_item(&mut record.entries, from, to)
                {
                    ready.selected_list = Some(list);
                    ready.selected_entry = Some(to);
                    ready.selected_string = None;
                    ready.reorder = RowGroup::Entry;
                    rebind_add(inputs, ready, false, cx);
                    reset_scroll(editor_scroll);
                    Some(Field::ListName)
                } else {
                    None
                }
            }
            Action::ToggleEnabled => {
                if let Some(list) = ready.list_mut() {
                    list.enabled = !list.enabled;
                }
                None
            }
            Action::DuplicateList => {
                let Some(list) = ready.list().cloned() else {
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
                ready.duplicate_list = Some(list);
                None
            }
            Action::ConfirmEntryDelete(confirm) => {
                ready.confirm_delete_entry = confirm;
                if confirm {
                    ready.confirm_delete_list = false;
                }
                None
            }
            Action::List(action) => {
                if let RowAction::Delete(index) = action
                    && (!ready.confirm_delete_list || ready.selected_list != Some(index))
                {
                    return;
                }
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
                if matches!(action, RowAction::Delete(_)) && !ready.confirm_delete_entry {
                    return;
                }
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
                        super::reorder::move_item(strings_ui, from, to);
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
                rebind_add(inputs, ready, adding, cx);
                None
            }
            Action::AddList => {
                if !ready.adding_list
                    || new_list_id_error(&ready.new_id_text, &ready.draft).is_some()
                {
                    return;
                }
                let (index, mut list) = match ready.duplicate_list.take() {
                    Some(list) => (
                        ready
                            .draft
                            .lists
                            .iter()
                            .position(|source| source.id == list.id)
                            .map_or(ready.draft.lists.len(), |index| index + 1),
                        list,
                    ),
                    None => (
                        ready.draft.lists.len(),
                        List {
                            enabled: true,
                            id: String::new(),
                            name: String::new(),
                            entries: Vec::new(),
                        },
                    ),
                };
                list.id = std::mem::take(&mut ready.new_id_text);
                list.name = std::mem::take(&mut ready.new_name_text);
                ready.selected_list = Some(index);
                ready.draft.lists.insert(index, list);
                ready.selected_entry = None;
                ready.selected_string = None;
                ready.reorder = RowGroup::List;
                reset_scroll(editor_scroll);
                rebind_add(inputs, ready, false, cx);
                Some(Field::ListName)
            }
            Action::ConfirmListDelete(confirm) => {
                ready.confirm_delete_list = confirm;
                if confirm {
                    ready.confirm_delete_entry = false;
                }
                None
            }
            Action::AddEntry(template) => {
                if ready.adding_list {
                    rebind_add(inputs, ready, false, cx);
                }
                let Some(list) = ready.list_mut() else { return };
                let id = list.id.clone();
                let index = list.entries.len();
                list.entries.push(if template {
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
                    }
                } else {
                    Entry {
                        name: "문자열 항목".into(),
                        body: EntryBody::Strings(vec![String::new()]),
                    }
                });
                ready.collapsed.remove(&id);
                ready.selected_entry = Some(index);
                ready.selected_string = None;
                ready.reorder = RowGroup::Entry;
                Some(Field::EntryName)
            }
            Action::DuplicateEntry => {
                let (Some(index), Some(mut duplicate)) =
                    (ready.selected_entry, ready.entry().cloned())
                else {
                    return;
                };
                let Some(list) = ready.list_mut() else { return };
                duplicate.name.push_str(" (복사)");
                list.entries.insert(index + 1, duplicate);
                ready.selected_entry = Some(index + 1);
                ready.reorder = RowGroup::Entry;
                Some(Field::EntryName)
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
            Action::Calibrate(_)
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
        ready.clamp_selection();
        if matches!(
            action,
            Action::AddEntry(_)
                | Action::DuplicateEntry
                | Action::Entry(RowAction::Move(..))
                | Action::Select(..)
                | Action::AddList
        ) && let Some(list) = ready.selected_list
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
                .any(|field| field.entity.read(cx).focus_handle(cx).is_focused(window));
            *strings_ui = string_inputs(ready, cx);
            if focused_string {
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use exile_core::{datapack::DataPack, game::Game, guide, settings::Settings};
    use gpui::TestAppContext;

    use super::*;
    use crate::ui::{
        SessionModel,
        settings_window::{SettingsSection, UiSettings},
        theme::Theme,
    };

    #[test]
    fn search_confirmation_actions_keep_only_one_prompt_armed() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            });
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search_strings.toml");
        let loaded = SearchStrings::parse(&path, DEFAULT_SEARCH_STRINGS_TOML).unwrap();
        let base = Settings::default();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
        let guide =
            guide::read_guide_files(&guide::guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = crate::slots::SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let session = app.new(|_| SessionModel {
            session: crate::session::Session::new(pack, guide, bank, &base).unwrap(),
            debug: Default::default(),
            force_redraw: false,
        });
        let settings =
            app.new(|_| UiSettings::new(base, dir.path().join("settings.toml"), path, |_| Ok(())));
        let handle = app.add_window(move |window, cx| {
            SettingsWindow::new(
                settings,
                session,
                Vec::new(),
                SettingsSection::Advanced,
                window,
                cx,
            )
        });

        handle
            .update(&mut app, |view, window, cx| {
                use Action::{ConfirmEntryDelete, ConfirmListDelete, Overwrite, Reload};

                let mut ready = ReadyState::new(loaded, None);
                ready.draft.lists[0].name.push_str(" (edited)");
                ready.status = Some(SearchStatus::Stale);
                view.search.state = LoadState::Ready(Box::new(ready));

                for (action, expected) in [
                    (ConfirmListDelete(true), [true, false, false, false]),
                    (ConfirmEntryDelete(true), [false, true, false, false]),
                    (ConfirmListDelete(true), [true, false, false, false]),
                    (ConfirmEntryDelete(true), [false, true, false, false]),
                    (Reload, [false, false, true, false]),
                    (ConfirmEntryDelete(true), [false, true, false, false]),
                    (Overwrite, [false, false, false, true]),
                ] {
                    view.search_action(action, window, cx);
                    let LoadState::Ready(ready) = &view.search.state else {
                        panic!("search editor left the ready state");
                    };
                    assert_eq!(
                        [
                            ready.confirm_delete_list,
                            ready.confirm_delete_entry,
                            ready.confirm_reload,
                            ready.confirm_overwrite,
                        ],
                        expected
                    );
                }
            })
            .unwrap();
    }
}
