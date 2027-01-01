//! 공백뿐인 줄은 건너뛰며, 남는 줄이 없는 문자열 항목은 호출자가 `enabled`로 걸러야 한다.
//! 범용 목록은 감지 순서에서 빠지며, 250자 제한은 읽을 때가 아니라 렌더링할 때 적용한다.
//! 붙여넣을 `strings`와 `template`에는 NUL 문자를 쓸 수 없다. 클립보드 텍스트가 NUL에서 끝나
//! 잘린 글자가 붙고 복원 비교도 어긋나기 때문에 읽을 때 그 값의 줄로 알린다.
//! 현재 커서는 열린 붙여넣기 세션이 소유하고, [`Entry::wheel`]은 항목의 끝에서 멈춘다. 다음 항목으로 넘어가거나 처음으로 도는 것은 세션이 정한다.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

use serde::Deserialize;
use toml::Spanned;
use toml_edit::{Array, Value};

use crate::{Diagnostic, datapack::Names, game::Game, paths::is_dos_device};

pub const MAX_STRING_CHARS: usize = 250;
pub const MAX_NEW_LIST_ID_CHARS: usize = 64;
pub const UNIVERSAL_ID: &str = "universal";
pub const RUNESHAPING_ID: &str = "builtin:runeshaping";
pub const RUNESHAPING_CONTROLLER_ID: &str = "builtin:runeshaping_controller";
pub const PASSIVE_TREE_ID: &str = "passive_tree";
/// 배신(신디케이트) 조사 화면. 감지하면 검색 목록 대신 치트시트의 배신 탭을 연다.
pub const BETRAYAL_ID: &str = "betrayal_board";

pub const DEFAULT_SEARCH_STRINGS_TOML: &str = r#"# 정규식을 넣어야 붙여넣기를 쓸 수 있습니다.
# 범용 정규식은 id = "universal" 목록과 [hotkeys] universal로 사용합니다.
[[list]]
id = "vendor"
name = "상인"
"#;

const POE2_SEARCH_STRINGS_TOML: &str = r#"# 정규식을 넣어야 붙여넣기를 쓸 수 있습니다.
# 범용 정규식은 id = "universal" 목록과 [hotkeys] universal로 사용합니다.
[[list]]
id = "vendor"
name = "상인"
[[list.entry]]
name = "레벨 1~21"
strings = ['"이동 속도"|"최대 생명력"|"생명력 최대치"']
[[list.entry.when]]
level = { min = 1, max = 21 }
[[list.entry]]
name = "레벨 22~45"
strings = ['"이동 속도"|"저항"|"최대 생명력"|"생명력 최대치"']
[[list.entry.when]]
level = { min = 22, max = 45 }
[[list.entry]]
name = "레벨 46 이상"
strings = ['"이동 속도"|"저항"|"젬 레벨"|"정신력"']
[[list.entry.when]]
level = { min = 46 }
"#;

pub fn default_toml(game: Game) -> &'static str {
    match game {
        Game::Poe1 => DEFAULT_SEARCH_STRINGS_TOML,
        Game::Poe2 => POE2_SEARCH_STRINGS_TOML,
    }
}

const UNIVERSAL_CONDITIONS: &str = "범용 정규식에는 조건을 쓸 수 없습니다";
const EMPTY_CONDITION: &str = "when 묶음에 조건이 하나 이상 필요합니다";
const EMPTY_AREA_NAMES: &str = "지역 이름 목록에 비어 있지 않은 이름을 넣어야 합니다";

fn empty_area_names(names: &[String]) -> bool {
    names.is_empty() || names.iter().any(|name| name.trim().is_empty())
}

const DUPLICATE_LIST_ID: &str = "목록 id가 중복되었습니다";
const EMPTY_STRINGS: &str = "strings는 비거나 다른 문자열과 빈 문자열을 섞을 수 없습니다";
const NUL_IN_STRINGS: &str = "strings에 NUL 문자를 쓸 수 없습니다";
const TEMPLATE_PLACEHOLDER: &str = "템플릿에는 {n}이 정확히 한 번 있어야 합니다";
const NUL_IN_TEMPLATE: &str = "템플릿에 NUL 문자를 쓸 수 없습니다";
const INVALID_NUMBER_RANGE: &str = "숫자 범위는 min <= start <= max여야 합니다";

