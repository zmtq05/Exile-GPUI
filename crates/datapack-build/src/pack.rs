//! 검사한 게임 데이터, 가이드와 선택적 상인 자료를 재현 가능한 zip으로 포장한다.
//!
//! `datapack-build [--patch <패치>] [--build-dir build] [--repo .] pack`.
//! `dist/exile-gpui-data-<리그>-<내용ID>/`와 같은 이름의 zip을 만든다.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail, ensure};
use exile_core::datapack::{DATAPACK_FORMAT, DataPack, GuideSource, Meta, TreeChanges, TreeIndex};
use exile_core::game::Game;
use exile_core::guide::guide_files_in;
use exile_core::guide::sources::file_hash;
use exile_core::patch::PatchVersion;
use serde::Deserialize;
use zip::write::SimpleFileOptions;

use crate::assets;
use crate::config::BuildConfig;
use crate::content::{ContentHashes, VENDOR_JSON, VENDOR_NOTICE};
use crate::staging;

const WIKI_SOURCE: &str = "https://www.poewiki.net/w/api.php";
const WIKI_LICENSE: &str = "CC BY-NC-SA 3.0";
const WIKI_LICENSE_NOTICE: &str =
    "Creative Commons Attribution-NonCommercial-ShareAlike 3.0 Unported (CC BY-NC-SA 3.0)";
const WIKI_LEGALCODE: &str = "https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode";
const WIKI_COPYRIGHTS: &str = "https://www.poewiki.net/wiki/Project:Copyrights";

#[derive(Deserialize)]
struct ExtractMeta {
    #[serde(default)]
    game: Game,
    tool: String,
    schema_sha256: String,
    index_sha256: String,
}

// DataPack::load validates the full rewards schema in the existing pack check.
#[derive(Deserialize)]
struct VendorProvenance<'a> {
    #[serde(borrow)]
    source: Cow<'a, str>,
    #[serde(borrow)]
    license: Cow<'a, str>,
    #[serde(borrow)]
    fetched_at: Cow<'a, str>,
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

fn copy_staged_dir(staging: &Path, output: &Path, dir: &str) -> anyhow::Result<()> {
    let mut files = BTreeMap::new();
    files_in(staging, Path::new(dir), &mut files)?;
    for (relative, source) in files {
        let dest = output.join(relative);
        fs::create_dir_all(dest.parent().context("출력 상위 폴더가 없습니다")?)?;
        fs::copy(source, dest)?;
    }
    Ok(())
}

fn copy_tree(
    staging: &Path,
    output: &Path,
    cfg: &BuildConfig,
    patch_league: (u32, u32),
) -> anyhow::Result<(Vec<String>, String)> {
    const STALE_TREE: &str = "트리 자료가 없습니다. `datapack-build tree`를 먼저 실행하세요";
    const STALE_CHANGES: &str =
        "지난 리그 트리 비교 자료가 설정과 다릅니다. `datapack-build tree`를 먼저 실행하세요";
    let tree = staging.join("tree");
    let changes_path = tree.join("changes.json");
    if cfg.tree_leagues == 0 {
        ensure!(
            cfg.tree_legacy_leagues == 0 && !changes_path.exists(),
            STALE_CHANGES
        );
        return Ok((Vec::new(), "없음".into()));
    }
    let bytes = fs::read(tree.join("index.json")).context(STALE_TREE)?;
    let index: TreeIndex = serde_json::from_slice(&bytes).context(STALE_TREE)?;
    ensure!(
        index.versions.len() == cfg.tree_leagues as usize && tree.join("orbits.json").is_file(),
        STALE_TREE
    );
    let mut entries: Vec<_> = index.versions.iter().collect();
    entries.sort_unstable_by_key(|(version, _)| Reverse(crate::tree::version_order(version)));
    let tags: Vec<_> = entries.iter().map(|(_, entry)| entry.tag.clone()).collect();
    ensure!(
        index == crate::tree::index(&tags).context(STALE_TREE)?
            && crate::tree::version_order(entries[0].0)
                .is_some_and(|league| league <= patch_league),
        STALE_TREE
    );
    for (_, entry) in &entries {
        ensure!(
            tree.join(&entry.file).is_file(),
            "트리 자료가 없습니다: {}. `datapack-build tree`를 먼저 실행하세요",
            entry.tag
        );
    }
    let legacy_tags = if cfg.tree_legacy_leagues > 0 {
        let bytes = fs::read(&changes_path).context(STALE_CHANGES)?;
        let changes: TreeChanges = serde_json::from_slice(&bytes).context(STALE_CHANGES)?;
        ensure!(
            changes.target.as_str() == entries[0].0.as_str()
                && changes.versions.len() == cfg.tree_legacy_leagues as usize,
            STALE_CHANGES
        );
        let mut entries: Vec<_> = changes.versions.into_iter().collect();
        entries.sort_unstable_by_key(|(version, _)| Reverse(crate::tree::version_order(version)));
        let mut tags = String::new();
        for (i, (_, entry)) in entries.into_iter().enumerate() {
            if i != 0 {
                tags.push_str(", ");
            }
            tags.push_str(&entry.tag);
        }
        tags
    } else {
        ensure!(!changes_path.exists(), STALE_CHANGES);
        "없음".into()
    };
    copy_staged_dir(staging, output, "tree")?;
    Ok((tags, legacy_tags))
}

