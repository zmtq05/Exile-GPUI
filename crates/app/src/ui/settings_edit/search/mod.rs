mod actions;
mod render;

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
};

use exile_core::{
    datapack::Names,
    search_strings::{
        Condition, DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, LevelRange, List, SearchStrings,
    },
};
use gpui::{
    App, Context, Entity, Focusable as _, Point, ScrollHandle, Subscription, Task, Window,
    prelude::*,
};

use super::super::{
    CalibrationTestResult, SearchSaveResult, SettingsWindow, TextInput, TextInputEvent,
};
use crate::omni::{CalibrationNeed, TemplateCache};

pub(in crate::ui::settings_window) struct SearchEdits {
    inputs: [SearchInput; 8],
    lists_scroll: ScrollHandle,
    editor_scroll: ScrollHandle,
    string_inputs: Vec<SearchInput>,
    /// `[min, max]` level inputs of each condition group of the selected entry.
    level_inputs: Vec<[SearchInput; 2]>,
    pub(in crate::ui::settings_window) calibration_loaded: bool,
    pub(in crate::ui::settings_window) calibration:
        HashMap<String, (CalibrationNeed, Option<(u32, u32)>)>,
    game_connected: bool,
    calibration_hook_ready: bool,
    /// 마지막 보정 테스트의 목록 ID와 결과. 보정 상태가 바뀌면 지운다.
    calibration_test: Option<(String, CalibrationTestResult)>,
    issues_scroll: ScrollHandle,
    path: Option<PathBuf>,
    state: LoadState,
    pending_button_action: Option<Rc<Action>>,
    load_task: Option<Task<()>>,
    _add_list_submit: [Subscription; 2],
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
        Self::with_input(key, false, cx)
    }

    fn level(text: &str, cx: &mut Context<SettingsWindow>) -> Self {
        let mut field = Self::with_input(None, true, cx);
        field.rebind(text, cx);
        field
    }

    fn with_input(key: Option<Field>, stepper: bool, cx: &mut Context<SettingsWindow>) -> Self {
        let entity = cx.new(|cx| TextInput::new("", cx).with_stepper_style(stepper));
        let observer = cx.observe(&entity, move |view, entity, cx| {
            view.disarm_close(cx);
            let input = entity.read(cx);
            let composing = input.is_composing();
            let saving = view.search_saving(cx);
            let search = &mut view.search;
            let slot = match key {
                Some(key) => Slot::Field(key),
                None => {
                    if let Some(index) = search
                        .string_inputs
                        .iter()
                        .position(|input| input.entity == entity)
                    {
                        Slot::String(index)
                    } else if let Some((group, bound)) = search
                        .level_inputs
                        .iter()
                        .enumerate()
                        .find_map(|(group, pair)| {
                            pair.iter()
                                .position(|input| input.entity == entity)
                                .map(|bound| (group, bound))
                        })
                    {
                        Slot::Level(group, bound)
                    } else {
                        return;
                    }
                }
            };
            let field = match slot {
                Slot::Field(key) => &mut search.inputs[key as usize],
                Slot::String(index) => &mut search.string_inputs[index],
                Slot::Level(group, bound) => &mut search.level_inputs[group][bound],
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
                    match slot {
                        Slot::Field(key) => ready.edit(key, input.text()),
                        Slot::String(index) => {
                            if let Some(EntryBody::Strings(strings)) =
                                ready.entry_mut().map(|entry| &mut entry.body)
                                && let Some(value) = strings.get_mut(index)
                            {
                                *value = input.text().to_owned();
                                ready.confirm_reload = false;
                                ready.confirm_overwrite = false;
                                ready.clear_status();
                            }
                        }
                        Slot::Level(group, bound) => ready.edit_level(group, bound, input.text()),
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

#[derive(Clone, Copy)]
enum Slot {
    Field(Field),
    String(usize),
    Level(usize, usize),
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
    /// Raw `[min, max]` level text of each condition group of the selected entry.
    level_text: Vec<[String; 2]>,
    picker: Option<Picker>,
    saving: bool,
    status: Option<SearchStatus>,
    copy_feedback: Option<CopyFeedback>,
    copy_task: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyFeedback {
    Copied,
    Failed,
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
            level_text: Vec::new(),
            picker: None,
            saving: false,
            status: None,
            copy_feedback: None,
            copy_task: None,
        };
        ready.clamp_selection();
        ready.selected_entry = ready
            .list()
            .and_then(|list| (!list.entries.is_empty()).then_some(0));
        ready.clamp_selection();
        ready.level_text = ready.entry().map(level_texts).unwrap_or_default();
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

    fn invalid_level(&self, group: usize, bound: usize) -> bool {
        self.level_text
            .get(group)
            .is_some_and(|text| parse_level(&text[bound]).is_err())
    }

    fn invalid_levels(&self) -> usize {
        (0..self.level_text.len())
            .flat_map(|group| [(group, 0), (group, 1)])
            .filter(|&(group, bound)| self.invalid_level(group, bound))
            .count()
    }

    fn has_invalid_numbers(&self) -> bool {
        (0..self.n_text.len()).any(|index| self.invalid_number(index)) || self.invalid_levels() > 0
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
            .filter(|text| !text.trim().is_empty() && !text.contains('\0'))
    }

    fn list_mut(&mut self) -> Option<&mut List> {
        self.draft.lists.get_mut(self.selected_list?)
    }

    fn entry_mut(&mut self) -> Option<&mut Entry> {
        let index = self.selected_entry?;
        self.list_mut()?.entries.get_mut(index)
    }

    fn condition_mut(&mut self, group: usize) -> Option<&mut Condition> {
        self.entry_mut()?.when.get_mut(group)
    }

    fn edit_level(&mut self, group: usize, bound: usize, text: &str) {
        self.confirm_reload = false;
        self.confirm_overwrite = false;
        if let Some(texts) = self.level_text.get_mut(group) {
            texts[bound] = text.to_owned();
        }
        if let Ok(value) = parse_level(text) {
            self.set_level(group, bound, value);
        }
        self.clear_status();
    }

    /// Set one bound; a range with neither bound is no level condition at all.
    fn set_level(&mut self, group: usize, bound: usize, value: Option<u32>) {
        let Some(condition) = self.condition_mut(group) else {
            return;
        };
        let mut range = condition.level.unwrap_or(LevelRange {
            min: None,
            max: None,
        });
        *[&mut range.min, &mut range.max][bound] = value;
        condition.level = (range.min.is_some() || range.max.is_some()).then_some(range);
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
        let groups = self.entry().map_or(0, |entry| entry.when.len());
        self.picker = self.picker.filter(|picker| picker.group < groups);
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
        self.copy_feedback = None;
        self.copy_task = None;
    }
}

/// The open area picker of one condition group's `previous` names.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Picker {
    group: usize,
    act: u8,
}

pub(super) const MAX_LEVEL: u32 = 100;

/// Empty text is no bound; anything else must be a whole level.
fn parse_level(text: &str) -> Result<Option<u32>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(|_| ())
}

fn level_texts(entry: &Entry) -> Vec<[String; 2]> {
    entry
        .when
        .iter()
        .map(|condition| {
            let range = condition.level;
            [
                range.and_then(|range| range.min),
                range.and_then(|range| range.max),
            ]
            .map(|bound| bound.map_or_else(String::new, |bound| bound.to_string()))
        })
        .collect()
}

/// Which name list of a condition group an area chip edits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AreaField {
    Town,
    Previous,
}

impl AreaField {
    fn token(self) -> &'static str {
        match self {
            Self::Town => "town",
            Self::Previous => "previous",
        }
    }

    fn names(self, condition: &Condition) -> &[String] {
        match self {
            Self::Town => condition.town.as_deref(),
            Self::Previous => condition.previous.as_deref(),
        }
        .unwrap_or_default()
    }

    fn names_mut(self, condition: &mut Condition) -> &mut Option<Vec<String>> {
        match self {
            Self::Town => &mut condition.town,
            Self::Previous => &mut condition.previous,
        }
    }
}

/// Pack areas in campaign order: act, then area level, then the numbers inside the area id.
/// The index is the area's position in `names.areas`, which actions use to name it.
fn ordered_areas(names: &Names) -> Vec<(usize, &exile_core::datapack::AreaEntry)> {
    fn id_key(id: &str) -> Vec<(u32, &str)> {
        id.split('_')
            .map(|part| {
                let digits =
                    part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                (part[..digits].parse().unwrap_or(u32::MAX), &part[digits..])
            })
            .collect()
    }
    let mut areas: Vec<_> = names.areas.iter().enumerate().collect();
    areas.sort_by_cached_key(|(_, (id, area))| {
        (
            area.act,
            area.level.unwrap_or(u32::MAX),
            id_key(id.as_str()),
        )
    });
    areas
        .into_iter()
        .map(|(index, (_, area))| (index, area))
        .collect()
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
    AddCondition,
    DeleteCondition(usize),
    /// Toggle the area at this `names.areas` position in a group's town or previous names.
    ToggleArea(usize, AreaField, usize),
    /// Remove the name at this position, including names the pack does not know.
    RemoveArea(usize, AreaField, usize),
    Picker(Option<usize>),
    PickerAct(u8),
    StepLevel(usize, usize, i8),
    MoveEntry(usize, usize, usize),
    ToggleEnabled,
    Calibrate(usize),
    TestCalibration(usize),
    DuplicateList,
    ConfirmEntryDelete(bool),
    AddForm(bool),
    AddList,
    ConfirmListDelete(bool),
    AddEntry(bool),
    AddUniversalString,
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
    pub(in crate::ui::settings_window) fn new(
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let inputs = FIELDS.map(|key| SearchInput::new(Some(key), cx));
        // Enter in the new list form adds the list, like its add button.
        let add_list_submit = [Field::NewId, Field::NewName].map(|key| {
            cx.subscribe_in(
                &inputs[key as usize].entity,
                window,
                |view, _, event, window, cx| match event {
                    TextInputEvent::Submit => view.search_action(Action::AddList, window, cx),
                },
            )
        });
        Self {
            inputs,
            lists_scroll: ScrollHandle::new(),
            editor_scroll: ScrollHandle::new(),
            string_inputs: Vec::new(),
            level_inputs: Vec::new(),
            calibration_loaded: false,
            calibration: HashMap::new(),
            game_connected: false,
            calibration_hook_ready: false,
            calibration_test: None,
            issues_scroll: ScrollHandle::new(),
            path: None,
            state: LoadState::Idle,
            pending_button_action: None,
            load_task: None,
            _add_list_submit: add_list_submit,
        }
    }

    pub(in crate::ui::settings_window) fn inputs(
        &self,
    ) -> impl Iterator<Item = &Entity<TextInput>> {
        self.inputs
            .iter()
            .chain(&self.string_inputs)
            .chain(self.level_inputs.iter().flatten())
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
        self.level_inputs.clear();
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
                    search.level_inputs = level_inputs(ready, cx);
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
        ready.picker = None;
        ready.level_text = ready.entry().map(level_texts).unwrap_or_default();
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

fn level_inputs(ready: &ReadyState, cx: &mut Context<SettingsWindow>) -> Vec<[SearchInput; 2]> {
    ready
        .level_text
        .iter()
        .map(|[min, max]| [SearchInput::level(min, cx), SearchInput::level(max, cx)])
        .collect()
}

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn cancel_search_button_action(&mut self) {
        self.search.pending_button_action = None;
    }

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
            if self.search.calibration != statuses {
                self.search.calibration_test = None;
            }
            self.search.calibration = statuses;
            cx.notify();
        }
    }

    pub fn set_calibration_test(
        &mut self,
        list_id: String,
        result: CalibrationTestResult,
        cx: &mut Context<Self>,
    ) {
        self.search.calibration_test = Some((list_id, result));
        cx.notify();
    }

    /// The calibration images changed, so the last test no longer describes them.
    pub fn clear_calibration_test(&mut self, cx: &mut Context<Self>) {
        if self.search.calibration_test.take().is_some() {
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
            if ready.selected_string != Some(index) {
                ready.clear_copy_feedback();
            }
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
        if let Some(rest) = id.strip_prefix("search-level-")
            && let Some((group, bound)) = rest.split_once('-')
        {
            let bound = ["min", "max"].iter().position(|name| *name == bound)?;
            return self
                .search
                .level_inputs
                .get(group.parse::<usize>().ok()?)
                .map(|pair| &pair[bound].entity);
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
        self.search_saving(cx)
            || self.search.pending_button_action.is_some()
            || self.any_composing(cx)
    }

    fn save_search(&mut self, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        if !ready.dirty() || ready.draft.issues(None).iter().any(|issue| !issue.warning) {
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

    /// Open the area picker of a condition group's previous names on one act's tab.
    pub fn open_search_area_picker(
        &mut self,
        group: usize,
        act: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_action(Action::Picker(Some(group)), window, cx);
        self.search_action(Action::PickerAct(act), window, cx);
    }

    /// Show the editor of the list at `index` instead of one of its entries.
    pub fn select_search_list(&mut self, index: usize, cx: &mut Context<Self>) {
        if let LoadState::Ready(ready) = &mut self.search.state
            && index < ready.draft.lists.len()
        {
            ready.selected_list = Some(index);
            ready.selected_entry = None;
            ready.selected_string = None;
            cx.notify();
        }
    }

    /// Close an open area picker; returns whether one was open.
    pub(in crate::ui::settings_window) fn close_search_picker(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if let LoadState::Ready(ready) = &mut self.search.state
            && ready.picker.take().is_some()
        {
            cx.notify();
            return true;
        }
        false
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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use exile_core::{datapack::DataPack, game::Game, guide, settings::Settings};
    use gpui::TestAppContext;

    use super::*;
    use crate::ui::{
        SessionModel,
        settings_window::{SettingsSection, SettingsStore},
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
        let settings = app
            .new(|_| SettingsStore::new(base, dir.path().join("settings.toml"), path, |_| Ok(())));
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