fn invalid_empty_strings<'a>(mut values: impl ExactSizeIterator<Item = &'a str>) -> bool {
    match values.len() {
        0 => true,
        1 => false,
        _ => values.any(str::is_empty),
    }
}

fn contains_nul(value: &str) -> bool {
    value.contains('\0')
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchStrings {
    pub lists: Vec<List>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub list: usize,
    pub entry: Option<usize>,
    /// 문제가 있는 문자열의 자리. 템플릿은 0이다.
    pub values: Vec<usize>,
    pub condition: Option<usize>,
    pub message: String,
    pub warning: bool,
}

impl Issue {
    /// 아직 채우지 않은 문자열이나 조건 묶음. [`SearchStrings::without_blanks`]가 뺀다.
    pub fn is_blank(&self) -> bool {
        self.message == EMPTY_STRINGS || self.message.ends_with(EMPTY_CONDITION)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub body: EntryBody,
    pub when: Vec<Condition>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Condition {
    pub town: Option<Vec<String>>,
    pub level: Option<LevelRange>,
    pub previous: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelRange {
    pub min: Option<u32>,
    pub max: Option<u32>,
}

impl LevelRange {
    fn error(self) -> Option<&'static str> {
        match (self.min, self.max) {
            (None, None) => Some("level에 min 또는 max가 필요합니다"),
            (Some(min), Some(max)) if min > max => Some("level의 min은 max 이하여야 합니다"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EntryContext<'a> {
    pub current_town: Option<&'a str>,
    pub level: Option<u32>,
    pub previous_area: Option<&'a str>,
}

impl Condition {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn matches(&self, context: EntryContext<'_>) -> bool {
        fn includes(names: &Option<Vec<String>>, area: Option<&str>) -> bool {
            names
                .as_ref()
                .is_none_or(|names| area.is_some_and(|area| names.iter().any(|name| name == area)))
        }

        !self.is_empty()
            && includes(&self.town, context.current_town)
            && includes(&self.previous, context.previous_area)
            && self.level.is_none_or(|range| {
                context.level.is_some_and(|level| {
                    range.error().is_none()
                        && range.min.is_none_or(|min| level >= min)
                        && range.max.is_none_or(|max| level <= max)
                })
            })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum EntryBody {
    Strings(Vec<String>),
    Template { template: String, n: NumberRange },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberRange {
    pub start: i32,
    pub min: i32,
    pub max: i32,
}

impl NumberRange {
    pub fn contains_start(&self) -> bool {
        (self.min..=self.max).contains(&self.start)
    }
}

pub struct NumberTemplate<'a> {
    before: &'a str,
    after: &'a str,
}

impl<'a> NumberTemplate<'a> {
    pub fn split(text: &'a str) -> Result<Self, &'static str> {
        let (before, after) = text.split_once("{n}").ok_or(TEMPLATE_PLACEHOLDER)?;
        if after.contains("{n}") {
            return Err(TEMPLATE_PLACEHOLDER);
        }
        Ok(Self { before, after })
    }

    fn fixed_chars(&self) -> usize {
        self.before.chars().count() + self.after.chars().count()
    }

    pub fn max_chars(&self, n: &NumberRange) -> usize {
        self.fixed_chars() + number_chars(n.min).max(number_chars(n.max))
    }

    pub fn expand(&self, value: i32) -> String {
        let mut text =
            String::with_capacity(self.before.len() + number_chars(value) + self.after.len());
        text.push_str(self.before);
        write!(text, "{value}").expect("String 쓰기는 실패하지 않음");
        text.push_str(self.after);
        text
    }

    pub fn render(&self, value: i32) -> Result<String, TooLong> {
        let chars = self.fixed_chars() + number_chars(value);
        if chars > MAX_STRING_CHARS {
            return Err(TooLong { chars });
        }
        Ok(self.expand(value))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub index: usize,
    pub n: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("정규식이 250자를 넘습니다: {chars}자")]
pub struct TooLong {
    pub chars: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSearchStrings {
    #[serde(default)]
    list: Vec<RawList>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawList {
    id: Spanned<String>,
    name: String,
    enabled: Option<bool>,
    #[serde(default)]
    entry: Vec<Spanned<RawEntry>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    name: Spanned<String>,
    strings: Option<Spanned<Vec<Spanned<String>>>>,
    template: Option<Spanned<String>>,
    n: Option<Spanned<NumberRange>>,
    when: Option<Spanned<Vec<Spanned<RawCondition>>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCondition {
    town: Option<Spanned<Vec<String>>>,
    level: Option<Spanned<LevelRange>>,
    previous: Option<Spanned<Vec<String>>>,
}

fn usable_file_name(id: &str) -> bool {
    if id.is_empty()
        || id.ends_with(['.', ' '])
        || id
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let stem = id.split('.').next().unwrap_or(id).trim_end_matches(' ');
    !is_dos_device(stem)
}

#[test]
fn rune_ninja_separate_ids() {
    for id in [RUNESHAPING_ID, RUNESHAPING_CONTROLLER_ID] {
        assert!(list_id_error(id).is_some());
    }
    for id in ["runeshaping", "Runeshaping", "runeshaping_CONTROLLER"] {
        let lists = SearchStrings::parse(
            Path::new("search_strings.toml"),
            &format!("[[list]]\nid = \"{id}\"\nname = \"Legacy\""),
        )
        .unwrap();
        assert_eq!(lists.lists[0].id, id);
        assert!(new_list_id_error(id, &SearchStrings { lists: vec![] }).is_none());
    }
}

fn list_id_error(id: &str) -> Option<&'static str> {
    if id.eq_ignore_ascii_case(PASSIVE_TREE_ID) {
        Some("passive_tree는 예약된 목록 id입니다")
    } else if id.eq_ignore_ascii_case(BETRAYAL_ID) {
        Some("betrayal_board는 예약된 목록 id입니다")
    } else if id != UNIVERSAL_ID && id.eq_ignore_ascii_case(UNIVERSAL_ID) {
        Some("범용 정규식 id는 소문자 universal로 써야 합니다")
    } else if !usable_file_name(id) {
        Some("목록 id를 Windows 파일 이름으로 쓸 수 없습니다")
    } else {
        None
    }
}

pub fn new_list_id_error(id: &str, current: &SearchStrings) -> Option<&'static str> {
    if id.chars().count() > MAX_NEW_LIST_ID_CHARS {
        return Some("목록 id는 64자 이하로 써야 합니다");
    }
    list_id_error(id).or_else(|| {
        current
            .lists
            .iter()
            .any(|list| list.id.eq_ignore_ascii_case(id))
            .then_some(DUPLICATE_LIST_ID)
    })
}

fn number_chars(n: i32) -> usize {
    n.unsigned_abs().checked_ilog10().unwrap_or(0) as usize + 1 + usize::from(n < 0)
}

/// 편집기 미리보기와 휠에서 쓰는 원본 줄 인덱스. 검색식 자체의 공백은 보존한다.
pub fn string_page_indices(strings: &[String]) -> impl DoubleEndedIterator<Item = usize> + '_ {
    strings
        .iter()
        .enumerate()
        .filter_map(|(index, value)| (!value.trim().is_empty()).then_some(index))
}

impl SearchStrings {
    pub fn parse(file: &Path, text: &str) -> Result<SearchStrings, Diagnostic> {
        let raw: RawSearchStrings =
            toml::from_str(text).map_err(|error| Diagnostic::from_toml(file, text, error))?;
        let error = |offset, message: &str| Diagnostic::parse_at(file, text, offset, message);
        let mut ids = HashSet::with_capacity(raw.list.len());
        for list in &raw.list {
            let id_offset = list.id.span().start;
            let id = list.id.get_ref().as_str();
            if let Some(message) = list_id_error(id) {
                return Err(error(id_offset, message));
            }
            if !ids.insert(id.to_ascii_lowercase()) {
                return Err(error(id_offset, DUPLICATE_LIST_ID));
            }
        }
        drop(ids);
        let mut lists = Vec::with_capacity(raw.list.len());
        for list in raw.list {
            let id = list.id.into_inner();
            let mut entries = Vec::with_capacity(list.entry.len());
            for entry in list.entry {
                let entry = entry.into_inner();
                if id == UNIVERSAL_ID
                    && let Some(groups) = &entry.when
                {
                    let offset = groups
                        .get_ref()
                        .first()
                        .map_or_else(|| groups.span().start, |group| group.span().start);
                    return Err(error(offset, UNIVERSAL_CONDITIONS));
                }
                let groups = entry.when.map(Spanned::into_inner).unwrap_or_default();
                let mut when = Vec::with_capacity(groups.len());
                for group in groups {
                    let offset = group.span().start;
                    let raw = group.into_inner();
                    for names in [&raw.town, &raw.previous].into_iter().flatten() {
                        if empty_area_names(names.get_ref()) {
                            return Err(error(names.span().start, EMPTY_AREA_NAMES));
                        }
                    }
                    if let Some(range) = &raw.level
                        && let Some(message) = range.get_ref().error()
                    {
                        return Err(error(range.span().start, message));
                    }
                    let condition = Condition {
                        town: raw.town.map(Spanned::into_inner),
                        level: raw.level.map(Spanned::into_inner),
                        previous: raw.previous.map(Spanned::into_inner),
                    };
                    if condition.is_empty() {
                        return Err(error(offset, EMPTY_CONDITION));
                    }
                    when.push(condition);
                }
                let body = match (entry.strings, entry.template) {
                    (Some(strings), None) => {
                        let values = strings.get_ref();
                        if invalid_empty_strings(values.iter().map(|v| v.get_ref().as_str())) {
                            return Err(error(strings.span().start, EMPTY_STRINGS));
                        }
                        if let Some(value) = values.iter().find(|v| contains_nul(v.get_ref())) {
                            return Err(error(value.span().start, NUL_IN_STRINGS));
                        }
                        if let Some(n) = entry.n {
                            return Err(error(n.span().start, "n은 template과 함께 써야 합니다"));
                        }
                        EntryBody::Strings(
                            strings
                                .into_inner()
                                .into_iter()
                                .map(Spanned::into_inner)
                                .collect(),
                        )
                    }
                    (None, Some(template)) => {
                        NumberTemplate::split(template.get_ref())
                            .map_err(|message| error(template.span().start, message))?;
                        if contains_nul(template.get_ref()) {
                            return Err(error(template.span().start, NUL_IN_TEMPLATE));
                        }
                        let n = entry.n.ok_or_else(|| {
                            error(template.span().start, "template에 n 범위가 필요합니다")
                        })?;
                        if !n.get_ref().contains_start() {
                            return Err(error(n.span().start, INVALID_NUMBER_RANGE));
                        }
                        EntryBody::Template {
                            template: template.into_inner(),
                            n: n.into_inner(),
                        }
                    }
                    (Some(_), Some(template)) => {
                        return Err(error(
                            template.span().start,
                            "strings와 template 중 하나만 써야 합니다",
                        ));
                    }
                    (None, None) => {
                        return Err(error(
                            entry.name.span().start,
                            "strings 또는 template이 필요합니다",
                        ));
                    }
                };
                entries.push(Entry {
                    name: entry.name.into_inner(),
                    body,
                    when,
                });
            }
            lists.push(List {
                id,
                name: list.name,
                enabled: list.enabled.unwrap_or(true),
                entries,
            });
        }
        Ok(SearchStrings { lists })
    }

    pub fn to_toml(&self) -> String {
        let mut text = String::new();
        for line in DEFAULT_SEARCH_STRINGS_TOML.lines().take(2) {
            text.push_str(line);
            text.push('\n');
        }
        for list in &self.lists {
            writeln!(
                text,
                "[[list]]\nid = {}\nname = {}",
                Value::from(list.id.as_str()),
                Value::from(list.name.as_str())
            )
            .expect("String 쓰기는 실패하지 않음");
            if !list.enabled {
                text.push_str("enabled = false\n");
            }
            for entry in &list.entries {
                writeln!(
                    text,
                    "[[list.entry]]\nname = {}",
                    Value::from(entry.name.as_str())
                )
                .expect("String 쓰기는 실패하지 않음");
                match &entry.body {
                    EntryBody::Strings(strings) => {
                        let values: Array = strings.iter().map(String::as_str).collect();
                        writeln!(text, "strings = {}", Value::Array(values))
                    }
                    EntryBody::Template { template, n } => writeln!(
                        text,
                        "template = {}\nn = {{ start = {}, min = {}, max = {} }}",
                        Value::from(template.as_str()),
                        n.start,
                        n.min,
                        n.max
                    ),
                }
                .expect("String 쓰기는 실패하지 않음");
                for condition in &entry.when {
                    text.push_str("[[list.entry.when]]\n");
                    for (key, names) in
                        [("town", &condition.town), ("previous", &condition.previous)]
                    {
                        if let Some(names) = names {
                            let values: Array = names.iter().map(String::as_str).collect();
                            writeln!(text, "{key} = {}", Value::Array(values))
                                .expect("String 쓰기는 실패하지 않음");
                        }
                    }
                    if let Some(range) = condition.level {
                        let mut values = toml_edit::InlineTable::new();
                        for (key, bound) in [("min", range.min), ("max", range.max)] {
                            if let Some(bound) = bound {
                                values.insert(key, Value::from(i64::from(bound)));
                            }
                        }
                        writeln!(text, "level = {values}").expect("String 쓰기는 실패하지 않음");
                    }
                }
            }
        }
        text
    }

    /// 채우지 않은 문자열과 조건 묶음을 뺀다. 문자열이 모두 비었으면 하나를 남긴다.
    pub fn without_blanks(&self) -> Self {
        let mut kept = self.clone();
        for entry in kept.lists.iter_mut().flat_map(|list| &mut list.entries) {
            entry.when.retain(|condition| !condition.is_empty());
            if let EntryBody::Strings(strings) = &mut entry.body
                && strings.len() > 1
            {
                strings.retain(|text| !text.is_empty());
                if strings.is_empty() {
                    strings.push(String::new());
                }
            }
        }
        kept
    }

    pub fn issues(&self, names: Option<&Names>) -> Vec<Issue> {
        let mut issues = Vec::new();
        let mut ids = HashSet::with_capacity(self.lists.len());
        for (list_idx, list) in self.lists.iter().enumerate() {
            let duplicate = !ids.insert(list.id.to_ascii_lowercase());
            for message in [
                list_id_error(&list.id),
                duplicate.then_some(DUPLICATE_LIST_ID),
            ]
            .into_iter()
            .flatten()
            {
                issues.push(Issue {
                    list: list_idx,
                    entry: None,
                    values: Vec::new(),
                    condition: None,
                    message: message.to_owned(),
                    warning: false,
                });
            }
            for (entry_idx, entry) in list.entries.iter().enumerate() {
                let mut error_at = |values: Vec<usize>, condition: Option<usize>, message: &str| {
                    issues.push(Issue {
                        list: list_idx,
                        entry: Some(entry_idx),
                        values,
                        condition,
                        message: message.to_owned(),
                        warning: false,
                    });
                };
                if list.id == UNIVERSAL_ID && !entry.when.is_empty() {
                    error_at(Vec::new(), None, UNIVERSAL_CONDITIONS);
                }
                for (group, condition) in entry.when.iter().enumerate() {
                    let mut report = |message| {
                        let message = format!("조건 묶음 {}: {message}", group + 1);
                        error_at(Vec::new(), Some(group), &message);
                    };
                    if condition.is_empty() {
                        report(EMPTY_CONDITION);
                    }
                    if let Some(message) = condition.level.and_then(LevelRange::error) {
                        report(message);
                    }
                    for areas in [&condition.town, &condition.previous].into_iter().flatten() {
                        if empty_area_names(areas) {
                            report(EMPTY_AREA_NAMES);
                        }
                    }
                }
                let (chars, long) = match &entry.body {
                    EntryBody::Strings(strings) => {
                        let rows = |bad: fn(&str) -> bool| -> Vec<usize> {
                            (0..strings.len())
                                .filter(|&row| bad(&strings[row]))
                                .collect()
                        };
                        if invalid_empty_strings(strings.iter().map(String::as_str)) {
                            error_at(rows(str::is_empty), None, EMPTY_STRINGS);
                        }
                        let nul = rows(contains_nul);
                        if !nul.is_empty() {
                            error_at(nul, None, NUL_IN_STRINGS);
                        }
                        let mut first_rows = HashMap::new();
                        let mut longest = 0;
                        let mut long = Vec::new();
                        for (index, value) in strings.iter().enumerate() {
                            if value.is_empty() {
                                continue;
                            }
                            let row = index + 1;
                            let message = if value.trim().is_empty() {
                                format!("문자열 #{row}: 공백만 있어 붙여넣을 때 건너뜁니다")
                            } else {
                                let chars = value.chars().count();
                                longest = longest.max(chars);
                                if chars > MAX_STRING_CHARS {
                                    long.push(index);
                                }
                                if strings.len() == 1 {
                                    continue;
                                }
                                let first = *first_rows.entry(value).or_insert(row);
                                if first == row {
                                    continue;
                                }
                                format!("문자열 #{row}: #{first}와 검색어가 같습니다")
                            };
                            issues.push(Issue {
                                list: list_idx,
                                entry: Some(entry_idx),
                                values: vec![index],
                                condition: None,
                                message,
                                warning: true,
                            });
                        }
                        (longest, long)
                    }
                    EntryBody::Template { template, n } => {
                        let parts = NumberTemplate::split(template);
                        if let Err(message) = parts {
                            error_at(vec![0], None, message);
                        }
                        if contains_nul(template) {
                            error_at(vec![0], None, NUL_IN_TEMPLATE);
                        }
                        if !n.contains_start() {
                            error_at(Vec::new(), None, INVALID_NUMBER_RANGE);
                        }
                        let chars = parts.map_or(0, |parts| parts.max_chars(n));
                        (chars, vec![0])
                    }
                };
                if let Some(names) = names {
                    for (group, name) in
                        entry
                            .when
                            .iter()
                            .enumerate()
                            .flat_map(|(group, condition)| {
                                [&condition.town, &condition.previous]
                                    .into_iter()
                                    .flatten()
                                    .flatten()
                                    .map(move |name| (group, name))
                            })
                    {
                        if !name.trim().is_empty()
                            && !names.areas.values().any(|area| &area.ko == name)
                        {
                            issues.push(Issue {
                                list: list_idx,
                                entry: Some(entry_idx),
                                values: Vec::new(),
                                condition: Some(group),
                                message: format!(
                                    "조건 묶음 {}: 데이터 팩에 없는 지역 이름: {name}",
                                    group + 1
                                ),
                                warning: true,
                            });
                        }
                    }
                }
                if chars > MAX_STRING_CHARS {
                    issues.push(Issue {
                        list: list_idx,
                        entry: Some(entry_idx),
                        values: long,
                        condition: None,
                        message: TooLong { chars }.to_string(),
                        warning: true,
                    });
                }
            }
        }
        issues
    }

    pub fn enabled_lists(&self) -> impl Iterator<Item = &List> {
        self.lists.iter().filter(|list| list.enabled)
    }

    pub fn enabled_list(&self, id: &str) -> Option<&List> {
        self.enabled_lists().find(|list| list.id == id)
    }

    pub fn detect_lists(&self) -> impl Iterator<Item = &List> {
        self.enabled_lists().filter(|list| list.id != UNIVERSAL_ID)
    }

    pub fn universal(&self) -> Option<&List> {
        self.enabled_list(UNIVERSAL_ID)
    }
}

impl List {
    pub fn visible_entry(&self, index: usize, context: EntryContext<'_>) -> Option<&Entry> {
        self.entries
            .get(index)
            .filter(|entry| self.enabled && entry.visible(context))
    }

    pub fn visible_entries(
        &self,
        context: EntryContext<'_>,
    ) -> impl Iterator<Item = (usize, &Entry)> {
        (0..self.entries.len()).filter_map(move |index| {
            self.visible_entry(index, context)
                .map(|entry| (index, entry))
        })
    }

    pub fn cycles_entries(&self) -> bool {
        self.id != UNIVERSAL_ID
    }

    pub fn wheel_position(
        &self,
        index: usize,
        context: EntryContext<'_>,
    ) -> Option<(usize, usize)> {
        let entry = self.visible_entry(index, context)?;
        let (mut position, mut count) = (1, 1);
        if self.cycles_entries() {
            for (other, sibling) in self.entries.iter().enumerate() {
                if other != index && sibling.visible(context) {
                    count += 1;
                    if other < index {
                        position += 1;
                    }
                }
            }
        }
        (count > 1 || entry.scrollable()).then_some((position, count))
    }
}

impl Entry {
    pub fn visible(&self, context: EntryContext<'_>) -> bool {
        self.enabled()
            && (self.when.is_empty()
                || self.when.iter().any(|condition| condition.matches(context)))
    }

    pub fn enabled(&self) -> bool {
        match &self.body {
            EntryBody::Strings(strings) => string_page_indices(strings).next().is_some(),
            EntryBody::Template { .. } => true,
        }
    }

    pub fn first(&self) -> Cursor {
        match &self.body {
            EntryBody::Strings(strings) => Cursor {
                index: string_page_indices(strings).next().unwrap_or(0),
                n: 0,
            },
            EntryBody::Template { n, .. } => Cursor {
                index: 0,
                n: n.start,
            },
        }
    }

    /// `up`으로 도는 휠이 지나갈 때의 첫 위치. 여기서 `wheel`로 끝까지 가면 모든 위치를 지난다.
    pub fn far_end(&self, up: bool) -> Cursor {
        match &self.body {
            EntryBody::Strings(strings) => {
                let mut pages = string_page_indices(strings);
                let page = if up { pages.next_back() } else { pages.next() };
                Cursor {
                    index: page.unwrap_or(0),
                    n: 0,
                }
            }
            EntryBody::Template { n, .. } => Cursor {
                index: 0,
                n: if up { n.min } else { n.max },
            },
        }
    }

    /// 커서는 이 항목의 first, far_end와 wheel로 얻은 유효한 위치여야 한다.
    /// 비활성 항목은 붙여넣기 전에 enabled로 걸러야 한다.
    pub fn render(&self, c: Cursor) -> Result<String, TooLong> {
        match &self.body {
            EntryBody::Strings(strings) => {
                let value = &strings[c.index];
                let chars = value.chars().count();
                if chars > MAX_STRING_CHARS {
                    Err(TooLong { chars })
                } else {
                    Ok(value.clone())
                }
            }
            EntryBody::Template { template, .. } => NumberTemplate::split(template)
                .expect("검사된 template")
                .render(c.n),
        }
    }

    pub fn wheel(&self, c: Cursor, up: bool) -> Option<Cursor> {
        match &self.body {
            EntryBody::Strings(strings) => {
                let index = if up {
                    string_page_indices(strings.get(..c.index)?).next_back()?
                } else {
                    let start = c.index.checked_add(1)?;
                    start + string_page_indices(strings.get(start..)?).next()?
                };
                Some(Cursor { index, ..c })
            }
            EntryBody::Template { n, .. } => {
                let value = if up {
                    c.n.checked_add(1)?
                } else {
                    c.n.checked_sub(1)?
                };
                (n.min..=n.max)
                    .contains(&value)
                    .then_some(Cursor { n: value, ..c })
            }
        }
    }

    pub fn scrollable(&self) -> bool {
        match &self.body {
            EntryBody::Strings(strings) => string_page_indices(strings).nth(1).is_some(),
            EntryBody::Template { n, .. } => n.min < n.max,
        }
    }

    pub fn position_label(&self, c: Cursor) -> String {
        match &self.body {
            EntryBody::Strings(strings) => {
                let mut position = 0;
                let mut total = 0;
                for index in string_page_indices(strings) {
                    total += 1;
                    if index == c.index {
                        position = total;
                    }
                }
                format!("{position}/{total}")
            }
            EntryBody::Template { .. } => format!("숫자 {}", c.n),
        }
    }
}
