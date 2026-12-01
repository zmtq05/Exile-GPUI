//! 팩과 가이드를 읽고 공통 검사기의 진단을 출력한다.
//!
//! `datapack-build check --pack <폴더>`: 오류가 있으면 종료 코드 1.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail};
use exile_core::datapack::{DataPack, TreeIndex};
use exile_core::game::Game;
use exile_core::guide::schema::hint_pack_path;
use exile_core::guide::{self, Guide, guide_files_in, read_guide_files};
use exile_core::tree::{data::TreeData, version::resolve};
use exile_core::{Diagnostic, DiagnosticKind, Severity};

pub fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        let severity = match diagnostic.severity {
            Severity::Error => "오류",
            Severity::Warning => "경고",
        };
        println!(
            "{}:{}:{}: {} {:?}: {}",
            diagnostic.file.display(),
            diagnostic.line,
            diagnostic.column,
            severity,
            diagnostic.kind,
            diagnostic.message.replace(['\n', '\r'], " ")
        );
    }
}

/// 반드시 있어야 하는 가이드를 읽고 검사한다.
pub fn read_checked(pack_dir: &Path, pack: &DataPack) -> anyhow::Result<Guide> {
    let dir = pack_dir.join("guide");
    read_checked_files(&dir, &guide_files_in(&dir), pack)
}

pub(crate) fn check_pack_guide(pack_dir: &Path, pack: &DataPack) -> anyhow::Result<()> {
    let dir = pack_dir.join("guide");
    let files = guide_files_in(&dir);
    if pack.meta.game == Game::Poe1 || !files.is_empty() {
        let guide = read_checked_files(&dir, &files, pack)?;
        let hints: BTreeSet<_> = guide
            .files
            .iter()
            .flat_map(|file| &file.sections)
            .flat_map(|section| &section.pages)
            .flat_map(|page| &page.steps)
            .filter_map(|step| step.hint.as_deref())
            .collect();
        for hint in hints {
            let path = pack_dir.join(hint_pack_path(hint).expect("검사를 통과한 그림 이름"));
            image::open(&path)
                .with_context(|| format!("그림 힌트 JPEG 검사 실패: {}", path.display()))?;
        }
    }
    Ok(())
}

fn read_checked_files(dir: &Path, files: &[PathBuf], pack: &DataPack) -> anyhow::Result<Guide> {
    if files.is_empty() {
        bail!("{}에 가이드 파일이 없습니다", dir.display());
    }
    let guide = read_guide_files(files).map_err(|diagnostics| {
        print_diagnostics(&diagnostics);
        anyhow::anyhow!("가이드를 읽지 못했습니다")
    })?;
    let mut diagnostics = guide::check(&guide, pack);
    for diagnostic in &mut diagnostics {
        if diagnostic.kind == DiagnosticKind::PageTooLong {
            diagnostic.severity = Severity::Error;
        }
    }
    print_diagnostics(&diagnostics);
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        bail!("가이드 검사에 실패했습니다");
    }
    Ok(guide)
}

pub(crate) fn read_trees(pack: &DataPack, expected: Option<&TreeIndex>) -> anyhow::Result<()> {
    if let Some(expected) = expected {
        anyhow::ensure!(
            pack.tree_index.as_ref() == Some(expected),
            "트리 인덱스가 설정된 태그와 다릅니다. `datapack-build tree`를 다시 실행하세요"
        );
        anyhow::ensure!(
            pack.orbits.is_some(),
            "데이터 팩에 트리 각도 자료가 없습니다"
        );
    }
    if let Some(index) = &pack.tree_index {
        for version in index.versions.keys() {
            let tree = resolve(version, pack)?;
            TreeData::load(&tree.path)
                .with_context(|| format!("트리 자료 검사 실패: {}", tree.path.display()))?;
        }
    }
    Ok(())
}

pub fn run(pack_dir: &Path, game: Game) -> anyhow::Result<()> {
    let pack = DataPack::load(pack_dir, game)?;
    if game == Game::Poe1 {
        let expected = (!pack.meta.tree_tags.is_empty())
            .then(|| crate::tree::index(&pack.meta.tree_tags))
            .transpose()?;
        read_trees(&pack, expected.as_ref())?;
    }
    check_pack_guide(pack_dir, &pack)
}
