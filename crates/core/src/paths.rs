//! 환경 변수와 설정에 따른 앱·데이터 팩·게임 로그 경로. 환경 변수 읽기는 호출자 몫이다.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::settings::Paths;

/// `EXILE_GPUI_HOME`을 우선하고, 없으면 `%APPDATA%\Exile-GPUI`를 쓴다.
pub fn app_home(env_home: Option<&OsStr>, appdata: Option<&OsStr>) -> Option<PathBuf> {
    env_home
        .map(PathBuf::from)
        .or_else(|| appdata.map(|dir| Path::new(dir).join("Exile-GPUI")))
}

/// 설정, 실행 파일 옆의 데이터 팩 폴더, 사용자 폴더 순서다.
pub fn datapack_dir(setting: &str, exe_dir: &Path, home: &Path) -> PathBuf {
    if !setting.is_empty() {
        return PathBuf::from(setting);
    }
    let bundled = exe_dir.join("datapack");
    if bundled.is_dir() {
        bundled
    } else {
        home.join("datapack")
    }
}

/// 로그 파일 설정, 게임 폴더 설정, 감지한 게임 실행 파일 폴더 순서다.
pub fn log_file(paths: &Paths, game_exe: &Path) -> PathBuf {
    if !paths.log_file.is_empty() {
        return PathBuf::from(&paths.log_file);
    }
    let dir = if paths.game_dir.is_empty() {
        game_exe.parent().unwrap_or_else(|| Path::new(""))
    } else {
        Path::new(&paths.game_dir)
    };
    dir.join("logs").join("KakaoClient.txt")
}
