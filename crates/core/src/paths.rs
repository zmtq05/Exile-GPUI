//! 환경 변수와 설정에 따른 앱·데이터 팩·게임 로그 경로. 환경 변수 읽기는 호출자 몫이다.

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

/// 게임별 사용자 파일을 공유 앱 홈과 분리한다.
pub fn game_home(home: &Path, game: Game) -> PathBuf {
    home.join(game.token())
}

/// 게임별 데이터 팩 폴더 이름.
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
            .and_then(install_game);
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
