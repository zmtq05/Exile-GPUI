//! 사용자 검색 목록의 TOML 검사와 붙여넣기 위치 계산.
//!
//! `strings = [""]` 항목은 비활성이므로 호출자가 `enabled`로 걸러야 한다.
//! 범용 목록은 감지 순서에서 빠지며, 250자 제한은 읽을 때가 아니라 렌더링할 때 적용한다.
//! 붙여넣을 `strings`와 `template`에는 NUL 문자를 쓸 수 없다. 클립보드 텍스트가 NUL에서 끝나
//! 잘린 글자가 붙고 복원 비교도 어긋나기 때문에 읽을 때 그 값의 줄로 알린다.
//! 현재 커서는 열린 붙여넣기 세션이 소유하고, 휠은 양끝에서 멈춘다.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::Path;

use serde::Deserialize;
use toml::Spanned;

use crate::{Diagnostic, DiagnosticKind, line_col};

pub const MAX_STRING_CHARS: usize = 250;
pub const UNIVERSAL_ID: &str = "universal";
pub const PASSIVE_TREE_ID: &str = "passive_tree";

pub const DEFAULT_SEARCH_STRINGS_TOML: &str = r#"# 검색 문자열을 넣어야 붙여넣기를 쓸 수 있습니다.
# 범용 목록은 id = "universal" 목록과 [hotkeys] universal로 사용합니다.
[[list]]
id = "vendor"
name = "상인"
"#;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchStrings {
    pub lists: Vec<List>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub id: String,
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub body: EntryBody,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub index: usize,
    pub n: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("검색 문자열이 250자를 넘습니다: {chars}자")]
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
}

fn diagnostic(file: &Path, text: &str, offset: usize, message: String) -> Diagnostic {
    let (line, column) = line_col(text, offset);
    Diagnostic {
        file: file.to_path_buf(),
        line,
        column,
        severity: DiagnosticKind::Parse.severity(),
        kind: DiagnosticKind::Parse,
        message,
        suggestions: Vec::new(),
    }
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
    // 확장자가 있어도 첫 점 앞의 이름이 장치명이면 Windows에서 쓸 수 없다.
    let stem = id.split('.').next().unwrap_or(id).trim_end_matches(' ');
    if ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        return false;
    }
    !stem.split_at_checked(3).is_some_and(|(prefix, suffix)| {
        (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
            && matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
    })
}

