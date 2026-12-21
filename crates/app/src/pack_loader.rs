use std::{
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::Result;
use exile_core::{
    datapack::{DataPack, LoadError, install, manifest::ManifestError},
    game::Game,
    paths,
};

use crate::{
    datapack_update::{RepairOutcome, needs_newer_app},
    session::UiNotice,
    startup_messages::{PublicStartupError, io_reason},
};

pub(crate) fn executable_directory() -> Result<PathBuf> {
    let mut exe = std::env::current_exe().map_err(|error| {
        PublicStartupError(format!(
            "실행 파일 위치를 확인하지 못했습니다 ({:?})",
            error.kind()
        ))
    })?;
    anyhow::ensure!(
        exe.pop(),
        PublicStartupError("실행 파일 폴더가 없습니다".into())
    );
    Ok(exe)
}

pub(crate) fn load_startup_pack<'a>(
    default_dir: &'a Path,
    override_dir: Option<&'a Path>,
    game: Game,
) -> (&'a Path, Result<DataPack, LoadError>) {
    if let Some(dir) = override_dir.filter(|dir| *dir != default_dir) {
        match DataPack::load(dir, game) {
            Err(error @ LoadError::GameMismatch { .. }) => {
                log::warn!(
                    "[paths] datapack_dir를 무시합니다: {}",
                    pack_load_failure(&error, dir)
                );
            }
            result => return (dir, result),
        }
    }
    (default_dir, DataPack::load(default_dir, game))
}

#[derive(Clone, Copy)]
enum Origin {
    Managed,
    Bundled { configured: bool },
    Configured { in_home: bool },
    HomeFallback,
}

impl Origin {
    fn label(self) -> &'static str {
        match self {
            Self::Bundled { .. } => "실행 파일 옆 폴더",
            Self::Managed | Self::HomeFallback | Self::Configured { in_home: true } => {
                "사용자 폴더"
            }
            Self::Configured { in_home: false } => "[paths] datapack_dir 폴더",
        }
    }
}

