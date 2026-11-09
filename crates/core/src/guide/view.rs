//! 가이드 전체(`Guide`), 파일 읽기, 조건에 맞는 단계 목록.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::conditions::Conditions;
use super::parse_file;
use super::schema::{GuideFile, Step};
use crate::{Diagnostic, DiagnosticKind, Severity};

#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub files: Vec<GuideFile>,
}

impl Guide {
    /// `meta.act` 오름차순으로 정렬한다.
    pub fn new(mut files: Vec<GuideFile>) -> Guide {
        files.sort_by_key(|f| f.meta.act);
        Guide { files }
    }
}

/// `act-N.toml`의 `N`. 숫자만 있어야 한다.
fn act_number(name: &str) -> Option<u32> {
    let n = name.strip_prefix("act-")?.strip_suffix(".toml")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// 폴더 안의 `act-N.toml` 파일을 `N` 오름차순으로 돌려준다. 폴더가 없으면 빈 목록.
pub fn guide_files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(u32, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let n = act_number(e.file_name().to_str()?)?;
            Some((n, e.path()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

/// 파일마다 읽고, 진단은 모두 모은다. 읽기 실패는 그 파일의 `Parse` 진단(줄 1)이다.
pub fn read_guide_files(paths: &[PathBuf]) -> Result<Guide, Vec<Diagnostic>> {
    let mut files = Vec::new();
    let mut diagnostics = Vec::new();
    for path in paths {
        match fs::read_to_string(path) {
            Ok(text) => match parse_file(path, &text) {
                Ok(file) => files.push(file),
                Err(d) => diagnostics.extend(d),
            },
            Err(e) => diagnostics.push(Diagnostic {
                file: path.clone(),
                line: 1,
                column: 1,
                severity: Severity::Error,
                kind: DiagnosticKind::Parse,
                message: format!("가이드 파일을 읽을 수 없습니다: {e}"),
                suggestions: Vec::new(),
            }),
        }
    }
    if diagnostics.is_empty() {
        Ok(Guide::new(files))
    } else {
        Err(diagnostics)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VisibleStep<'a> {
    pub act: u8,
    pub section_id: &'a str,
    pub step: &'a Step,
    /// Phase 1에서는 항상 `false`.
    pub skipped: bool,
}

/// 파일·구간·단계 순서로 `when`이 조건에 맞는 단계만 돌려준다.
pub fn visible_steps<'a>(guide: &'a Guide, c: &Conditions) -> Vec<VisibleStep<'a>> {
    let mut out = Vec::new();
    for file in &guide.files {
        for section in &file.sections {
            for step in section.steps.iter().filter(|s| s.when.matches(c)) {
                out.push(VisibleStep {
                    act: file.meta.act,
                    section_id: &section.id,
                    step,
                    skipped: false,
                });
            }
        }
    }
    out
}

/// `i`가 든 페이지의 범위. 페이지는 `target_area`가 같은 보이는 단계가 이어진 묶음이고,
/// 화면에 한 번에 보이며 진행과 수동 이동의 단위다. 변환기는 지역을 떠나는 줄(`➞ 다음 지역`)을
/// 떠나는 지역에 두므로, 한 페이지는 "그 지역에서 할 일 + 다음 지역으로 가기"가 된다.
pub fn page(view: &[VisibleStep<'_>], i: usize) -> Range<usize> {
    let area = &view[i].step.target_area;
    let start = view[..i]
        .iter()
        .rposition(|v| &v.step.target_area != area)
        .map_or(0, |p| p + 1);
    let end = view[i..]
        .iter()
        .position(|v| &v.step.target_area != area)
        .map_or(view.len(), |p| i + p);
    start..end
}
