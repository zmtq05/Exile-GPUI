mod actions;
mod render;
pub(in crate::ui::settings_window) use render::SearchPageNotice;

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
    rc::Rc,
    sync::Arc,
};

use exile_core::{
    datapack::{AreaEntry, DataPack},
    detect::CaptureContext,
    game::Game,
    search_strings::{
        Condition, Cursor, Entry, EntryBody, LevelRange, List, NumberTemplate, SearchStrings,
        UNIVERSAL_ID, default_toml, new_list_id_error,
    },
};
use gpui::{
    App, Context, Entity, Focusable as _, Point, ScrollHandle, Subscription, Task, Window,
    prelude::*,
};

use super::super::{
    CalibrationTestResult, FailedSearch, SearchSaveResult, SettingsStore, SettingsWindow,
    TextInput, TextInputEvent, persistence::SearchSaveMode, undo::moved_index,
};
use crate::dirs::AppDirs;
use crate::omni::{CalibrationNeed, CalibrationTarget, TemplateCache};
use crate::ui::text_input::CaretScroll;

pub(in crate::ui::settings_window) struct SearchEdits {
    inputs: [SearchInput; 8],
    page: CaretScroll,
    /// 다음에 그릴 때 화면 안으로 들일 줄.
    reveal: Rc<Cell<Option<Reveal>>>,
    string_inputs: Vec<SearchInput>,
    level_inputs: Vec<[SearchInput; 2]>,
    pub(in crate::ui::settings_window) calibration_loaded: bool,
    pub(in crate::ui::settings_window) calibration:
        HashMap<String, (CalibrationNeed, Option<(u32, u32)>)>,
    pub(super) game_connected: bool,
    pub(super) calibration_hook_ready: bool,
    calibration_context: Option<CaptureContext>,
    calibration_test: Option<(String, CalibrationTestResult)>,
    picker_scroll: ScrollHandle,
    #[cfg(test)]
    pub(in crate::ui::settings_window) loads: usize,
    state: LoadState,
    /// 다시 읽은 뒤에 펼칠 목록과 항목.
    reopen: Option<(String, Option<usize>)>,
    _add_list_submit: [Subscription; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reveal {
    Open,
    String(usize),
    Condition(usize),
    AddList,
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
    fn invalid_level(&self) -> bool {
        parse_level(&self.committed).is_err()
    }

    fn invalid_number(&self) -> bool {
        self.committed.parse::<i32>().is_err()
    }

    fn new(key: Option<Field>, cx: &mut Context<SettingsWindow>) -> Self {
        Self::with_input(key, false, |input| input, cx)
    }

    /// 긴 정규식을 접어 모두 보이는 칸.
    fn expression(
        key: Option<Field>,
        page: &CaretScroll,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        Self::with_input(key, false, |input| input.wrapped(page.clone()), cx)
    }

    fn level(text: &str, cx: &mut Context<SettingsWindow>) -> Self {
        let mut field = Self::with_input(None, true, |input| input, cx);
        field.rebind(text, cx);
        field
    }

    fn with_input(
        key: Option<Field>,
        stepper: bool,
        style: impl FnOnce(TextInput) -> TextInput,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let entity = cx.new(|cx| style(TextInput::new("", cx).with_stepper_style(stepper)));
        let observer = cx.observe(&entity, move |view, entity, cx| {
            view.disarm_close(cx);
            let input = entity.read(cx);
            let composing = input.is_composing();
            let search_busy = view.search_busy(cx);
            let search = &mut view.search;
            let LoadState::Ready(ready) = &mut search.state else {
                return;
            };
            let (field, index) = if let Some(key) = key {
                (&mut search.inputs[key as usize], 0)
            } else {
                let rows = if stepper {
                    search.level_inputs.as_flattened_mut()
                } else {
                    &mut search.string_inputs[..]
                };
                let Some((index, field)) = rows
                    .iter_mut()
                    .enumerate()
                    .find(|(_, field)| field.entity == entity)
                else {
                    return;
                };
                (field, index)
            };
            let composition_changed =
                std::mem::replace(&mut field.composing, composing) != composing;
            let edited =
                !search_busy && field.read_only.is_none() && field.committed != input.text();
            if edited {
                field.committed = input.text().to_owned();
                if let Some(key) = key {
                    ready.edit(key, input.text());
                } else if stepper {
                    if let Ok(value) = parse_level(input.text()) {
                        ready.set_level(index / 2, index % 2, value);
                    }
                } else if let Some(EntryBody::Strings(strings)) =
                    ready.entry_mut().map(|entry| &mut entry.body)
                    && let Some(value) = strings.get_mut(index)
                {
                    input.text().clone_into(value);
                }
                ready.typing = true;
                ready.copy_feedback.clear();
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
    Loading(Option<Task<()>>),
    Ready(Box<ReadyState>),
    Broken { message: String },
}

struct ReadyState {
    /// 파일을 읽었을 때의 목록. 되돌리기가 이 목록으로 돌아간다.
    opened: Arc<SearchStrings>,
    /// 파일에 저장된 목록.
    saved: Arc<SearchStrings>,
    /// 저장을 맡긴 마지막 목록. 저장하지 못했으면 `saved`와 같다.
    submitted: Arc<SearchStrings>,
    draft: SearchStrings,
    /// 현재 프레임의 표시 전용 검사 결과. 저장할 때는 초안을 직접 검사한다.
    render_issues: Vec<exile_core::search_strings::Issue>,
    render_composing: bool,
    disk: Option<Vec<u8>>,
    drops_comments: bool,
    selected_list: Option<usize>,
    selected_entry: Option<usize>,
    selected_string: Option<usize>,
    reorder: RowGroup,
    adding_list: bool,
    calibration_ids: HashSet<String>,
    duplicate_list: Option<ListDuplicate>,
    new_id_text: String,
    new_name_text: String,
    picker: Option<Picker>,
    typing: bool,
    status: Option<SearchStatus>,
    copy_feedback: crate::ui::widgets::CopyFeedback,
    /// `copy_feedback`가 말하는 문자열.
    copied: Option<StringAt>,
    /// 방금 종류를 바꾼 항목의 (자리, 바꾼 뒤, 바꾸기 전). 고치지 않고 되돌리면 앞의 값을 살린다.
    swapped: Option<((usize, usize), EntryBody, EntryBody)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) struct StringAt {
    list: usize,
    entry: usize,
    string: usize,
}

/// 새 항목을 넣을 목록. 범용은 파일에 없으면 그때 만든다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum AddTo {
    Universal,
    List(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum EntryKind {
    Strings,
    Number,
}

/// 화면에 차례로 보이는 한 줄. 번호는 파일 순서다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageRow {
    /// 파일에 아직 없는 범용.
    NewUniversal,
    List(usize),
    ListSettings(usize),
    Entry(usize, usize),
    Empty(Option<usize>),
}

enum SearchStatus {
    Stale,
    Error(String),
}

impl ReadyState {
    fn new(loaded: SearchStrings, disk: Option<Vec<u8>>) -> Self {
        // 앱이 처음 만들어 둔 파일의 주석은 사용자가 쓴 글이 아니다.
        let drops_comments = disk.as_deref().is_some_and(|bytes| {
            bytes != loaded.to_toml().as_bytes()
                && ![Game::Poe1, Game::Poe2]
                    .iter()
                    .any(|game| bytes == default_toml(*game).as_bytes())
        });
        let opened = Arc::new(loaded.clone());
        Self {
            draft: loaded,
            render_issues: Vec::new(),
            render_composing: false,
            saved: opened.clone(),
            submitted: opened.clone(),
            opened,
            disk,
            drops_comments,
            selected_list: None,
            selected_entry: None,
            selected_string: None,
            reorder: RowGroup::default(),
            adding_list: false,
            calibration_ids: HashSet::new(),
            duplicate_list: None,
            new_id_text: String::new(),
            new_name_text: String::new(),
            picker: None,
            typing: false,
            status: None,
            copy_feedback: Default::default(),
            copied: None,
            swapped: None,
        }
    }

    /// 창이 닫혀 있는 동안 저장하지 못한 목록을 이어서 고친다.
    fn restore(&mut self, failed: &FailedSearch) {
        self.draft = (*failed.strings).clone();
        self.clamp_selection();
        let same_file = match &failed.mode {
            SearchSaveMode::IfUnchanged(disk) => *disk == self.disk,
            // 덮어쓰기는 비교할 원본이 없어 다시 확인받아야 한다.
            SearchSaveMode::Overwrite => false,
        };
        self.status = Some(match &failed.error {
            Some(message) if same_file => SearchStatus::Error(message.clone()),
            Some(_) | None => SearchStatus::Stale,
        });
    }

    fn dirty(&self) -> bool {
        self.saving() != *self.submitted
    }

    /// 파일에 쓸 목록. 채우지 않은 칸은 화면에만 남는다.
    fn saving(&self) -> SearchStrings {
        self.draft.without_blanks()
    }

    fn has_valid_changes(&self) -> bool {
        self.dirty() && self.saving().issues(None).iter().all(|issue| issue.warning)
    }

    /// 주석이 있는 파일을 처음 저장하거나 저장하지 못했을 때는 사용자가 저장을 눌러야 한다.
    fn needs_save_button(&self) -> bool {
        self.drops_comments || matches!(self.status, Some(SearchStatus::Error(_)))
    }

    /// 목록 추가·복제 폼의 ID나 이름 칸에 글자가 있다. 폼을 숨겨도 추가하거나 취소할 때까지 남는다.
    fn has_add_draft(&self) -> bool {
        !self.new_id_text.is_empty() || !self.new_name_text.is_empty()
    }

    fn new_list_id_error(&self) -> Option<&'static str> {
        new_list_id_error(&self.new_id_text, &self.draft).or_else(|| {
            let entries = &self.duplicate_list.as_ref()?.list.entries;
            (self.new_id_text == UNIVERSAL_ID && entries.iter().any(|entry| !entry.when.is_empty()))
                .then_some(crate::copy::notice::CONDITIONAL_LIST_UNIVERSAL)
        })
    }

    fn list(&self) -> Option<&List> {
        self.selected_list
            .and_then(|index| self.draft.lists.get(index))
    }

    fn entry(&self) -> Option<&Entry> {
        self.list()?.entries.get(self.selected_entry?)
    }

    /// `at`의 문자열. 숫자 항목이면 시작 값을 넣은 글이다.
    fn copy_expression(&self, at: StringAt) -> Option<String> {
        let entry = self.draft.lists.get(at.list)?.entries.get(at.entry)?;
        let rendered = match &entry.body {
            EntryBody::Strings(strings) => {
                strings.get(at.string)?;
                entry.render(Cursor {
                    index: at.string,
                    n: 0,
                })
            }
            EntryBody::Template { template, n } => {
                if !n.contains_start() {
                    return None;
                }
                NumberTemplate::split(template).ok()?.render(n.start)
            }
        };
        rendered
            .ok()
            .filter(|text| !text.trim().is_empty() && !text.contains('\0'))
    }

    fn string_at(&self, string: usize) -> Option<StringAt> {
        let (list, entry) = self.selected_list.zip(self.selected_entry)?;
        Some(StringAt {
            list,
            entry,
            string,
        })
    }

    fn is_universal(&self, list: usize) -> bool {
        self.draft
            .lists
            .get(list)
            .is_some_and(|list| list.id == UNIVERSAL_ID)
    }

    /// `from` 목록이 한 칸 위와 아래로 옮겨 갈 자리. 범용은 늘 맨 위라 옮기지 않고, 다른 목록이
    /// 옮겨 갈 자리로도 치지 않는다.
    fn list_neighbors(&self, from: usize) -> [Option<usize>; 2] {
        if self.is_universal(from) {
            return [None; 2];
        }
        let others = || (0..self.draft.lists.len()).filter(|&index| !self.is_universal(index));
        [
            others().rfind(|&index| index < from),
            others().find(|&index| index > from),
        ]
    }

    /// 범용은 파일의 어디에 있든, 아직 없어도 맨 위에 보인다. 나머지는 파일 순서대로다.
    fn rows(&self) -> Vec<PageRow> {
        let lists = 0..self.draft.lists.len();
        let mut rows = Vec::new();
        if !lists.clone().any(|index| self.is_universal(index)) {
            rows.extend([PageRow::NewUniversal, PageRow::Empty(None)]);
        }
        let (universal, others): (Vec<_>, Vec<_>) =
            lists.partition(|&index| self.is_universal(index));
        for index in universal.into_iter().chain(others) {
            rows.push(PageRow::List(index));
            if self.selected_list == Some(index) && self.selected_entry.is_none() {
                rows.push(PageRow::ListSettings(index));
            }
            let entries = self.draft.lists[index].entries.len();
            if entries == 0 {
                rows.push(PageRow::Empty(Some(index)));
            }
            rows.extend((0..entries).map(|entry| PageRow::Entry(index, entry)));
        }
        rows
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

    fn close(&mut self) {
        self.selected_list = None;
        self.selected_entry = None;
        self.selected_string = None;
    }

    fn clamp_selection(&mut self) {
        let entries = self.list().map(|list| list.entries.len());
        if entries.is_none_or(|len| self.selected_entry.is_some_and(|entry| entry >= len)) {
            self.close();
        }
        let string_count = match self.entry().map(|entry| &entry.body) {
            Some(EntryBody::Strings(strings)) => strings.len(),
            _ => 0,
        };
        self.selected_string = clamp_index(self.selected_string, string_count);
    }

    fn visible(&self, field: Field) -> bool {
        match field {
            Field::NewId | Field::NewName => self.adding_list,
            Field::ListName => self.entry().is_none() && self.list().is_some(),
            Field::EntryName => self.entry().is_some(),
            Field::Value | Field::Start | Field::Min | Field::Max => {
                matches!(
                    self.entry().map(|entry| &entry.body),
                    Some(EntryBody::Template { .. })
                )
            }
        }
    }

    fn edit(&mut self, key: Field, text: &str) {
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
                if let (Ok(value), Some(EntryBody::Template { n, .. })) = (
                    text.parse::<i32>(),
                    self.entry_mut().map(|entry| &mut entry.body),
                ) {
                    let [start, min, max] = [&mut n.start, &mut n.min, &mut n.max];
                    *[start, min, max][index] = value;
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Picker {
    row: gpui::EntityId,
    field: AreaField,
    act: u8,
}

pub(super) const MAX_LEVEL: u32 = 100;

fn parse_level(text: &str) -> Result<Option<u32>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(|_| ())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum AreaField {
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

#[derive(Default)]
struct ConditionAreas<'a> {
    towns: Vec<(usize, &'a AreaEntry)>,
    previous: Vec<(usize, &'a AreaEntry)>,
}

impl ConditionAreas<'_> {
    fn acts(&self) -> Vec<u8> {
        let mut acts: Vec<_> = self.previous.iter().map(|(_, area)| area.act).collect();
        acts.dedup();
        acts
    }

    fn first_act(&self, condition: &Condition) -> u8 {
        AreaField::Previous
            .names(condition)
            .iter()
            .find_map(|name| {
                self.previous
                    .iter()
                    .filter(|(_, area)| &area.ko == name)
                    .min_by_key(|(index, _)| *index)
                    .map(|(_, area)| area.act)
            })
            .or_else(|| {
                self.previous
                    .iter()
                    .any(|(_, area)| area.act == 1)
                    .then_some(1)
            })
            .or_else(|| self.previous.first().map(|(_, area)| area.act))
            .unwrap_or(1)
    }
}

fn ordered_areas(pack: &DataPack) -> ConditionAreas<'_> {
    fn id_key(id: &str) -> Vec<(u32, &str)> {
        id.split('_')
            .map(|part| {
                let digits =
                    part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                (part[..digits].parse().unwrap_or(u32::MAX), &part[digits..])
            })
            .collect()
    }
    let mut areas: Vec<_> = pack.names.areas.iter().enumerate().collect();
    areas.sort_by_cached_key(|(_, (id, area))| {
        (
            area.act,
            area.level.unwrap_or(u32::MAX),
            id_key(id.as_str()),
        )
    });
    let mut choices = ConditionAreas::default();
    for (index, (id, area)) in areas {
        if exile_core::map_tracker::is_town(pack.meta.game, id, &pack.names) {
            choices.towns.push((index, area));
        } else {
            choices.previous.push((index, area));
        }
    }
    choices
}

fn clamp_index(index: Option<usize>, len: usize) -> Option<usize> {
    len.checked_sub(1).map(|last| index.unwrap_or(0).min(last))
}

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

    fn wrap(self, action: RowAction) -> Edit {
        match self {
            Self::List => Edit::List(action),
            Self::Entry => Edit::Entry(action),
            Self::String => Edit::String(action),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::ui::settings_window) enum RowAction {
    Select(usize),
    Move(usize, usize),
    Delete(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum SearchTarget {
    List(usize),
    Entry { list: usize, entry: usize },
}

#[derive(Clone, Copy)]
pub(in crate::ui::settings_window) enum Action {
    Edit(Edit),
    Calibrate(usize),
    TestCalibration(usize),
    CopyExpression(StringAt),
    Reload,
    Save,
    Overwrite,
}

impl Action {
    fn needs_valid_number(self) -> bool {
        !matches!(self, Self::Edit(Edit::Revert) | Self::Reload)
    }
}

impl From<Edit> for Action {
    fn from(edit: Edit) -> Self {
        Self::Edit(edit)
    }
}

/// 초안을 고치는 동작.
#[derive(Clone, Copy)]
pub(in crate::ui::settings_window) enum Edit {
    DeleteList(usize),
    DeleteEntry(usize, usize),
    DeleteString(usize, gpui::EntityId),
    List(RowAction),
    Entry(RowAction),
    String(RowAction),
    Select(usize, Option<usize>),
    Close,
    SetKind(EntryKind),
    AddCondition,
    DeleteCondition(usize, gpui::EntityId),
    ToggleArea(usize, AreaField, usize),
    RemoveArea(usize, AreaField, usize),
    Picker(Option<(usize, AreaField)>),
    PickerAct(u8),
    StepLevel(usize, usize, i8),
    MoveEntry(usize, usize, usize),
    ToggleEnabled(usize),
    DuplicateList(usize),
    AddForm(bool),
    AddList,
    AddEntry(AddTo),
    DuplicateEntry(usize, usize),
    AddString,
    Revert,
}

fn change_rows<T>(rows: &mut Vec<T>, selected: &mut Option<usize>, action: RowAction) -> bool {
    match action {
        RowAction::Select(index) if index < rows.len() && *selected != Some(index) => {
            *selected = Some(index);
            true
        }
        RowAction::Move(from, to) => {
            if super::reorder::move_item(rows, from, to) {
                *selected = selected.map(|index| moved_index(index, from, to));
            }
            false
        }
        RowAction::Delete(removed) if removed < rows.len() => {
            rows.remove(removed);
            let changed = *selected == Some(removed);
            *selected = selected.and_then(|index| {
                clamp_index(Some(index - usize::from(removed < index)), rows.len())
            });
            changed
        }
        RowAction::Select(_) | RowAction::Delete(_) => false,
    }
}

impl SearchEdits {
    pub(in crate::ui::settings_window) fn picker_open(&self) -> bool {
        let LoadState::Ready(ready) = &self.state else {
            return false;
        };
        ready.picker.is_some_and(|picker| {
            self.level_inputs
                .iter()
                .any(|fields| fields[0].entity.entity_id() == picker.row)
        })
    }

    pub(in crate::ui::settings_window) fn close_picker(&mut self) {
        if let LoadState::Ready(ready) = &mut self.state {
            ready.picker = None;
        }
    }

    pub(in crate::ui::settings_window) fn new(
        covered: Rc<Cell<gpui::Pixels>>,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let page = CaretScroll {
            scroll: ScrollHandle::new(),
            covered,
        };
        let inputs = FIELDS.map(|key| match key {
            Field::Value => SearchInput::expression(Some(key), &page, cx),
            Field::NewId
            | Field::NewName
            | Field::ListName
            | Field::EntryName
            | Field::Start
            | Field::Min
            | Field::Max => SearchInput::new(Some(key), cx),
        });
        let add_list_submit = [Field::NewId, Field::NewName].map(|key| {
            cx.subscribe_in(
                &inputs[key as usize].entity,
                window,
                |view, _, event, window, cx| match event {
                    TextInputEvent::Submit => view.search_action(Edit::AddList, window, cx),
                },
            )
        });
        Self {
            inputs,
            page,
            reveal: Rc::default(),
            string_inputs: Vec::new(),
            level_inputs: Vec::new(),
            calibration_loaded: false,
            calibration: HashMap::new(),
            game_connected: false,
            calibration_hook_ready: false,
            calibration_context: None,
            calibration_test: None,
            picker_scroll: ScrollHandle::new(),
            #[cfg(test)]
            loads: 0,
            state: LoadState::Idle,
            reopen: None,
            _add_list_submit: add_list_submit,
        }
    }

    pub(in crate::ui::settings_window) fn page_scroll(&self) -> &ScrollHandle {
        &self.page.scroll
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

    pub(in crate::ui::settings_window) fn has_unsaved_changes(&self) -> bool {
        matches!(&self.state, LoadState::Ready(ready)
            if ready.dirty() || ready.has_add_draft() || self.number_errors() > 0)
    }

    fn has_number_parse_error(&self) -> bool {
        self.number_errors() > 0
    }

    fn number_errors(&self) -> usize {
        let template =
            matches!(&self.state, LoadState::Ready(ready) if ready.visible(Field::Start));
        self.level_inputs
            .iter()
            .flatten()
            .filter(|field| field.invalid_level())
            .count()
            + self.inputs[Field::Start as usize..]
                .iter()
                .filter(|field| template && field.invalid_number())
                .count()
    }

    pub(in crate::ui::settings_window) fn reveal_universal(&self) {
        reset_scroll(&self.page.scroll);
    }

    pub(in crate::ui::settings_window) fn enter(
        &mut self,
        store: &Entity<SettingsStore>,
        cx: &mut Context<SettingsWindow>,
    ) {
        match &mut self.state {
            LoadState::Ready(ready) => ready.copy_feedback.clear(),
            LoadState::Idle => self.reload(store, cx),
            LoadState::Loading(_) | LoadState::Broken { .. } => {}
        }
    }

    /// 맡긴 저장이 남아 있으면 끝난 뒤에 읽는다.
    fn reload(&mut self, store: &Entity<SettingsStore>, cx: &mut Context<SettingsWindow>) {
        if let LoadState::Ready(ready) = &self.state {
            self.reopen = ready
                .list()
                .map(|list| (list.id.clone(), ready.selected_entry));
        }
        if store.read(cx).is_search_saving() {
            self.state = LoadState::Loading(None);
            cx.notify();
        } else {
            self.load(store, cx);
        }
    }

    fn load(&mut self, store: &Entity<SettingsStore>, cx: &mut Context<SettingsWindow>) {
        let store = store.read(cx);
        let path = store.search_strings_file().to_path_buf();
        let game = store.running().game;
        #[cfg(test)]
        {
            self.loads += 1;
        }
        reset_scroll(&self.page.scroll);
        self.string_inputs.clear();
        self.level_inputs.clear();
        let load = cx
            .background_executor()
            .spawn(async move { load_file(&path, game) });
        self.state = LoadState::Loading(Some(cx.spawn(async move |view, cx| {
            let result = load.await;
            let _ = view.update(cx, |view, cx| {
                let search = &mut view.search;
                search.state = match result {
                    Ok(ready) => LoadState::Ready(Box::new(ready)),
                    Err(message) => LoadState::Broken { message },
                };
                if let LoadState::Ready(ready) = &mut search.state {
                    if let Some(failed) = &view.settings.read(cx).search_failed {
                        ready.restore(failed);
                    }
                    if let Some((id, entry)) = search.reopen.take() {
                        ready.selected_list =
                            ready.draft.lists.iter().position(|list| list.id == id);
                        ready.selected_entry = entry;
                        ready.clamp_selection();
                    }
                    rebind_add(&mut search.inputs, ready, false, cx);
                    rebind_selection(&mut search.inputs, ready, cx);
                    search.string_inputs = string_inputs(ready, &search.page, cx);
                    search.level_inputs = level_inputs(ready, cx);
                }
                cx.notify();
            });
        })));
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn save_finished(
        &mut self,
        store: &Entity<SettingsStore>,
        result: &SearchSaveResult,
        cx: &mut Context<SettingsWindow>,
    ) {
        match &mut self.state {
            LoadState::Ready(ready) => {
                ready.status = match result {
                    SearchSaveResult::Saved { strings, bytes, .. } => {
                        ready.saved = strings.clone();
                        ready.disk = Some(bytes.clone());
                        ready.drops_comments = false;
                        None
                    }
                    SearchSaveResult::Stale => {
                        ready.submitted = ready.saved.clone();
                        Some(SearchStatus::Stale)
                    }
                    SearchSaveResult::Error(message) => {
                        ready.submitted = ready.saved.clone();
                        Some(SearchStatus::Error(message.clone()))
                    }
                };
                cx.notify();
            }
            LoadState::Loading(None) if !store.read(cx).is_search_saving() => self.load(store, cx),
            LoadState::Idle | LoadState::Broken { .. } | LoadState::Loading(_) => {}
        }
    }
}

fn submit_search(
    settings: &Entity<SettingsStore>,
    ready: &mut ReadyState,
    mode: SearchSaveMode,
    typing: bool,
    cx: &mut Context<SettingsWindow>,
) -> bool {
    let strings = Arc::new(ready.saving());
    let submitted = settings.update(cx, |settings, cx| {
        settings.commit_search(strings.clone(), mode, typing, cx)
    });
    if submitted {
        ready.submitted = strings;
    }
    submitted
}

fn reset_scroll(scroll: &ScrollHandle) {
    scroll.set_offset(Point::default());
    scroll.scroll_to_top_of_item(0);
}

fn read_disk(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[test]
fn search_file_errors_hide_os_and_decoder_details() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-dir-xyz");
    fs::write(&path, [0xff]).unwrap();
    let message = load_file(&path, Game::Poe1).err().unwrap();
    assert_eq!(
        message,
        "정규식을 읽지 못했습니다 (UTF-8 텍스트가 아님). UTF-8로 저장하세요"
    );
    let message = load_file(dir.path(), Game::Poe1).err().unwrap();
    assert!(
        message.starts_with("정규식을 읽지 못했습니다 ("),
        "{message}"
    );
    assert!(!message.contains("os error"), "{message}");
}

fn load_file(path: &Path, game: Game) -> Result<ReadyState, String> {
    use crate::startup_messages::search_read_error;
    let disk = read_disk(path).map_err(search_read_error)?;
    let source = match disk.as_deref() {
        Some(bytes) => std::str::from_utf8(bytes).map_err(|error| {
            search_read_error(io::Error::new(io::ErrorKind::InvalidData, error))
        })?,
        None => default_toml(game),
    };
    let loaded = SearchStrings::parse(path, source).map_err(|diag| {
        let file = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        format!("{file}:{}:{} {}", diag.line, diag.column, diag.message)
    })?;
    let mut ready = ReadyState::new(loaded, disk);
    // 게임에 연결하기 전에는 화면 보정 캐시가 비어 있다. 그림은 읽지 않는다.
    if let Ok(bytes) = fs::read(AppDirs::calibration_for_search(path))
        && let Ok(saved) = serde_json::from_slice::<exile_core::state::calibration::Calibration>(
            bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
        )
    {
        ready.calibration_ids.extend(saved.entries.into_keys());
    }
    Ok(ready)
}

struct ListDuplicate {
    list: List,
    preserve_selection: bool,
}

/// 다른 편집기를 열며 목록 추가 폼을 닫는다. 글이 있으면 초안을 남겨 `+ 목록`이 다시 연다.
fn hide_add(
    inputs: &mut [SearchInput; 8],
    ready: &mut ReadyState,
    cx: &mut Context<SettingsWindow>,
) {
    if ready.has_add_draft() {
        ready.adding_list = false;
    } else {
        rebind_add(inputs, ready, false, cx);
    }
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
    cx: &mut Context<SettingsWindow>,
) {
    ready.picker = None;
    inputs[Field::ListName as usize].rebind(ready.list().map_or("", |list| &list.name), cx);
    inputs[Field::EntryName as usize].rebind(ready.entry().map_or("", |entry| &entry.name), cx);
    let numbers = match ready.entry().map(|entry| &entry.body) {
        Some(EntryBody::Template { n, .. }) => [n.start, n.min, n.max].map(|n| n.to_string()),
        Some(EntryBody::Strings(_)) | None => Default::default(),
    };
    for (input, text) in inputs[Field::Start as usize..].iter_mut().zip(numbers) {
        input.rebind(&text, cx);
    }
    let value = match ready.entry().map(|entry| &entry.body) {
        Some(EntryBody::Template { template, .. }) => template,
        _ => "",
    };
    inputs[Field::Value as usize].rebind(value, cx);
}

fn string_inputs(
    ready: &ReadyState,
    page: &CaretScroll,
    cx: &mut Context<SettingsWindow>,
) -> Vec<SearchInput> {
    let Some(EntryBody::Strings(strings)) = ready.entry().map(|entry| &entry.body) else {
        return Vec::new();
    };
    strings
        .iter()
        .map(|text| {
            let mut field = SearchInput::expression(None, page, cx);
            field.rebind(text, cx);
            field
        })
        .collect()
}

fn level_inputs(ready: &ReadyState, cx: &mut Context<SettingsWindow>) -> Vec<[SearchInput; 2]> {
    ready
        .entry()
        .into_iter()
        .flat_map(|entry| &entry.when)
        .map(|condition| level_pair(condition, cx))
        .collect()
}

fn level_pair(condition: &Condition, cx: &mut Context<SettingsWindow>) -> [SearchInput; 2] {
    let range = condition.level.unwrap_or(LevelRange {
        min: None,
        max: None,
    });
    [range.min, range.max].map(|bound| {
        SearchInput::level(
            &bound.map_or_else(String::new, |value| value.to_string()),
            cx,
        )
    })
}

impl SettingsWindow {
    pub fn update_search_calibration(
        &mut self,
        saved: &SearchStrings,
        templates: &TemplateCache,
        connected: bool,
        keyboard_ready: bool,
        context: Option<&CaptureContext>,
        cx: &mut Context<Self>,
    ) {
        if let LoadState::Ready(ready) = &mut self.search.state {
            ready.calibration_ids.extend(templates.0.keys().cloned());
        }
        let statuses = CalibrationTarget::for_game(saved, self.game())
            .map(|(id, _)| {
                let status = match context {
                    Some(context) => templates.calibration_need(id, context),
                    None if templates.needs_calibration(id, None) => CalibrationNeed::NotCalibrated,
                    None => CalibrationNeed::Ready,
                };
                let size = (status == CalibrationNeed::Ready)
                    .then(|| context.map(|context| context.client_size))
                    .flatten();
                (id.to_owned(), (status, size))
            })
            .collect::<HashMap<_, _>>();
        let calibration_changed = self.search.calibration_context.as_ref() != context
            || self.search.calibration != statuses;
        if !self.search.calibration_loaded
            || self.search.game_connected != connected
            || self.search.calibration_hook_ready != keyboard_ready
            || calibration_changed
        {
            self.search.calibration_loaded = true;
            self.search.calibration_hook_ready = keyboard_ready;
            self.search.game_connected = connected;
            if calibration_changed {
                self.search.calibration_context = context.cloned();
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

    pub(crate) fn revalidate_calibration_test(
        &mut self,
        previous: &TemplateCache,
        current: &TemplateCache,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, _)) = &self.search.calibration_test
            && self
                .search
                .calibration_context
                .as_ref()
                .is_none_or(|context| !current.same_detection(previous, id, context))
        {
            self.clear_calibration_test(cx);
        }
    }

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
        let focused =
            |input: &SearchInput| input.entity.read(cx).focus_handle(cx).is_focused(window);
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        if focused(&self.search.inputs[Field::EntryName as usize]) {
            ready.reorder = RowGroup::Entry;
        } else if let Some(index) = self.search.string_inputs.iter().position(focused) {
            if ready.selected_string != Some(index) {
                ready.copy_feedback.clear();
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
        if self.search_busy(cx) {
            return false;
        }
        let Some((index, current)) = self
            .search
            .string_inputs
            .iter()
            .enumerate()
            .find(|(_, input)| input.entity.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        if current.entity.read(cx).is_pasting() {
            return true;
        }
        if let Some(input) = self.search.string_inputs[index + 1..]
            .iter()
            .find(|input| input.read_only.is_none())
        {
            window.focus(&input.entity.read(cx).focus_handle(cx), cx);
            cx.notify();
        } else {
            self.search_action(Edit::AddString, window, cx);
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

    pub fn rendered_text_input(&self) -> Option<&Entity<TextInput>> {
        self.rendered_text_input.as_ref()
    }

    pub(super) fn search_busy(&self, cx: &App) -> bool {
        self.settings.read(cx).busy()
    }

    pub(in crate::ui::settings_window) fn search_menu_list(&self, index: usize) -> Option<&List> {
        let LoadState::Ready(ready) = &self.search.state else {
            return None;
        };
        ready.draft.lists.get(index)
    }

    pub(in crate::ui::settings_window) fn search_list_neighbors(
        &self,
        index: usize,
    ) -> [Option<usize>; 2] {
        match &self.search.state {
            LoadState::Ready(ready) => ready.list_neighbors(index),
            LoadState::Idle | LoadState::Loading(_) | LoadState::Broken { .. } => [None; 2],
        }
    }

    /// 지운 문자열을 되돌릴 항목의 문자열. 항목이 없으면 `None`.
    pub(in crate::ui::settings_window) fn search_strings_at(
        &self,
        list: usize,
        entry: usize,
    ) -> Option<&[String]> {
        match &self.search_menu_list(list)?.entries.get(entry)?.body {
            EntryBody::Strings(strings) => Some(strings),
            EntryBody::Template { .. } => None,
        }
    }

    /// 지운 문자열을 되돌린다. 지금 다른 편집을 받을 수 없으면 false.
    pub(in crate::ui::settings_window) fn restore_search_string(
        &mut self,
        list: usize,
        entry: usize,
        index: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.search_menu_enabled(cx) {
            return false;
        }
        let LoadState::Ready(ready) = &mut self.search.state else {
            return false;
        };
        let record = ready.draft.lists.get_mut(list);
        let Some(EntryBody::Strings(strings)) = record
            .and_then(|list| list.entries.get_mut(entry))
            .map(|entry| &mut entry.body)
        else {
            return false;
        };
        let index = index.min(strings.len());
        strings.insert(index, text.to_owned());
        if ready.selected_list == Some(list) && ready.selected_entry == Some(entry) {
            let mut field = SearchInput::expression(None, &self.search.page, cx);
            field.rebind(text, cx);
            self.search.string_inputs.insert(index, field);
            ready.selected_string = ready
                .selected_string
                .map(|selected| selected + usize::from(index <= selected));
        }
        ready.copy_feedback.clear();
        true
    }

    pub(in crate::ui::settings_window) fn search_has_entry(
        &self,
        list: usize,
        entry: usize,
    ) -> bool {
        self.search_menu_list(list)
            .is_some_and(|list| entry < list.entries.len())
    }

    /// 지운 조건 묶음을 되돌린다. 지금 다른 편집을 받을 수 없으면 false.
    pub(in crate::ui::settings_window) fn restore_search_condition(
        &mut self,
        list: usize,
        entry: usize,
        index: usize,
        condition: &Condition,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.search_menu_enabled(cx) {
            return false;
        }
        let LoadState::Ready(ready) = &mut self.search.state else {
            return false;
        };
        let Some(when) = ready
            .draft
            .lists
            .get_mut(list)
            .and_then(|list| list.entries.get_mut(entry))
            .map(|entry| &mut entry.when)
        else {
            return false;
        };
        let index = index.min(when.len());
        when.insert(index, condition.clone());
        if ready.selected_list == Some(list) && ready.selected_entry == Some(entry) {
            self.search
                .level_inputs
                .insert(index, level_pair(condition, cx));
        }
        ready.copy_feedback.clear();
        true
    }

    pub(in crate::ui::settings_window) fn search_menu_enabled(&self, cx: &App) -> bool {
        !self.search_busy(cx) && !self.search.has_number_parse_error()
    }

    /// 목록 추가 폼이 열려 있거나 숨긴 추가 초안이 있다. 목록 복제는 그 폼을 덮어쓰므로 막는다.
    pub(in crate::ui::settings_window) fn search_add_pending(&self) -> bool {
        matches!(&self.search.state, LoadState::Ready(ready) if ready.adding_list || ready.has_add_draft())
    }

    fn save_search(&mut self, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        if !ready.has_valid_changes() {
            return;
        }
        let mode = if overwrite {
            SearchSaveMode::Overwrite
        } else {
            SearchSaveMode::IfUnchanged(ready.disk.clone())
        };
        if submit_search(&self.settings, ready, mode, false, cx) {
            ready.status = None;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    /// 오류가 없는 편집은 바로 저장한다. 사용자가 골라야 하는 저장은 버튼을 기다린다.
    pub(in crate::ui::settings_window) fn commit_search_edits(&mut self, cx: &mut Context<Self>) {
        if self.search.has_number_parse_error() {
            return;
        }
        let LoadState::Ready(ready) = &mut self.search.state else {
            return;
        };
        let typing = std::mem::take(&mut ready.typing);
        let edited_since_failure = matches!(ready.status, Some(SearchStatus::Error(_)))
            && self
                .settings
                .read(cx)
                .search_failed
                .as_ref()
                .is_some_and(|failed| *failed.strings != ready.saving());
        if edited_since_failure {
            ready.status = None;
        }
        if ready.saving() == *ready.saved {
            self.settings
                .update(cx, |settings, _| settings.search_failed = None);
        }
        if ready.needs_save_button()
            || matches!(ready.status, Some(SearchStatus::Stale))
            || !ready.has_valid_changes()
        {
            return;
        }
        let mode = SearchSaveMode::IfUnchanged(ready.disk.clone());
        submit_search(&self.settings, ready, mode, typing, cx);
    }

    pub fn open_search_area_picker(
        &mut self,
        group: usize,
        act: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_action(Edit::Picker(Some((group, AreaField::Previous))), window, cx);
        self.search_action(Edit::PickerAct(act), window, cx);
    }

    pub fn select_search_list(&mut self, index: usize, cx: &mut Context<Self>) {
        if let LoadState::Ready(ready) = &mut self.search.state
            && index < ready.draft.lists.len()
        {
            ready.selected_list = Some(index);
            ready.selected_entry = None;
            ready.selected_string = None;
            rebind_selection(&mut self.search.inputs, ready, cx);
            cx.notify();
        }
    }

    pub(in crate::ui::settings_window) fn search_reorder_target(&self) -> Option<SearchTarget> {
        let LoadState::Ready(ready) = &self.search.state else {
            return None;
        };
        let list = ready.selected_list?;
        match ready.reorder {
            RowGroup::List => Some(SearchTarget::List(list)),
            RowGroup::Entry => Some(SearchTarget::Entry {
                list,
                entry: ready.selected_entry?,
            }),
            RowGroup::String => None,
        }
    }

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
        if group == RowGroup::List {
            if let Some(from) = ready.selected_list
                && let [up, below] = ready.list_neighbors(from)
                && let Some(to) = if down { below } else { up }
            {
                self.search_action(Edit::List(RowAction::Move(from, to)), window, cx);
            }
            return;
        }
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
