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
