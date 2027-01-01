use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use exile_core::{game::Game, paths, settings::Paths};
use exile_platform::game::find_game;

pub(crate) const SEARCH_STRINGS_FILE: &str = "search_strings.toml";
const STATE_DIR: &str = "state";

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
        let state = game_home.join(STATE_DIR);
        Self {
            slots: state.join("slots"),
            calibration_file: Self::calibration_file_path(&state),
            calibration_dir: Self::calibration_dir_path(&state),
            logs: home.join("logs"),
            settings_file: Self::settings_path(&home),
            search_strings_file: game_home.join(SEARCH_STRINGS_FILE),
            user_guide: Self::user_guide_path(&game_home),
            guide_copies_file: Self::guide_copies_path(&game_home),
            state,
            game_home,
            home,
        }
    }

    pub(crate) fn settings_path(home: &Path) -> PathBuf {
        home.join("settings.toml")
    }

    pub(crate) fn user_guide_path(game_home: &Path) -> PathBuf {
        game_home.join("guide")
    }

    pub(crate) fn guide_copies_path(game_home: &Path) -> PathBuf {
        game_home.join(STATE_DIR).join("guide_copies.json")
    }

    pub(crate) fn calibration_for_search(search_file: &Path) -> PathBuf {
        Self::calibration_file_path(&search_file.with_file_name(STATE_DIR))
    }

    pub(crate) fn calibration_file_path(state: &Path) -> PathBuf {
        state.join("calibration.json")
    }

    pub(crate) fn calibration_dir_path(state: &Path) -> PathBuf {
        state.join("calibration")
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

pub(crate) fn guide_at_risk(home: &Path, game: Game, configured: &str) -> bool {
    // 사용자 폴더를 따로 지정해도 CLI로 만든 기본 사본은 남아 있다.
    let managed = |dir: &Path| guide_in_managed_pack(home, dir, &[game]);
    if Game::ALL
        .iter()
        .any(|&owner| managed(&AppDirs::user_guide_path(&paths::game_home(home, owner))))
    {
        return true;
    }
    let guide = Path::new(configured);
    if configured.is_empty() || !managed(guide) {
        return false;
    }
    if !matches!(guide.try_exists(), Ok(false)) {
        return true;
    }
    // 이전 앱이 현재 팩을 .prev로 옮긴 직후 종료됐을 수 있다.
    let home = home.canonicalize().unwrap_or_else(|_| home.to_owned());
    let resolved = resolve_destination(guide);
    let Ok(relative) = resolved.strip_prefix(&home) else {
        return true;
    };
    let mut parts = relative.components();
    let name = paths::datapack_dir_name(game);
    parts
        .next()
        .is_some_and(|first| first.as_os_str().eq_ignore_ascii_case(name))
        && !matches!(
            home.join(paths::previous_datapack_dir_name(game))
                .join(parts.as_path())
                .try_exists(),
            Ok(false)
        )
}

// 가져오기는 없는 폴더도 만든다. 기존 경로의 정션을 풀되 아직 없는 부분도 비교한다.
fn resolve_destination(guide_dir: &Path) -> PathBuf {
    let absolute = std::path::absolute(guide_dir).unwrap_or_else(|_| guide_dir.to_owned());
    absolute
        .ancestors()
        .find_map(|dir| {
            let base = dir.canonicalize().ok()?;
            Some(base.join(absolute.strip_prefix(dir).ok()?))
        })
        .unwrap_or(absolute)
}

/// 갱신은 현재 팩과 백업, 예약 폴더 안의 팩과 백업을 통째로 교체하거나 지운다.
pub(crate) fn guide_in_managed_pack(home: &Path, guide_dir: &Path, games: &[Game]) -> bool {
    let home = home
        .join(".")
        .canonicalize()
        .unwrap_or_else(|_| home.to_owned());
    let managed = |dir: &Path| {
        let Ok(relative) = dir.strip_prefix(&home) else {
            return false;
        };
        let mut parts = relative.iter();
        let Some(first) = parts.next() else {
            return false;
        };
        let second = parts.next();
        games.iter().any(|&game| {
            let pack = |dir: &std::ffi::OsStr| {
                dir.eq_ignore_ascii_case(paths::datapack_dir_name(game))
                    || dir.eq_ignore_ascii_case(paths::previous_datapack_dir_name(game))
            };
            pack(first)
                || first.eq_ignore_ascii_case(paths::staged_datapack_dir_name(game))
                    && second.is_some_and(pack)
        })
    };

    managed(&resolve_destination(guide_dir))
        || guide_dir
            .join("backup")
            .canonicalize()
            .is_ok_and(|dir| managed(&dir))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_calibration_uses_the_sibling_state_directory() {
        for (path, state) in [
            ("search_strings.toml", "state"),
            ("poe2/search_strings.toml", "poe2/state"),
            ("/", "/state"),
            ("..", "../state"),
        ] {
            assert_eq!(
                AppDirs::calibration_for_search(Path::new(path)),
                Path::new(state).join("calibration.json")
            );
        }
    }

    #[test]
    fn missing_guide_paths_match_only_the_selected_games_managed_folders() {
        let home = tempfile::tempdir().unwrap();
        let managed =
            |dir: &str| guide_in_managed_pack(home.path(), &home.path().join(dir), &[Game::Poe2]);
        assert!(managed("DATAPACK-POE2.PREV/guide"));
        assert!(managed("Datapack-poe2.staged/DATAPACK-POE2.PREV/guide"));
        assert!(!managed("datapack-poe2.staged/datapack.prev/guide"));
        assert!(!managed("datapack-poe2.staged/guide"));
        assert!(!managed("datapack-poe2.prev-old/guide"));
    }
}
