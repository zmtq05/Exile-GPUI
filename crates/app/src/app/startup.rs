use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result};
use exile_core::{
    datapack::{DATAPACK_FORMAT, DataPack, LoadError, manifest::ManifestError},
    game::Game,
    guide::Guide,
    paths,
    settings::{Settings, default_font_size_for_dpi},
    state::{AppState, Loaded, SlotState, load_or_default, slot_path},
};

use super::{GuideFadeWatch, RuntimeAppState};
pub(crate) use crate::dirs::startup_game;
pub use crate::startup_messages::PublicStartupError;
pub(crate) use crate::startup_messages::{settings_save_error, state_recovery_notice};
use crate::{
    datapack_update::{RepairOutcome, needs_newer_app},
    dirs::{AppDirs, migrate_legacy_poe1},
    save_queue::{SaveQueue, SaveTracker},
    session::{NoticeLevel, Session, UiNotice},
    slots::SlotBank,
    startup_messages::{io_reason, settings_parse_error, settings_read_error},
};

pub(crate) const FORMAT_NOTICE: &str = "datapack-format";

pub(super) fn load_slots(home: &Path) -> Result<BTreeMap<u8, Loaded<SlotState>>> {
    let mut loaded = BTreeMap::new();
    for slot in 1..=9 {
        let path = slot_path(home, slot)?;
        if path.try_exists().unwrap_or(true) {
            loaded.insert(slot, load_or_default::<SlotState>(&path));
        }
    }
    Ok(loaded)
}

fn restore_slot_bank(
    home: &Path,
    active_slot: u8,
    pack: &DataPack,
    guide: &Guide,
    guide_enabled: bool,
) -> Result<SlotBank> {
    let mut loaded = load_slots(home)?;
    let mut notices = Vec::new();
    for (slot, state) in &mut loaded {
        notices.extend(
            state
                .notices
                .drain(..)
                .map(|notice| state_recovery_notice(format!("state-slot-{slot}"), &notice)),
        );
    }
    let mut bank =
        SlotBank::new_with_guide_enabled(loaded, active_slot, pack, guide, guide_enabled)
            .map_err(PublicStartupError)?;
    notices.append(&mut bank.notices);
    bank.notices = notices;
    Ok(bank)
}

pub(super) fn restore_startup_session(
    home: &Path,
    app_state_path: &Path,
    pack: Arc<DataPack>,
    guide: Guide,
    settings: &Settings,
) -> Result<(RuntimeAppState, Session)> {
    let mut app_state = load_or_default::<AppState>(app_state_path);
    let bank = restore_slot_bank(
        home,
        app_state.value.active_slot,
        &pack,
        &guide,
        settings.guide.enabled,
    )?;
    let session = Session::new(pack, guide, bank, settings)
        .map_err(|notice| PublicStartupError(notice.text))?;
    app_state.value.active_slot = session.active_slot();
    Ok((
        RuntimeAppState {
            game: session.game(),
            saved: app_state,
            guide_open: true,
            guide_fade: GuideFadeWatch::default(),
            debug_open: settings.debug.panel,
            tray_calibration: false,
        },
        session,
    ))
}

pub(super) fn enqueue_slots(
    session: &mut Session,
    home: &Path,
    queue: &SaveQueue,
    tracker: &mut SaveTracker,
    final_save: bool,
) {
    for removal in session.take_slot_removals() {
        let path = slot_path(home, removal.slot).expect("valid slot");
        let generation = queue.remove(path.clone());
        tracker.record(path, generation, removal.slot, removal.epoch);
    }
    let snapshots = if final_save {
        session.final_slot_saves()
    } else {
        session.take_slot_saves()
    };
    for snapshot in snapshots {
        let path = slot_path(home, snapshot.slot).expect("valid slot");
        let generation = queue.request(path.clone(), snapshot.bytes);
        tracker.record(path, generation, snapshot.slot, snapshot.epoch);
    }
}

