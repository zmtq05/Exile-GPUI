use std::{
    fs, io,
    path::{Path, PathBuf},
};

use exile_core::{
    diag_bundle::{DiagnosticInput, RedactionContext, format_bundle},
    game::Game,
};

use crate::{dirs::AppDirs, logging::BUILD_COMMIT};

pub fn collect_bundle(
    dirs: &AppDirs,
    game: Game,
    game_dirs: &[PathBuf],
    max_log_lines: usize,
) -> String {
    let input = DiagnosticInput {
        app_version: env!("CARGO_PKG_VERSION").into(),
        build_commit: BUILD_COMMIT.into(),
        game_label: game.label().into(),
        os_summary: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        crash_marker: fs::read_to_string(dirs.logs.join("crash-marker")).ok(),
        safety_json: fs::read_to_string(dirs.state.join("safety.json")).ok(),
        prev_log: fs::read_to_string(dirs.logs.join("exile-gpui.log.1")).ok(),
        current_log: fs::read_to_string(dirs.logs.join("exile-gpui.log")).ok(),
    };
    let ctx = RedactionContext {
        home_dir: Some(dirs.home.to_string_lossy().into_owned()),
        user_profile: std::env::var("USERPROFILE").ok(),
        username: std::env::var("USERNAME").ok(),
        game_dirs: game_dirs
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
    };
    format_bundle(&input, &ctx, max_log_lines)
}

pub fn write_bundle(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_and_scrubs_logs_crash_marker_and_safety_state() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = AppDirs::new(temp.path().join("fake-home"), Game::Poe1);
        dirs.ensure().unwrap();
        fs::write(dirs.logs.join("crash-marker"), "crashed POESESSID=secret").unwrap();
        fs::write(
            dirs.logs.join("exile-gpui.log.1"),
            r"previous C:\Users\FakeUser\data",
        )
        .unwrap();
        fs::write(
            dirs.logs.join("exile-gpui.log"),
            format!("loaded {} D:/PrivateGame/log\n정상", dirs.home.display()),
        )
        .unwrap();
        fs::write(dirs.state.join("safety.json"), r#"{"sends":42}"#).unwrap();
        let report = collect_bundle(&dirs, Game::Poe1, &[PathBuf::from(r"D:\PrivateGame")], 10);
        for sensitive in ["fake-home", "FakeUser", "PrivateGame", "secret"] {
            assert!(!report.contains(sensitive));
        }
        for expected in [
            "crashed POESESSID=<REDACTED>",
            "previous <USER_DIR>",
            "loaded <HOME> <GAME_DIR>/log",
            "정상",
            r#"{"sends":42}"#,
        ] {
            assert!(report.contains(expected), "{expected}");
        }
    }
}
