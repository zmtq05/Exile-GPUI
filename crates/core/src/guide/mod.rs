pub mod check;
pub mod conditions;
pub mod particle;
pub mod placeholder;
pub mod schema;
pub mod sources;
pub mod suggest;
pub mod transfer;
pub mod view;

use std::ops::Range;
use std::path::Path;

use serde::Deserialize;
use toml::Spanned;
use toml::de::{DeArray, DeTable, DeValue, Deserializer};

use crate::{Diagnostic, DiagnosticKind, LineStarts, Severity, line_col};
pub use check::{MAX_PAGE_GUIDE_LINES, check};
pub use conditions::{Bandit, Conditions, When, all_combinations};
pub use placeholder::{
    Particle, Piece, Span, SpanKind, TemplateError, parse_template, render_spans,
};
pub use schema::{
    GUIDE_FORMAT, GuideFile, GuideMeta, Icon, Page, Section, SourceLocation, SourceMap, Step,
    StepSource,
};
pub use suggest::suggest;
pub use view::{
    Guide, VisibleStep, guide_files_in, page, purchase_marker, read_guide_files,
    validate_acquire_anchors, visible_steps,
};

fn diagnostic(
    path: &Path,
    text: &str,
    offset: Option<usize>,
    message: impl Into<String>,
) -> Diagnostic {
    let (line, column) = line_col(text, offset.unwrap_or(0));
    Diagnostic {
        file: path.to_path_buf(),
        line,
        column,
        severity: Severity::Error,
        kind: DiagnosticKind::Parse,
        message: message.into(),
        suggestions: Vec::new(),
    }
}

pub fn parse_file(path: &Path, text: &str) -> Result<GuideFile, Vec<Diagnostic>> {
    let root = DeTable::parse(text).map_err(|e| {
        vec![diagnostic(
            path,
            text,
            e.span().map(|s| s.start),
            "가이드 TOML 문법이 올바르지 않습니다",
        )]
    })?;

    if let Some((version, span)) = format_version(root.get_ref())
        && version != i128::from(GUIDE_FORMAT)
    {
        let message = if version < i128::from(GUIDE_FORMAT) {
            format!(
                "이전 가이드 형식은 더 이상 지원하지 않습니다. 지원 형식은 {GUIDE_FORMAT}입니다. 사용자 사본이면 `guide reset` 뒤에 해당 막 번호를 붙여 실행하세요"
            )
        } else {
            format!("가이드 형식이 지원 형식 {GUIDE_FORMAT}보다 새롭습니다")
        };
        return Err(vec![diagnostic(path, text, Some(span.start), message)]);
    }

    let mut locations = SourceMap::default();
    record_root(text, root.get_ref(), &mut locations);

    let mut file = GuideFile::deserialize(Deserializer::from(root)).map_err(|e| {
        vec![diagnostic(
            path,
            text,
            e.span().map(|s| s.start),
            "가이드 TOML 항목이나 값의 형식이 올바르지 않습니다",
        )]
    })?;
    if file.meta.act == 0 {
        let at = locations
            .get("meta.act")
            .expect("deserialized meta.act has a recorded location");
        return Err(vec![Diagnostic {
            file: path.to_path_buf(),
            line: at.line,
            column: at.column,
            severity: Severity::Error,
            kind: DiagnosticKind::Parse,
            message: "막 번호는 1 이상이어야 합니다".to_owned(),
            suggestions: Vec::new(),
        }]);
    }
    file.path = path.to_path_buf();
    file.locations = locations;
    Ok(file)
}

fn format_version(root: &DeTable<'_>) -> Option<(i128, Range<usize>)> {
    let DeValue::Table(meta) = root.get("meta")?.get_ref() else {
        return None;
    };
    let value = meta.get("format_version")?;
    let DeValue::Integer(i) = value.get_ref() else {
        return None;
    };
    let version = i128::from_str_radix(i.as_str(), i.radix()).ok()?;
    Some((version, value.span()))
}

fn table_of<'a, 'i>(value: &'a Spanned<DeValue<'i>>) -> Option<&'a DeTable<'i>> {
    if let DeValue::Table(t) = value.get_ref() {
        Some(t)
    } else {
        None
    }
}

fn array_of<'a, 'i>(value: &'a Spanned<DeValue<'i>>) -> Option<&'a DeArray<'i>> {
    if let DeValue::Array(a) = value.get_ref() {
        Some(a)
    } else {
        None
    }
}

struct Recorder<'a> {
    text: &'a str,
    line_starts: LineStarts,
    map: &'a mut SourceMap,
}

impl Recorder<'_> {
    fn at(&mut self, path: String, span: &Range<usize>) {
        let (line, column) = self.line_starts.line_col(self.text, span.start);
        self.map.insert(path, SourceLocation { line, column });
    }
}

fn record_root(text: &str, root: &DeTable<'_>, map: &mut SourceMap) {
    let mut r = Recorder {
        text,
        line_starts: LineStarts::new(text),
        map,
    };
    if let Some(meta) = root.get("meta").and_then(table_of) {
        for (key, value) in meta.iter() {
            r.at(format!("meta.{}", key.get_ref()), &value.span());
        }
    }
    let Some(sections) = root.get("section").and_then(array_of) else {
        return;
    };
    for (s, section) in sections.iter().enumerate() {
        let base = format!("section[{s}]");
        r.at(base.clone(), &section.span());
        let Some(section) = table_of(section) else {
            continue;
        };
        for (key, value) in section.iter() {
            if key.get_ref() != "page" {
                r.at(format!("{base}.{}", key.get_ref()), &value.span());
            }
        }
        let Some(pages) = section.get("page").and_then(array_of) else {
            continue;
        };
        for (p, page) in pages.iter().enumerate() {
            let base = format!("{base}.page[{p}]");
            r.at(base.clone(), &page.span());
            let Some(page) = table_of(page) else {
                continue;
            };
            if let Some(area) = page.get("area") {
                r.at(format!("{base}.area"), &area.span());
            }
            let Some(steps) = page.get("step").and_then(array_of) else {
                continue;
            };
            for (t, step) in steps.iter().enumerate() {
                let base = format!("{base}.step[{t}]");
                r.at(base.clone(), &step.span());
                if let Some(step) = table_of(step) {
                    record_step(&mut r, &base, step);
                }
            }
        }
    }
}

fn record_step(r: &mut Recorder<'_>, base: &str, step: &DeTable<'_>) {
    for (key, value) in step.iter() {
        let key = key.get_ref();
        let path = format!("{base}.{key}");
        r.at(path.clone(), &value.span());
        match key.as_ref() {
            "sub" | "reward_offers" => {
                if let Some(items) = array_of(value) {
                    for (n, item) in items.iter().enumerate() {
                        r.at(format!("{path}[{n}]"), &item.span());
                    }
                }
            }
            "refs" | "when" => {
                if let Some(table) = table_of(value) {
                    for (name, item) in table.iter() {
                        r.at(format!("{path}.{}", name.get_ref()), &item.span());
                    }
                }
            }
            _ => {}
        }
    }
}
