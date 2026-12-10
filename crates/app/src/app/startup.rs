use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use exile_core::{
    datapack::{DATAPACK_FORMAT, DataPack, LoadError},
    game::Game,
    guide::Guide,
    paths,
    settings::{Paths, Settings, SettingsSaveError, default_font_size_for_dpi},
    state::{AppState, Loaded, Notice, SlotState, load_or_default, slot_path},
};
use exile_platform::game::find_game;

use super::{GuideFadeWatch, RuntimeAppState};
use crate::{
    datapack_update::RepairOutcome,
    dirs::{AppDirs, migrate_legacy_poe1},
    restart::RestartRequest,
    save_queue::{SaveQueue, SaveTracker},
    session::{NoticeLevel, Session, UiNotice},
    slots::SlotBank,
};

/// A redacted startup message suitable for the fatal dialog and log.
#[derive(Debug)]
pub struct PublicStartupError(pub(crate) String);

impl fmt::Display for PublicStartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PublicStartupError {}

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

pub(crate) fn state_recovery_notice(key: impl Into<String>, notice: &Notice) -> UiNotice {
    // The state store embeds the backup path in this recovery message.
    let prefix = "손상된 상태 파일을 ";
    let suffix = "에 보관하고 기본값으로 시작합니다.";
    let text = if let Some(backup) = notice
        .message
        .strip_prefix(prefix)
        .and_then(|message| message.strip_suffix(suffix))
    {
        let name = Path::new(backup).file_name().and_then(|name| name.to_str());
        match name {
            Some(name) => format!("{prefix}{name}{suffix}"),
            None => "손상된 상태 파일을 보관하고 기본값으로 시작합니다.".to_owned(),
        }
    } else {
        notice.message.clone()
    };
    UiNotice::new(key, text, NoticeLevel::Error)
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
                "settings.toml: 설정 파일을 읽지 못했습니다 ({:?})",
                error.kind()
            )
        })
        .and_then(|text| {
            Settings::parse_with_warning(path, &text)
                .map_err(|d| settings_parse_error(d.line, d.column))
        });
    match parsed {
        Ok((settings, warning)) => {
            if let Some(message) = warning {
                log::warn!("{message}");
            }
            settings
        }
        Err(error) => {
            notices.push(UiNotice::new(
                "settings",
                format!("설정을 읽지 못해 기본값을 사용합니다\n{error}"),
                NoticeLevel::Error,
            ));
            Settings::default()
        }
    }
}

fn settings_parse_error(line: u32, column: u32) -> String {
    format!("설정 파일을 해석하지 못했습니다 (settings.toml:{line}:{column})")
}

pub(crate) fn settings_save_error(error: SettingsSaveError) -> String {
    use SettingsSaveError::*;

    match error {
        Read(error) => format!(
            "settings.toml: 설정 파일을 읽지 못했습니다 ({:?})",
            error.kind()
        ),
        InvalidSettings(d) => settings_parse_error(d.line, d.column),
        Parse(_) | NotATable | MissingSpan => {
            "settings.toml: 설정 파일을 해석하지 못했습니다".into()
        }
        Save(_) => "settings.toml: 설정 파일을 저장하지 못했습니다".into(),
        InvalidMapInfoOverride(_) => {
            "settings.toml: 맵 모드 위험도 설정이 올바르지 않습니다".into()
        }
        InvalidFontSize(_) => "settings.toml: 글자 크기가 허용 범위를 벗어났습니다".into(),
        InvalidOverlayOpacity(_) | InvalidAutoCloseMinutes(_) => error.to_string(),
        InvalidGuideFadeSeconds(_) => {
            "settings.toml: 가이드 표시 시간이 허용 범위를 벗어났습니다".into()
        }
        Mismatch | ConcurrentEdit | NoGameExecutable | Binding(_) => error.to_string(),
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
            "settings.toml: 설정 폴더 생성 실패 ({:?})",
            error.kind()
        ))
    })?;
    let initial_font_size = exile_platform::window::settings_work_area(None)
        .map_or(14, |(_, scale)| default_font_size_for_dpi(scale));
    Settings::ensure_file_with_font_size(&file, initial_font_size)
        .map_err(|error| PublicStartupError(settings_save_error(error)))?;
    Ok(load_settings(&file, notices))
}

