use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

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
use crate::content::{ContentHashes, POB_NOTICE, VENDOR_JSON, VENDOR_NOTICE};
use crate::staging::{self, check_file, checked_metadata, metadata_if_present, reject_link};

const WIKI_SOURCE: &str = "https://www.poewiki.net/w/api.php";
const PUBLISH_MARKER: &str = "publishing";
const WIKI_LICENSE: &str = "CC BY-NC-SA 3.0";
const WIKI_LICENSE_NOTICE: &str =
    "Creative Commons Attribution-NonCommercial-ShareAlike 3.0 Unported (CC BY-NC-SA 3.0)";
const WIKI_LEGALCODE: &str = "https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode";
const WIKI_COPYRIGHTS: &str = "https://www.poewiki.net/wiki/Project:Copyrights";

const POB_LICENSE: &str = r#"Path of Building Community
Source: https://github.com/PathOfBuildingCommunity/PathOfBuilding/blob/3dbca4463c0a59079d9f7f032d8240cf868e09da/src/Classes/PassiveTree.lua
The 40-slot orbit angle table is used in tree/orbits.json.

MIT License

Copyright (c) 2016 David Gowor

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"#;

#[derive(Deserialize)]
struct ExtractMeta {
    #[serde(default)]
    game: Game,
    tool: String,
    schema_sha256: String,
    index_sha256: String,
}

#[derive(Deserialize)]
struct VendorProvenance<'a> {
    #[serde(borrow)]
    source: Cow<'a, str>,
    #[serde(borrow)]
    license: Cow<'a, str>,
    #[serde(borrow)]
    fetched_at: Cow<'a, str>,
}

fn copy_file(source: &Path, destination: &Path) -> anyhow::Result<()> {
    check_file(source)?;
    fs::copy(source, destination)
        .with_context(|| format!("파일 복사 실패: {}", source.display()))?;
    Ok(())
}

fn add_member(
    files: &mut BTreeMap<String, PathBuf>,
    relative: &Path,
    source: PathBuf,
) -> anyhow::Result<()> {
    let name = relative
        .to_str()
        .context("파일 경로가 UTF-8이 아닙니다")?
        .replace('\\', "/");
    ensure!(
        name.split('/').all(|part| !matches!(part, "" | "." | "..")),
        "잘못된 팩 경로: {name}"
    );
    ensure!(!files.contains_key(&name), "중복된 ZIP 멤버 경로: {name}");
    files.insert(name, source);
    Ok(())
}

fn files_in(
    root: &Path,
    relative: &Path,
    files: &mut BTreeMap<String, PathBuf>,
) -> anyhow::Result<()> {
    let dir = root.join(relative);
    checked_metadata(&dir).with_context(|| format!("{} 확인 실패", dir.display()))?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = relative.join(entry.file_name());
        let metadata = entry.metadata()?;
        reject_link(&entry.path(), &metadata)?;
        if metadata.is_dir() {
            files_in(root, &path, files)?;
        } else if metadata.is_file() {
            add_member(files, &path, entry.path())?;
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
        copy_file(&source, &dest)?;
    }
    Ok(())
}