/// A v1 table without `color` is readable by the app but cannot be published as v2.
fn require_gem_colors(path: &Path) -> anyhow::Result<()> {
    #[derive(Deserialize)]
    struct Gem {
        #[serde(rename = "color")]
        _color: exile_core::datapack::GemColor,
    }
    let file = std::io::BufReader::new(fs::File::open(path)?);
    serde_json::from_reader::<_, BTreeMap<String, Gem>>(file)
        .with_context(|| format!("{}: 형식 2 젬 color 검사 실패", path.display()))?;
    Ok(())
}

fn copy_assets(staging: &Path, output: &Path) -> anyhow::Result<String> {
    let incomplete = staging.join(assets::INCOMPLETE_FILE);
    match fs::symlink_metadata(&incomplete) {
        Ok(_) => bail!("staging 에셋 생성 미완료: {}", incomplete.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("{} 확인 실패", incomplete.display()));
        }
    }
    let source_patch_file = staging.join(assets::SOURCE_PATCH_FILE);
    let source_patch = fs::read_to_string(&source_patch_file).with_context(|| {
        format!(
            "staging 에셋 원본 패치를 읽을 수 없습니다: {}. `datapack-build assets`를 다시 실행하세요",
            source_patch_file.display()
        )
    })?;
    PatchVersion::parse(&source_patch).with_context(|| {
        format!(
            "{}: 잘못된 패치 번호 {source_patch:?}",
            source_patch_file.display()
        )
    })?;
    fs::create_dir(output.join("icons"))?;
    fs::create_dir(output.join("fonts"))?;
    for relative in assets::staged_files() {
        let source = staging.join(&relative);
        let metadata = fs::symlink_metadata(&source)
            .with_context(|| format!("staging 에셋 확인 실패: {}", source.display()))?;
        ensure!(
            metadata.is_file(),
            "일반 파일이 아닌 항목: {}",
            source.display()
        );
        fs::copy(&source, output.join(relative))
            .with_context(|| format!("staging 에셋 복사 실패: {}", source.display()))?;
    }
    Ok(source_patch)
}

fn copy_hints(repo: &Path, output: &Path, game: Game) -> anyhow::Result<()> {
    let source = repo.join("tools/datapack/hints").join(game.token());
    let images = match fs::read_dir(&source) {
        Ok(images) => images,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("{} 읽기 실패", source.display()));
        }
    };
    let dest = output.join("hints");
    fs::create_dir(&dest)?;
    for entry in images {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "jpg") {
            ensure!(
                entry.file_type()?.is_file(),
                "일반 파일이 아닌 항목: {}",
                path.display()
            );
            fs::copy(&path, dest.join(entry.file_name()))
                .with_context(|| format!("그림 힌트 복사 실패: {}", path.display()))?;
        }
    }
    let notice = "NOTICE-Exile-UI-hints.txt";
    fs::copy(source.join(notice), output.join(notice))
        .context("그림 힌트 고지 파일을 복사하지 못했습니다")?;
    Ok(())
}

