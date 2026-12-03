use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use exile_core::{
    datapack::{DATAPACK_FORMAT, DataPack, LoadError},
    game::Game,
    guide::Guide,
    paths,
    settings::{Paths, Settings},
    state::{AppState, Loaded, SlotState, load_or_default, slot_path},
};
use exile_platform::game::find_game;

use super::{GuideFadeWatch, RuntimeAppState};
use crate::{
    dirs::{AppDirs, migrate_legacy_poe1},
    save_queue::{SaveQueue, SaveTracker},
    session::{NoticeLevel, Session, UiNotice},
    slots::SlotBank,
};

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
) -> Result<SlotBank> {
    SlotBank::new(load_slots(home)?, active_slot, pack, guide).map_err(anyhow::Error::msg)
}

pub(super) fn restore_startup_session(
    home: &Path,
    app_state_path: &Path,
    pack: Arc<DataPack>,
    guide: Guide,
    settings: &Settings,
) -> Result<(RuntimeAppState, Session)> {
    let mut app_state = load_or_default::<AppState>(app_state_path);
    let bank = restore_slot_bank(home, app_state.value.active_slot, &pack, &guide)?;
    let session =
        Session::new(pack, guide, bank, settings).map_err(|notice| anyhow::anyhow!(notice.text))?;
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
        .map_err(|error| format!("{}: {error}", path.display()))
        .and_then(|text| {
            Settings::parse_with_warning(path, &text)
                .map_err(|d| format!("{}:{}: {}", d.file.display(), d.line, d.message))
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

pub(crate) fn startup_settings(home: &Path, notices: &mut Vec<UiNotice>) -> Result<Settings> {
    let conflicts = migrate_legacy_poe1(home).context("PoE1 사용자 파일을 이전하지 못했습니다")?;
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
    std::fs::create_dir_all(home)?;
    Settings::ensure_file(&file)?;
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

fn executable_directory() -> Result<PathBuf> {
    let mut exe = std::env::current_exe()?;
    anyhow::ensure!(exe.pop(), "실행 파일 폴더가 없습니다");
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
                log::warn!("[paths] datapack_dir를 무시합니다: {error}");
            }
            result => return (dir, result),
        }
    }
    (default_dir, DataPack::load(default_dir, game))
}

pub(super) fn load_launch_pack(
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> Result<DataPack> {
    let exe_dir = executable_directory()?;
    let default_dir = paths::datapack_dir(&exe_dir, home, game);
    let (pack_dir, pack) = load_startup_pack(&default_dir, override_dir, game);
    pack.map_err(|error| {
        startup_pack_error(
            error,
            pack_dir,
            &exe_dir,
            home,
            game,
            override_dir.filter(|dir| *dir == pack_dir),
        )
    })
}

pub(super) fn startup_pack_error(
    error: LoadError,
    pack_dir: &Path,
    exe_dir: &Path,
    home: &Path,
    game: Game,
    override_dir: Option<&Path>,
) -> anyhow::Error {
    match error {
        LoadError::Missing { .. } => {
            let folder = paths::datapack_dir_name(game);
            let bundled = exe_dir.join(folder);
            if pack_dir == bundled {
                let mut advice = format!(
                    "실행 파일 옆 {} 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요",
                    bundled.display(),
                );
                if override_dir == Some(bundled.as_path()) {
                    advice.push_str(". 이 폴더를 지울 때는 [paths] datapack_dir 설정도 비우세요");
                }
                return anyhow::Error::new(error).context(advice);
            }
            let mut advice = format!(
                "데이터 팩을 다음 위치 중 한 곳에 풀어 넣으세요: {} 또는 {}",
                bundled.display(),
                home.join(folder).display(),
            );
            if let Some(dir) = override_dir {
                let _ = write!(
                    advice,
                    ". [paths] datapack_dir가 지정되어 있으므로 {}에 풀어 넣거나 설정을 비우고 위 위치를 사용하세요",
                    dir.display(),
                );
            }
            anyhow::Error::new(error).context(advice)
        }
        LoadError::NewerFormat { .. } => anyhow::Error::new(error).context(
            "이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요",
        ),
        _ => error.into(),
    }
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
