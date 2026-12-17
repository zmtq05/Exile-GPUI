use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use exile_core::{game::Game, paths, settings::Paths};
use exile_platform::game::find_game;

pub struct AppDirs {
    pub home: PathBuf,
    pub game_home: PathBuf,
    pub state: PathBuf,
    pub slots: PathBuf,
    pub calibration_file: PathBuf,
    pub calibration_dir: PathBuf,
    pub logs: PathBuf,
    pub settings_file: PathBuf,
    pub search_strings_file: PathBuf,
    pub user_guide: PathBuf,
    pub guide_copies_file: PathBuf,
}

impl AppDirs {
    pub fn resolve_home() -> anyhow::Result<PathBuf> {
        let env_home = env::var_os("EXILE_GPUI_HOME");
        let appdata = env::var_os("APPDATA");
        paths::app_home(env_home.as_deref(), appdata.as_deref())
            .ok_or_else(|| anyhow::anyhow!("EXILE_GPUI_HOME 또는 APPDATA가 필요합니다"))
    }

    pub fn new(home: PathBuf, game: Game) -> Self {
        let game_home = paths::game_home(&home, game);
        let state = game_home.join("state");
        Self {
            slots: state.join("slots"),
            calibration_file: state.join("calibration.json"),
            calibration_dir: state.join("calibration"),
            logs: home.join("logs"),
            settings_file: Self::settings_path(&home),
            search_strings_file: game_home.join("search_strings.toml"),
            user_guide: game_home.join("guide"),
            guide_copies_file: state.join("guide_copies.json"),
            state,
            game_home,
            home,
        }
    }

    pub(crate) fn settings_path(home: &Path) -> PathBuf {
        home.join("settings.toml")
    }

    pub(crate) fn last_game_path(home: &Path) -> PathBuf {
        home.join("last-game.txt")
    }

    /// 설정이나 상태 파일은 만들거나 덮어쓰지 않는다.
    pub fn ensure(&self) -> io::Result<()> {
        for dir in [
            &self.home,
            &self.state,
            &self.slots,
            &self.calibration_dir,
            &self.logs,
            &self.user_guide,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }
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

pub(crate) fn manages_pack(exe_dir: &Path, override_dir: Option<&Path>, game: Game) -> bool {
    override_dir.is_none() && !exe_dir.join(paths::datapack_dir_name(game)).is_dir()
}

fn entry_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn migrate_legacy_poe1(home: &Path) -> anyhow::Result<Vec<&'static str>> {
    let destination = paths::game_home(home, Game::Poe1);
    let mut conflicts = Vec::new();
    for name in ["state", "guide", "search_strings.toml"] {
        let migration_failed = |_| anyhow::anyhow!("{name} 이전 실패");
        let source = home.join(name);
        if !entry_exists(&source).map_err(migration_failed)? {
            continue;
        }
        let target = destination.join(name);
        if entry_exists(&target).map_err(migration_failed)? {
            conflicts.push(name);
            continue;
        }
        fs::create_dir_all(&destination).map_err(migration_failed)?;
        fs::rename(&source, &target).map_err(migration_failed)?;
    }
    Ok(conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn migrate_legacy_poe1_reports_a_locked_entry_without_private_details() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let source = home.join("search_strings.toml");
        let target = paths::game_home(home, Game::Poe1).join("search_strings.toml");
        let original = "synthetic legacy file";
        fs::write(&source, original).unwrap();
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE
            .open(&source)
            .unwrap();
        let os_error = fs::rename(&source, &target).unwrap_err();
        assert_eq!(os_error.raw_os_error(), Some(32)); // ERROR_SHARING_VIOLATION

        let error = migrate_legacy_poe1(home).unwrap_err();
        let message = format!("{error:#}");
        assert_eq!(message, "search_strings.toml 이전 실패");
        assert!(!message.contains(home.to_string_lossy().as_ref()));
        assert!(!message.contains(&os_error.to_string()));
        drop(lock);
        assert_eq!(fs::read_to_string(source).unwrap(), original);
        assert!(!target.exists());
    }

    #[test]
    fn migrate_legacy_poe1_moves_only_game_data() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        for dir in ["state/slots", "guide", "logs", "poe2/state"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        let moved = [
            "state/slots/1.json",
            "guide/act-1.toml",
            "search_strings.toml",
        ];
        let retained = [
            "logs/exile-gpui.log",
            "poe2/state/app.json",
            "settings.toml",
        ];
        for file in moved.into_iter().chain(retained) {
            fs::write(home.join(file), file).unwrap();
        }

        migrate_legacy_poe1(home).unwrap();

        for entry in ["state", "guide", "search_strings.toml"] {
            assert!(!home.join(entry).exists());
        }
        for file in moved {
            assert_eq!(
                fs::read_to_string(home.join("poe1").join(file)).unwrap(),
                file
            );
        }
        for file in retained {
            assert_eq!(fs::read_to_string(home.join(file)).unwrap(), file);
        }
    }

    #[test]
    fn migrate_legacy_poe1_fills_missing_entries_in_an_existing_game_home() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        fs::create_dir_all(home.join("poe1/state")).unwrap();
        fs::write(home.join("poe1/state/app.json"), "먼저 옮긴 파일").unwrap();
        fs::write(home.join("search_strings.toml"), "이어서 옮긴 파일").unwrap();

        migrate_legacy_poe1(home).unwrap();

        assert!(!home.join("search_strings.toml").exists());
        assert_eq!(
            fs::read_to_string(home.join("poe1/state/app.json")).unwrap(),
            "먼저 옮긴 파일"
        );
        assert_eq!(
            fs::read_to_string(home.join("poe1/search_strings.toml")).unwrap(),
            "이어서 옮긴 파일"
        );
    }

    #[test]
    fn migrate_legacy_poe1_does_not_create_a_home_when_there_is_nothing_to_move() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        fs::create_dir(home.join("logs")).unwrap();

        migrate_legacy_poe1(home).unwrap();

        assert!(!home.join("poe1").exists());
    }

    #[test]
    fn migrate_legacy_poe1_reports_conflicts_and_preserves_both_copies() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let destination = home.join("poe1");
        fs::create_dir_all(destination.join("state")).unwrap();
        fs::write(destination.join("state/app.json"), "먼저 옮긴 파일").unwrap();
        fs::create_dir(home.join("guide")).unwrap();
        fs::write(home.join("guide/act-1.toml"), "이어서 옮긴 파일").unwrap();
        let target = destination.join("search_strings.toml");
        fs::write(&target, "이전 사본").unwrap();
        fs::write(home.join("search_strings.toml"), "남은 원본").unwrap();

        assert_eq!(migrate_legacy_poe1(home).unwrap(), ["search_strings.toml"]);
        assert_eq!(fs::read_to_string(&target).unwrap(), "이전 사본");
        assert_eq!(
            fs::read_to_string(home.join("search_strings.toml")).unwrap(),
            "남은 원본"
        );

        fs::rename(home.join("search_strings.toml"), home.join("backup.toml")).unwrap();
        assert!(migrate_legacy_poe1(home).unwrap().is_empty());

        assert_eq!(
            fs::read_to_string(home.join("poe1/state/app.json")).unwrap(),
            "먼저 옮긴 파일"
        );
        assert_eq!(
            fs::read_to_string(home.join("poe1/guide/act-1.toml")).unwrap(),
            "이어서 옮긴 파일"
        );
        assert_eq!(
            fs::read_to_string(home.join("poe1/search_strings.toml")).unwrap(),
            "이전 사본"
        );
    }
}