fn copy_game_tables(staging: &Path, output: &Path, game: Game) -> anyhow::Result<()> {
    let mut files = BTreeMap::new();
    files_in(staging, Path::new("game"), &mut files)?;
    fs::create_dir(output.join("game"))?;
    for (path, source) in files {
        let include = match path.as_str() {
            "game/names.json"
            | "game/gems.json"
            | "game/items.json"
            | crate::tables::PASSIVE_NAMES_FILE => true,
            "game/quest_rewards.json" | "game/regex_ko.json" => game == Game::Poe1,
            crate::tables::CURRENCY_NOTES_FILE => game == Game::Poe2,
            _ => false,
        };
        if include {
            copy_file(&source, &output.join(&path))
                .with_context(|| format!("staging 게임 자료 복사 실패: {path}"))?;
        }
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
    let index_path = tree.join("index.json");
    check_file(&index_path).context(STALE_TREE)?;
    let bytes = fs::read(index_path).context(STALE_TREE)?;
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
        check_file(&changes_path).context(STALE_CHANGES)?;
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

fn copy_assets(staging: &Path, output: &Path, game: Game) -> anyhow::Result<String> {
    let incomplete = staging.join(assets::INCOMPLETE_FILE);
    match fs::symlink_metadata(&incomplete) {
        Ok(_) => bail!("staging 에셋 생성 미완료: {}", incomplete.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("{} 확인 실패", incomplete.display()));
        }
    }
    let source_patch_file = staging.join(assets::SOURCE_PATCH_FILE);
    let read_error = || {
        format!(
            "{}: staging 에셋 원본 패치를 읽을 수 없습니다. `datapack-build assets`를 다시 실행하세요",
            source_patch_file.display()
        )
    };
    check_file(&source_patch_file).with_context(read_error)?;
    let source_patch = fs::read_to_string(&source_patch_file).with_context(read_error)?;
    PatchVersion::parse(&source_patch).with_context(|| {
        format!(
            "{}: 잘못된 패치 번호 {source_patch:?}",
            source_patch_file.display()
        )
    })?;
    fs::create_dir(output.join("icons"))?;
    for relative in assets::staged_files(game) {
        let source = staging.join(&relative);
        copy_file(&source, &output.join(relative))
            .with_context(|| format!("staging 에셋 복사 실패: {}", source.display()))?;
    }
    for relative in assets::optional_staged_files() {
        let source = staging.join(&relative);
        if metadata_if_present(&source)?.is_some() {
            copy_file(&source, &output.join(relative))
                .with_context(|| format!("staging 에셋 복사 실패: {}", source.display()))?;
        }
    }
    Ok(source_patch)
}

fn copy_hints(repo: &Path, build_dir: &Path, output: &Path, game: Game) -> anyhow::Result<()> {
    let locked = crate::hints::lock_and_recover_cache(build_dir)?;
    let cache = locked.path();
    let source = crate::hints::source_dir(repo, game);
    let Some(names) = crate::hints::read_cache(cache, &source)? else {
        println!("그림 힌트를 받지 않아 팩에 넣지 않습니다. `datapack-build hints`로 받으세요");
        return Ok(());
    };
    let dest = output.join("hints");
    fs::create_dir(&dest)?;
    for name in names {
        copy_file(&cache.join(&name), &dest.join(&name))
            .with_context(|| format!("그림 힌트 복사 실패: {name}"))?;
    }
    let notice = "NOTICE-Exile-UI-hints.txt";
    copy_file(&source.join(notice), &output.join(notice))
        .context("그림 힌트 고지 파일을 복사하지 못했습니다")?;
    Ok(())
}

pub(super) fn copy_layouts(
    repo: &Path,
    build_dir: &Path,
    output: &Path,
    game: Game,
) -> anyhow::Result<()> {
    let locked = crate::layouts::lock_and_recover_cache(build_dir)?;
    let cache = locked.path();
    let list = cache.join(crate::layouts::LIST_FILE);
    metadata_if_present(&list)?;
    let Some((names, zones)) = crate::layouts::read_cache(cache)? else {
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
        copy_file(&zones.join(name), &dest.join(name))
            .with_context(|| format!("지역 배치 그림 복사 실패: {name}"))?;
    }
    let notice = exile_core::layouts::NOTICE;
    copy_file(
        &repo
            .join("tools/datapack/layouts")
            .join(game.token())
            .join(notice),
        &output.join(notice),
    )
    .context("지역 배치 그림 고지 파일을 복사하지 못했습니다")?;
    Ok(())
}

fn vendor_file_present(path: &Path) -> anyhow::Result<bool> {
    match metadata_if_present(path)? {
        Some(meta) if meta.is_file() => Ok(true),
        Some(_) => bail!("일반 파일이 아닌 항목: {}", path.display()),
        None => Ok(false),
    }
}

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

fn copy_anoints(repo: &Path, output: &Path, game: Game) -> anyhow::Result<()> {
    let source = repo.join("tools/datapack/anoints").join(game.token());
    let path = source.join("anoints.json");
    if !vendor_file_present(&path)? {
        eprintln!("성유 · 감정 자료 생략: {}", path.display());
        return Ok(());
    }
    let json = fs::read_to_string(&path)?;
    exile_core::anoints::AnointDatabase::parse(game, &json)
        .with_context(|| format!("성유 · 감정 자료 검증 실패: {}", path.display()))?;
    let notice = "NOTICE-Exile-UI-anoints.txt";
    let notice_bytes = fs::read(source.join(notice))?;
    let destination = output.join("vendor");
    fs::create_dir_all(&destination)?;
    fs::write(output.join(exile_core::anoints::VENDOR_PATH), json)?;
    fs::write(destination.join(notice), notice_bytes)?;
    Ok(())
}

#[cfg(test)]
#[test]
fn packs_valid_pinned_anoints_with_mit_notice_and_skips_absent_cache() {
    let output = tempfile::tempdir().unwrap();
    let empty_repo = tempfile::tempdir().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for game in [Game::Poe1, Game::Poe2] {
        let game_output = output.path().join(game.token());
        copy_anoints(empty_repo.path(), &game_output, game).unwrap();
        assert!(!game_output.join("vendor").exists());

        if game == Game::Poe1 {
            fs::create_dir_all(game_output.join("vendor")).unwrap();
        }
        copy_anoints(&repo, &game_output, game).unwrap();
        let (db, _) = exile_core::anoints::AnointDatabase::load(game, &game_output);
        assert!(!db.amulets.is_empty());
        assert_eq!(db.rings.is_empty(), game == Game::Poe2);
        let notice =
            fs::read_to_string(game_output.join("vendor/NOTICE-Exile-UI-anoints.txt")).unwrap();
        assert!(notice.contains("MIT License"));
        assert!(notice.contains("Copyright (c) 2022 Lailloken"));
    }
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

    fs::create_dir_all(output.join("vendor"))?;
    fs::write(output.join(VENDOR_JSON), &json)?;
    fs::write(output.join(VENDOR_NOTICE), notice)?;
    Ok(Some(provenance.fetched_at.into_owned()))
}

fn hash_file(path: &Path) -> anyhow::Result<String> {
    let hex = file_hash(path)?;
    Ok(format!("sha256:{hex}"))
}

fn hash_files(files: &BTreeMap<String, PathBuf>) -> anyhow::Result<BTreeMap<String, String>> {
    let entries: Vec<_> = files.iter().collect();
    let workers = thread::available_parallelism().map_or(1, usize::from);
    let chunk_size = entries.len().div_ceil(workers).max(1);
    thread::scope(|scope| {
        let jobs: Vec<_> = entries
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|&(name, path)| Ok((name.clone(), hash_file(path)?)))
                        .collect::<anyhow::Result<Vec<_>>>()
                })
            })
            .collect();
        let mut hashes = BTreeMap::new();
        for job in jobs {
            hashes.extend(job.join().unwrap()?);
        }
        Ok(hashes)
    })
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

