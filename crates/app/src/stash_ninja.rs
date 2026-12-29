//! 창고 시세(Exile-UI `modules/stash-ninja.ahk`) 앱 쪽: 내장 배치 자료와 탭 설정 파일.

use exile_core::{
    game::Game,
    geometry::{PhysicalPoint, PhysicalSize},
    stash_ninja::{config::Config, *},
};
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub(crate) use exile_core::stash_ninja::view::{Frame, OpenTab};

/// 상류 `stash-ninja.ini`의 탭별 값과 공통 프로필.
const CONFIG: &str = "stash_ninja.json";

/// 게임의 내장 배치 자료. 한 번만 푼다.
pub(crate) fn layout(game: Game) -> &'static Layout {
    static POE1: LazyLock<Layout> = LazyLock::new(Layout::poe1);
    static POE2: LazyLock<Layout> = LazyLock::new(Layout::poe2);
    match game {
        Game::Poe1 => &POE1,
        Game::Poe2 => &POE2,
    }
}

/// 상태 폴더가 게임별이라 파일도 게임마다 따로다. 파일이 없으면 그 게임의 기본값이다. 해석하지 못한 파일은 `stash_ninja.json.bad`로 옮기고 기본값을 쓴다.
/// 읽거나 옮기지 못하면 `Err`이고, 원본을 덮지 않게 부르는 쪽이 고치기를 막는다.
pub(crate) fn load_config(dir: &Path, game: Game) -> Result<Config, String> {
    const FAILED: &str = "보관함 시세 탭 설정을 읽지 못했습니다. 파일 접근 권한을 확인하세요";
    const BACKUP_EXISTS: &str = "이전 복구 파일이 이미 있습니다. stash_ninja.json.bad를 다른 곳에 보관한 뒤 다시 시도하세요.";
    let path = config_path(dir);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::new(game)),
        Err(error) => return Err(crate::startup_messages::report_error(FAILED, error).into()),
    };
    match Config::from_json(&bytes, game) {
        Ok(mut config) => {
            for tab in config.tabs.values_mut() {
                tab.gap = tab.gap.filter(|&gap| valid_gap(gap));
            }
            Ok(config)
        }
        Err(parse) => {
            let bad = path.with_extension("json.bad");
            #[cfg(windows)]
            let moved = exile_platform::file_id::move_noreplace(&path, &bad);
            #[cfg(not(windows))]
            let moved = tempfile::TempPath::try_from_path(path).and_then(|mut file| {
                file.disable_cleanup(true);
                file.persist_noclobber(&bad).map_err(|error| error.error)
            });
            moved.map_err(|error| {
                log::warn!("보관함 시세 설정 해석: {parse}");
                let message = if error.kind() == std::io::ErrorKind::AlreadyExists && bad.is_file()
                {
                    BACKUP_EXISTS
                } else {
                    FAILED
                };
                crate::startup_messages::report_error(message, error)
            })?;
            log::warn!("보관함 시세 설정 해석: {parse}. stash_ninja.json.bad로 옮김");
            Ok(Config::new(game))
        }
    }
}

pub(crate) fn config_path(dir: &Path) -> PathBuf {
    dir.join(CONFIG)
}

