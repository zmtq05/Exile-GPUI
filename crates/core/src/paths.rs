use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::game::Game;
use crate::settings::Paths;

/// `EXILE_GPUI_HOME`을 우선하고, 없으면 `%APPDATA%\Exile-GPUI`를 쓴다.
pub fn app_home(env_home: Option<&OsStr>, appdata: Option<&OsStr>) -> Option<PathBuf> {
    env_home
        .map(PathBuf::from)
        .or_else(|| appdata.map(|dir| Path::new(dir).join("Exile-GPUI")))
}

pub fn game_home(home: &Path, game: Game) -> PathBuf {
    home.join(game.token())
}

pub fn datapack_dir_name(game: Game) -> &'static str {
    match game {
        Game::Poe1 => "datapack",
        Game::Poe2 => "datapack-poe2",
    }
}

/// 실행 파일 옆의 데이터 팩 폴더, 사용자 폴더 순서다.
pub fn datapack_dir(exe_dir: &Path, home: &Path, game: Game) -> PathBuf {
    let name = datapack_dir_name(game);
    let bundled = exe_dir.join(name);
    if bundled.is_dir() {
        bundled
    } else {
        home.join(name)
    }
}

pub fn install_game(dir: &Path) -> Option<Game> {
    dir.file_name()
        .map(|name| Game::guess_from_install_dir(&name.to_string_lossy()))
}

/// 같은 게임이나 게임을 알 수 없는 로그 파일 설정, 게임 폴더 설정, 실행 파일 폴더 순서다.
pub fn log_file(
    paths: &Paths,
    game_exe: &Path,
    game: Game,
    mut warn: impl FnMut(&str, &Path, Game),
) -> PathBuf {
    let log = Path::new(&paths.log_file);
    if !paths.log_file.is_empty() {
        let log_game = log
            .parent()
            .filter(|dir| {
                dir.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("logs"))
            })
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(OsStr::to_str)
            .and_then(Game::from_install_dir_name);
        match log_game {
            Some(found) if found != game => warn("log_file", log, found),
            _ => return log.to_path_buf(),
        }
    }
    let mut dir = game_exe.parent().unwrap_or_else(|| Path::new(""));
    if !paths.game_dir.is_empty() {
        let configured = Path::new(&paths.game_dir);
        match install_game(configured) {
            Some(found) if found != game => warn("game_dir", configured, found),
            _ => dir = configured,
        }
    }
    dir.join("logs").join("KakaoClient.txt")
}