pub fn run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<PathBuf> {
    let patch_league = PatchVersion::parse(&cfg.patch)
        .with_context(|| format!("잘못된 패치 번호: {}", cfg.patch))?
        .league();
    let (dist, root_name, release_prefix) = match cfg.game {
        Game::Poe1 => {
            let (major, minor) = patch_league;
            (
                repo.join("dist"),
                "datapack",
                Some(format!("exile-gpui-data-{major}.{minor}-")),
            )
        }
        Game::Poe2 => (build_dir.to_owned(), "datapack-poe2", None),
    };
    let _dist_lock = staging::Lock::acquire(&dist)?;
    if let Some(prefix) = &release_prefix {
        let mut releases = BTreeSet::new();
        for entry in fs::read_dir(&dist)? {
            let name = entry?.file_name();
            let Some(release) = name.to_str().and_then(|name| {
                name.strip_suffix(".zip.prev")
                    .or_else(|| name.strip_suffix(".prev"))
                    .or_else(|| name.strip_suffix(".publishing"))
            }) else {
                continue;
            };
            if release
                .strip_prefix(prefix.as_str())
                .is_some_and(|id| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                releases.insert(dist.join(release));
            }
        }
        for release in releases {
            recover_pack(&release, root_name)?;
        }
    } else {
        recover_pack(&dist.join(root_name), root_name)?;
    }
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    let _lock = staging::Lock::acquire(&staging)?;
    staging::require_complete_tables(&staging)?;
    let (temporary, _) = staging::generation_paths(&dist, "pack", "", &staging::generation_id()?);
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
        let output = match &release_prefix {
            Some(prefix) => dist.join(format!("{prefix}{id}")),
            None => dist.join(root_name),
        };
        publish_pack(&folder, &zip_path, &output, root_name)
            .with_context(|| format!("팩 배포 실패: {}", output.display()))?;
        Ok(output)
    })();
    remove_temporary(&temporary);
    result
}

