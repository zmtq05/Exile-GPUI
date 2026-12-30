use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail};
use exile_core::datapack::{DataPack, TreeIndex};
use exile_core::game::Game;
use exile_core::guide::schema::hint_pack_path;
use exile_core::guide::{self, Guide, read_guide_files};
use exile_core::rune_ninja::{
    PriceIndex, RUNESHAPES_FILE, Runeshape, listed_rewards, rune_icon_kind,
};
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

fn pack_guide_files(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    match dir.symlink_metadata() {
        Ok(_) => guide::view::try_guide_files_in(dir),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
    .with_context(|| format!("가이드 파일 열거 실패: {}", dir.display()))
}

pub fn read_checked(pack_dir: &Path, pack: &DataPack) -> anyhow::Result<Guide> {
    let dir = pack_dir.join("guide");
    read_checked_files(&dir, &pack_guide_files(&dir)?, pack)
}

pub(crate) fn check_pack_guide(pack_dir: &Path, pack: &DataPack) -> anyhow::Result<()> {
    let dir = pack_dir.join("guide");
    let files = pack_guide_files(&dir)?;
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
                .with_context(|| format!("이미지 가이드 JPEG 검사 실패: {}", path.display()))?;
        }
    }
    check_layouts(pack_dir, pack)
}

fn check_layouts(pack_dir: &Path, pack: &DataPack) -> anyhow::Result<()> {
    let dir = pack_dir.join(exile_core::layouts::DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("{} 읽기 실패", dir.display())),
    };
    anyhow::ensure!(
        pack_dir.join(exile_core::layouts::NOTICE).is_file(),
        "지역 배치 그림 고지 파일이 없습니다: {}",
        exile_core::layouts::NOTICE
    );
    // PoE2의 지역 ID는 대소문자가 섞여 있고 그림 파일은 소문자다. 원본처럼 대소문자를 가리지 않는다.
    let known: BTreeSet<String> = pack
        .names
        .areas
        .keys()
        .map(|area| area.as_str().to_ascii_lowercase())
        .collect();
    let mut unknown = BTreeSet::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .context("지역 배치 그림 이름이 UTF-8이 아닙니다")?;
        let file = exile_core::layouts::parse_file_name(name)
            .with_context(|| format!("지역 배치 그림 이름이 올바르지 않습니다: {name}"))?;
        image::open(entry.path()).with_context(|| {
            format!("지역 배치 그림 JPEG 검사 실패: {}", entry.path().display())
        })?;
        let zone = file.zone.to_ascii_lowercase();
        if !known.contains(&zone) {
            unknown.insert(zone);
        }
    }
    if !unknown.is_empty() {
        println!(
            "경고: 팩 이름표에 없는 지역의 배치 그림 {}곳: {}",
            unknown.len(),
            unknown.into_iter().collect::<Vec<_>>().join(", ")
        );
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

/// 룬형태 조합 보상 중 앱이 이 팩으로 이름을 알아보지 못해 `???`로 보여 줄 것이 없는지 확인한다.
pub fn rune_rewards(pack: &DataPack) -> anyhow::Result<()> {
    let index = PriceIndex::new(&Default::default(), pack);
    let unknown: Vec<_> = listed_rewards()
        .filter(|name| !index.recognizes(name, &[]))
        .collect();
    if !unknown.is_empty() {
        bail!(
            "팩에 이름이 없는 룬형태 조합 보상 {}개: {}",
            unknown.len(),
            unknown.join(", ")
        );
    }
    rune_icons(&pack.dir)
}

/// 새 룬은 그림이 없어도 앱이 그 줄을 글자로 읽으므로 팩을 막지 않고 알리기만 한다.
fn rune_icons(pack_dir: &Path) -> anyhow::Result<()> {
    let path = pack_dir.join(RUNESHAPES_FILE);
    if !path.try_exists()? {
        return Ok(());
    }
    let shapes: Vec<Runeshape> = serde_json::from_slice(&std::fs::read(&path)?)
        .with_context(|| format!("{} JSON 오류", path.display()))?;
    let runes: BTreeSet<_> = shapes.iter().flat_map(|shape| &shape.runes).collect();
    for rune in runes {
        let kind = rune_icon_kind(rune);
        if !pack_dir.join(format!("icons/{kind}.png")).is_file() {
            println!(
                "경고: 룬 {rune}의 그림이 없습니다. tools/extract/src/icons.ts에 {kind}를 추가하세요"
            );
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
