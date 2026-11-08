//! 검사한 게임 데이터와 가이드를 해시 목록 및 재현 가능한 zip으로 포장한다.
//!
//! `datapack-build [--patch <패치>] [--build-dir build] [--repo .] pack`.
//! `dist/exile-gpui-data-<패치>/`와 같은 이름의 zip을 만든다.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use exile_core::datapack::{DATAPACK_FORMAT, DataPack, GuideSource, Meta};
use exile_core::guide::guide_files_in;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

use crate::config::BuildConfig;

#[derive(Deserialize)]
struct ExtractMeta {
    tool: String,
    schema_sha256: String,
    index_sha256: String,
}

fn files_in(
    root: &Path,
    relative: &Path,
    files: &mut BTreeMap<String, PathBuf>,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let path = relative.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            files_in(root, &path, files)?;
        } else if kind.is_file() {
            let name = path
                .to_str()
                .context("파일 경로가 UTF-8이 아닙니다")?
                .replace('\\', "/");
            files.insert(name, root.join(path));
        } else {
            bail!("일반 파일이 아닌 항목: {}", entry.path().display());
        }
    }
    Ok(())
}

fn copy_game(staging: &Path, output: &Path) -> anyhow::Result<()> {
    let mut files = BTreeMap::new();
    files_in(staging, Path::new("game"), &mut files)?;
    for (relative, source) in files {
        let dest = output.join(relative);
        fs::create_dir_all(dest.parent().context("출력 상위 폴더가 없습니다")?)?;
        fs::copy(source, dest)?;
    }
    Ok(())
}

fn hash_file(path: &Path) -> anyhow::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 65536];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    let bytes = digest.finalize();
    let mut hash = String::with_capacity(71);
    hash.push_str("sha256:");
    for byte in bytes {
        use std::fmt::Write;
        write!(hash, "{byte:02x}")?;
    }
    Ok(hash)
}

fn git_revision(repo: &Path) -> String {
    Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// 기존 배포 폴더와 zip은 먼저 지운다. 실패한 포장은 둘 다 남기지 않는다.
/// Phase 1A에서는 game/만 staging에서 가져오며 build-cache/는 배포하지 않는다.
pub fn run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<PathBuf> {
    let dist = repo.join("dist");
    fs::create_dir_all(&dist)?;
    let name = format!("exile-gpui-data-{}", cfg.patch);
    let output = dist.join(&name);
    let zip_path = dist.join(format!("{name}.zip"));
    if output.exists() {
        fs::remove_dir_all(&output)?;
    }
    if zip_path.exists() {
        fs::remove_file(&zip_path)?;
    }
    fs::create_dir_all(&output)?;
    let result = build(build_dir, repo, cfg, &output, &zip_path);
    if let Err(error) = result {
        fs::remove_dir_all(&output).context("실패한 배포 폴더를 지우지 못했습니다")?;
        if zip_path.exists() {
            fs::remove_file(&zip_path).context("실패한 zip을 지우지 못했습니다")?;
        }
        return Err(error);
    }
    Ok(output)
}

fn build(
    build_dir: &Path,
    repo: &Path,
    cfg: &BuildConfig,
    output: &Path,
    zip_path: &Path,
) -> anyhow::Result<()> {
    let extract: ExtractMeta = serde_json::from_str(&fs::read_to_string(
        build_dir
            .join("raw")
            .join(&cfg.patch)
            .join("extract-meta.json"),
    )?)?;
    copy_game(&build_dir.join("pack-staging").join(&cfg.patch), output)?;
    fs::create_dir_all(output.join("guide"))?;
    for source in guide_files_in(&repo.join("guide")) {
        fs::copy(
            &source,
            output
                .join("guide")
                .join(source.file_name().context("가이드 파일 이름이 없습니다")?),
        )?;
    }
    fs::write(
        output.join("NOTICE-GGG.txt"),
        format!(
            "Path of Exile의 이름, 문구, 패시브 트리 데이터는 Grinding Gear Games의 권리다. 이 파일들은 게임 데이터에서 추출했다.\n추출 도구: {}\n패치: {}\n트리 태그: 없음\n",
            extract.tool, cfg.patch
        ),
    )?;
    let license = fs::read_to_string(repo.join("tools/extract/vendor/exile-leveling/LICENSE"))
        .context("exile-leveling MIT 라이선스를 읽지 못했습니다")?;
    fs::write(
        output.join("NOTICE-exile-leveling.txt"),
        format!(
            "원본: https://github.com/HeartofPhos/exile-leveling\n커밋: {}\nguide/ 문구는 exile-leveling 경로 자료에서 파생했습니다.\n\n{license}",
            cfg.exile_leveling_commit
        ),
    )?;
    let mut files = BTreeMap::new();
    files_in(output, Path::new(""), &mut files)?;
    let hashes = files
        .iter()
        .map(|(name, path)| Ok((name.clone(), hash_file(path)?)))
        .collect::<anyhow::Result<BTreeMap<_, _>>>()?;
    let revision = git_revision(repo);
    let meta = Meta {
        format_version: DATAPACK_FORMAT,
        patch: cfg.patch.clone(),
        tool_version: format!("datapack-build {} ({revision})", env!("CARGO_PKG_VERSION")),
        extractor: extract.tool,
        schema_hash: format!("sha256:{}", extract.schema_sha256),
        index_hash: format!("sha256:{}", extract.index_sha256),
        wiki_fetched_at: None,
        tree_tags: vec![],
        guide_source: GuideSource {
            exile_leveling: cfg.exile_leveling_commit.clone(),
            repo: revision,
        },
        files: hashes,
    };
    let json = serde_json::to_string_pretty(&meta)? + "\n";
    fs::write(output.join("meta.json"), json)?;
    let pack = DataPack::load(output)?;
    crate::check::read_checked(output, &pack)?;
    files.insert("meta.json".into(), output.join("meta.json"));
    let mut zip = zip::ZipWriter::new(fs::File::create(zip_path)?);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)?);
    for (relative, path) in files {
        zip.start_file(format!("datapack/{relative}"), options)?;
        std::io::copy(&mut fs::File::open(path)?, &mut zip)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}