fn pack_dir_exists(path: &Path) -> anyhow::Result<bool> {
    let Some(metadata) = metadata_if_present(path)? else {
        return Ok(false);
    };
    ensure!(metadata.is_dir(), "팩 폴더가 아닌 항목: {}", path.display());
    Ok(true)
}

fn pack_zip_exists(path: &Path) -> anyhow::Result<bool> {
    let Some(metadata) = metadata_if_present(path)? else {
        return Ok(false);
    };
    ensure!(
        metadata.is_file(),
        "팩 ZIP 파일이 아닌 항목: {}",
        path.display()
    );
    Ok(true)
}

fn publish_pack(
    folder: &Path,
    staged_zip: &Path,
    output: &Path,
    root_name: &str,
) -> anyhow::Result<()> {
    let backup = output.with_added_extension("prev");
    let zip = output.with_added_extension("zip");
    let zip_backup = zip.with_added_extension("prev");
    let had_zip = pack_zip_exists(&zip)?;
    let had_dir = pack_dir_exists(output)?;
    fs::File::create_new(output.with_added_extension(PUBLISH_MARKER))?;
    let install = (|| -> std::io::Result<()> {
        backup_directory_or_mark_absent(output, &backup, had_dir)?;
        fs::rename(folder, output)?;
        backup_zip_or_mark_absent(&zip, &zip_backup, had_zip)?;
        fs::rename(staged_zip, &zip)?;
        fs::rename(&backup, folder)
    })();
    if let Err(error) = install {
        recover_pack(output, root_name)
            .with_context(|| format!("팩 설치 실패({error}) 후 복구 실패"))?;
        return Err(error.into());
    }
    recover_pack(output, root_name)
}

fn backup_directory_or_mark_absent(
    output: &Path,
    backup: &Path,
    exists: bool,
) -> std::io::Result<()> {
    if exists {
        fs::rename(output, backup)
    } else {
        fs::File::create_new(backup).map(drop)
    }
}

