use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use datapack_build::{
    check, config::BuildConfig, convert_route, exceptions::Exceptions, pack, tables,
};
use exile_core::datapack::DataPack;
use exile_core::datapack::install::InstallError;
use exile_core::game::Game;
use exile_core::tree::{data::TreeData, version::resolve};
use sha2::{Digest, Sha256};

static NEXT: AtomicU64 = AtomicU64::new(0);
const VENDOR_JSON_PATH: &str = "vendor/vendor_rewards.ko.json";
const VENDOR_LICENSE_PATH: &str = "vendor/LICENSE-vendor-data";
const TREE_FILES: [&str; 4] = [
    "tree/3.29.1b/data.json",
    "tree/3.28.0g/data.json",
    "tree/index.json",
    "tree/orbits.json",
];
const TREE_DATA: &str = r#"{ "nodes": {"10": {}}, "groups": {}, "constants": {"orbitRadii":[0], "skillsPerOrbit":[1]} }"#;
const TREE_CHANGES: &str = r#"{"target":"3_29","versions":{"3_27":{"tag":"3.27.0g","changed":[10]},"3_9":{"tag":"3.9.0","changed":[]}}}"#;
const EXILE_UI_NOTICE: &str = "fixture MIT notice";
const ICON_NAMES: [&str; 29] = [
    "quest",
    "quest_item",
    "waypoint",
    "portal",
    "town",
    "area_move",
    "kill",
    "trial",
    "buy",
    "crafting",
    "currency_chaos",
    "currency_exalted",
    "currency_divine",
    "travel_hideout",
    "travel_kingsmarch",
    "travel_monastery",
    "travel_menagerie",
    "travel_heist",
    "travel_sanctum",
    "travel_delve",
    "travel_guild",
    "dir_0",
    "dir_1",
    "dir_2",
    "dir_3",
    "dir_4",
    "dir_5",
    "dir_6",
    "dir_7",
];
const ASSETS_PATCH_PATH: &str = "build-cache/assets_patch.txt";
const ASSETS_PATCH: &str = "3.29.3.3";
const VENDOR_JSON: &str = r#"{
  "source": "https://www.poewiki.net/w/api.php",
  "license": "CC BY-NC-SA 3.0",
  "fetched_at": "2026-11-18T09:08:07Z",
  "rewards": [{
    "gem": "Metadata/Items/Gems/SkillGemBlight",
    "quest": "a1q1",
    "npc": "Metadata/NPC/Act1/Nessa",
    "act": 1,
    "classes": "all"
  }],
  "unresolved": []
}"#;
const VENDOR_LICENSE: &str = concat!(
    "Source: Path of Exile Wiki — https://www.poewiki.net/w/api.php\r\n",
    "Original authors: Path of Exile Wiki contributors (https://www.poewiki.net/)\r\n",
    "License: Creative Commons Attribution-NonCommercial-ShareAlike 3.0 Unported (CC BY-NC-SA 3.0)\r\n",
    "Original license: https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode\r\n",
    "Wiki Copyrights: https://www.poewiki.net/wiki/Project:Copyrights\r\n",
    "Fetched at: 2026-11-18T09:08:07Z\r\n",
    "Transformation: Wiki rows mapped to game IDs.\r\n",
);

struct Repo(PathBuf);
impl Repo {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "exile-pack-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        copy_dir(
            &fixtures.join("datapack-mini/game"),
            &root.join("build/pack-staging/3.29.3.4/game"),
        );
        let gems = root.join("build/pack-staging/3.29.3.4/game/gems.json");
        let table: exile_core::datapack::Gems =
            serde_json::from_slice(&fs::read(&gems).unwrap()).unwrap();
        fs::write(gems, serde_json::to_vec(&table).unwrap()).unwrap();
        fs::write(
            root.join("build/pack-staging/3.29.3.4/game/items.json"),
            r#"{"bases":{},"uniques":[{"en":"Test Unique","ko":"고유 견본"}]}"#,
        )
        .unwrap();
        copy_dir(&fixtures.join("guide/valid"), &root.join("guide"));
        fs::write(root.join("guide/NOTICE-Exile-UI.txt"), EXILE_UI_NOTICE).unwrap();
        let license = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/extract/vendor/exile-leveling/LICENSE");
        let vendor = root.join("tools/extract/vendor/exile-leveling");
        fs::create_dir_all(&vendor).unwrap();
        fs::copy(license, vendor.join("LICENSE")).unwrap();
        fs::create_dir_all(root.join("build/raw/3.29.3.4")).unwrap();
        fs::write(
            root.join("build/raw/3.29.3.4/extract-meta.json"),
            r#"{"tool":"pathofexile-dat@16.0.1","schema_sha256":"abc","index_sha256":"def"}"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("build/pack-staging/3.29.3.4/build-cache")).unwrap();
        fs::write(
            root.join("build/pack-staging/3.29.3.4/build-cache/private.json"),
            "{}",
        )
        .unwrap();
        let staging = root.join("build/pack-staging/3.29.3.4");
        fs::create_dir_all(staging.join("icons")).unwrap();
        fs::write(staging.join(ASSETS_PATCH_PATH), ASSETS_PATCH).unwrap();
        for (i, name) in ICON_NAMES.iter().enumerate() {
            image::RgbaImage::from_pixel(1, 1, image::Rgba([i as u8, 20, 30, 255]))
                .save(staging.join(format!("icons/{name}.png")))
                .unwrap();
        }
        for path in &TREE_FILES[..2] {
            let path = staging.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, TREE_DATA).unwrap();
        }
        fs::write(
            staging.join("tree/index.json"),
            r#"{"3_29":{"tag":"3.29.1b","file":"3.29.1b/data.json"},"3_28":{"tag":"3.28.0g","file":"3.28.0g/data.json"}}"#,
        )
        .unwrap();
        fs::write(
            staging.join("tree/orbits.json"),
            serde_json::to_vec(&serde_json::json!({"16": vec![0; 16], "40": vec![0; 40]})).unwrap(),
        )
        .unwrap();
        Self(root)
    }
    fn cfg(&self) -> BuildConfig {
        BuildConfig {
            game: exile_core::game::Game::Poe1,
            patch: "3.29.3.4".into(),
            tree_leagues: 2,
            tree_legacy_leagues: 0,
            exile_leveling_commit: "b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba".into(),
            client_strings: vec![],
        }
    }
    fn run(&self) -> anyhow::Result<PathBuf> {
        pack::run(&self.0.join("build"), &self.0, &self.cfg())
    }
    fn staging(&self) -> PathBuf {
        self.0.join("build/pack-staging/3.29.3.4")
    }
    fn stage_vendor(&self) {
        let staging = self.staging();
        fs::create_dir_all(staging.join("vendor")).unwrap();
        fs::write(staging.join(VENDOR_JSON_PATH), VENDOR_JSON).unwrap();
        fs::write(staging.join(VENDOR_LICENSE_PATH), VENDOR_LICENSE).unwrap();
    }
    fn assert_unpublished(&self) {
        assert_eq!(self.dist_entry_count(), 0);
    }
    fn assert_only_pack(&self, folder: &Path) {
        assert!(folder.is_dir());
        assert!(folder.with_added_extension("zip").is_file());
        assert_eq!(self.dist_entry_count(), 2);
    }
    fn dist_entry_count(&self) -> usize {
        fs::read_dir(self.0.join("dist"))
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().file_name() != ".assets-pack.lock")
            .count()
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn pack_is_loadable_hashed_and_reproducible() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    let name = folder.file_name().unwrap().to_str().unwrap();
    let id = name.strip_prefix("exile-gpui-data-3.29-").unwrap();
    assert_eq!(id.len(), 8);
    assert!(id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    assert_eq!(data.meta.format_version, 3);
    assert_eq!(data.meta.schema_hash, "sha256:abc");
    assert_eq!(data.meta.index_hash, "sha256:def");
    assert_eq!(data.meta.extractor, "pathofexile-dat@16.0.1");
    assert!(data.meta.wiki_fetched_at.is_none());
    assert_eq!(
        data.meta.guide_source.exile_leveling,
        Some(repo.cfg().exile_leveling_commit)
    );
    assert_eq!(data.meta.guide_source.repo, "unknown");
    assert!(data.meta.tool_version.ends_with(" (unknown)"));
    assert!(!folder.join("build-cache").exists());
    assert_eq!(
        data.meta.files.len(),
        12 + ICON_NAMES.len() + TREE_FILES.len()
    );
    assert!(data.meta.files.contains_key("game/regex_ko.json"));
    assert!(data.meta.files.contains_key("game/items.json"));
    assert_eq!(data.unique_en("고유 견본"), Some("Test Unique"));
    assert!(data.regex_ko.is_empty());
    for (path, hash) in &data.meta.files {
        let digest = Sha256::digest(fs::read(folder.join(path)).unwrap());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(*hash, format!("sha256:{hex}"));
        assert!(!path.contains('\\'));
    }
    assert!(!data.meta.files.contains_key("meta.json"));
    let zip = folder.with_added_extension("zip");
    let first = fs::read(&zip).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&first)).unwrap();
    let mut names = vec![];
    for i in 0..archive.len() {
        let file = archive.by_index(i).unwrap();
        assert!(file.name().unwrap().starts_with("datapack/"));
        let date = file.last_modified().unwrap();
        assert_eq!(
            (
                date.year(),
                date.month(),
                date.day(),
                date.hour(),
                date.minute(),
                date.second()
            ),
            (1980, 1, 1, 0, 0, 0)
        );
        names.push(file.name().unwrap().into_owned());
    }
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    sorted.dedup();
    assert_eq!(names, sorted, "normalized ZIP member names must be unique");
    let mut expected = data
        .meta
        .files
        .keys()
        .map(|path| format!("datapack/{path}"))
        .collect::<Vec<_>>();
    expected.push("datapack/meta.json".into());
    expected.sort();
    assert_eq!(names, expected);
    fs::write(folder.join("obsolete.txt"), "stale").unwrap();
    assert_eq!(repo.run().unwrap(), folder);
    assert!(!folder.join("obsolete.txt").exists());
    assert_eq!(fs::read(zip).unwrap(), first);
}

