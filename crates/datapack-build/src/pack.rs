//! 검사한 게임 데이터, 가이드와 선택적 상인 자료를 재현 가능한 zip으로 포장한다.
//!
//! `datapack-build [--patch <패치>] [--build-dir build] [--repo .] pack`.
//! `dist/exile-gpui-data-<패치>/`와 같은 이름의 zip을 만든다.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail, ensure};
use exile_core::datapack::{DATAPACK_FORMAT, DataPack, GuideSource, Meta, TreeIndex};
use exile_core::guide::guide_files_in;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

use crate::assets;
use crate::config::BuildConfig;

const VENDOR_JSON: &str = "vendor/vendor_rewards.ko.json";
const VENDOR_NOTICE: &str = "vendor/LICENSE-vendor-data";
const WIKI_SOURCE: &str = "https://www.poewiki.net/w/api.php";
const WIKI_LICENSE: &str = "CC BY-NC-SA 3.0";
const WIKI_LICENSE_NOTICE: &str =
    "Creative Commons Attribution-NonCommercial-ShareAlike 3.0 Unported (CC BY-NC-SA 3.0)";
const WIKI_LEGALCODE: &str = "https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode";
const WIKI_COPYRIGHTS: &str = "https://www.poewiki.net/wiki/Project:Copyrights";

#[derive(Deserialize)]
struct ExtractMeta {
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

fn copy_tree(staging: &Path, output: &Path, tags: &[String]) -> anyhow::Result<Option<TreeIndex>> {
    let Some(first) = tags.first() else {
        return Ok(None);
    };
    let index = crate::tree::index(tags)?;
    let tree = staging.join("tree");
    for tag in tags {
        ensure!(
            tree.join(tag).join("data.json").is_file(),
            "트리 자료가 없습니다: {tag}. `datapack-build tree`를 먼저 실행하세요"
        );
    }
    ensure!(
        tree.join("index.json").is_file() && tree.join("orbits.json").is_file(),
        "트리 자료가 없습니다: {first}. `datapack-build tree`를 먼저 실행하세요"
    );
    copy_staged_dir(staging, output, "tree")?;
    Ok(Some(index))
}

/// A v1 table without `color` is readable by the app but cannot be published as v2.
fn require_gem_colors(path: &Path) -> anyhow::Result<()> {
    use serde::de::{Deserializer as _, IgnoredAny, MapAccess, Visitor};
    #[derive(Deserialize)]
    struct Gem {
        #[serde(rename = "color")]
        _color: exile_core::datapack::GemColor,
    }
    struct Table;
    impl<'de> Visitor<'de> for Table {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a gem table with explicit colors")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while map.next_entry::<IgnoredAny, Gem>()?.is_some() {}
            Ok(())
        }
    }
    let file = std::io::BufReader::new(fs::File::open(path)?);
    serde_json::Deserializer::from_reader(file)
        .deserialize_map(Table)
        .with_context(|| format!("{}: 형식 2 젬 color 검사 실패", path.display()))
}

fn copy_assets(staging: &Path, output: &Path) -> anyhow::Result<()> {
    let incomplete = staging.join(assets::INCOMPLETE_FILE);
    match fs::symlink_metadata(&incomplete) {
        Ok(_) => bail!("staging 에셋 생성 미완료: {}", incomplete.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("{} 확인 실패", incomplete.display()));
        }
    }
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
    let bytes = timestamp.as_bytes();
    if !matches!(
        bytes,
        [
            _,
            _,
            _,
            _,
            b'-',
            _,
            _,
            b'-',
            _,
            _,
            b'T',
            _,
            _,
            b':',
            _,
            _,
            b':',
            _,
            _,
            b'Z'
        ]
    ) {
        return false;
    }
    let number = |start: usize, end: usize| {
        bytes[start..end].iter().try_fold(0_u16, |value, &digit| {
            digit
                .is_ascii_digit()
                .then(|| value * 10 + u16::from(digit - b'0'))
        })
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        number(0, 4),
        number(5, 7),
        number(8, 10),
        number(11, 13),
        number(14, 16),
        number(17, 19),
    ) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap =
                year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
            28 + u16::from(leap)
        }
        _ => return false,
    };
    (1..=days).contains(&day) && hour < 24 && minute < 60 && second < 60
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
/// staging에서 게임, 아이콘·글꼴, 트리 및 선택적 상인 자료를 가져온다.
pub fn run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<PathBuf> {
    exile_core::patch::PatchVersion::parse(&cfg.patch)
        .with_context(|| format!("잘못된 패치 번호: {}", cfg.patch))?;
    let _lock = crate::staging::Lock::acquire(&build_dir.join("pack-staging").join(&cfg.patch))?;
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
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    copy_staged_dir(&staging, output, "game")?;
    require_gem_colors(&output.join("game/gems.json"))?;
    copy_assets(&staging, output)?;
    let tree_index = copy_tree(&staging, output, &cfg.tree_tags)?;
    let wiki_fetched_at = copy_vendor(&staging, output)?;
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
            "Path of Exile의 이름, 문구, 패시브 트리 데이터는 Grinding Gear Games의 권리다. 이 파일들은 게임 데이터에서 추출했다.\n아이콘과 글꼴 또한 아래와 같은 패치의 게임 데이터에서 추출했다.\n추출 도구: {}\n패치: {}\n트리 태그: {}\n패시브 트리 자료: https://github.com/grindinggear/skilltree-export (태그별 data.json 원본 바이트)\n궤도 각도 출처: GGG skilltree-export 3.29.1 README (16칸), Path of Building PassiveTree.lua (3dbca44, MIT, 40칸)\n",
            extract.tool,
            cfg.patch,
            if cfg.tree_tags.is_empty() {
                "없음".into()
            } else {
                cfg.tree_tags.join(", ")
            },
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
        wiki_fetched_at,
        tree_tags: cfg.tree_tags.clone(),
        guide_source: GuideSource {
            exile_leveling: cfg.exile_leveling_commit.clone(),
            repo: revision,
        },
        files: hashes,
    };
    let json = serde_json::to_string_pretty(&meta)? + "\n";
    fs::write(output.join("meta.json"), json)?;
    let pack = DataPack::load(output)?;
    crate::check::read_trees(&pack, tree_index.as_ref())?;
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