pub(crate) fn startup_game(home: &Path, paths: &Paths) -> (Game, &'static str) {
    if let Some(game) = find_game(&paths.game_exe_names).and_then(|game| game.install_game_guess())
    {
        return (game, "실행 중인 게임 프로세스");
    }
    if let Some(game) = paths::install_game(Path::new(&paths.game_dir)) {
        return (game, "설정 [paths] game_dir");
    }
    if let Ok(token) = std::fs::read_to_string(AppDirs::last_game_path(home))
        && let Some(game) = Game::from_token(token.trim())
    {
        return (game, "지난 감지");
    }
    (Game::Poe1, "기본값")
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

/// Settings-save restarts reuse the pack the previous run already checked; a game switch or a
/// missing user pack still needs the automatic download.
pub(super) fn checks_pack_update(
    restart: Option<&RestartRequest>,
    managed: bool,
    has_user_pack: bool,
) -> bool {
    managed && (!has_user_pack || restart.is_none_or(|request| request.section.is_none()))
}

/// The app downloads and repairs only the user-folder pack, never a bundled or configured one.
/// A bundled folder wins even when the user folder is the executable folder.
pub(super) fn manages_pack(exe_dir: &Path, override_dir: Option<&Path>, game: Game) -> bool {
    override_dir.is_none() && !exe_dir.join(paths::datapack_dir_name(game)).is_dir()
}

pub fn load_launch_pack(
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> Result<(DataPack, &'static str)> {
    let exe_dir = executable_directory()?;
    let default_dir = paths::datapack_dir(&exe_dir, home, game);
    let (pack_dir, pack) = load_startup_pack(&default_dir, override_dir, game);
    launch_pack(pack, pack_dir, &exe_dir, home, game, override_dir)
}

/// Loads the managed user-folder pack, calls `repair` once if its files are damaged, and drops a
/// leftover backup once the pack loads.
/// `None` means the user cancelled the repair download, which ends startup without a dialog.
pub(crate) fn load_managed_pack(
    home: &Path,
    game: Game,
    notices: &mut Vec<UiNotice>,
    repair: impl FnOnce() -> RepairOutcome,
) -> Result<Option<(DataPack, &'static str)>> {
    let exe_dir = executable_directory()?;
    let pack_dir = home.join(paths::datapack_dir_name(game));
    let mut pack = DataPack::load(&pack_dir, game);
    if matches!(
        pack,
        Err(LoadError::Missing { .. }
            | LoadError::Io { .. }
            | LoadError::Parse { .. }
            | LoadError::Invalid { .. })
    ) {
        log::warn!("데이터 팩이 손상되어 복구합니다");
        match repair() {
            RepairOutcome::Repaired(notice) => {
                notices.push(notice);
                pack = DataPack::load(&pack_dir, game);
            }
            RepairOutcome::Cancelled => return Ok(None),
            RepairOutcome::Failed => {}
        }
    }
    let loaded = launch_pack(pack, &pack_dir, &exe_dir, home, game, None)?;
    // The live pack loads, so a leftover backup is no longer needed.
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
) -> Result<(DataPack, &'static str)> {
    let pack = pack.map_err(|error| {
        startup_pack_error(
            error,
            pack_dir,
            exe_dir,
            home,
            game,
            override_dir.filter(|dir| *dir == pack_dir),
        )
    })?;
    Ok((pack, pack_source(pack_dir, exe_dir, home, game)))
}

fn pack_source(pack_dir: &Path, exe_dir: &Path, home: &Path, game: Game) -> &'static str {
    let folder = paths::datapack_dir_name(game);
    if pack_dir == exe_dir.join(folder) {
        "번들"
    } else if pack_dir == home.join(folder) {
        "사용자 폴더"
    } else {
        "[paths] datapack_dir"
    }
}

fn pack_load_failure(error: &LoadError, pack_dir: &Path) -> String {
    // The loader supplies fixed locations under the chosen pack directory.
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
        LoadError::Io { file, .. } => {
            format!("데이터 팩 파일을 읽을 수 없습니다 ({})", file_label(file))
        }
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
            "데이터 팩의 게임이 설정과 다릅니다 ({}, 기대 {}, 팩 {})",
            file_label(file),
            expected.label(),
            found.label(),
        ),
        LoadError::Invalid { file, .. } => {
            format!("데이터 팩 내용이 올바르지 않습니다 ({})", file_label(file))
        }
    }
}