#[test]
fn pack_copies_tree_and_writes_tags_to_meta_and_notice() {
    use std::io::Read;

    let repo = Repo::new();
    let folder = repo.run().unwrap();
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    assert_eq!(data.meta.tree_tags, ["3.29.1b", "3.28.0g"]);
    let mut archive =
        zip::ZipArchive::new(fs::File::open(folder.with_added_extension("zip")).unwrap()).unwrap();
    for path in TREE_FILES {
        let expected = fs::read(repo.staging().join(path)).unwrap();
        assert_eq!(fs::read(folder.join(path)).unwrap(), expected, "{path}");
        let mut bytes = Vec::new();
        archive
            .by_name(&format!("datapack/{path}"))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, expected, "{path}");
        assert!(data.meta.files.contains_key(path), "{path}");
    }
    for (version, path) in [("3_29", TREE_FILES[0]), ("3_28", TREE_FILES[1])] {
        let tree = resolve(version, &data).unwrap();
        assert_eq!(tree.path, folder.join(path));
        assert!(TreeData::load(&tree.path).unwrap().nodes.contains_key(&10));
    }
    let notice = fs::read_to_string(folder.join("NOTICE-GGG.txt")).unwrap();
    assert!(
        notice
            .lines()
            .any(|line| line == "트리 태그: 3.29.1b, 3.28.0g")
    );
    assert!(notice.lines().any(|line| {
        line == "패시브 트리 자료: https://github.com/grindinggear/skilltree-export (태그별 data.json 원본 바이트)"
    }));
}

#[test]
fn pack_includes_legacy_comparison_and_resolves_missing_league() {
    let repo = Repo::new();
    let mut cfg = repo.cfg();
    cfg.tree_legacy_leagues = 2;
    let path = "tree/changes.json";
    fs::write(repo.staging().join(path), TREE_CHANGES).unwrap();

    let folder = pack::run(&repo.0.join("build"), &repo.0, &cfg).unwrap();
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    let tree = resolve("3_27", &data).unwrap();
    assert_eq!(tree.legacy.as_deref(), Some("3_27"));
    assert_eq!(tree.path, folder.join(TREE_FILES[0]));
    let mut archive =
        zip::ZipArchive::new(fs::File::open(folder.with_added_extension("zip")).unwrap()).unwrap();
    assert!(archive.by_name(&format!("datapack/{path}")).is_ok());
    assert!(data.meta.files.contains_key(path));
    let notice = fs::read_to_string(folder.join("NOTICE-GGG.txt")).unwrap();
    assert!(
        notice
            .lines()
            .any(|line| line == "지난 리그 비교 태그: 3.27.0g, 3.9.0")
    );
}

#[test]
fn pack_lists_the_nodes_that_cost_no_level_points() {
    let repo = Repo::new();
    fs::write(
        repo.staging().join(TREE_FILES[0]),
        r#"{ "nodes": {"10": {}, "11": {"classStartIndex": 0}, "12": {"ascendancyName": "Test"}},
            "groups": {}, "constants": {"orbitRadii":[0], "skillsPerOrbit":[1]} }"#,
    )
    .unwrap();

    let folder = repo.run().unwrap();
    let path = "tree/free_nodes.json";
    let listed: serde_json::Value =
        serde_json::from_slice(&fs::read(folder.join(path)).unwrap()).unwrap();
    assert_eq!(listed, serde_json::json!({"3_28": [], "3_29": [11, 12]}));
    let data = DataPack::load(&folder, Game::Poe1).unwrap();
    assert!(data.meta.files.contains_key(path));
}

#[test]
fn pack_requires_exact_tree_league_count() {
    let repo = Repo::new();
    let mut cfg = repo.cfg();
    for requested in [1, 3] {
        cfg.tree_leagues = requested;
        let error = pack::run(&repo.0.join("build"), &repo.0, &cfg).unwrap_err();
        assert_eq!(
            error.to_string(),
            "트리 자료가 없습니다. `datapack-build tree`를 먼저 실행하세요"
        );
        repo.assert_unpublished();
    }
}

#[test]
fn pack_requires_exact_legacy_league_count() {
    let repo = Repo::new();
    let changes = repo.staging().join("tree/changes.json");
    fs::write(&changes, TREE_CHANGES).unwrap();
    let mut cfg = repo.cfg();
    let assert_mismatch = |cfg: &_| {
        let error = pack::run(&repo.0.join("build"), &repo.0, cfg).unwrap_err();
        assert_eq!(
            error.to_string(),
            "지난 리그 트리 비교 자료가 설정과 다릅니다. `datapack-build tree`를 먼저 실행하세요"
        );
        repo.assert_unpublished();
    };
    for requested in [0, 1, 3] {
        cfg.tree_legacy_leagues = requested;
        assert_mismatch(&cfg);
    }

    fs::remove_file(changes).unwrap();
    cfg.tree_leagues = 0;
    assert_mismatch(&cfg);
}

#[test]
fn pack_rejects_tree_league_newer_than_build_patch() {
    let repo = Repo::new();
    let tree = repo.staging().join("tree");
    fs::rename(tree.join("3.28.0g"), tree.join("3.100.0")).unwrap();
    fs::write(
        tree.join("index.json"),
        r#"{"3_29":{"tag":"3.29.1b","file":"3.29.1b/data.json"},"3_100":{"tag":"3.100.0","file":"3.100.0/data.json"}}"#,
    )
    .unwrap();
    assert_eq!(
        repo.run().unwrap_err().to_string(),
        "트리 자료가 없습니다. `datapack-build tree`를 먼저 실행하세요"
    );
    repo.assert_unpublished();
}

#[test]
fn pack_fails_without_tree_staging() {
    let repo = Repo::new();
    fs::remove_dir_all(repo.staging().join("tree")).unwrap();
    assert_eq!(
        repo.run().unwrap_err().to_string(),
        "트리 자료가 없습니다. `datapack-build tree`를 먼저 실행하세요"
    );
    repo.assert_unpublished();
}

#[test]
fn pack_rejects_missing_indexed_tree_file() {
    let repo = Repo::new();
    fs::remove_file(repo.staging().join(TREE_FILES[1])).unwrap();
    assert_eq!(
        repo.run().unwrap_err().to_string(),
        "트리 자료가 없습니다: 3.28.0g. `datapack-build tree`를 먼저 실행하세요"
    );
    repo.assert_unpublished();
}