/// 옴니키를 누른 칸이 든 탭(내장 배치 자료).
pub(crate) fn pick_tab(
    game: Game,
    name: &str,
    cursor: Option<PhysicalPoint>,
    size: PhysicalSize,
    controller: bool,
    config: &Config,
    dedicated: impl Fn(Tab) -> bool,
) -> Option<usize> {
    view::pick_tab(
        layout(game),
        name,
        cursor,
        size,
        controller,
        config,
        dedicated,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::state::store::save_atomic;

    #[test]
    fn invalid_gap_does_not_move_slots_or_reset_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        for gap in ["-1", "2147483647", "0", "4", "255", "256"] {
            let json = format!(r#"{{"use_global":true,"tabs":{{"currency1":{{"gap":{gap}}}}}}}"#);
            std::fs::write(dir.path().join(CONFIG), json).unwrap();
            let config = load_config(dir.path(), Game::Poe2).unwrap();
            assert!(config.use_global);
            assert_eq!(
                config.tab(Tab::Currency1).gap,
                match gap {
                    "0" => Some(0),
                    "4" => Some(4),
                    "255" => Some(MAX_GAP),
                    _ => None,
                }
            );
        }
        for gap in ["NaN", "Infinity", "1e999", "1.25", "2147483648"] {
            let json = format!(r#"{{"tabs":{{"currency1":{{"gap":{gap}}}}}}}"#);
            assert!(Config::from_json(json.as_bytes(), Game::Poe2).is_err());
        }
    }

    #[test]
    fn partial_poe1_config_uses_poe1_profiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG),
            r#"{"use_global":true,"tabs":{"currency1":{"gap":4}}}"#,
        )
        .unwrap();
        let config = load_config(dir.path(), Game::Poe1).unwrap();
        assert!(config.use_global);
        assert_eq!(config.global, default_profiles(Game::Poe1));
        assert_eq!(config.tabs[&Tab::Currency1].gap, Some(4));
        assert_eq!(
            config.tabs[&Tab::Currency1].profiles,
            default_profiles(Game::Poe1)
        );
    }

    #[test]
    fn stash_config_with_bom_keeps_bookmarks() {
        let dir = tempfile::tempdir().unwrap();
        let path = config_path(dir.path());
        let bytes = concat!(
            "\u{feff}",
            r#"{"tabs":{"breach":{"bookmarking":true,"bookmarks":[{"breach splinter":2},{},{},{},{}]}}}"#
        );
        std::fs::write(&path, bytes).unwrap();
        let config = load_config(dir.path(), Game::Poe2).unwrap();
        let tab = &config.tabs[&Tab::Breach];
        assert!(tab.bookmarking);
        assert_eq!(tab.bookmarks[0]["breach splinter"], 2);
        assert_eq!(std::fs::read_to_string(path).unwrap(), bytes);
    }

    #[test]
    #[cfg(windows)]
    fn stash_recovery_keeps_read_only_attributes_on_collision() {
        use std::os::windows::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let path = config_path(dir.path());
        std::fs::write(&path, "{").unwrap();
        std::fs::write(path.with_extension("json.bad"), "previous").unwrap();
        let mut permissions = path.metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let before = path.metadata().unwrap().file_attributes();
        let error = load_config(dir.path(), Game::Poe2).unwrap_err();
        assert_eq!(path.metadata().unwrap().file_attributes(), before);
        assert!(error.contains("stash_ninja.json.bad"), "{error}");
    }

    #[test]
    fn stash_config_recovery_keeps_both_broken_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = config_path(dir.path());
        let backup = path.with_extension("json.bad");
        std::fs::write(&path, "{").unwrap();
        std::fs::write(&backup, "previous").unwrap();
        assert!(load_config(dir.path(), Game::Poe2).is_err());
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "previous");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{");
    }

    #[test]
    fn config_round_trips_and_moves_a_broken_file_aside() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            load_config(dir.path(), Game::Poe2),
            Ok(Config::new(Game::Poe2))
        );

        let config = Config {
            use_global: true,
            ..Config::new(Game::Poe1)
        };
        save_atomic(&config_path(dir.path()), &config).unwrap();
        assert_eq!(load_config(dir.path(), Game::Poe1), Ok(config));

        std::fs::write(dir.path().join(CONFIG), "{").unwrap();
        assert_eq!(
            load_config(dir.path(), Game::Poe1),
            Ok(Config::new(Game::Poe1))
        );
        assert!(
            !dir.path().join(CONFIG).exists(),
            "다음 저장이 덮지 않게 옮긴다"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("stash_ninja.json.bad")).unwrap(),
            "{"
        );
    }

    #[test]
    fn stash_config_error_hides_parse_and_rename_details() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(CONFIG), "{").unwrap();
        std::fs::create_dir(dir.path().join("stash_ninja.json.bad")).unwrap();
        let message = load_config(dir.path(), Game::Poe2).unwrap_err();
        assert_eq!(
            message,
            "보관함 시세 탭 설정을 읽지 못했습니다. 파일 접근 권한을 확인하세요"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(CONFIG)).unwrap(),
            "{"
        );
    }

    #[test]
    fn unreadable_config_is_an_error_and_stays_in_place() {
        let dir = tempfile::tempdir().unwrap();
        // 폴더는 파일로 읽을 수 없다. 읽기 실패를 흉내 낸다.
        std::fs::create_dir(dir.path().join(CONFIG)).unwrap();
        assert!(load_config(dir.path(), Game::Poe2).is_err());
        assert!(dir.path().join(CONFIG).is_dir(), "원본을 건드리지 않는다");
    }
}
