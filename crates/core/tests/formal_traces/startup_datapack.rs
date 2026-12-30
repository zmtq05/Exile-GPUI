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

fn close_after_commit(trace: &mut Trace, token: &InstallCancellation) {
    trace.step(
        "CloseDuringCommit",
        "",
        (
            token.request_cancel(),
            token.is_cancelled(),
            token.is_committing(),
        ),
    );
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
    if cancel {
        assert!(!token.request_cancel());
    } else {
        close_after_commit(&mut trace, token);
    }
    trace
}

fn staged(name: &'static str, previous: &str, cancel: bool) -> Trace {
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
    if cancel {
        let accepted = token.request_cancel();
        let result = staging.activate(&token);
        trace.step(
            "CancelActivation",
            "",
            (
                accepted,
                result == Err(InstallError::Cancelled),
                token.is_committing(),
                state(&live),
                state(&backup),
            ),
        );
        assert!(live.join("origin").exists());
        assert!(staging.load().unwrap().is_some());
        return trace;
    }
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
    close_after_commit(&mut trace, &token);
    trace
}

fn restore(name: &'static str, previous: &str, repair: bool) -> Trace {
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
    match previous {
        "valid" => {}
        "damaged" => fs::write(backup.join("game/names.json"), b"{").unwrap(),
        "missing" => fs::rename(&backup, home.join("unused")).unwrap(),
        _ => unreachable!(),
    }
    if repair {
        fs::create_dir(&live).unwrap();
        fs::copy(backup.join("meta.json"), live.join("meta.json")).unwrap();
        assert_eq!(state(&live), "damaged");
    }
    assert_eq!(state(&backup), previous);
    let mut trace = inspect(name, home);
    let token = InstallCancellation::default();
    let ok = restore_loadable_backup(home, GAME, &token).unwrap();
    trace.step(
        "Restore",
        "",
        (ok, token.is_committing(), state(&live), state(&backup)),
    );
    trace
}

fn app(name: &'static str, current: &str, launch: Option<bool>) -> Trace {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let folder = AppFolder::new(home.join("fixture.exe"));
    fs::write(folder.exe(), b"current").unwrap();
    let foreign = folder.exe().with_added_extension("old");
    fs::write(&foreign, b"unowned").unwrap();
    let partial = folder.begin().unwrap();
    fs::write(partial.exe(), b"new").unwrap();
    for file in ["LICENSE-APACHE", "LICENSE-MIT", "THIRD_PARTY_NOTICES.md"] {
        fs::write(partial.exe().with_file_name(file), b"notice").unwrap();
    }
    partial.finish("0.2.0").unwrap();
    let mut trace = inspect(name, home);
    let swap = folder.apply_staged(current).unwrap();
    if let Some(launch) = launch {
        let swap = swap.unwrap();
        assert!(folder.was_updated());
        if launch {
            swap.finish().unwrap();
        } else {
            swap.roll_back().unwrap();
        }
    } else {
        assert!(swap.is_none());
    }
    assert_eq!(fs::read(&foreign).unwrap(), b"unowned");
    trace.step(
        if launch.is_some() {
            "SwapApp"
        } else {
            "DiscardOldApp"
        },
        launch.unwrap_or_default(),
        (
            fs::read_to_string(folder.exe()).unwrap(),
            folder.previous().exists(),
            folder.was_updated(),
            home.join("exile-gpui-update/version").exists(),
        ),
    );
    trace
}

#[derive(Clone, Copy, PartialEq)]
enum AppAttempt {
    Ready,
    CancelDownload,
    CancelDuringMarker,
    CancelAfterMarker,
    MissingNotice,
    MarkerCollision,
}