#[test]
fn check_rejects_broken_tree_file() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    for &relative in &TREE_FILES[..2] {
        let path = folder.join(relative);
        fs::write(&path, "{}").unwrap();
        let error = format!(
            "{:#}",
            check::run(&folder, exile_core::game::Game::Poe1).unwrap_err()
        );
        assert!(error.replace('\\', "/").contains(relative), "{error}");
        assert!(error.contains("트리 JSON이 올바르지 않습니다"), "{error}");
        fs::write(path, TREE_DATA).unwrap();
    }
}

#[test]
fn check_requires_declared_index_entries_and_orbits() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    for (file, replacement) in [
        ("index.json", None),
        ("index.json", Some("{}")),
        ("orbits.json", None),
    ] {
        let path = folder.join("tree").join(file);
        let original = fs::read(&path).unwrap();
        if let Some(text) = replacement {
            fs::write(&path, text).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        assert!(
            check::run(&folder, exile_core::game::Game::Poe1).is_err(),
            "{file} {replacement:?}"
        );
        fs::write(path, original).unwrap();
    }
}

#[test]
fn all_staged_assets_reach_pack_zip_and_meta() {
    use std::io::Read;

    let repo = Repo::new();
    let staging = repo.staging();
    fs::write(staging.join("icons/source.dds"), b"not an output").unwrap();
    let folder = repo.run().unwrap();
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    let mut archive =
        zip::ZipArchive::new(fs::File::open(folder.with_added_extension("zip")).unwrap()).unwrap();
    for path in ICON_NAMES.iter().map(|name| format!("icons/{name}.png")) {
        let expected = fs::read(staging.join(&path)).unwrap();
        assert_eq!(fs::read(folder.join(&path)).unwrap(), expected, "{path}");
        let mut archived = Vec::new();
        archive
            .by_name(&format!("datapack/{path}"))
            .unwrap()
            .read_to_end(&mut archived)
            .unwrap();
        assert_eq!(archived, expected, "{path}");
        let digest: String = Sha256::digest(&expected)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(data.meta.files[&path], format!("sha256:{digest}"));
    }
    assert!(!folder.join("icons/source.dds").exists());
    assert!(!data.meta.files.contains_key("icons/source.dds"));
    assert!(!folder.join(ASSETS_PATCH_PATH).exists());
    assert!(!data.meta.files.contains_key(ASSETS_PATCH_PATH));
    assert!(
        archive
            .by_name(&format!("datapack/{ASSETS_PATCH_PATH}"))
            .is_err()
    );
    let notice = fs::read_to_string(folder.join("NOTICE-GGG.txt")).unwrap();
    let pack_patch_line = format!("패치: {}", data.meta.patch);
    let assets_patch_line = format!("아이콘 추출 패치: {ASSETS_PATCH}");
    assert!(notice.lines().any(|line| line == pack_patch_line));
    assert!(notice.lines().any(|line| line == assets_patch_line));
}

#[test]
fn missing_staged_asset_cannot_publish_pack() {
    let repo = Repo::new();
    let published = repo.run().unwrap();
    let icon = repo.staging().join("icons/dir_7.png");
    fs::remove_file(icon).unwrap();
    let error = format!("{:#}", repo.run().unwrap_err());
    assert!(error.contains("dir_7.png"), "{error}");
    repo.assert_only_pack(&published);
}

#[test]
fn pack_from_assets_without_currency_icons_still_builds() {
    // `-AssetsFrom`으로 화폐 그림을 뽑기 전의 에셋을 다시 쓰는 경우. 앱은 단위 이름을 적는다.
    let repo = Repo::new();
    for unit in ["chaos", "exalted", "divine"] {
        fs::remove_file(repo.staging().join(format!("icons/currency_{unit}.png"))).unwrap();
    }
    let folder = repo.run().unwrap();
    assert!(!folder.join("icons/currency_chaos.png").exists());
    assert!(folder.join("icons/dir_7.png").is_file());
}

#[test]
fn missing_asset_source_patch_cannot_publish_pack() {
    let repo = Repo::new();
    fs::remove_file(repo.staging().join(ASSETS_PATCH_PATH)).unwrap();
    let error = format!("{:#}", repo.run().unwrap_err());
    assert!(
        error.contains("`datapack-build assets`를 다시 실행하세요"),
        "{error}"
    );
    repo.assert_unpublished();
}

#[test]
fn vendor_json_and_license_are_both_packaged() {
    use std::io::Read;

    let repo = Repo::new();
    repo.stage_vendor();
    fs::write(repo.staging().join("vendor/report.json"), "{}").unwrap();
    fs::write(repo.staging().join("build-cache/private.pob"), "fixture").unwrap();
    let folder = repo.run().unwrap();
    let mut archive =
        zip::ZipArchive::new(fs::File::open(folder.with_added_extension("zip")).unwrap()).unwrap();
    for (path, bytes) in [
        (VENDOR_JSON_PATH, VENDOR_JSON.as_bytes()),
        (VENDOR_LICENSE_PATH, VENDOR_LICENSE.as_bytes()),
    ] {
        assert_eq!(fs::read(folder.join(path)).unwrap(), bytes);
        let mut archived = Vec::new();
        archive
            .by_name(&format!("datapack/{path}"))
            .unwrap()
            .read_to_end(&mut archived)
            .unwrap();
        assert_eq!(archived, bytes);
    }
    assert!(!folder.join("vendor/report.json").exists());
    assert!(!folder.join("build-cache").exists());
    assert!(archive.by_name("datapack/vendor/report.json").is_err());
    assert!(archive.by_name("datapack/build-cache/private.pob").is_err());
}

#[test]
fn vendor_without_license_fails_pack() {
    let repo = Repo::new();
    let published = repo.run().unwrap();
    repo.stage_vendor();
    fs::remove_file(repo.staging().join(VENDOR_LICENSE_PATH)).unwrap();
    assert!(repo.run().is_err());
    repo.assert_only_pack(&published);
}

#[test]
fn license_without_vendor_json_fails_pack() {
    let repo = Repo::new();
    let published = repo.run().unwrap();
    repo.stage_vendor();
    fs::remove_file(repo.staging().join(VENDOR_JSON_PATH)).unwrap();
    assert!(repo.run().is_err());
    repo.assert_only_pack(&published);
}

#[test]
fn nonregular_vendor_files_cannot_publish_pack() {
    for relative in [VENDOR_JSON_PATH, VENDOR_LICENSE_PATH] {
        let repo = Repo::new();
        repo.stage_vendor();
        let published = repo.run().unwrap();
        let path = repo.staging().join(relative);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();

        let error = repo.run().unwrap_err().to_string();
        let rejected_path = error
            .strip_prefix("일반 파일이 아닌 항목: ")
            .unwrap_or_else(|| panic!("expected nonregular file rejection: {error}"));
        assert_eq!(Path::new(rejected_path), path.as_path());
        repo.assert_only_pack(&published);
    }
}

#[test]
fn vendor_timestamp_reaches_meta() {
    let repo = Repo::new();
    repo.stage_vendor();
    let data = DataPack::load(&repo.run().unwrap(), exile_core::game::Game::Poe1).unwrap();
    assert_eq!(
        data.meta.wiki_fetched_at.as_deref(),
        Some("2026-11-18T09:08:07Z")
    );
}

#[test]
fn vendor_and_regex_override_hashes_are_in_meta() {
    let repo = Repo::new();
    repo.stage_vendor();
    let regex = r#"["Metadata/Items/Gems/SkillGemBlight"]"#;
    fs::write(repo.staging().join("game/regex_ko.json"), regex).unwrap();
    let data = DataPack::load(&repo.run().unwrap(), exile_core::game::Game::Poe1).unwrap();
    for (path, bytes) in [
        (VENDOR_JSON_PATH, VENDOR_JSON.as_bytes()),
        (VENDOR_LICENSE_PATH, VENDOR_LICENSE.as_bytes()),
        ("game/regex_ko.json", regex.as_bytes()),
    ] {
        let hex: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let hash = format!("sha256:{hex}");
        assert_eq!(data.meta.files.get(path), Some(&hash), "{path}");
    }
}

