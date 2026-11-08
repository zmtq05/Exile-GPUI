//! Phase 1의 가이드는 설정한 폴더 하나만 사용하며, 없으면 데이터 팩을 사용한다.

use std::path::{Path, PathBuf};

use super::{Guide, check, read_guide_files};
use crate::datapack::DataPack;
use crate::{Diagnostic, DiagnosticKind, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    GuideDir,
    Pack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFile {
    pub name: String,
    pub path: PathBuf,
    pub origin: Origin,
}

/// 사용자 폴더를 설정했으면 데이터 팩으로 대체하지 않는다.
pub fn resolve_file(name: &str, guide_dir: Option<&Path>, pack_dir: &Path) -> Option<ResolvedFile> {
    let (path, origin) = match guide_dir {
        Some(dir) => (dir.join(name), Origin::GuideDir),
        None => (pack_dir.join("guide").join(name), Origin::Pack),
    };
    path.is_file().then(|| ResolvedFile {
        name: name.to_owned(),
        path,
        origin,
    })
}

/// 1막부터 10막까지 있는 파일만 막 순서로 찾는다. 결과를 캐시하지 않는다.
pub fn resolve_all(guide_dir: Option<&Path>, pack_dir: &Path) -> Vec<ResolvedFile> {
    (1..=10)
        .filter_map(|act| resolve_file(&format!("act-{act}.toml"), guide_dir, pack_dir))
        .collect()
}

/// 읽을 수 있는 파일은 모두 검사한다. 오류가 하나라도 있으면 전체 진단을 반환한다.
pub fn load_guide(
    files: &[ResolvedFile],
    pack: &DataPack,
    source_dir: &Path,
) -> Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>> {
    if files.is_empty() {
        return Err(vec![Diagnostic {
            file: source_dir.to_path_buf(),
            line: 1,
            column: 1,
            severity: Severity::Error,
            kind: DiagnosticKind::Parse,
            message: format!("가이드 파일이 없습니다: {}", source_dir.display()),
            suggestions: Vec::new(),
        }]);
    }
    let mut parsed = Vec::new();
    let mut diagnostics = Vec::new();
    for file in files {
        match read_guide_files(std::slice::from_ref(&file.path)) {
            Ok(guide) => parsed.extend(guide.files),
            Err(errors) => diagnostics.extend(errors),
        }
    }
    let guide = Guide::new(parsed);
    diagnostics.extend(check(&guide, pack));
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        Err(diagnostics)
    } else {
        Ok((guide, diagnostics))
    }
}