/// 받아 둔 지역 배치 그림을 `layouts/`로 복사하고 고지를 팩 루트에 둔다. 받은 적이 없으면 넣지 않는다.
fn copy_layouts(repo: &Path, build_dir: &Path, output: &Path, game: Game) -> anyhow::Result<()> {
    let Some((names, zones)) = crate::layouts::read_cache(&crate::layouts::cache_dir(build_dir))?
    else {
        println!(
            "지역 배치 그림을 받지 않아 팩에 넣지 않습니다. `datapack-build layouts`로 받으세요"
        );
        return Ok(());
    };
    let dest = output.join(exile_core::layouts::DIR);
    fs::create_dir(&dest)?;
    for name in names
        .iter()
        .filter(|name| name.as_str() != crate::layouts::EXPLANATION)
    {
        fs::copy(zones.join(name), dest.join(name))
            .with_context(|| format!("지역 배치 그림 복사 실패: {name}"))?;
    }
    let notice = exile_core::layouts::NOTICE;
    fs::copy(
        repo.join("tools/datapack/layouts")
            .join(game.token())
            .join(notice),
        output.join(notice),
    )
    .context("지역 배치 그림 고지 파일을 복사하지 못했습니다")?;
    Ok(())
}

fn vendor_file_present(path: &Path) -> anyhow::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => bail!("일반 파일이 아닌 항목: {}", path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("{} 확인 실패", path.display())),
    }
}

// wiki writes RFC 3339 in UTC, at whole-second precision.
fn valid_wiki_timestamp(timestamp: &str) -> bool {
    const FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";
    jiff::civil::DateTime::strptime(FORMAT, timestamp)
        .is_ok_and(|date| date.year() >= 0 && date.strftime(FORMAT).to_string() == timestamp)
}

fn notice_value<'a>(notice: &'a str, field: &str) -> Option<&'a str> {
    let mut values = notice.lines().filter_map(|line| {
        let (label, value) = line.split_once(':')?;
        (label == field).then(|| value.trim_start())
    });
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn copy_vendor(staging: &Path, output: &Path) -> anyhow::Result<Option<String>> {
    let json_path = staging.join(VENDOR_JSON);
    let notice_path = staging.join(VENDOR_NOTICE);
    match (
        vendor_file_present(&json_path)?,
        vendor_file_present(&notice_path)?,
    ) {
        (false, false) => return Ok(None),
        (false, true) => bail!("상인 판매 자료 파일이 없습니다: {}", json_path.display()),
        (true, false) => bail!("상인 판매 자료 고지가 없습니다: {}", notice_path.display()),
        (true, true) => {}
    }

    let json =
        fs::read(&json_path).with_context(|| format!("{} 읽기 실패", json_path.display()))?;
    let provenance: VendorProvenance<'_> = serde_json::from_slice(&json)
        .with_context(|| format!("{} JSON 오류", json_path.display()))?;
    ensure!(
        provenance.source == WIKI_SOURCE,
        "{VENDOR_JSON}: 승인된 Wiki API 출처가 아닙니다"
    );
    ensure!(
        provenance.license == WIKI_LICENSE,
        "{VENDOR_JSON}: 승인된 라이선스({WIKI_LICENSE})와 다릅니다"
    );
    ensure!(
        valid_wiki_timestamp(&provenance.fetched_at),
        "{VENDOR_JSON}: fetched_at은 UTC RFC 3339 초 단위 시각이어야 합니다"
    );

    let notice = fs::read_to_string(&notice_path)
        .with_context(|| format!("{} 읽기 실패", notice_path.display()))?;
    let source = notice_value(&notice, "Source")
        .and_then(|value| value.strip_prefix("Path of Exile Wiki — "));
    ensure!(
        source == Some(provenance.source.as_ref()),
        "{VENDOR_NOTICE}: Source가 없거나 JSON과 다릅니다"
    );
    for (field, expected) in [
        ("License", WIKI_LICENSE_NOTICE),
        ("Original license", WIKI_LEGALCODE),
        ("Wiki Copyrights", WIKI_COPYRIGHTS),
        ("Fetched at", provenance.fetched_at.as_ref()),
    ] {
        ensure!(
            notice_value(&notice, field) == Some(expected),
            "{VENDOR_NOTICE}: {field} 항목이 누락·중복되었거나 승인된 자료와 다릅니다"
        );
    }

    fs::create_dir(output.join("vendor"))?;
    fs::write(output.join(VENDOR_JSON), &json)?;
    fs::write(output.join(VENDOR_NOTICE), notice)?;
    Ok(Some(provenance.fetched_at.into_owned()))
}