#[test]
fn pack_without_vendor_still_works() {
    let repo = Repo::new();
    fs::create_dir(repo.staging().join("vendor")).unwrap();
    fs::remove_file(repo.staging().join("game/regex_ko.json")).unwrap();
    let folder = repo.run().unwrap();
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    assert!(data.vendor.is_none());
    assert!(data.meta.wiki_fetched_at.is_none());
    assert!(!data.meta.files.contains_key(VENDOR_JSON_PATH));
    assert!(!data.meta.files.contains_key(VENDOR_LICENSE_PATH));
    assert!(!data.meta.files.contains_key("game/regex_ko.json"));
    assert!(!folder.join("vendor").exists());
}

#[test]
fn pack_carries_the_anoint_recipes_the_app_reads() {
    use exile_core::anoints::{AnointDatabase, LoadStatus, RECIPES_FILE};
    let repo = Repo::new();
    let recipes = r#"{"amulets":[{"name":"Acrimony","oils":[1,10,10],"stats":[]}],"rings":[]}"#;
    fs::write(repo.staging().join(RECIPES_FILE), recipes).unwrap();
    let folder = repo.run().unwrap();
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    assert!(data.meta.files.contains_key(RECIPES_FILE));
    assert_eq!(
        AnointDatabase::load(exile_core::game::Game::Poe1, &folder).1,
        LoadStatus::Loaded(1)
    );
}

#[test]
fn load_rejects_missing_or_corrupt_registered_vendor_rewards() {
    let repo = Repo::new();
    repo.stage_vendor();
    let folder = repo.run().unwrap();
    let path = folder.join(VENDOR_JSON_PATH);
    fs::remove_file(&path).unwrap();
    assert!(DataPack::load(&folder, exile_core::game::Game::Poe1).is_err());
    fs::write(path, "{").unwrap();
    assert!(DataPack::load(&folder, exile_core::game::Game::Poe1).is_err());
}

