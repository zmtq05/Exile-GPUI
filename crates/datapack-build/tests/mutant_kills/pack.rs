use std::fs;
use std::path::{Path, PathBuf};

use datapack_build::{config::BuildConfig, pack};
use exile_core::{chat_macros::fast_travel_icon_destinations, datapack::DataPack, game::Game};

use super::{mini_pack, write_guide, write_tables};

const PATCH: &str = "3.29.3.4";

fn staging(root: &Path) -> PathBuf {
    root.join("build/pack-staging").join(PATCH)
}

fn config() -> BuildConfig {
    BuildConfig {
        game: Game::Poe1,
        patch: PATCH.into(),
        tree_leagues: 0,
        tree_legacy_leagues: 0,
        exile_leveling_commit: String::new(),
        client_strings: vec![],
    }
}

fn run(root: &Path) -> anyhow::Result<PathBuf> {
    pack::run(&root.join("build"), root, &config())
}

fn staged_pack() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let raw = root.join("build/raw").join(PATCH);
    fs::create_dir_all(&raw).unwrap();
    fs::write(
        raw.join("extract-meta.json"),
        r#"{"tool":"fixture","schema_sha256":"abc","index_sha256":"def"}"#,
    )
    .unwrap();
    let stage = staging(root);
    write_tables(&stage, &mini_pack());
    fs::create_dir(stage.join("build-cache")).unwrap();
    fs::write(stage.join("build-cache/assets_patch.txt"), PATCH).unwrap();
    let icons = stage.join("icons");
    fs::create_dir(&icons).unwrap();
    let required = [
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
    ];
    for name in required
        .into_iter()
        .map(str::to_owned)
        .chain((0..8).map(|i| format!("dir_{i}")))
        .chain(fast_travel_icon_destinations(Game::Poe1).map(|name| format!("travel_{name}")))
    {
        fs::write(icons.join(format!("{name}.png")), b"fixture").unwrap();
    }
    write_guide(root);
    fs::write(root.join("guide/NOTICE-Exile-UI.txt"), "fixture").unwrap();
    let vendor = root.join("tools/extract/vendor/exile-leveling");
    fs::create_dir_all(&vendor).unwrap();
    fs::write(vendor.join("LICENSE"), "fixture").unwrap();
    repo
}

#[cfg(unix)]
#[test]
fn dangling_asset_marker_reports_invalid_data() {
    use std::io::{Error, ErrorKind};

    let repo = staged_pack();
    let marker = staging(repo.path()).join(".assets-incomplete");
    std::os::unix::fs::symlink("missing", &marker).unwrap();
    let error = run(repo.path()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<Error>().map(Error::kind),
        Some(ErrorKind::InvalidData)
    );
    fs::remove_file(marker).unwrap();
    run(repo.path()).unwrap();
}

#[test]
fn matching_vendor_timestamps_still_require_a_two_digit_month() {
    let repo = staged_pack();
    let vendor = staging(repo.path()).join("vendor");
    fs::create_dir(&vendor).unwrap();
    let fixture = mini_pack();
    let original = fixture.meta.wiki_fetched_at.unwrap();
    let publish = |timestamp: &str| {
        for file in ["vendor_rewards.ko.json", "LICENSE-vendor-data"] {
            let text = fs::read_to_string(fixture.dir.join("vendor").join(file)).unwrap();
            fs::write(vendor.join(file), text.replace(&original, timestamp)).unwrap();
        }
        run(repo.path())
    };

    assert!(publish("2026-1-17T15:13:16Z").is_err());
    let canonical = "2026-01-17T15:13:16Z";
    let output = publish(canonical).unwrap();
    let pack = DataPack::load(&output, Game::Poe1).unwrap();
    assert_eq!(pack.meta.wiki_fetched_at.as_deref(), Some(canonical));
}

#[test]
fn pack_records_the_source_revision_when_built_from_a_git_checkout() {
    let repo = staged_pack();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(repo.path())
            .env("GIT_DIR", repo.path().join(".git"))
            .env("GIT_WORK_TREE", repo.path())
            .env_remove("GIT_INDEX_FILE")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "--quiet"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--no-gpg-sign",
        "--allow-empty",
        "--quiet",
        "-m",
        "fixture",
    ]);
    let head = git(&["rev-parse", "--short", "HEAD"]);
    let output = run(repo.path()).unwrap();
    let meta = DataPack::load(&output, Game::Poe1).unwrap().meta;
    assert_eq!(meta.guide_source.repo, head.trim());
    assert!(meta.tool_version.contains(head.trim()));
}