fn hash_file(path: &Path) -> anyhow::Result<String> {
    let hex = file_hash(path)?;
    Ok(format!("sha256:{hex}"))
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

/// 모든 검사와 zip 생성이 끝난 뒤 배포한다. 실패하면 기존 배포물을 유지한다.
/// PoE1은 `dist/`에 버전별로, PoE2는 게임별 빌드 폴더의 `datapack-poe2`에 배포한다.
pub fn run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<PathBuf> {
    let patch_league = PatchVersion::parse(&cfg.patch)
        .with_context(|| format!("잘못된 패치 번호: {}", cfg.patch))?
        .league();
    let (dist, root_name) = match cfg.game {
        Game::Poe1 => (repo.join("dist"), "datapack"),
        Game::Poe2 => (build_dir.to_owned(), "datapack-poe2"),
    };
    let _lock = staging::Lock::acquire(&build_dir.join("pack-staging").join(&cfg.patch))?;
    fs::create_dir_all(&dist)?;
    let (temporary, backup) =
        staging::generation_paths(&dist, "pack", "", &staging::generation_id()?);
    fs::create_dir(&temporary)?;
    let result = (|| {
        let folder = temporary.join(root_name);
        let zip_path = temporary.join("pack.zip");
        fs::create_dir(&folder)?;
        let id = build(
            build_dir,
            repo,
            cfg,
            patch_league,
            &folder,
            &zip_path,
            root_name,
        )?;
        let output = match cfg.game {
            Game::Poe1 => {
                let (major, minor) = patch_league;
                dist.join(format!("exile-gpui-data-{major}.{minor}-{id}"))
            }
            Game::Poe2 => dist.join(root_name),
        };
        let zip = output.with_added_extension("zip");
        // 다른 핫픽스라도 내용이 같으면 같은 배포 경로에 설치한다.
        let _dist_lock = staging::Lock::acquire(&dist)?;
        let previous = output.exists().then_some(backup.as_path());
        staging::replace_dir(&folder, &output, previous, || {
            fs::rename(&zip_path, &zip).with_context(|| format!("zip 설치 실패: {}", zip.display()))
        })?;
        if let Some(previous) = previous {
            remove_temporary(previous);
        }
        Ok(output)
    })();
    remove_temporary(&temporary);
    result
}

fn remove_temporary(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path) {
        eprintln!("임시 배포 폴더 제거 실패: {}: {error}", path.display());
    }
}