#[test]
fn invalid_vendor_json_cannot_publish_pack() {
    let repo = Repo::new();
    repo.stage_vendor();
    for (case, json) in [
        ("malformed JSON", "{".to_owned()),
        (
            "invalid reward schema",
            VENDOR_JSON.replace(r#""all""#, "[]"),
        ),
        (
            "unapproved source",
            VENDOR_JSON.replace(
                "https://www.poewiki.net/w/api.php",
                "https://example.invalid",
            ),
        ),
        (
            "wrong license",
            VENDOR_JSON.replace("CC BY-NC-SA 3.0", "CC BY-SA 3.0"),
        ),
        (
            "timestamp disagreement",
            VENDOR_JSON.replace("09:08:07", "09:08:08"),
        ),
    ] {
        fs::write(repo.staging().join(VENDOR_JSON_PATH), json).unwrap();
        assert!(repo.run().is_err(), "{case}");
        repo.assert_unpublished();
    }
}

#[test]
fn invalid_vendor_notice_cannot_publish_pack() {
    let repo = Repo::new();
    repo.stage_vendor();
    for (case, original, replacement) in [
        ("source", "/w/api.php", "/wiki/"),
        (
            "license name",
            "Creative Commons Attribution-NonCommercial-ShareAlike",
            "CC0",
        ),
        ("license version", "CC BY-NC-SA 3.0", "CC BY-NC-SA 4.0"),
        ("legalcode URL", "/3.0/legalcode", "/3.0/legalcode-notice"),
        ("copyrights link", "Wiki Copyrights:", "Unrelated link:"),
        (
            "duplicate license field",
            "Original license:",
            "License: CC BY-NC-SA 3.0\nOriginal license:",
        ),
        ("fetched at", "09:08:07", "09:08:08"),
    ] {
        fs::write(
            repo.staging().join(VENDOR_LICENSE_PATH),
            VENDOR_LICENSE.replace(original, replacement),
        )
        .unwrap();
        assert!(repo.run().is_err(), "{case}");
        repo.assert_unpublished();
    }
}

#[test]
fn matching_invalid_vendor_timestamps_cannot_publish_pack() {
    let repo = Repo::new();
    repo.stage_vendor();
    for bad_stamp in ["", "2026-02-30T09:08:07Z", "2026-11-18T25:08:07Z"] {
        for (path, content) in [
            (VENDOR_JSON_PATH, VENDOR_JSON),
            (VENDOR_LICENSE_PATH, VENDOR_LICENSE),
        ] {
            fs::write(
                repo.staging().join(path),
                content.replace("2026-11-18T09:08:07Z", bad_stamp),
            )
            .unwrap();
        }
        assert!(repo.run().is_err(), "{bad_stamp:?}");
        repo.assert_unpublished();
    }
}

#[test]
fn pack_rejects_zip_entries_the_installer_refuses_before_publishing() {
    let repo = Repo::new();
    let published = repo.run().unwrap();
    let zip = fs::read(published.with_added_extension("zip")).unwrap();
    fs::write(repo.staging().join("tree/bad\u{7f}.txt"), "extra").unwrap();

    let error = repo.run().unwrap_err();
    assert_eq!(
        error.downcast_ref::<InstallError>(),
        Some(&InstallError::Entry),
        "{error:#}"
    );
    repo.assert_only_pack(&published);
    assert_eq!(
        fs::read(published.with_added_extension("zip")).unwrap(),
        zip
    );
}

#[test]
fn invalid_guide_cannot_replace_a_completed_pack() {
    let repo = Repo::new();
    let published = repo.run().unwrap();
    let zip = fs::read(published.with_added_extension("zip")).unwrap();
    fs::write(repo.0.join("guide/act-1.toml"), "broken = [").unwrap();
    assert!(repo.run().is_err());
    repo.assert_only_pack(&published);
    DataPack::load(&published, exile_core::game::Game::Poe1).unwrap();
    assert_eq!(
        fs::read(published.with_added_extension("zip")).unwrap(),
        zip
    );
}

#[test]
fn pack_restores_an_interrupted_release_before_a_failed_build() {
    for game in Game::ALL {
        let repo = Repo::new();
        let build = repo.0.join("build");
        let cfg = BuildConfig { game, ..repo.cfg() };
        fs::write(
            build.join("raw/3.29.3.4/extract-meta.json"),
            serde_json::to_vec(&serde_json::json!({
                "game": game, "tool": "fixture", "schema_sha256": "abc", "index_sha256": "def"
            }))
            .unwrap(),
        )
        .unwrap();
        let run = || pack::run(&build, &repo.0, &cfg);
        let output = run().unwrap();
        let pack = DataPack::load(&output, game).unwrap();
        let zip = output.with_added_extension("zip");
        let backup = output.with_added_extension("prev");
        let zip_backup = zip.with_added_extension("prev");
        let marker = output.with_added_extension("publishing");
        let original: Vec<_> = pack
            .meta
            .files
            .keys()
            .map(String::as_str)
            .chain(["meta.json"])
            .map(|relative| output.join(relative))
            .chain([zip.clone()])
            .map(|path| {
                let bytes = fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect();
        fs::write(repo.staging().join(".tables-incomplete"), "").unwrap();
        let recover = || {
            let error = run().unwrap_err();
            assert!(
                error.to_string().contains(".tables-incomplete"),
                "{error:#}"
            );
            assert!(!backup.exists());
            assert!(!zip_backup.exists());
            assert!(!marker.exists());
        };
        let assert_original = || {
            assert!(!output.join("release-b").exists());
            for (path, bytes) in &original {
                assert_eq!(fs::read(path).unwrap(), *bytes, "{}", path.display());
            }
        };

        fs::File::create_new(&marker).unwrap();
        recover();
        assert_original();

        for step in 0..4 {
            fs::File::create_new(&marker).unwrap();
            fs::rename(&output, &backup).unwrap();
            if step >= 1 {
                fs::create_dir(&output).unwrap();
                fs::write(output.join("release-b"), "new directory").unwrap();
            }
            if step >= 2 {
                fs::rename(&zip, &zip_backup).unwrap();
            }
            if step >= 3 {
                fs::write(&zip, "new ZIP").unwrap();
            }
            recover();
            assert_original();
        }

        fs::File::create_new(&marker).unwrap();
        fs::rename(&output, &backup).unwrap();
        fs::create_dir(&output).unwrap();
        fs::write(output.join("release-b"), "new directory").unwrap();
        fs::rename(&zip, &zip_backup).unwrap();
        fs::rename(&zip_backup, &zip).unwrap();
        for _ in 0..2 {
            recover();
            assert_original();
        }

        fs::File::create_new(&marker).unwrap();
        fs::write(&zip_backup, "retired ZIP").unwrap();
        recover();
        assert_original();

        fs::remove_dir_all(&output).unwrap();
        fs::remove_file(&zip).unwrap();
        for step in 0..4 {
            fs::File::create_new(&marker).unwrap();
            fs::File::create_new(&backup).unwrap();
            if step >= 1 {
                fs::create_dir(&output).unwrap();
            }
            if step >= 2 {
                fs::create_dir(&zip_backup).unwrap();
            }
            if step >= 3 {
                fs::write(&zip, "first ZIP").unwrap();
            }
            recover();
            assert!(!output.exists());
            assert!(!zip.exists());
        }
    }
}

#[test]
fn pack_preserves_unmarked_backups_and_live_outputs() {
    for extension in ["prev", "zip.prev"] {
        let repo = Repo::new();
        let output = repo.run().unwrap();
        let zip = output.with_added_extension("zip");
        let backup = output.with_added_extension(extension);
        let original = fs::read(&zip).unwrap();
        let meta = fs::read(output.join("meta.json")).unwrap();
        fs::write(&backup, "orphan").unwrap();
        assert!(repo.run().is_err());
        assert_eq!(fs::read(&backup).unwrap(), b"orphan");
        assert_eq!(fs::read(&zip).unwrap(), original);
        assert_eq!(fs::read(output.join("meta.json")).unwrap(), meta);
    }
}

#[test]
fn interrupted_tables_block_pack_and_route_conversion_until_rerun() {
    let repo = Repo::new();
    let cfg = BuildConfig {
        client_strings: vec!["ItemDisplayStringClass".into()],
        ..repo.cfg()
    };
    let ex = Exceptions::default();
    let build = repo.0.join("build");
    let staging = repo.staging();
    let raw = build.join("raw").join(&cfg.patch);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/raw-mini");
    copy_dir(&fixture.join("tables"), &raw.join("tables"));
    fs::write(
        raw.join("extract-meta.json"),
        r#"{"patch":"3.29.3.4","tool":"fixture","schema_sha256":"abc","index_sha256":"def"}"#,
    )
    .unwrap();
    fs::remove_file(repo.0.join("guide/act-2.toml")).unwrap();
    fs::write(
        repo.0.join("guide/act-1.toml"),
        "[meta]\nformat_version=3\nact=1\ndatapack_min='3.29'\n[[section]]\nid='test'\n[[section.page]]\narea='1_1_town'\n[[section.page.step]]\nid='a1-001'\ntext='Town'\n",
    )
    .unwrap();
    let routes = build.join("routes");
    fs::create_dir(&routes).unwrap();
    for act in 1..=10 {
        let route = serde_json::json!({
            "act": act,
            "commit": cfg.exile_leveling_commit,
            "lines": [{
                "line": 1, "kind": "step", "cond": null, "area_after": "1_1_town",
                "parts": [{"type": "generic", "value": "Town"}]
            }]
        });
        fs::write(routes.join(format!("act-{act}.json")), route.to_string()).unwrap();
    }
    let tables = || tables::run(&raw, &cfg, &ex, &staging);
    let convert = || convert_route::run(&build, &repo.0, &cfg, &ex);
    tables().unwrap();
    let published = repo.run().unwrap();
    convert().unwrap();

    let names = staging.join("game/names.json");
    let previous_names = fs::read(&names).unwrap();
    let areas = raw.join("tables/English/WorldAreas.json");
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(&areas).unwrap()).unwrap();
    let town = rows.iter_mut().find(|row| row["Id"] == "1_1_town").unwrap();
    town["Name"] = serde_json::json!("New town name");
    fs::write(areas, serde_json::to_vec(&rows).unwrap()).unwrap();
    let marker = staging.join(".tables-incomplete");
    let owner = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(staging.join(".assets-pack.lock"))
        .unwrap();
    owner.try_lock().unwrap();
    for error in [tables().unwrap_err(), convert().unwrap_err()] {
        assert!(
            format!("{error:#}").contains(".assets-pack.lock"),
            "{error:#}"
        );
    }
    owner.unlock().unwrap();
    drop(owner);
    assert!(!marker.exists());
    assert_eq!(fs::read(&names).unwrap(), previous_names);

    let rewards = staging.join("game/quest_rewards.json");
    let previous_rewards = fs::read(&rewards).unwrap();
    fs::remove_file(&rewards).unwrap();
    fs::create_dir(&rewards).unwrap();
    let error = tables().unwrap_err();
    assert!(
        format!("{error:#}").contains("quest_rewards.json"),
        "{error:#}"
    );
    assert_ne!(fs::read(&names).unwrap(), previous_names);
    assert!(marker.is_file());
    fs::remove_dir(&rewards).unwrap();
    fs::write(&rewards, previous_rewards).unwrap();

    for error in [repo.run().unwrap_err(), convert().unwrap_err()] {
        assert!(
            format!("{error:#}").contains(".tables-incomplete"),
            "{error:#}"
        );
    }
    repo.assert_only_pack(&published);
    tables().unwrap();
    assert!(!marker.exists());
    assert_ne!(repo.run().unwrap(), published);
    convert().unwrap();
    assert!(
        fs::read_to_string(repo.0.join("tools/datapack/converted/act-1.toml"))
            .unwrap()
            .contains("New town name")
    );
}

#[test]
fn pack_cannot_install_while_dist_is_locked() {
    let repo = Repo::new();
    let published = repo.run().unwrap();
    let path = repo.0.join("dist").join(".assets-pack.lock");
    let owner = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    owner.try_lock().unwrap();
    let error = repo.run().unwrap_err().to_string();
    assert!(error.contains(path.to_str().unwrap()), "{error}");
    repo.assert_only_pack(&published);
}

#[test]
fn missing_guides_cannot_publish_pack() {
    let repo = Repo::new();
    fs::remove_dir_all(repo.0.join("guide")).unwrap();
    assert!(repo.run().is_err());
    repo.assert_unpublished();
}

#[cfg(any(unix, windows))]
fn leave_dangling_act(guide: &Path) {
    let act = guide.join("act-1.toml");
    let target = guide.join("linked-source");
    fs::remove_file(&act).unwrap();
    fs::create_dir(&target).unwrap();
    link_directory(&target, &act);
    fs::remove_dir(&target).unwrap();
    assert!(
        fs::read_dir(guide)
            .unwrap()
            .any(|entry| entry.unwrap().path() == act)
    );
    assert!(fs::metadata(&act).is_err());
    assert!(guide.join("act-2.toml").is_file());
}

#[cfg(any(unix, windows))]
fn assert_act_lookup_failed(error: anyhow::Error) {
    use std::io::{Error, ErrorKind};

    assert_eq!(
        error.downcast_ref::<Error>().map(Error::kind),
        Some(ErrorKind::NotFound),
        "{error:#}"
    );
}

#[cfg(any(unix, windows))]
#[test]
fn pack_rejects_uninspectable_act_entry() {
    let repo = Repo::new();
    leave_dangling_act(&repo.0.join("guide"));

    assert_act_lookup_failed(repo.run().unwrap_err());
    repo.assert_unpublished();
}

#[cfg(any(unix, windows))]
#[test]
fn check_and_replay_reject_uninspectable_act_entry() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    leave_dangling_act(&folder.join("guide"));

    assert_act_lookup_failed(check::run(&folder, Game::Poe1).unwrap_err());
    assert_act_lookup_failed(datapack_build::replay::run(&folder, Game::Poe1, 3).unwrap_err());
}

#[test]
fn cli_check_and_replay_work_without_build_config() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    for command in ["check", "replay"] {
        let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
            .current_dir(&repo.0)
            .args([command, "--pack"])
            .arg(&folder)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if command == "replay" {
            assert!(String::from_utf8_lossy(&output.stdout).ends_with("실패 수: 0\n"));
        }
    }
    fs::write(folder.join("guide/act-1.toml"), "broken = [").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .args(["check", "--pack"])
        .arg(folder)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("오류 Parse:"));
}

fn run_diff(repo: &Repo, old: &Path, new: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .current_dir(&repo.0)
        .arg("diff")
        .arg(old)
        .arg(new)
        .output()
        .unwrap()
}