impl SearchStrings {
    pub fn parse(file: &Path, text: &str) -> Result<SearchStrings, Diagnostic> {
        let raw: RawSearchStrings = toml::from_str(text).map_err(|e: toml::de::Error| {
            diagnostic(
                file,
                text,
                e.span().map_or(0, |span| span.start),
                e.message().to_owned(),
            )
        })?;
        let error = |offset, message: &str| diagnostic(file, text, offset, message.to_owned());
        let mut ids = HashSet::with_capacity(raw.list.len());
        for list in &raw.list {
            let id_offset = list.id.span().start;
            let id = list.id.get_ref().as_str();
            if id.eq_ignore_ascii_case(PASSIVE_TREE_ID) {
                return Err(error(id_offset, "passive_tree는 예약된 목록 id입니다"));
            }
            if id != UNIVERSAL_ID && id.eq_ignore_ascii_case(UNIVERSAL_ID) {
                return Err(error(
                    id_offset,
                    "범용 목록 id는 소문자 universal로 써야 합니다",
                ));
            }
            if !usable_file_name(id) {
                return Err(error(
                    id_offset,
                    "목록 id를 Windows 파일 이름으로 쓸 수 없습니다",
                ));
            }
            if !ids.insert(id.to_ascii_lowercase()) {
                return Err(error(id_offset, "목록 id가 중복되었습니다"));
            }
        }
        drop(ids);
        let mut lists = Vec::with_capacity(raw.list.len());
        for list in raw.list {
            let id = list.id.into_inner();
            let mut entries = Vec::with_capacity(list.entry.len());
            for entry in list.entry {
                let entry = entry.into_inner();
                let body = match (entry.strings, entry.template) {
                    (Some(strings), None) => {
                        let values = strings.get_ref();
                        if values.is_empty()
                            || (values.len() > 1 && values.iter().any(|v| v.get_ref().is_empty()))
                        {
                            return Err(error(
                                strings.span().start,
                                "strings는 비거나 다른 문자열과 빈 문자열을 섞을 수 없습니다",
                            ));
                        }
                        if let Some(value) = values.iter().find(|v| v.get_ref().contains('\0')) {
                            return Err(error(
                                value.span().start,
                                "strings에 NUL 문자를 쓸 수 없습니다",
                            ));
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
                        if template.get_ref().is_empty()
                            || template.get_ref().matches("{n}").count() != 1
                        {
                            return Err(error(
                                template.span().start,
                                "template에는 {n}이 정확히 한 번 있어야 합니다",
                            ));
                        }
                        if template.get_ref().contains('\0') {
                            return Err(error(
                                template.span().start,
                                "template에 NUL 문자를 쓸 수 없습니다",
                            ));
                        }
                        let n = entry.n.ok_or_else(|| {
                            error(template.span().start, "template에 n 범위가 필요합니다")
                        })?;
                        let range = n.get_ref();
                        if !(range.min <= range.start && range.start <= range.max) {
                            return Err(error(
                                n.span().start,
                                "숫자 범위는 min <= start <= max여야 합니다",
                            ));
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
                });
            }
            lists.push(List {
                id,
                name: list.name,
                entries,
            });
        }
        Ok(SearchStrings { lists })
    }

    pub fn detect_lists(&self) -> impl Iterator<Item = &List> {
        self.lists.iter().filter(|list| list.id != UNIVERSAL_ID)
    }

    pub fn universal(&self) -> Option<&List> {
        self.lists.iter().find(|list| list.id == UNIVERSAL_ID)
    }
}

impl Entry {
    pub fn enabled(&self) -> bool {
        !matches!(&self.body, EntryBody::Strings(strings) if strings.len() == 1 && strings[0].is_empty())
    }

    pub fn first(&self) -> Cursor {
        Cursor {
            index: 0,
            n: match &self.body {
                EntryBody::Strings(_) => 0,
                EntryBody::Template { n, .. } => n.start,
            },
        }
    }

    /// 커서는 이 항목의 first와 wheel로 얻은 유효한 위치여야 한다.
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
            EntryBody::Template { template, .. } => {
                let (before, after) = template.split_once("{n}").expect("검사된 template");
                let digits = c.n.unsigned_abs().checked_ilog10().unwrap_or(0) as usize
                    + 1
                    + usize::from(c.n < 0);
                let chars = before.chars().count() + digits + after.chars().count();
                if chars > MAX_STRING_CHARS {
                    return Err(TooLong { chars });
                }
                let mut rendered = String::with_capacity(before.len() + digits + after.len());
                rendered.push_str(before);
                write!(rendered, "{}", c.n).expect("String 쓰기는 실패하지 않음");
                rendered.push_str(after);
                Ok(rendered)
            }
        }
    }

    pub fn wheel(&self, c: Cursor, up: bool) -> Option<Cursor> {
        match &self.body {
            EntryBody::Strings(strings) => {
                let index = if up {
                    c.index.checked_sub(1)?
                } else {
                    c.index.checked_add(1)?
                };
                (index < strings.len()).then_some(Cursor { index, ..c })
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
            EntryBody::Strings(strings) => strings.len() >= 2,
            EntryBody::Template { .. } => true,
        }
    }

    pub fn position_label(&self, c: Cursor) -> String {
        match &self.body {
            EntryBody::Strings(strings) => format!("{}/{}", c.index + 1, strings.len()),
            EntryBody::Template { .. } => format!("숫자 {}", c.n),
        }
    }
}