/// 지정 폴더와 번들이 모두 없으면 자동 설치 경로에 맡긴다.
pub fn load_local_pack(
    exe_dir: &Path,
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> Result<Option<(DataPack, &'static str)>> {
    let folder = paths::datapack_dir_name(game);
    let default_dir = match paths::bundled_datapack_dir(exe_dir, game) {
        Some(dir) => dir,
        None if override_dir.is_some() => home.join(folder),
        None => return Ok(None),
    };
    let (dir, pack) = load_startup_pack(&default_dir, override_dir, game);
    let configured = override_dir == Some(dir);
    let origin = if dir == exe_dir.join(folder) {
        Origin::Bundled { configured }
    } else if configured {
        Origin::Configured {
            in_home: dir == home.join(folder),
        }
    } else {
        Origin::HomeFallback
    };
    launch_pack(pack, dir, game, origin).map(Some)
}

/// 백신 검사처럼 곧 풀리는 잠금은 기다렸다가 다시 읽는다.
fn load_when_unblocked(
    pack_dir: &Path,
    game: Game,
    mut wait: impl FnMut(Duration),
) -> Result<DataPack, LoadError> {
    let mut pack = DataPack::load(pack_dir, game);
    for delay in [100, 300, 600].map(Duration::from_millis) {
        if !pack.as_ref().is_err_and(LoadError::read_blocked) {
            break;
        }
        wait(delay);
        pack = DataPack::load(pack_dir, game);
    }
    pack
}

pub(crate) fn load_managed_pack(
    home: &Path,
    game: Game,
    notices: &mut Vec<UiNotice>,
    repair: impl FnOnce() -> RepairOutcome,
) -> Result<Option<(DataPack, &'static str)>> {
    let pack_dir = home.join(paths::datapack_dir_name(game));
    let mut pack = load_when_unblocked(&pack_dir, game, thread::sleep);
    if pack.as_ref().is_err_and(LoadError::is_damaged) {
        log::warn!("데이터 팩이 손상되어 복구합니다");
        match repair() {
            RepairOutcome::Repaired(notice) => {
                notices.push(notice);
                pack = DataPack::load(&pack_dir, game);
            }
            RepairOutcome::Cancelled => return Ok(None),
            RepairOutcome::NeedsNewerApp => return Err(needs_newer_app()),
            RepairOutcome::Failed => {}
        }
    }
    let loaded = launch_pack(pack, &pack_dir, game, Origin::Managed)?;
    if let Err(error) = install::discard_backup(home, game) {
        log::warn!("이전 데이터 팩 백업을 지우지 못했습니다 ({error})");
    }
    Ok(Some(loaded))
}

fn launch_pack(
    pack: Result<DataPack, LoadError>,
    dir: &Path,
    game: Game,
    origin: Origin,
) -> Result<(DataPack, &'static str)> {
    let pack = pack.map_err(|error| {
        let newer = matches!(error, LoadError::NewerFormat { .. });
        let public = startup_pack_error(error, dir, game, origin);
        if newer {
            anyhow::Error::new(ManifestError::NeedsNewerApp).context(public)
        } else {
            public.into()
        }
    })?;
    Ok((pack, origin.label()))
}

fn pack_load_failure(error: &LoadError, pack_dir: &Path) -> String {
    let file_label = |file: &Path| {
        file.strip_prefix(pack_dir)
            .ok()
            .filter(|relative| !relative.as_os_str().is_empty() && relative.is_relative())
            .map_or_else(
                || "데이터 팩".to_owned(),
                |relative| relative.display().to_string(),
            )
    };
    match error {
        LoadError::Missing { file } => format!("데이터 팩 파일이 없습니다 ({})", file_label(file)),
        LoadError::Io { file, kind, .. } => format!(
            "데이터 팩 파일을 읽을 수 없습니다 ({}, {})",
            file_label(file),
            io_reason(*kind)
        ),
        LoadError::Parse {
            file, line, column, ..
        } => {
            format!(
                "데이터 팩 JSON이 올바르지 않습니다 ({}:{line}:{column})",
                file_label(file)
            )
        }
        LoadError::NewerFormat { found, supported } => {
            format!("데이터 팩 형식 {found}은 지원 형식 {supported}보다 새롭습니다")
        }
        LoadError::GameMismatch {
            file,
            expected,
            found,
        } => format!(
            "데이터 팩 게임이 설정과 다릅니다 ({}, 기대 {}, 팩 {})",
            file_label(file),
            expected.label(),
            found.label(),
        ),
        LoadError::Invalid { file, .. } => {
            format!("데이터 팩 내용이 올바르지 않습니다 ({})", file_label(file))
        }
    }
}

fn startup_pack_error(
    error: LoadError,
    pack_dir: &Path,
    game: Game,
    origin: Origin,
) -> PublicStartupError {
    let source = origin.label();
    let reason = pack_load_failure(&error, pack_dir);
    let folder = paths::datapack_dir_name(game);
    let configured = matches!(
        origin,
        Origin::Configured { .. } | Origin::Bundled { configured: true }
    );
    let missing = matches!(error, LoadError::Missing { .. });
    let unzip = format!("데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에 풀어 넣으세요");
    let advice = if matches!(error, LoadError::NewerFormat { .. }) {
        "이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요".to_owned()
    } else if configured
        && matches!(
            error,
            LoadError::Io {
                kind: std::io::ErrorKind::InvalidFilename | std::io::ErrorKind::NotADirectory,
                ..
            }
        )
    {
        "[paths] datapack_dir 경로가 올바르지 않습니다. 이 설정을 고치거나 비우세요".to_owned()
    } else if error.read_blocked() {
        "백신이나 다른 프로그램이 데이터 팩 파일을 쓰거나 막고 있을 수 있습니다. 그 프로그램을 닫거나 차단을 확인한 뒤 다시 시도하세요".to_owned()
    } else {
        match origin {
            Origin::Bundled { configured } => {
                let mut advice = format!("실행 파일 옆 {folder} 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요");
                if configured {
                    advice.push_str(". 이 폴더를 지울 때는 [paths] datapack_dir 설정도 비우세요");
                }
                advice
            }
            Origin::Configured { .. } if missing => format!(
                "{unzip}. [paths] datapack_dir에 지정한 폴더에 풀어 넣거나 설정을 비우고 위 위치를 사용하세요"
            ),
            Origin::Configured { .. } => {
                "[paths] datapack_dir에 지정한 폴더를 정상 데이터 팩으로 통째로 바꾸거나 설정을 비우세요".to_owned()
            }
            Origin::Managed if missing => format!("다시 시도하면 데이터 팩을 자동으로 받습니다. 수동 설치하려면 {unzip}"),
            Origin::Managed if matches!(error, LoadError::GameMismatch { .. }) => format!(
                "사용자 폴더의 {folder} 폴더 이름을 바꿔 백업한 뒤 다시 시도하면 데이터 팩을 새로 받습니다"
            ),
            Origin::Managed => format!(
                "다시 시도하면 데이터 팩을 새로 받습니다. 계속 실패하면 인터넷 연결을 확인하거나 {unzip}"
            ),
            Origin::HomeFallback => format!(
                "[paths] datapack_dir 설정이 있어 데이터 팩을 자동으로 받지 않습니다. 이 설정을 비우거나 사용자 폴더의 {folder} 폴더에 정상 데이터 팩을 넣으세요"
            ),
        }
    };
    PublicStartupError(format!("{source}의 {reason}. {advice}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::NoticeLevel;
    use exile_core::datapack::DATAPACK_FORMAT;
    use std::fs;

    #[test]
    fn pack_startup_failures_omit_paths_and_raw_errors() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("private-exe-xyz");
        let home = dir.path().join("private-home-xyz");
        let override_dir = dir.path().join("private-override-xyz");
        let game = Game::Poe1;
        let folder = paths::datapack_dir_name(game);
        let bundled_dir = exe_dir.join(folder);
        let home_dir = home.join(folder);
        for (pack_dir, origin, source) in [
            (
                &bundled_dir,
                Origin::Bundled { configured: false },
                "실행 파일 옆 폴더",
            ),
            (&home_dir, Origin::Managed, "사용자 폴더"),
            (
                &override_dir,
                Origin::Configured { in_home: false },
                "[paths] datapack_dir",
            ),
        ] {
            let error = startup_pack_error(
                DataPack::load(pack_dir, game).unwrap_err(),
                pack_dir,
                game,
                origin,
            );
            let text = format!("{error:#}");
            assert!(text.contains(source));
            assert!(text.contains("meta.json"));
            assert!(text.contains(folder));
            assert!(!text.contains("private-"));
        }

        let file = override_dir.join("meta.json");
        let error = LoadError::Parse {
            file: file.clone(),
            line: 4,
            column: 5,
            message: "secret-macro-val".into(),
        };
        let error = startup_pack_error(
            error,
            &override_dir,
            game,
            Origin::Configured { in_home: false },
        );
        let text = format!("{error:#}");
        assert!(text.contains("meta.json:4:5"));
        assert!(!text.contains("private-"));
        assert!(!text.contains("secret-macro-val"));

        let mismatch = LoadError::GameMismatch {
            file,
            expected: game,
            found: Game::Poe2,
        };
        let warning = pack_load_failure(&mismatch, &override_dir);
        assert!(warning.contains("meta.json"));
        assert!(!warning.contains("private-"));
    }

    #[test]
    fn broken_pack_startup_failures_say_what_to_do_for_each_location() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("exe");
        let home = dir.path().join("home");
        let override_dir = dir.path().join("override");
        let game = Game::Poe1;
        let folder = paths::datapack_dir_name(game);
        let broken = |pack_dir: &Path| LoadError::Parse {
            file: pack_dir.join("meta.json"),
            line: 1,
            column: 2,
            message: String::new(),
        };
        let text = |error: LoadError, pack_dir: &Path, origin| {
            startup_pack_error(error, pack_dir, game, origin).to_string()
        };
        let home_dir = home.join(folder);

        let bundled = text(
            broken(&exe_dir.join(folder)),
            &exe_dir.join(folder),
            Origin::Bundled { configured: false },
        );
        assert!(bundled.starts_with(
            "실행 파일 옆 폴더의 데이터 팩 JSON이 올바르지 않습니다 (meta.json:1:2). "
        ));
        assert!(bundled.contains("통째로 바꾸거나 지우세요"));
        let managed = text(broken(&home_dir), &home_dir, Origin::Managed);
        assert!(managed.contains(&format!(
            "다시 시도하면 데이터 팩을 새로 받습니다. 계속 실패하면 인터넷 연결을 확인하거나 데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에"
        )));
        let mismatch = LoadError::GameMismatch {
            file: home_dir.join("meta.json"),
            expected: game,
            found: Game::Poe2,
        };
        assert!(
            text(mismatch, &home_dir, Origin::Managed).contains(&format!(
                "사용자 폴더의 {folder} 폴더 이름을 바꿔 백업한 뒤 다시 시도하면"
            ))
        );
        let fallback = text(broken(&home_dir), &home_dir, Origin::HomeFallback);
        assert!(
            fallback
                .contains("[paths] datapack_dir 설정이 있어 데이터 팩을 자동으로 받지 않습니다")
        );
        assert!(!fallback.contains("새로 받습니다"));
        let configured = text(
            broken(&override_dir),
            &override_dir,
            Origin::Configured { in_home: false },
        );
        assert!(configured.contains("[paths] datapack_dir에 지정한 폴더를"));

        let io = |kind| LoadError::Io {
            file: home_dir.join("meta.json"),
            kind,
            message: String::new(),
        };
        let fix = "그 프로그램을 닫거나 차단을 확인한 뒤 다시 시도하세요";
        let denied = text(
            io(std::io::ErrorKind::PermissionDenied),
            &home_dir,
            Origin::Managed,
        );
        assert!(denied.contains("(meta.json, 접근 거부)"));
        assert!(denied.contains(fix));
        // Windows ERROR_SHARING_VIOLATION arrives as Uncategorized, which tests cannot build.
        let shared = text(
            io(std::io::ErrorKind::Other),
            &override_dir,
            Origin::Configured { in_home: false },
        );
        assert!(shared.contains(fix));
        assert!(!shared.contains("통째로 바꾸거나"));
        let bad_path = text(
            io(std::io::ErrorKind::InvalidFilename),
            &override_dir,
            Origin::Configured { in_home: false },
        );
        assert!(bad_path.contains(", 잘못된 경로)"));
        assert!(bad_path.contains("경로가 올바르지 않습니다. 이 설정을 고치거나 비우세요"));
        assert!(!bad_path.contains(fix));
        let not_text = text(
            io(std::io::ErrorKind::InvalidData),
            &home_dir,
            Origin::Managed,
        );
        assert!(not_text.contains("(meta.json, UTF-8 텍스트가 아님)"));
        assert!(!not_text.contains("백신"));
        assert!(not_text.contains("다시 시도하면 데이터 팩을 새로 받습니다"));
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
    fn bundled_or_configured_packs_are_never_managed() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path();
        let home = exe.join("home");
        let bundled = exe.join(paths::datapack_dir_name(Game::Poe1));
        assert!(
            load_local_pack(exe, &home, Game::Poe1, None)
                .unwrap()
                .is_none()
        );
        let configured = load_local_pack(exe, &home, Game::Poe1, Some(exe)).unwrap_err();
        assert!(configured.to_string().contains("설정을 비우고"));
        fs::create_dir(&bundled).unwrap();
        let local = load_local_pack(exe, &home, Game::Poe1, None).unwrap_err();
        assert!(local.to_string().contains("실행 파일 옆"));
        assert!(!local.to_string().contains("설정도 비우세요"));
        let pinned = load_local_pack(exe, &home, Game::Poe1, Some(&bundled)).unwrap_err();
        assert!(pinned.to_string().contains("설정도 비우세요"));
        assert!(
            load_local_pack(exe, &home, Game::Poe2, None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn loaded_managed_pack_drops_a_leftover_backup() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(paths::datapack_dir_name(Game::Poe1));
        let previous = live.with_extension("prev");
        copy_dir(&fixture, &live);
        copy_dir(&fixture, &previous);
        let mut notices = Vec::new();
        load_managed_pack(home.path(), Game::Poe1, &mut notices, || {
            unreachable!("정상 팩은 복구하지 않습니다")
        })
        .unwrap()
        .unwrap();
        assert!(!previous.exists());
    }

    #[cfg(windows)]
    #[test]
    fn locked_managed_pack_is_reported_as_blocked_and_never_repaired() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(paths::datapack_dir_name(Game::Poe1));
        let previous = live.with_extension("prev");
        copy_dir(&fixture, &live);
        copy_dir(&fixture, &previous);
        let names = live.join("game/names.json");
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&names)
            .unwrap();
        let mut notices = Vec::new();
        let calls = std::cell::Cell::new(0);
        let error = load_managed_pack(home.path(), Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            RepairOutcome::Failed
        })
        .unwrap_err();
        let text = format!("{error:#}");
        assert_eq!(calls.get(), 0, "잠긴 팩을 손상으로 처리했습니다");
        assert!(text.contains("백신이나 다른 프로그램"), "{text}");
        assert!(previous.is_dir());

        let mut lock = Some(lock);
        let mut waits = 0;
        load_when_unblocked(&live, Game::Poe1, |_| {
            waits += 1;
            drop(lock.take());
        })
        .unwrap();
        assert_eq!(waits, 1);

        fs::write(&names, [0xff]).unwrap();
        load_managed_pack(home.path(), Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            RepairOutcome::Failed
        })
        .unwrap_err();
        assert_eq!(calls.get(), 1, "UTF-8이 아닌 파일은 손상입니다");
    }

    #[test]
    fn only_a_damaged_managed_pack_is_repaired_once() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("private-home");
        let live = home.join(paths::datapack_dir_name(Game::Poe1));
        copy_dir(&fixture, &live);
        let names = live.join("game/names.json");
        fs::remove_file(&names).unwrap();
        let calls = std::cell::Cell::new(0);
        let mut notices = Vec::new();

        let (_, source) = load_managed_pack(&home, Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            fs::copy(fixture.join("game/names.json"), &names).unwrap();
            RepairOutcome::Repaired(UiNotice::new("repaired", "복구", NoticeLevel::Info))
        })
        .unwrap()
        .unwrap();
        assert_eq!((calls.get(), source), (1, "사용자 폴더"));
        assert_eq!(notices.len(), 1);

        fs::remove_file(&names).unwrap();
        calls.set(0);
        let error = load_managed_pack(&home, Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            RepairOutcome::Failed
        })
        .unwrap_err();
        let text = format!("{error:#}");
        assert_eq!(calls.get(), 1);
        assert!(text.contains("names.json"), "{text}");
        assert!(!text.contains("private-"), "{text}");

        calls.set(0);
        let cancelled = load_managed_pack(&home, Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            RepairOutcome::Cancelled
        })
        .unwrap();
        assert!(cancelled.is_none());
        assert_eq!((calls.get(), notices.len()), (1, 1));

        fs::write(
            live.join("meta.json"),
            format!(r#"{{"format_version":{}}}"#, DATAPACK_FORMAT + 1),
        )
        .unwrap();
        calls.set(0);
        let error = load_managed_pack(&home, Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            RepairOutcome::Failed
        })
        .unwrap_err();
        assert_eq!(calls.get(), 0);
        assert!(format!("{error:#}").contains("프로그램을 최신 버전으로 업데이트하세요"));
    }
}