#[test]
fn recovery_only_claims_eight_hex_digit_release_ids_in_the_current_league() {
    let repo = staged_pack();
    let dist = repo.path().join("dist");
    fs::create_dir(&dist).unwrap();
    let marker = |name: &str| dist.join(format!("exile-gpui-data-{name}.publishing"));
    let interrupted = marker("3.29-2ad3beef");
    fs::write(&interrupted, "").unwrap();
    let unrelated = [
        "3.29-1234567",
        "3.29-123456789",
        "3.29-abcdefgh",
        "3.28-2ad3beef",
    ];
    for name in unrelated {
        fs::write(marker(name), "keep").unwrap();
    }

    run(repo.path()).unwrap();
    assert!(!interrupted.exists());
    for name in unrelated {
        assert_eq!(fs::read(marker(name)).unwrap(), b"keep", "{name}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn failed_replacement_restores_the_previous_archive_and_directory() {
    let repo = staged_pack();
    let output = run(repo.path()).unwrap();
    let archive = output.with_added_extension("zip");
    let original_zip = fs::read(&archive).unwrap();
    let original_meta = fs::read(output.join("meta.json")).unwrap();
    fs::write(
        repo.path()
            .join("build/raw")
            .join(PATCH)
            .join("extract-meta.json"),
        r#"{"tool":"updated","schema_sha256":"abc","index_sha256":"def"}"#,
    )
    .unwrap();

    // Linux에서 읽기 전용 폴더는 같은 부모 아래에서 이름을 바꿀 수 있지만 다른 부모로 옮길 수 없다.
    if !denied_when_read_only(&output, || run(repo.path()).map(drop)) {
        return;
    }
    assert_eq!(fs::read(output.join("meta.json")).unwrap(), original_meta);
    assert_eq!(fs::read(&archive).unwrap(), original_zip);

    assert_eq!(run(repo.path()).unwrap(), output);
    assert_ne!(fs::read(archive).unwrap(), original_zip);
}

#[cfg(target_os = "linux")]
fn denied_when_read_only(dir: &Path, attempt: impl FnOnce() -> anyhow::Result<()>) -> bool {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::PermissionsExt;

    let permissions = fs::metadata(dir).unwrap().permissions();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
    // root 등 디렉터리 권한을 우회하는 환경에서는 거부를 재현할 수 없다.
    let blocked = fs::File::create_new(dir.join("probe")).is_err();
    let result = blocked.then(attempt);
    fs::set_permissions(dir, permissions).unwrap();
    if let Some(result) = result {
        let error = result.unwrap_err();
        assert_eq!(
            error.downcast_ref::<Error>().map(Error::kind),
            Some(ErrorKind::PermissionDenied),
            "{error:#}"
        );
    }
    blocked
}

#[cfg(target_os = "linux")]
#[test]
fn asset_build_reports_write_denial_even_when_it_can_lock_staging() {
    let repo = tempfile::tempdir().unwrap();
    let dir = staging(repo.path());
    fs::create_dir_all(&dir).unwrap();
    fs::File::create_new(dir.join(".assets-pack.lock")).unwrap();

    denied_when_read_only(&dir, || {
        datapack_build::assets::run(&repo.path().join("build"), &config(), PATCH)
    });
}

#[cfg(target_os = "linux")]
#[test]
fn an_interrupted_build_cannot_block_the_next_publication() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let repo = staged_pack();
    let root = repo.path();
    let dist = root.join("dist");
    fs::create_dir(&dist).unwrap();
    fs::create_dir_all(root.join("tools/datapack")).unwrap();
    fs::write(
        root.join("tools/datapack/build.toml"),
        "tree_leagues = 0\nclient_strings = []\n",
    )
    .unwrap();

    // 입력을 열린 파이프로 두면 배포 준비 중에 프로세스를 확실히 중단할 수 있다.
    let meta = root.join("build/raw").join(PATCH).join("extract-meta.json");
    let saved = fs::read(&meta).unwrap();
    fs::remove_file(&meta).unwrap();
    std::os::unix::fs::symlink("/dev/stdin", &meta).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .current_dir(root)
        .args(["--patch", PATCH, "pack"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let started = || {
        fs::read_dir(&dist)
            .unwrap()
            .any(|entry| entry.unwrap().path().is_dir())
    };
    while !started() && start.elapsed() < Duration::from_secs(5) {
        assert!(child.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(started());

    fs::remove_file(&meta).unwrap();
    fs::write(meta, saved).unwrap();
    let output = run(root).unwrap();
    DataPack::load(&output, Game::Poe1).unwrap();
    assert!(output.with_added_extension("zip").is_file());
}
