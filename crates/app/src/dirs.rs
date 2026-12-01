//! 사용자 파일의 위치. 환경 변수 변경은 시작할 때 한 번만 읽는다.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use exile_core::{game::Game, paths};

pub struct AppDirs {
    pub home: PathBuf,
    /// 슬롯·가이드·검색 목록·보정의 게임별 루트.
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

fn entry_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn migrate_legacy_poe1(home: &Path) -> anyhow::Result<()> {
    let destination = paths::game_home(home, Game::Poe1);
    // 중단된 이전은 다음 시작에서 루트에 남은 항목부터 이어 간다.
    for name in ["state", "guide", "search_strings.toml"] {
        let source = home.join(name);
        if !entry_exists(&source)? {
            continue;
        }
        let target = destination.join(name);
        anyhow::ensure!(
            !entry_exists(&target)?,
            "이전 대상이 이미 있습니다: {}",
            target.display()
        );
        fs::create_dir_all(&destination)?;
        fs::rename(&source, &target)
            .with_context(|| format!("{}을(를) 옮기지 못했습니다", source.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn migrate_legacy_poe1_preserves_both_copies_on_conflict_and_resumes() {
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

        let error = migrate_legacy_poe1(home).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(target.to_string_lossy().as_ref())
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "이전 사본");
        assert_eq!(
            fs::read_to_string(home.join("search_strings.toml")).unwrap(),
            "남은 원본"
        );

        fs::rename(home.join("search_strings.toml"), home.join("backup.toml")).unwrap();
        migrate_legacy_poe1(home).unwrap();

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