fn build(
    build_dir: &Path,
    repo: &Path,
    cfg: &BuildConfig,
    patch_league: (u32, u32),
    output: &Path,
    zip_path: &Path,
    root_name: &str,
) -> anyhow::Result<String> {
    let extract: ExtractMeta = serde_json::from_str(&fs::read_to_string(
        build_dir
            .join("raw")
            .join(&cfg.patch)
            .join("extract-meta.json"),
    )?)?;
    ensure!(
        extract.game == cfg.game,
        "추출 자료 게임 {} != {}",
        extract.game.token(),
        cfg.game.token()
    );
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    match cfg.game {
        Game::Poe1 => copy_staged_dir(&staging, output, "game")?,
        Game::Poe2 => {
            fs::create_dir(output.join("game"))?;
            for file in ["game/names.json", "game/gems.json", "game/items.json"] {
                fs::copy(staging.join(file), output.join(file))
                    .with_context(|| format!("staging 게임 자료 복사 실패: {file}"))?;
            }
        }
    }
    require_gem_colors(&output.join("game/gems.json"))?;
    let assets_patch = copy_assets(&staging, output)?;
    copy_hints(repo, output, cfg.game)?;
    copy_layouts(repo, build_dir, output, cfg.game)?;
    let (tree_tags, legacy_tags) = if cfg.game == Game::Poe1 {
        copy_tree(&staging, output, cfg, patch_league)?
    } else {
        (Vec::new(), String::new())
    };
    let (wiki_fetched_at, guide_source) = match cfg.game {
        Game::Poe1 => (copy_vendor(&staging, output)?, repo.join("guide")),
        Game::Poe2 => (None, repo.join("guide-poe2")),
    };
    let files = guide_files_in(&guide_source);
    let has_guide = !files.is_empty();
    if cfg.game == Game::Poe1 || has_guide {
        let guide = output.join("guide");
        fs::create_dir_all(&guide)?;
        for source in files {
            fs::copy(
                &source,
                guide.join(source.file_name().context("가이드 파일 이름이 없습니다")?),
            )?;
        }
    }
    if cfg.game == Game::Poe1 {
        let license = fs::read_to_string(repo.join("tools/extract/vendor/exile-leveling/LICENSE"))
            .context("exile-leveling MIT 라이선스를 읽지 못했습니다")?;
        fs::write(
            output.join("NOTICE-exile-leveling.txt"),
            format!(
                "원본: https://github.com/HeartofPhos/exile-leveling\n커밋: {}\nguide/ 문구는 exile-leveling 경로 자료에서 파생했습니다.\n\n{license}",
                cfg.exile_leveling_commit
            ),
        )?;
    } else if has_guide {
        let notice = "NOTICE-Exile-UI.txt";
        fs::copy(guide_source.join(notice), output.join(notice))
            .context("Exile-UI MIT 고지 파일을 복사하지 못했습니다")?;
    }
    let notice = match cfg.game {
        Game::Poe1 => {
            let tags = if tree_tags.is_empty() {
                "없음".into()
            } else {
                tree_tags.join(", ")
            };
            format!(
                "Path of Exile의 이름, 문구, 패시브 트리 데이터는 Grinding Gear Games의 권리다. 이 파일들은 게임 데이터에서 추출했다.\n아이콘과 글꼴 또한 게임 데이터에서 추출했다.\n추출 도구: {}\n패치: {}\n아이콘·글꼴 추출 패치: {assets_patch}\n트리 태그: {tags}\n지난 리그 비교 태그: {legacy_tags}\n패시브 트리 자료: https://github.com/grindinggear/skilltree-export (태그별 data.json 원본 바이트)\n궤도 각도 출처: GGG skilltree-export 3.29.1 README (16칸), Path of Building PassiveTree.lua (3dbca44, MIT, 40칸)\n",
                extract.tool, cfg.patch,
            )
        }
        Game::Poe2 => format!(
            "Path of Exile 2의 이름, 문구, 아이콘, 글꼴은 Grinding Gear Games의 권리다.\n이름·문구·아이콘·글꼴 원본: https://patch-poe2.poecdn.com\n추출 도구: {}\n패치: {}\n아이콘·글꼴 추출 패치: {assets_patch}\n",
            extract.tool, cfg.patch,
        ),
    };
    fs::write(output.join("NOTICE-GGG.txt"), notice)?;
    let mut files = BTreeMap::new();
    files_in(output, Path::new(""), &mut files)?;
    let hashes = files
        .iter()
        .map(|(name, path)| Ok((name.clone(), hash_file(path)?)))
        .collect::<anyhow::Result<BTreeMap<_, _>>>()?;
    let revision = git_revision(repo);
    let meta = Meta {
        format_version: DATAPACK_FORMAT,
        game: cfg.game,
        patch: cfg.patch.clone(),
        tool_version: format!("datapack-build {} ({revision})", env!("CARGO_PKG_VERSION")),
        extractor: extract.tool,
        schema_hash: format!("sha256:{}", extract.schema_sha256),
        index_hash: format!("sha256:{}", extract.index_sha256),
        wiki_fetched_at,
        tree_tags,
        guide_source: GuideSource {
            exile_leveling: (cfg.game == Game::Poe1).then(|| cfg.exile_leveling_commit.clone()),
            repo: revision,
        },
        files: hashes,
    };
    let json = serde_json::to_string_pretty(&meta)? + "\n";
    fs::write(output.join("meta.json"), json)?;
    let pack = DataPack::load(output, cfg.game)?;
    if cfg.game == Game::Poe1 {
        crate::check::read_trees(&pack, None)?;
    }
    crate::check::check_pack_guide(output, &pack)?;
    let id = ContentHashes::read(output, &meta.files)?.id();
    files.insert("meta.json".into(), output.join("meta.json"));
    let mut zip = zip::ZipWriter::new(fs::File::create(zip_path)?);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)?);
    for (relative, path) in files {
        zip.start_file(format!("{root_name}/{relative}"), options)?;
        std::io::copy(&mut fs::File::open(path)?, &mut zip)?;
    }
    zip.finish()?.flush()?;
    Ok(id)
}