fn diff(repo: &Repo, old: &Path, new: &Path) -> String {
    let output = run_diff(repo, old, new);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn write_diff_pack(root: &Path, patch: &str, files: &[(&str, &str)]) {
    let files: std::collections::BTreeMap<_, _> = files
        .iter()
        .map(|&(relative, contents)| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
            let hash = Sha256::digest(contents);
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            (relative, format!("sha256:{hex}"))
        })
        .collect();
    let meta = serde_json::json!({ "patch": patch, "files": files });
    fs::write(root.join("meta.json"), meta.to_string()).unwrap();
}

#[test]
fn diff_ignores_provenance_and_normalizes_vendor_json() {
    let repo = Repo::new();
    let old = repo.0.join("old");
    let new = repo.0.join("new");
    for (folder, patch, vendor, provenance) in [
        (
            &old,
            "3.29.3.4",
            r#"{"rewards":[{"gem":"G","act":1}],"fetched_at":"old"}"#,
            "0",
        ),
        (
            &new,
            "3.29.3.5",
            r#"{ "fetched_at": "new", "rewards": [ { "act": 1, "gem": "G" } ] }"#,
            "1",
        ),
    ] {
        write_diff_pack(
            folder,
            patch,
            &[
                ("game/gems.json", "old game bytes"),
                (VENDOR_JSON_PATH, vendor),
                (VENDOR_LICENSE_PATH, provenance),
                ("NOTICE-GGG.txt", provenance),
                ("NOTICE-exile-leveling.txt", provenance),
            ],
        );
    }
    assert_eq!(
        diff(&repo, &old, &new),
        "자료 패치: 3.29.3.4 → 3.29.3.5\n내용 같음 (624df6c7)\n"
    );
}