fn stage_app(name: &'static str, attempts: &[AppAttempt]) -> Trace {
    use AppAttempt::*;
    let dir = tempdir().unwrap();
    let home = dir.path();
    let folder = AppFolder::new(home.join("fixture.exe"));
    fs::write(folder.exe(), b"current").unwrap();
    let stage = home.join("exile-gpui-update");
    let notices = ["LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.md"];
    let disk = || {
        (
            fs::read_to_string(folder.exe()).unwrap(),
            stage.exists(),
            stage.join("app.zip").is_file(),
            stage.join("exile-gpui.exe").is_file(),
            notices
                .iter()
                .filter(|path| stage.join(path).is_file())
                .count(),
            stage.join("version").is_file(),
            stage.join("version.part").exists(),
        )
    };
    let mut trace = inspect(name, home);
    for &attempt in attempts {
        let token = InstallCancellation::default();
        let cancel = |trace: &mut Trace| {
            trace.step(
                "CancelApp",
                "",
                (
                    token.request_cancel(),
                    token.is_cancelled(),
                    token.is_committing(),
                ),
            )
        };
        let partial = folder.begin().unwrap();
        let mut zip = ZipWriter::new(File::create(partial.zip()).unwrap());
        for file in ["exile-gpui.exe"].into_iter().chain(notices) {
            let member = if attempt == MissingNotice && file == notices[2] {
                "other"
            } else {
                file
            };
            zip.start_file(member, SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"synthetic").unwrap();
        }
        zip.finish().unwrap();
        trace.step("BeginApp", "", disk());
        if attempt == CancelDownload {
            cancel(&mut trace);
            drop(partial);
            folder.discard_staged().unwrap();
            trace.step("DiscardApp", "", disk());
            continue;
        }
        let unpacked = partial.unpack();
        trace.step(
            "UnpackApp",
            attempt != MissingNotice,
            (unpacked.is_ok(), disk()),
        );
        if attempt == MissingNotice {
            assert!(unpacked.is_err());
            drop(partial);
            trace.step("FailedApp", "", disk());
            continue;
        }
        unpacked.unwrap();
        if attempt == CancelDuringMarker {
            cancel(&mut trace);
        }
        if attempt == MarkerCollision {
            fs::write(stage.join("version.part"), b"pending").unwrap();
        }
        let result = partial.finish("0.2.0");
        trace.step(
            "FinishApp",
            attempt != MarkerCollision,
            (result.is_ok(), disk()),
        );
        if attempt == MarkerCollision {
            assert_eq!(
                result.unwrap_err().kind(),
                std::io::ErrorKind::AlreadyExists
            );
            trace.step("FailedApp", "", disk());
            continue;
        }
        result.unwrap();
        if attempt == CancelAfterMarker {
            cancel(&mut trace);
        }
        if token.is_cancelled() {
            folder.discard_staged().unwrap();
            trace.step("DiscardApp", "", disk());
            assert!(folder.apply_staged("0.1.0").unwrap().is_none());
        } else {
            trace.step("AppReady", "", (token.is_cancelled(), disk()));
        }
    }
    trace
}

#[test]
fn startup_datapack() {
    use AppAttempt::*;
    export(
        "startup-datapack",
        [
            download("first", false, false),
            download("cancel", true, false),
            download("retry", false, true),
            staged("empty_backup", "missing", false),
            staged("preserve", "valid", false),
            staged("promote", "damaged", false),
            staged("cancel_activation", "valid", true),
            restore("restore", "valid", false),
            restore("repair", "valid", true),
            restore("unavailable", "missing", false),
            restore("no_loadable_backup", "damaged", false),
            stage_app("app_ready", &[Ready]),
            stage_app("app_cancel_download", &[CancelDownload]),
            stage_app("app_cancel_during_marker", &[CancelDuringMarker]),
            stage_app("app_cancel_after_marker", &[CancelAfterMarker]),
            stage_app("app_partial_unpack_retry", &[MissingNotice, Ready]),
            stage_app("app_marker_retry", &[MarkerCollision, Ready]),
            stage_app("app_retry_cancel", &[MarkerCollision, CancelDuringMarker]),
            app("upgrade", "0.1.0", Some(true)),
            app("rollback", "0.1.0", Some(false)),
            app("same_version", "0.2.0", None),
            app("older_version", "0.3.0", None),
        ],
    );
}
