use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

use super::{Trace, export};
use exile_core::{
    app_release::AppFolder,
    datapack::{
        DataPack, Meta,
        install::{
            InstallCancellation, InstallError, StagedPack, extract_and_install,
            restore_loadable_backup,
        },
        manifest::Pack,
    },
    game::Game,
    guide::sources::file_hash,
};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

const GAME: Game = Game::Poe1;

fn archive(home: &Path) -> Pack {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini");
    let mut meta: Meta =
        serde_json::from_slice(&fs::read(fixture.join("meta.json")).unwrap()).unwrap();
    let path = home.join("test.zip");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    for name in [
        "game/gems.json",
        "game/names.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
        "guide/.gitkeep",
        "vendor/LICENSE-vendor-data",
        "vendor/vendor_rewards.ko.json",
    ] {
        let file = fixture.join(name);
        meta.files
            .insert(name.into(), format!("sha256:{}", file_hash(&file).unwrap()));
        zip.start_file(format!("datapack/{name}"), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&fs::read(file).unwrap()).unwrap();
    }
    let metadata = home.join("meta.json");
    fs::write(&metadata, serde_json::to_vec(&meta).unwrap()).unwrap();
    zip.start_file("datapack/meta.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&fs::read(&metadata).unwrap()).unwrap();
    zip.finish().unwrap();
    Pack {
        game: GAME,
        format_version: meta.format_version,
        patch: meta.patch,
        file: "test.zip".into(),
        size: fs::metadata(&path).unwrap().len(),
        sha256: file_hash(&path).unwrap(),
        meta_sha256: file_hash(&metadata).unwrap(),
    }
}

fn state(dir: &Path) -> &'static str {
    if !dir.exists() {
        "missing"
    } else if DataPack::load(dir, GAME).is_ok() {
        "valid"
    } else {
        "damaged"
    }
}

fn inspect(name: &'static str, home: &Path) -> Trace {
    let mut trace = Trace::new(name);
    let live = home.join("datapack");
    trace.step(
        "Inspect",
        "",
        (
            state(&live),
            state(&live.with_extension("prev")),
            home.join("exile-gpui-update/version").exists(),
        ),
    );
    trace
}

fn download(name: &'static str, cancel: bool, retry: bool) -> Trace {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let pack = archive(home);
    let mut trace = inspect(name, home);
    let token = InstallCancellation::default();
    if cancel {
        let accepted = token.request_cancel();
        trace.step(
            "Cancel",
            "",
            (accepted, token.is_cancelled(), token.is_committing()),
        );
    }
    let live = home.join("datapack");
    if retry {
        let bad = home.join("broken.zip");
        fs::write(&bad, b"invalid archive").unwrap();
        let result = extract_and_install(home, &bad, &pack, &token);
        assert_eq!(result, Err(InstallError::Archive));
        trace.step(
            "ArchiveError",
            "",
            (result.is_err(), token.is_committing(), state(&live)),
        );
    }
    let next = InstallCancellation::default();
    let token = if retry { &next } else { &token };
    let result = extract_and_install(home, &home.join(&pack.file), &pack, token);
    let outcome = match result {
        Ok(()) => "installed",
        Err(InstallError::Cancelled) => "cancelled",
        Err(err) => panic!("{err}"),
    };
    trace.step(
        "Install",
        cancel,
        (
            outcome,
            token.is_committing(),
            token.is_cancelled(),
            state(&live),
        ),
    );
    assert!(!token.request_cancel());
    trace
}

fn staged(name: &'static str, previous: &str) -> Trace {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let pack = archive(home);
    let install = |dir: &Path| {
        extract_and_install(
            dir,
            &home.join(&pack.file),
            &pack,
            &InstallCancellation::default(),
        )
        .unwrap()
    };
    let live = home.join("datapack");
    let backup = live.with_extension("prev");
    install(home);
    let staging = StagedPack::prepare(home, GAME).unwrap();
    if previous != "missing" {
        let root = staging.checked_root().unwrap();
        install(root);
        fs::rename(root.join("datapack"), &backup).unwrap();
        fs::write(backup.join("origin"), b"backup").unwrap();
        if previous == "damaged" {
            fs::write(backup.join("game/names.json"), b"{").unwrap();
        }
    }
    fs::write(live.join("origin"), b"live").unwrap();
    install(staging.checked_root().unwrap());
    assert_eq!(state(&backup), previous);
    let mut trace = inspect(name, home);
    let token = InstallCancellation::default();
    let applied = staging.activate(&token).unwrap();
    trace.step(
        "Activate",
        "",
        (
            applied,
            token.is_committing(),
            state(&live),
            state(&backup),
            fs::read_to_string(backup.join("origin")).unwrap(),
        ),
    );
    assert!(!live.join("origin").exists());
    assert!(!token.request_cancel());
    trace
}

fn restore() -> Trace {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let pack = archive(home);
    extract_and_install(
        home,
        &home.join(&pack.file),
        &pack,
        &InstallCancellation::default(),
    )
    .unwrap();
    let live = home.join("datapack");
    let backup = live.with_extension("prev");
    fs::rename(&live, &backup).unwrap();
    let mut trace = inspect("restore", home);
    let token = InstallCancellation::default();
    let ok = restore_loadable_backup(home, GAME, &token).unwrap();
    trace.step(
        "Restore",
        "",
        (ok, token.is_committing(), state(&live), state(&backup)),
    );
    trace
}

fn app(name: &'static str, launch: bool) -> Trace {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let folder = AppFolder::new(home.join("fixture.exe"));
    fs::write(folder.exe(), b"current").unwrap();
    let partial = folder.begin().unwrap();
    fs::write(partial.exe(), b"new").unwrap();
    for file in ["LICENSE-APACHE", "LICENSE-MIT", "THIRD_PARTY_NOTICES.md"] {
        fs::write(partial.exe().with_file_name(file), b"notice").unwrap();
    }
    partial.finish("0.2.0").unwrap();
    let mut trace = inspect(name, home);
    let swap = folder.apply_staged("0.1.0").unwrap().unwrap();
    assert!(folder.was_updated());
    if launch {
        swap.finish().unwrap();
    } else {
        swap.roll_back().unwrap();
    }
    trace.step(
        "SwapApp",
        launch,
        (
            fs::read_to_string(folder.exe()).unwrap(),
            folder.previous().exists(),
            folder.was_updated(),
            home.join("exile-gpui-update/version").exists(),
        ),
    );
    trace
}

#[test]
fn startup_datapack() {
    export(
        "startup-datapack",
        [
            download("first", false, false),
            download("cancel", true, false),
            download("retry", false, true),
            staged("empty_backup", "missing"),
            staged("preserve", "valid"),
            staged("promote", "damaged"),
            restore(),
            app("upgrade", true),
            app("rollback", false),
        ],
    );
}