pub(super) fn startup_pack_error(
    error: LoadError,
    pack_dir: &Path,
    exe_dir: &Path,
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> PublicStartupError {
    let source = pack_source(pack_dir, exe_dir, home, game);
    let reason = pack_load_failure(&error, pack_dir);
    let advice = match error {
        LoadError::Missing { .. } => {
            let folder = paths::datapack_dir_name(game);
            let bundled = exe_dir.join(folder);
            let advice = if pack_dir == bundled {
                let mut advice = format!(
                    "실행 파일 옆 {folder} 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요",
                );
                if override_dir == Some(bundled.as_path()) {
                    advice.push_str(". 이 폴더를 지울 때는 [paths] datapack_dir 설정도 비우세요");
                }
                advice
            } else {
                let mut advice = format!(
                    "데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에 풀어 넣으세요",
                );
                if override_dir.is_some() {
                    advice.push_str(". [paths] datapack_dir에 지정한 폴더에 풀어 넣거나 설정을 비우고 위 위치를 사용하세요");
                } else if pack_dir == home.join(folder) {
                    advice = format!(
                        "앱을 다시 실행하면 데이터 팩을 자동으로 받습니다. 수동 설치하려면 {advice}"
                    );
                }
                advice
            };
            Some(advice)
        }
        LoadError::NewerFormat { .. } => Some(
            "이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요"
                .to_owned(),
        ),
        _ => None,
    };
    PublicStartupError(match advice {
        Some(advice) => format!("{advice}: {reason} ({source})"),
        None => format!("{reason} ({source})"),
    })
}

pub(super) fn old_pack_format_notice(pack: &DataPack) -> Option<UiNotice> {
    let found = pack.meta.format_version;
    (found < DATAPACK_FORMAT).then(|| {
        UiNotice::new(
            "datapack-format",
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
                .contains("settings.toml: 설정 파일을 읽지 못했습니다 (NotFound)")
        );
        assert!(notices[1].text.contains("settings.toml:2:"));
        for notice in notices {
            assert_eq!(notice.key, "settings");
            assert!(notice.text.contains("기본값을 사용합니다"));
            assert!(!notice.text.contains("private-dir-xyz"));
            assert!(!notice.text.contains("secret-macro-val"));
        }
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
            (&bundled_dir, "번들"),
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
    fn pack_update_is_skipped_only_for_settings_restarts_with_a_user_pack() {
        use crate::ui::settings_window::SettingsSection;

        let settings = RestartRequest {
            pid: 1,
            section: Some(SettingsSection::General),
        };
        let game_switch = RestartRequest {
            pid: 1,
            section: None,
        };
        for (restart, managed, has_user_pack, checks) in [
            (None, true, true, true),
            (None, true, false, true),
            (Some(&game_switch), true, true, true),
            (Some(&game_switch), true, false, true),
            (Some(&settings), true, false, true),
            (Some(&settings), true, true, false),
            (None, false, false, false),
            (Some(&game_switch), false, false, false),
            (Some(&settings), false, false, false),
        ] {
            assert_eq!(
                checks_pack_update(restart, managed, has_user_pack),
                checks,
                "{:?} managed={managed} pack={has_user_pack}",
                restart.map(|request| request.section)
            );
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
    fn bundled_or_configured_packs_are_never_managed() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path();
        let folder = paths::datapack_dir_name(Game::Poe1);
        assert!(manages_pack(exe_dir, None, Game::Poe1));
        assert!(!manages_pack(exe_dir, Some(exe_dir), Game::Poe1));
        // EXILE_GPUI_HOME may be the executable folder, so its pack is also the bundled one.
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

        // An offline or failed reinstall keeps the original redacted failure.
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

        // Cancelling the download ends startup without the failure dialog.
        calls.set(0);
        let cancelled = load_managed_pack(&home, Game::Poe1, &mut notices, || {
            calls.set(calls.get() + 1);
            RepairOutcome::Cancelled
        })
        .unwrap();
        assert!(cancelled.is_none());
        assert_eq!((calls.get(), notices.len()), (1, 1));

        // Reinstalling cannot help a pack made for a newer program.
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