fn backup_zip_or_mark_absent(zip: &Path, backup: &Path, exists: bool) -> std::io::Result<()> {
    if exists {
        fs::rename(zip, backup)
    } else {
        fs::create_dir(backup)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackupState {
    Missing,
    AbsentOriginal,
    Saved,
}

fn directory_backup_state(path: &Path) -> anyhow::Result<BackupState> {
    Ok(match metadata_if_present(path)? {
        None => BackupState::Missing,
        Some(metadata) if metadata.is_dir() => BackupState::Saved,
        Some(_metadata) => BackupState::AbsentOriginal,
    })
}

fn zip_backup_state(path: &Path) -> anyhow::Result<BackupState> {
    Ok(match metadata_if_present(path)? {
        None => BackupState::Missing,
        Some(metadata) if metadata.is_dir() => BackupState::AbsentOriginal,
        Some(_metadata) => BackupState::Saved,
    })
}

enum RecoveryAction {
    CheckLegacy,
    Rollback,
    Cleanup,
}

fn recovery_action(directory: BackupState, zip: BackupState, marked: bool) -> RecoveryAction {
    match directory {
        BackupState::Missing => RecoveryAction::Cleanup,
        BackupState::Saved if !marked && zip == BackupState::Missing => RecoveryAction::CheckLegacy,
        BackupState::Saved | BackupState::AbsentOriginal => RecoveryAction::Rollback,
    }
}

fn recover_pack(output: &Path, root_name: &str) -> anyhow::Result<()> {
    let backup = output.with_added_extension("prev");
    let zip = output.with_added_extension("zip");
    let zip_backup = zip.with_added_extension("prev");
    let marker = output.with_added_extension(PUBLISH_MARKER);
    let recover = || -> anyhow::Result<()> {
        let previous = directory_backup_state(&backup)?;
        let zip_previous = zip_backup_state(&zip_backup)?;
        let marked = metadata_if_present(&marker)?.is_some();
        let action = recovery_action(previous, zip_previous, marked);
        if matches!(action, RecoveryAction::CheckLegacy)
            && pack_dir_exists(output)?
            && pack_zip_exists(&zip)?
        {
            let mut archive = zip::ZipArchive::new(fs::File::open(&zip)?)?;
            let mut meta = Vec::new();
            archive
                .by_name(&format!("{root_name}/meta.json"))?
                .read_to_end(&mut meta)?;
            let matches_zip = |dir: &Path| -> anyhow::Result<bool> {
                let path = dir.join("meta.json");
                let Some(metadata) = metadata_if_present(&path)? else {
                    return Ok(false);
                };
                Ok(metadata.is_file() && fs::read(path)? == meta)
            };
            if matches_zip(output)? {
                fs::remove_dir_all(&backup)?;
                return Ok(());
            }
            ensure!(
                matches_zip(&backup)?,
                "설치된 ZIP과 일치하는 팩 폴더가 없습니다"
            );
        }
        match action {
            RecoveryAction::Cleanup => match zip_previous {
                BackupState::Missing => {}
                BackupState::AbsentOriginal => fs::remove_dir(&zip_backup)?,
                BackupState::Saved => fs::remove_file(&zip_backup)?,
            },
            RecoveryAction::CheckLegacy | RecoveryAction::Rollback => {
                if zip_previous != BackupState::Missing && pack_zip_exists(&zip)? {
                    fs::remove_file(&zip)?;
                }
                match zip_previous {
                    BackupState::Missing => {}
                    BackupState::AbsentOriginal => fs::remove_dir(&zip_backup)?,
                    BackupState::Saved => fs::rename(&zip_backup, &zip)?,
                }
                if pack_dir_exists(output)? {
                    fs::remove_dir_all(output)?;
                }
                match previous {
                    BackupState::Missing => unreachable!(),
                    BackupState::AbsentOriginal => fs::remove_file(&backup)?,
                    BackupState::Saved => fs::rename(&backup, output)?,
                }
            }
        }
        if marked {
            fs::remove_file(marker)?;
        }
        Ok(())
    };
    recover().with_context(|| format!("팩 배포 복구 실패: {}", output.display()))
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
    copy_game_tables(&staging, output, cfg.game)?;
    require_gem_colors(&output.join("game/gems.json"))?;
    let assets_patch = copy_assets(&staging, output, cfg.game)?;
    copy_hints(repo, build_dir, output, cfg.game)?;
    copy_anoints(repo, output, cfg.game)?;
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
    metadata_if_present(&guide_source)?;
    let files = guide_files_in(&guide_source);
    let has_guide = !files.is_empty();
    if cfg.game == Game::Poe1 || has_guide {
        let guide = output.join("guide");
        fs::create_dir_all(&guide)?;
        for source in files {
            copy_file(
                &source,
                &guide.join(source.file_name().context("가이드 파일 이름이 없습니다")?),
            )?;
        }
        let notice = "NOTICE-Exile-UI.txt";
        copy_file(&guide_source.join(notice), &output.join(notice))
            .context("Exile-UI MIT 고지 파일을 복사하지 못했습니다")?;
    }
    if cfg.game == Game::Poe1 {
        fs::write(output.join(POB_NOTICE), POB_LICENSE)?;
        let license_path = repo.join("tools/extract/vendor/exile-leveling/LICENSE");
        check_file(&license_path)?;
        let license = fs::read_to_string(license_path)
            .context("exile-leveling MIT 라이선스를 읽지 못했습니다")?;
        fs::write(
            output.join("NOTICE-exile-leveling.txt"),
            format!(
                "원본: https://github.com/HeartofPhos/exile-leveling\n커밋: {}\nguide/ 가이드는 Exile-UI 기본 가이드를 거쳐 exile-leveling 경로 자료에서 파생했습니다.\n\n{license}",
                cfg.exile_leveling_commit
            ),
        )?;
    }
    let notice = match cfg.game {
        Game::Poe1 => {
            let tags = if tree_tags.is_empty() {
                "없음".into()
            } else {
                tree_tags.join(", ")
            };
            format!(
                "Path of Exile의 이름, 문구, 패시브 트리 데이터는 Grinding Gear Games의 권리다. 이 파일들은 게임 데이터에서 추출했다.\n아이콘 또한 게임 데이터에서 추출했다.\n추출 도구: {}\n패치: {}\n아이콘 추출 패치: {assets_patch}\n트리 태그: {tags}\n지난 리그 비교 태그: {legacy_tags}\n패시브 트리 자료: https://github.com/grindinggear/skilltree-export (태그별 data.json 원본 바이트)\n궤도 각도 출처: GGG skilltree-export 3.29.1 README (16칸), Path of Building PassiveTree.lua (3dbca44, MIT, 40칸, {POB_NOTICE})\n",
                extract.tool, cfg.patch,
            )
        }
        Game::Poe2 => format!(
            "Path of Exile 2의 이름, 문구, 아이콘은 Grinding Gear Games의 권리다.\n추출 원본: https://patch-poe2.poecdn.com\n추출 도구: {}\n패치: {}\n아이콘 추출 패치: {assets_patch}\n",
            extract.tool, cfg.patch,
        ),
    };
    fs::write(output.join("NOTICE-GGG.txt"), notice)?;
    let mut files = BTreeMap::new();
    files_in(output, Path::new(""), &mut files)?;
    let hashes = hash_files(&files)?;
    let meta_path = output.join("meta.json");
    add_member(&mut files, Path::new("meta.json"), meta_path.clone())?;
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
    fs::write(meta_path, json)?;
    let pack = DataPack::load(output, cfg.game)?;
    if cfg.game == Game::Poe1 {
        crate::check::read_trees(&pack, None)?;
    }
    crate::check::check_pack_guide(output, &pack)?;
    let id = ContentHashes::read(output, &meta.files)?.id();
    const ZIP_BUFFER_SIZE: usize = 64 * 1024;
    let mut zip = zip::ZipWriter::new(BufWriter::with_capacity(
        ZIP_BUFFER_SIZE,
        fs::File::create(zip_path)?,
    ));
    let options = SimpleFileOptions::default()
        .last_modified_time(zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)?);
    for (relative, path) in files {
        let method = if Path::new(&relative)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        zip.start_file(
            format!("{root_name}/{relative}"),
            options.compression_method(method),
        )?;
        let mut input = BufReader::with_capacity(ZIP_BUFFER_SIZE, fs::File::open(path)?);
        std::io::copy(&mut input, &mut zip)?;
    }
    zip.finish()?.flush()?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_packs_exclude_legacy_fonts_and_only_poe1_has_pob_notice() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        for game in [Game::Poe1, Game::Poe2] {
            let temp = tempfile::tempdir().unwrap();
            let repo = temp.path();
            let build_dir = repo.join("build");
            let cfg = BuildConfig {
                game,
                patch: "3.29.3.4".into(),
                tree_leagues: 0,
                tree_legacy_leagues: 0,
                exile_leveling_commit: String::new(),
                client_strings: Vec::new(),
            };
            let raw = build_dir.join("raw").join(&cfg.patch);
            fs::create_dir_all(&raw).unwrap();
            fs::write(
                raw.join("extract-meta.json"),
                serde_json::to_vec(&serde_json::json!({
                    "game": game.token(), "tool": "fixture",
                    "schema_sha256": "abc", "index_sha256": "def",
                }))
                .unwrap(),
            )
            .unwrap();
            let staging = build_dir.join("pack-staging").join(&cfg.patch);
            copy_staged_dir(&fixtures.join("datapack-mini"), &staging, "game").unwrap();
            let gems = staging.join("game/gems.json");
            let table: exile_core::datapack::Gems =
                serde_json::from_slice(&fs::read(&gems).unwrap()).unwrap();
            fs::write(gems, serde_json::to_vec(&table).unwrap()).unwrap();
            fs::write(
                staging.join("game/items.json"),
                r#"{"bases":{},"uniques":[]}"#,
            )
            .unwrap();
            for relative in assets::staged_files(game).chain([assets::SOURCE_PATCH_FILE.into()]) {
                let path = staging.join(relative);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, &cfg.patch).unwrap();
            }
            fs::create_dir(staging.join("fonts")).unwrap();
            fs::write(staging.join("fonts/legacy.ttf"), "stale staging file").unwrap();
            fs::write(staging.join(crate::tables::CURRENCY_NOTES_FILE), b"{}").unwrap();
            fs::write(staging.join("game/stale.bak"), b"old table").unwrap();
            if game == Game::Poe1 {
                fs::create_dir(repo.join("guide")).unwrap();
                fs::copy(
                    fixtures.join("guide/valid/act-1.toml"),
                    repo.join("guide/act-1.toml"),
                )
                .unwrap();
                fs::write(repo.join("guide/NOTICE-Exile-UI.txt"), "fixture notice").unwrap();
                let license_dir = repo.join("tools/extract/vendor/exile-leveling");
                fs::create_dir_all(&license_dir).unwrap();
                fs::write(license_dir.join("LICENSE"), "fixture license").unwrap();
            }

            let output = repo.join("pack");
            let zip_path = repo.join("pack.zip");
            fs::create_dir(&output).unwrap();
            let id = build(&build_dir, repo, &cfg, (3, 29), &output, &zip_path, "pack").unwrap();
            assert!(!output.join("fonts").exists());
            let mut zip = zip::ZipArchive::new(fs::File::open(zip_path).unwrap()).unwrap();
            let mut meta: Meta =
                serde_json::from_reader(zip.by_name("pack/meta.json").unwrap()).unwrap();
            assert!(!meta.files.keys().any(|name| name.starts_with("fonts/")));
            for (path, expected) in [
                (crate::tables::CURRENCY_NOTES_FILE, game == Game::Poe2),
                ("game/quest_rewards.json", game == Game::Poe1),
                ("game/stale.bak", false),
            ] {
                assert_eq!(output.join(path).exists(), expected, "{game:?} {path}");
                assert_eq!(meta.files.contains_key(path), expected, "{game:?} {path}");
                assert_eq!(
                    zip.by_name(&format!("pack/{path}")).is_ok(),
                    expected,
                    "{game:?} {path}"
                );
                assert!(staging.join(path).is_file());
            }
            assert!(
                !zip.file_names()
                    .any(|name| name.unwrap().starts_with("pack/fonts/"))
            );
            let entry = zip.by_name(&format!("pack/{POB_NOTICE}"));
            if game == Game::Poe1 {
                let mut notice = String::new();
                entry.unwrap().read_to_string(&mut notice).unwrap();
                assert_eq!(notice, POB_LICENSE);
                let path = output.join(POB_NOTICE);
                assert_eq!(notice, fs::read_to_string(&path).unwrap());
                assert_eq!(
                    meta.files.remove(POB_NOTICE).unwrap(),
                    hash_file(&path).unwrap()
                );
            } else {
                assert!(matches!(entry, Err(zip::result::ZipError::FileNotFound)));
                assert!(!meta.files.contains_key(POB_NOTICE));
            }
            assert_eq!(ContentHashes::read(&output, &meta.files).unwrap().id(), id);
        }
    }

    #[test]
    fn normalized_member_collision_preserves_the_first_path() {
        let mut files = BTreeMap::new();
        let name = "game/nested/file.txt";
        add_member(&mut files, Path::new(name), "first".into()).unwrap();
        let error = add_member(
            &mut files,
            Path::new(r"game\nested\file.txt"),
            "second".into(),
        )
        .unwrap_err();
        assert!(error.to_string().contains(name));
        assert_eq!(files, BTreeMap::from([(name.into(), "first".into())]));
    }
}