pub(super) fn load_settings(path: &Path, notices: &mut Vec<UiNotice>) -> Settings {
    let parsed = std::fs::read_to_string(path)
        .map_err(|error| {
            format!(
                "{}. 트레이 메뉴의 설정 폴더 열기로 파일을 확인한 뒤 재시작하세요",
                settings_read_error(error.kind())
            )
        })
        .and_then(|text| {
            Settings::parse_with_warning(path, &text).map_err(|d| {
                format!(
                    "{}. 그 줄을 고친 뒤 재시작하세요",
                    settings_parse_error(d.line, d.column)
                )
            })
        });
    match parsed {
        Ok((settings, warning)) => {
            if let Some(message) = warning {
                notices.push(UiNotice::new(
                    "settings-guide-hint",
                    message,
                    NoticeLevel::Info,
                ));
            }
            settings
        }
        Err(error) => {
            notices.push(UiNotice::new(
                "settings",
                format!("기본 설정으로 시작했습니다\n{error}"),
                NoticeLevel::Error,
            ));
            Settings::default()
        }
    }
}

pub(crate) fn startup_settings(home: &Path, notices: &mut Vec<UiNotice>) -> Result<Settings> {
    let conflicts = migrate_legacy_poe1(home).context(PublicStartupError(
        "PoE1 사용자 파일을 이전하지 못했습니다".into(),
    ))?;
    if !conflicts.is_empty() {
        notices.push(UiNotice::new(
            "legacy-poe1-migration",
            format!(
                "{} 항목이 기존 PoE1 데이터와 겹쳐 이전을 건너뛰었습니다. 두 사본을 보존하고 기존 PoE1 데이터를 사용합니다",
                conflicts.join(", ")
            ),
            NoticeLevel::Info,
        ));
    }
    let file = AppDirs::settings_path(home);
    std::fs::create_dir_all(home).map_err(|error| {
        PublicStartupError(format!(
            "설정 폴더를 만들지 못했습니다 ({}). 폴더 쓰기 권한과 백신 차단을 확인하세요",
            io_reason(error.kind())
        ))
    })?;
    let initial_font_size = exile_platform::window::settings_work_area(None)
        .map_or(14, |(_, scale)| default_font_size_for_dpi(scale));
    Settings::ensure_file_with_font_size(&file, initial_font_size)
        .map_err(|error| PublicStartupError(settings_save_error(error)))?;
    Ok(load_settings(&file, notices))
}