#[test]
fn diff_reports_id_changes_and_limits_samples() {
    let repo = Repo::new();
    let old = repo.0.join("old");
    let new = repo.0.join("new");
    let mut new_names = serde_json::json!({
        "WorldAreas": {"area_existing": {"en": "Existing", "act": 2}},
        "FutureTable": {"same": {"en": "Same"}},
    });
    for i in (1..=12).rev() {
        new_names["WorldAreas"][format!("area_{i:02}")] = serde_json::json!({"act": 1});
    }
    write_diff_pack(
        &old,
        "3.29.3.4",
        &[
            (
                "game/names.json",
                r#"{"WorldAreas":{"area_existing":{"en":"Existing","act":1}},"BaseItemTypes":{"gem_removed":{"en":"Removed"}},"FutureTable":{"same":{"en":"Same"}}}"#,
            ),
            ("game/gems.json", r#"{"gem_existing":{"required_level":1}}"#),
        ],
    );
    write_diff_pack(
        &new,
        "3.29.3.5",
        &[
            ("game/names.json", &new_names.to_string()),
            ("game/gems.json", r#"{"gem_existing":{"required_level":4}}"#),
        ],
    );

    let output = diff(&repo, &old, &new);
    assert!(
        output.starts_with(concat!(
            "자료 패치: 3.29.3.4 → 3.29.3.5\n",
            "변경: game/gems.json\n",
            "  gems: 추가 0, 삭제 0, 변경 1\n",
            "    변경: gem_existing\n",
            "변경: game/names.json\n",
            "  BaseItemTypes: 추가 0, 삭제 1, 변경 0\n",
            "    삭제: gem_removed\n",
            "  WorldAreas: 추가 12, 삭제 0, 변경 1\n",
            "    추가: area_01, area_02, area_03, area_04, area_05, ",
            "area_06, area_07, area_08, area_09, area_10, … 외 2개\n",
            "    변경: area_existing\n",
            "바뀐 파일 2개 (",
        )),
        "{output}"
    );
}

#[test]
fn diff_reports_path_for_invalid_id_json() {
    let repo = Repo::new();
    let old = repo.0.join("old");
    let new = repo.0.join("new");
    for (path, contents, expected) in [
        ("game/gems.json", "invalid", "팩 JSON 읽기 실패"),
        ("game/gems.json", "[]", "최상위 값이 JSON 객체가 아닙니다"),
        (
            "game/names.json",
            r#"{"WorldAreas":[]}"#,
            "WorldAreas 묶음이 JSON 객체가 아닙니다",
        ),
    ] {
        write_diff_pack(&old, "3.29.3.4", &[(path, "{}")]);
        write_diff_pack(&new, "3.29.3.5", &[(path, contents)]);
        let output = run_diff(&repo, &old, &new);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
        let native_path = path.replace('/', std::path::MAIN_SEPARATOR_STR);
        assert!(
            stderr.contains(path) || stderr.contains(&native_path),
            "{stderr}"
        );
    }
}

#[test]
fn changed_game_file_changes_pack_name_and_diff() {
    let repo = Repo::new();
    let old = repo.run().unwrap();
    fs::write(
        repo.staging().join("game/items.json"),
        r#"{"bases":{},"uniques":[{"en":"Changed","ko":"고유 견본"}]}"#,
    )
    .unwrap();
    let new = repo.run().unwrap();
    assert_ne!(old, new);
    let id = |folder: &Path| {
        folder
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("exile-gpui-data-3.29-")
            .unwrap()
            .to_owned()
    };
    let (old_id, new_id) = (id(&old), id(&new));
    assert_eq!(
        diff(&repo, &old, &new),
        format!(
            "자료 패치: 3.29.3.4 → 3.29.3.4\n변경: game/items.json\n바뀐 파일 1개 ({old_id} → {new_id})\n"
        )
    );
}

#[test]
fn diff_lists_added_and_removed_paths_in_order() {
    let repo = Repo::new();
    let old = repo.0.join("old");
    let new = repo.0.join("new");
    for (folder, files) in [
        (&old, ["game/b.json", "game/c.json"]),
        (&new, ["game/a.json", "game/d.json"]),
    ] {
        write_diff_pack(folder, "3.29.3.4", &files.map(|path| (path, "{}")));
    }
    let output = diff(&repo, &old, &new);
    assert!(output.contains(
        "\n추가: game/a.json\n삭제: game/b.json\n삭제: game/c.json\n추가: game/d.json\n바뀐 파일 4개 ("
    ));
}

#[test]
fn diff_rejects_modified_or_missing_manifest_files() {
    let repo = Repo::new();
    let old = repo.0.join("old");
    let new = repo.0.join("new");
    for relative in ["game/gems.json", "game/names.json"] {
        write_diff_pack(&old, "3.29.3.4", &[(relative, "{}")]);
        write_diff_pack(&new, "3.29.3.5", &[(relative, r#"{"added":{}}"#)]);
        let path = new.join(relative);
        for (contents, expected) in [
            (Some(r#"{"changed":{}}"#), "팩 파일 해시 불일치"),
            (None, "팩 파일 읽기 실패"),
        ] {
            if let Some(contents) = contents {
                fs::write(&path, contents).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            let output = run_diff(&repo, &old, &new);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{stderr}");
            assert!(output.stdout.is_empty());
            assert!(stderr.contains(expected), "{stderr}");
            assert!(stderr.contains(path.to_str().unwrap()), "{stderr}");
        }
    }
}

#[test]
fn cli_anonymize_range_without_build_config() {
    let repo = Repo::new();
    let input = repo.0.join("input.txt");
    let output = repo.0.join("output.txt");
    fs::write(&input, include_str!("../fixtures/log_sample.txt")).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .current_dir(&repo.0)
        .arg("anonymize-log")
        .arg(&input)
        .arg(&output)
        .args(["--from-line", "2", "--to-line", "4"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(output).unwrap();
    assert_eq!(text.lines().count(), 3);
    assert!(!text.contains("seed 1"));
}

#[test]
fn semantic_guide_error_removes_pack() {
    let repo = Repo::new();
    let path = repo.0.join("guide/act-1.toml");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("area = \"1_1_1\"", "area = \"not-an-area\"");
    fs::write(path, text).unwrap();
    assert!(repo.run().is_err());
    repo.assert_unpublished();
}

#[test]
fn replay_failure_prints_combination_variant_step_area_and_count() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .args(["replay", "--pack"])
        .arg(folder)
        .args(["--lookahead", "0"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let first = stdout.lines().next().unwrap();
    assert!(first.starts_with("bandit="));
    assert!(first.contains(" Plain a1-001 "));
    assert!(stdout.lines().last().unwrap().starts_with("실패 수: "));
    assert!(!stdout.ends_with("실패 수: 0\n"));
}

#[test]
fn cli_pack_uses_build_config_and_cli_patch() {
    let repo = Repo::new();
    fs::create_dir_all(repo.0.join("tools/datapack")).unwrap();
    fs::write(
        repo.0.join("tools/datapack/build.toml"),
        "tree_leagues = 0\nexile_leveling_commit = \"test-commit\"\nclient_strings = []\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .arg("--repo")
        .arg(&repo.0)
        .arg("--build-dir")
        .arg(repo.0.join("build"))
        .args(["--patch", "3.29.3.4", "pack"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let path = stdout
        .lines()
        .last()
        .unwrap()
        .strip_prefix("출력: ")
        .unwrap();
    let folder = Path::new(path);
    let pack = DataPack::load(folder, exile_core::game::Game::Poe1).unwrap();
    assert!(pack.meta.tree_tags.is_empty());
    assert!(!folder.join("tree").exists());
    assert_eq!(
        pack.meta.guide_source.exile_leveling.as_deref(),
        Some("test-commit")
    );
    let notice = fs::read_to_string(folder.join("NOTICE-GGG.txt")).unwrap();
    assert!(notice.contains("Path of Exile의 이름, 문구, 패시브 트리 데이터는 Grinding Gear Games의 권리다. 이 파일들은 게임 데이터에서 추출했다."));
    assert!(notice.contains("pathofexile-dat@16.0.1"));
    assert!(notice.contains("3.29.3.4"));
    assert!(notice.contains("트리 태그: 없음"));
    let metadata = fs::read_to_string(folder.join("meta.json")).unwrap();
    assert!(metadata.ends_with("}\n"));
}

const HINT_JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01,
    0x01, 0x01, 0x11, 0x00, 0xff, 0xc4, 0x00, 0x26, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xda, 0x00, 0x08,
    0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0x3f, 0xff, 0xd9,
];

#[test]
fn poe2_pack_omits_staged_trees_and_checks_its_own_optional_guide() {
    let repo = Repo::new();
    let build = repo.0.join("build");
    fs::write(
        build.join("raw/3.29.3.4/extract-meta.json"),
        r#"{"game":"poe2","tool":"fixture","schema_sha256":"abc","index_sha256":"def"}"#,
    )
    .unwrap();
    let cfg = BuildConfig {
        game: Game::Poe2,
        tree_leagues: 0,
        ..repo.cfg()
    };
    // 룬형성 시세가 보상 줄의 룬을 알아보는 자료.
    let runes = [
        exile_core::rune_ninja::RUNESHAPES_FILE,
        "icons/rune_fire.png",
    ];
    for file in runes {
        fs::write(repo.staging().join(file), "[]").unwrap();
    }
    let folder = pack::run(&build, &repo.0, &cfg).unwrap();
    for file in runes {
        assert!(folder.join(file).is_file(), "{file}");
    }
    assert!(!folder.join("tree").exists());
    assert!(!folder.join("guide").exists());
    assert!(!folder.join("hints").exists());
    check::run(&folder, Game::Poe2).unwrap();

    // 룬형태 조합 보상의 이름이 빠진 팩은 배포 전 검사에서 막힌다.
    let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .args(["--game", "poe2", "check", "--pack"])
        .arg(&folder)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let mut pack = exile_core::datapack::DataPack::load(&folder, Game::Poe2).unwrap();
    let error = check::rune_rewards(&pack).unwrap_err().to_string();
    assert!(String::from_utf8_lossy(&output.stderr).contains(&error));
    let (_, missing) = error.split_once("개: ").unwrap();
    let missing: Vec<_> = missing.split(", ").collect();
    assert!(missing.contains(&"올로스의 영웅담"), "{error}");
    assert!(!missing.contains(&"고유 반지"), "시세가 없는 보상이다");
    pack.items.uniques = missing
        .iter()
        .map(|name| exile_core::datapack::NameEntry {
            en: format!("{name} (en)"),
            ko: (*name).into(),
        })
        .collect();
    check::rune_rewards(&pack).unwrap();

    let guide = repo.0.join("guide-poe2");
    fs::create_dir(&guide).unwrap();
    let act = r#"
[meta]
format_version = 3
act = 1
datapack_min = "3.29"

[[section]]
id = "beach"

[[section.page]]
area = "1_1_1"

[[section.page.step]]
id = "a1-001"
text = "{@hint:길}을 따라 진행하세요."
hint = "road+sign"
"#;
    fs::write(guide.join("act-1.toml"), act).unwrap();
    let notice = "NOTICE-Exile-UI.txt";
    fs::write(guide.join(notice), "fixture MIT notice").unwrap();
    let hints = repo.0.join("tools/datapack/hints/poe2");
    fs::create_dir_all(&hints).unwrap();
    let hints_notice = "NOTICE-Exile-UI-hints.txt";
    fs::write(hints.join(hints_notice), "이미지 가이드 고지").unwrap();
    let hash: String = Sha256::digest(HINT_JPEG)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    fs::write(
        hints.join("files.sha256"),
        format!("{hash}  road+sign.jpg\n"),
    )
    .unwrap();
    let cache = build.join("hints");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("unlisted.jpg"), HINT_JPEG).unwrap();
    let error = pack::run(&build, &repo.0, &cfg).unwrap_err();
    assert!(format!("{error:#}").contains("이미지 가이드 캐시가 불완전합니다"));
    fs::write(cache.join("road+sign.jpg"), HINT_JPEG).unwrap();
    let folder = pack::run(&build, &repo.0, &cfg).unwrap();
    assert_eq!(
        fs::read_to_string(folder.join("guide/act-1.toml")).unwrap(),
        act
    );
    assert_eq!(
        fs::read_to_string(folder.join(notice)).unwrap(),
        "fixture MIT notice"
    );
    assert!(!folder.join("guide/act-2.toml").exists());
    assert_eq!(
        fs::read(folder.join("hints/road+sign.jpg")).unwrap(),
        HINT_JPEG
    );
    assert!(!folder.join("hints/unlisted.jpg").exists());
    assert!(!folder.join("hints/files.sha256").exists());
    assert_eq!(
        fs::read_to_string(folder.join(hints_notice)).unwrap(),
        "이미지 가이드 고지"
    );
    let pack = DataPack::load(&folder, Game::Poe2).unwrap();
    assert!(pack.meta.files.contains_key("hints/road+sign.jpg"));
    assert!(pack.meta.files.contains_key(hints_notice));
    check::run(&folder, Game::Poe2).unwrap();

    fs::write(folder.join("hints/road+sign.jpg"), b"invalid JPEG").unwrap();
    let error = check::run(&folder, Game::Poe2).unwrap_err();
    assert!(error.to_string().contains("이미지 가이드 JPEG 검사 실패"));
    assert!(error.to_string().contains("road+sign.jpg"));

    fs::remove_file(folder.join("hints/road+sign.jpg")).unwrap();
    assert!(check::run(&folder, Game::Poe2).is_err());

    fs::write(folder.join("guide/act-1.toml"), "broken = [").unwrap();
    assert!(check::run(&folder, Game::Poe2).is_err());
}

#[test]
fn poe1_pack_includes_both_guide_notices_and_hashes() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    let notice = fs::read_to_string(folder.join("NOTICE-exile-leveling.txt")).unwrap();
    assert!(notice.contains("https://github.com/HeartofPhos/exile-leveling"));
    assert!(notice.contains(&repo.cfg().exile_leveling_commit));
    assert!(notice.contains("Exile-UI 기본 가이드를 거쳐"));
    let license =
        fs::read_to_string(repo.0.join("tools/extract/vendor/exile-leveling/LICENSE")).unwrap();
    assert!(notice.ends_with(&license));
    let exile_ui = "NOTICE-Exile-UI.txt";
    assert_eq!(
        fs::read_to_string(folder.join(exile_ui)).unwrap(),
        EXILE_UI_NOTICE
    );
    assert!(!folder.join("guide").join(exile_ui).exists());
    let data = DataPack::load(&folder, exile_core::game::Game::Poe1).unwrap();
    assert!(data.meta.files.contains_key("NOTICE-exile-leveling.txt"));
    assert!(data.meta.files.contains_key(exile_ui));
}

#[test]
fn invalid_patch_is_rejected_before_touching_paths() {
    let repo = Repo::new();
    let scratch = repo.0.join("invalid-patch-check");
    let build_dir = scratch.join("build");
    let sentinel = repo.0.join("keep.txt");
    fs::write(&sentinel, "do not delete").unwrap();
    fs::create_dir_all(repo.0.join("tools/datapack")).unwrap();
    fs::write(
        repo.0.join("tools/datapack/build.toml"),
        "tree_leagues = 0\nexile_leveling_commit = \"test-commit\"\nclient_strings = []\n",
    )
    .unwrap();

    for bad_patch in ["../../..", "../escape", "3.29/../../x", "invalid", "3", ""] {
        let mut cfg = repo.cfg();
        cfg.patch = bad_patch.into();
        let err = pack::run(&build_dir, &repo.0, &cfg).unwrap_err();
        assert!(
            err.to_string().contains("잘못된 패치 번호"),
            "{bad_patch:?}: {err}"
        );
        assert!(
            sentinel.exists(),
            "{bad_patch:?} must not remove repo files"
        );
        assert!(!scratch.exists(), "{bad_patch:?} must not create staging");
        assert!(
            !repo.0.join("dist").exists(),
            "{bad_patch:?} must not create dist"
        );

        let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
            .arg("--repo")
            .arg(&repo.0)
            .arg("--build-dir")
            .arg(&build_dir)
            .args(["--patch", bad_patch, "tables"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{bad_patch:?} must fail in CLI");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("잘못된 패치 번호"),
            "{bad_patch:?}: {stderr}"
        );
    }
}

fn tiny_jpeg() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut bytes)
        .encode(&[90; 12], 2, 2, image::ExtendedColorType::Rgb8)
        .unwrap();
    bytes
}

#[test]
fn layout_lock_remains_exclusive_across_cache_replacement() {
    let repo = Repo::new();
    repo.run().unwrap();
    let build = repo.0.join("build");
    let cache = build.join("layouts");
    fs::create_dir(&cache).unwrap();
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(build.join(".layouts-lock/.assets-pack.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let assert_locked = || {
        let error = repo.run().unwrap_err();
        assert!(
            format!("{error:#}").contains("배치 그림 캐시 잠금"),
            "{error:#}"
        );
    };
    assert_locked();
    fs::rename(&cache, build.join("old-layouts")).unwrap();
    fs::create_dir(&cache).unwrap();
    assert_locked();
    drop(lock);
    fs::remove_dir(cache).unwrap();
    repo.run().unwrap();
}

#[test]
fn pack_copies_cached_layouts_and_check_rejects_unreadable_ones() {
    let repo = Repo::new();
    let folder = repo.run().unwrap();
    assert!(
        !folder.join("layouts").exists(),
        "받지 않았으면 넣지 않는다"
    );

    let cache = repo.0.join("build/layouts");
    let zones = cache.join("zones");
    fs::create_dir_all(&zones).unwrap();
    let names = ["1_1_2 1.jpg", "1_1_2 x.jpg", "explanation.jpg"];
    let jpeg = tiny_jpeg();
    for name in names {
        fs::write(zones.join(name), &jpeg).unwrap();
    }
    let list: std::collections::BTreeMap<_, _> = names.iter().map(|name| (*name, 1)).collect();
    fs::write(
        cache.join("file-list.json"),
        serde_json::to_vec(&list).unwrap(),
    )
    .unwrap();
    let notice = "NOTICE-Exile-UI-layouts.txt";
    let notices = repo.0.join("tools/datapack/layouts/poe1");
    fs::create_dir_all(&notices).unwrap();
    fs::write(notices.join(notice), "레이아웃 고지").unwrap();

    let folder = repo.run().unwrap();
    assert_eq!(fs::read(folder.join("layouts/1_1_2 1.jpg")).unwrap(), jpeg);
    assert!(folder.join("layouts/1_1_2 x.jpg").is_file());
    assert!(!folder.join("layouts/explanation.jpg").exists());
    assert_eq!(
        fs::read_to_string(folder.join(notice)).unwrap(),
        "레이아웃 고지"
    );
    let data = DataPack::load(&folder, Game::Poe1).unwrap();
    assert!(data.meta.files.contains_key("layouts/1_1_2 1.jpg"));
    assert!(data.meta.files.contains_key(notice));
    check::run(&folder, Game::Poe1).unwrap();

    let picture = folder.join("layouts/1_1_2 1.jpg");
    fs::write(&picture, b"not a jpeg").unwrap();
    let error = check::run(&folder, Game::Poe1).unwrap_err();
    assert!(error.to_string().contains("지역 배치 그림 JPEG 검사 실패"));
    fs::write(&picture, &jpeg).unwrap();
    fs::write(folder.join("layouts/1_1_2 q.jpg"), &jpeg).unwrap();
    let error = check::run(&folder, Game::Poe1).unwrap_err();
    assert!(error.to_string().contains("이름이 올바르지 않습니다"));

    fs::remove_file(zones.join("1_1_2 x.jpg")).unwrap();
    let error = repo.run().unwrap_err();
    assert!(format!("{error:#}").contains("불완전"), "{error:#}");
}

#[cfg(any(unix, windows))]
fn link_directory(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();

    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(target, link).is_err() {
        junction(target, link);
    }
}

#[cfg(windows)]
pub(super) fn junction(target: &Path, link: &Path) {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "New-Item -ItemType Junction -Path $env:EXILE_TEST_LINK -Target $env:EXILE_TEST_LINK_TARGET -ErrorAction Stop | Out-Null"])
        .env("EXILE_TEST_LINK", link)
        .env("EXILE_TEST_LINK_TARGET", target)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(windows)]
#[test]
fn diff_rejects_a_game_junction_with_matching_manifest_hashes() {
    let repo = Repo::new();
    let old = repo.0.join("old");
    let new = repo.0.join("new");
    let relative = "game/names.json";
    write_diff_pack(&old, "3.29.3.4", &[(relative, "{}")]);
    write_diff_pack(&new, "3.29.3.5", &[(relative, r#"{"added":{}}"#)]);
    let link = new.join("game");
    let sibling = repo.0.join("outside-game");
    fs::rename(&link, &sibling).unwrap();
    junction(&sibling, &link);

    let output = run_diff(&repo, &old, &new);
    fs::remove_dir(&link).unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("심볼릭 링크 또는 재분석 지점"), "{stderr}");
}

#[cfg(any(unix, windows))]
#[test]
fn pack_rejects_linked_walk_roots_and_intermediate_source_dirs() {
    for (step, relative) in ["game", "game/linked", "icons", "game"]
        .into_iter()
        .enumerate()
    {
        let repo = Repo::new();
        let staging = repo.0.join("build/pack-staging/3.29.3.4");
        let link = staging.join(relative);
        let target = repo.0.join("linked-source");
        if link.exists() {
            fs::rename(&link, &target).unwrap();
        } else {
            fs::create_dir(&target).unwrap();
            fs::write(target.join("sample"), "synthetic").unwrap();
        }
        link_directory(&target, &link);
        let mut cfg = repo.cfg();
        if step == 3 {
            cfg.game = Game::Poe2;
            let extract = repo.0.join("build/raw/3.29.3.4/extract-meta.json");
            let mut meta: serde_json::Value =
                serde_json::from_slice(&fs::read(&extract).unwrap()).unwrap();
            meta["game"] = serde_json::json!("poe2");
            fs::write(extract, serde_json::to_vec(&meta).unwrap()).unwrap();
        }
        let result = pack::run(&repo.0.join("build"), &repo.0, &cfg);
        #[cfg(unix)]
        fs::remove_file(&link).unwrap();
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        let error = result.expect_err("linked source must fail");
        assert!(
            format!("{error:#}").contains("심볼릭 링크 또는 재분석 지점"),
            "step={step}: {error:#}"
        );
    }
}

#[cfg(unix)]
#[test]
fn pack_rejects_two_paths_that_normalize_to_one_zip_member() {
    let repo = Repo::new();
    let game = repo.0.join("build/pack-staging/3.29.3.4/game");
    fs::create_dir(game.join("nested")).unwrap();
    fs::write(game.join("nested/file.txt"), "first").unwrap();
    fs::write(game.join(r"nested\file.txt"), "second").unwrap();
    let error = repo.run().expect_err("duplicate ZIP member must fail");
    assert!(
        format!("{error:#}").contains("중복된 ZIP 멤버 경로: game/nested/file.txt"),
        "{error:#}"
    );
}