pub(super) fn executable_directory() -> Result<PathBuf> {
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

pub(crate) fn default_pack_directory(dirs: &AppDirs, game: Game) -> Result<PathBuf> {
    Ok(paths::datapack_dir(
        &executable_directory()?,
        &dirs.home,
        game,
    ))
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

pub fn load_launch_pack(
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> Result<(DataPack, &'static str)> {
    let exe_dir = executable_directory()?;
    let default_dir = paths::datapack_dir(&exe_dir, home, game);
    let (pack_dir, pack) = load_startup_pack(&default_dir, override_dir, game);
    launch_pack(pack, pack_dir, &exe_dir, home, game, override_dir, false)
}

/// UTF-8이 아닌 내용만 팩 손상이다. 나머지 읽기 오류는 OS나 다른 프로그램이 막은 경우다.
/// Windows 공유 위반은 PermissionDenied가 아니라 Uncategorized로 온다.
fn read_blocked(error: &LoadError) -> bool {
    matches!(error, LoadError::Io { kind, .. } if *kind != std::io::ErrorKind::InvalidData)
}

/// 백신 검사처럼 곧 풀리는 잠금은 기다렸다가 다시 읽는다.
fn load_when_unblocked(
    pack_dir: &Path,
    game: Game,
    mut wait: impl FnMut(Duration),
) -> Result<DataPack, LoadError> {
    let mut pack = DataPack::load(pack_dir, game);
    for delay in [100, 300, 600].map(Duration::from_millis) {
        if !pack.as_ref().is_err_and(read_blocked) {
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
    let exe_dir = executable_directory()?;
    let pack_dir = home.join(paths::datapack_dir_name(game));
    let mut pack = load_when_unblocked(&pack_dir, game, thread::sleep);
    let damaged = match &pack {
        Ok(_) | Err(LoadError::NewerFormat { .. } | LoadError::GameMismatch { .. }) => false,
        Err(error @ LoadError::Io { .. }) => !read_blocked(error),
        Err(LoadError::Missing { .. } | LoadError::Parse { .. } | LoadError::Invalid { .. }) => {
            true
        }
    };
    if damaged {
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
    let loaded = launch_pack(pack, &pack_dir, &exe_dir, home, game, None, true)?;
    let previous = pack_dir.with_extension("prev");
    if previous.exists()
        && let Err(error) = std::fs::remove_dir_all(&previous)
    {
        log::warn!(
            "이전 데이터 팩 백업을 지우지 못했습니다 ({:?})",
            error.kind()
        );
    }
    Ok(Some(loaded))
}

fn launch_pack(
    pack: Result<DataPack, LoadError>,
    pack_dir: &Path,
    exe_dir: &Path,
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
    managed: bool,
) -> Result<(DataPack, &'static str)> {
    let pack = pack.map_err(|error| {
        let newer = matches!(error, LoadError::NewerFormat { .. });
        let public = startup_pack_error(
            error,
            pack_dir,
            exe_dir,
            home,
            game,
            override_dir.filter(|dir| *dir == pack_dir),
            managed,
        );
        if newer {
            anyhow::Error::new(ManifestError::NeedsNewerApp).context(public)
        } else {
            public.into()
        }
    })?;
    Ok((pack, pack_source(pack_dir, exe_dir, home, game)))
}

fn pack_source(pack_dir: &Path, exe_dir: &Path, home: &Path, game: Game) -> &'static str {
    let folder = paths::datapack_dir_name(game);
    if pack_dir == exe_dir.join(folder) {
        "실행 파일 옆 폴더"
    } else if pack_dir == home.join(folder) {
        "사용자 폴더"
    } else {
        "[paths] datapack_dir 폴더"
    }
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

/// `managed` means the app downloads and repairs the pack in the user folder itself.
pub(super) fn startup_pack_error(
    error: LoadError,
    pack_dir: &Path,
    exe_dir: &Path,
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
    managed: bool,
) -> PublicStartupError {
    let source = pack_source(pack_dir, exe_dir, home, game);
    let reason = pack_load_failure(&error, pack_dir);
    let folder = paths::datapack_dir_name(game);
    let bundled = exe_dir.join(folder);
    let missing = matches!(error, LoadError::Missing { .. });
    let blocked = read_blocked(&error);
    let unzip = format!("데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에 풀어 넣으세요");
    let advice = match error {
        LoadError::NewerFormat { .. } => {
            "이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요"
                .to_owned()
        }
        LoadError::Io {
            kind: std::io::ErrorKind::InvalidFilename | std::io::ErrorKind::NotADirectory,
            ..
        } if override_dir.is_some() => {
            "[paths] datapack_dir 경로가 올바르지 않습니다. 이 설정을 고치거나 비우세요".to_owned()
        }
        _ if blocked => {
            "백신이나 다른 프로그램이 데이터 팩 파일을 쓰거나 막고 있을 수 있습니다. 그 프로그램을 닫거나 차단을 확인한 뒤 다시 시도하세요"
                .to_owned()
        }
        _ if pack_dir == bundled => {
            let mut advice = format!(
                "실행 파일 옆 {folder} 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요",
            );
            if override_dir == Some(bundled.as_path()) {
                advice.push_str(". 이 폴더를 지울 때는 [paths] datapack_dir 설정도 비우세요");
            }
            advice
        }
        _ if override_dir.is_some() && missing => format!(
            "{unzip}. [paths] datapack_dir에 지정한 폴더에 풀어 넣거나 설정을 비우고 위 위치를 사용하세요"
        ),
        _ if override_dir.is_some() => {
            "[paths] datapack_dir에 지정한 폴더를 정상 데이터 팩으로 통째로 바꾸거나 설정을 비우세요"
                .to_owned()
        }
        _ if managed && missing => {
            format!("다시 시도하면 데이터 팩을 자동으로 받습니다. 수동 설치하려면 {unzip}")
        }
        LoadError::GameMismatch { .. } if managed => format!(
            "사용자 폴더의 {folder} 폴더 이름을 바꿔 백업한 뒤 다시 시도하면 데이터 팩을 새로 받습니다"
        ),
        _ if managed => format!(
            "다시 시도하면 데이터 팩을 새로 받습니다. 계속 실패하면 인터넷 연결을 확인하거나 {unzip}"
        ),
        // 설정한 datapack_dir가 다른 게임용이라 사용자 폴더로 넘어온 경우다. 자동 관리는 꺼져 있다.
        _ => format!(
            "[paths] datapack_dir 설정이 있어 데이터 팩을 자동으로 받지 않습니다. 이 설정을 비우거나 사용자 폴더의 {folder} 폴더에 정상 데이터 팩을 넣으세요"
        ),
    };
    PublicStartupError(format!("{source}의 {reason}. {advice}"))
}

pub(super) fn old_pack_format_notice(pack: &DataPack) -> Option<UiNotice> {
    let found = pack.meta.format_version;
    (found < DATAPACK_FORMAT).then(|| {
        UiNotice::new(
            FORMAT_NOTICE,
            format!(
                "데이터 팩 형식 {found}은 이 프로그램의 형식 {DATAPACK_FORMAT}보다 오래되었습니다. 아이템 링크 메뉴가 비어 있을 수 있으니 새 데이터 팩으로 교체하세요"
            ),
            NoticeLevel::Info,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn settings_startup_notice_omits_private_path_and_rejected_value() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("private-dir-xyz");
        fs::create_dir(&home).unwrap();
        let path = home.join("settings.toml");
        let mut notices = Vec::new();

        load_settings(&path, &mut notices);
        fs::write(&path, "[chat_macros]\ncustom = 'secret-macro-val'\n").unwrap();
        load_settings(&path, &mut notices);

        assert_eq!(notices.len(), 2);
        assert!(
            notices[0]
                .text
                .contains("settings.toml을 읽지 못했습니다 (파일 없음)")
        );
        assert!(notices[1].text.contains("settings.toml 2행 "));
        assert!(notices[1].text.contains("그 줄을 고친 뒤 재시작하세요"));
        for notice in notices {
            assert_eq!(notice.key, "settings");
            assert!(notice.text.starts_with("기본 설정으로 시작했습니다\n"));
            assert!(!notice.text.contains("private-dir-xyz"));
            assert!(!notice.text.contains("secret-macro-val"));
        }
    }

    #[test]
    fn preserved_tab_warning_becomes_a_startup_notice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[hotkeys]\ntoggle_guide = 'tab'\n").unwrap();
        let mut notices = Vec::new();

        let settings = load_settings(&path, &mut notices);

        assert_eq!(settings.hotkeys.guide_hint, None);
        assert_eq!(
            notices,
            [UiNotice::new(
                "settings-guide-hint",
                "기존 Tab 단축키를 유지하기 위해 그림 힌트와 지역 배치도 키를 배정하지 않았습니다",
                NoticeLevel::Info,
            )]
        );
    }

    #[test]
    fn app_and_slot_state_recovery_shows_only_the_backup_basename() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("private-dir-xyz");
        let app = home.join("state/app.json");
        let slot = slot_path(&home, 1).unwrap();
        fs::create_dir_all(slot.parent().unwrap()).unwrap();
        for path in [&app, &slot] {
            fs::write(path, b"invalid JSON").unwrap();
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = Guide::new(vec![
            exile_core::guide::parse_file(
                Path::new("act-1.toml"),
                include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
            )
            .unwrap(),
        ]);
        let (app_state, mut session) =
            restore_startup_session(&home, &app, pack, guide, &Settings::default()).unwrap();
        let app_notice = state_recovery_notice("state-app", &app_state.saved.notices[0]);
        let slot_notice = session
            .take_notices()
            .into_iter()
            .find(|notice| notice.key == "state-slot-1")
            .unwrap();
        assert_eq!(app_notice.key, "state-app");

        for (path, notice) in [(&app, app_notice), (&slot, slot_notice)] {
            let prefix = format!("{}.broken-", path.file_name().unwrap().to_str().unwrap());
            let backup = fs::read_dir(path.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .find(|name| name.starts_with(&prefix))
                .unwrap();
            assert!(notice.text.contains(&backup));
            assert!(!notice.text.contains("private-dir-xyz"));
        }
    }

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
        for (pack_dir, source) in [
            (&bundled_dir, "실행 파일 옆 폴더"),
            (&home_dir, "사용자 폴더"),
            (&override_dir, "[paths] datapack_dir"),
        ] {
            let error = startup_pack_error(
                DataPack::load(pack_dir, game).unwrap_err(),
                pack_dir,
                &exe_dir,
                &home,
                game,
                (pack_dir == &override_dir).then_some(override_dir.as_path()),
                pack_dir == &home_dir,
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
            &exe_dir,
            &home,
            game,
            Some(&override_dir),
            false,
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
        let text = |error: LoadError, pack_dir: &Path, override_dir: Option<&Path>, managed| {
            startup_pack_error(
                error,
                pack_dir,
                &exe_dir,
                &home,
                game,
                override_dir,
                managed,
            )
            .to_string()
        };
        let home_dir = home.join(folder);

        let bundled = text(
            broken(&exe_dir.join(folder)),
            &exe_dir.join(folder),
            None,
            false,
        );
        assert!(bundled.starts_with(
            "실행 파일 옆 폴더의 데이터 팩 JSON이 올바르지 않습니다 (meta.json:1:2). "
        ));
        assert!(bundled.contains("통째로 바꾸거나 지우세요"));
        let managed = text(broken(&home_dir), &home_dir, None, true);
        assert!(managed.contains(&format!(
            "다시 시도하면 데이터 팩을 새로 받습니다. 계속 실패하면 인터넷 연결을 확인하거나 데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에"
        )));
        let mismatch = LoadError::GameMismatch {
            file: home_dir.join("meta.json"),
            expected: game,
            found: Game::Poe2,
        };
        assert!(text(mismatch, &home_dir, None, true).contains(&format!(
            "사용자 폴더의 {folder} 폴더 이름을 바꿔 백업한 뒤 다시 시도하면"
        )));
        let fallback = text(broken(&home_dir), &home_dir, None, false);
        assert!(
            fallback
                .contains("[paths] datapack_dir 설정이 있어 데이터 팩을 자동으로 받지 않습니다")
        );
        assert!(!fallback.contains("새로 받습니다"));
        let configured = text(
            broken(&override_dir),
            &override_dir,
            Some(&override_dir),
            false,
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
            None,
            true,
        );
        assert!(denied.contains("(meta.json, 접근 거부)"));
        assert!(denied.contains(fix));
        // Windows ERROR_SHARING_VIOLATION arrives as Uncategorized, which tests cannot build.
        let shared = text(
            io(std::io::ErrorKind::Other),
            &override_dir,
            Some(&override_dir),
            false,
        );
        assert!(shared.contains(fix));
        assert!(!shared.contains("통째로 바꾸거나"));
        let bad_path = text(
            io(std::io::ErrorKind::InvalidFilename),
            &override_dir,
            Some(&override_dir),
            false,
        );
        assert!(bad_path.contains(", 잘못된 경로)"));
        assert!(bad_path.contains("경로가 올바르지 않습니다. 이 설정을 고치거나 비우세요"));
        assert!(!bad_path.contains(fix));
        let not_text = text(io(std::io::ErrorKind::InvalidData), &home_dir, None, true);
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
        use crate::dirs::manages_pack;

        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path();
        let folder = paths::datapack_dir_name(Game::Poe1);
        assert!(manages_pack(exe_dir, None, Game::Poe1));
        assert!(!manages_pack(exe_dir, Some(exe_dir), Game::Poe1));
        fs::create_dir(exe_dir.join(folder)).unwrap();
        assert!(!manages_pack(exe_dir, None, Game::Poe1));
        assert!(manages_pack(exe_dir, None, Game::Poe2));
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
