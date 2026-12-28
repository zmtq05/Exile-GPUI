use std::{
    fs, io,
    path::{Path, PathBuf},
};

use exile_core::{
    diag_bundle::{DiagnosticInput, RedactionContext, format_bundle},
    game::Game,
};

use crate::{dirs::AppDirs, logging::BUILD_COMMIT};

fn read_optional(path: PathBuf) -> Option<String> {
    match fs::read(path) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some("(unreadable)".into()),
    }
}

pub fn collect_bundle(
    dirs: &AppDirs,
    game: Game,
    game_dirs: &[PathBuf],
    max_log_lines: usize,
) -> String {
    let ctx = RedactionContext {
        user_profile: std::env::var("USERPROFILE").ok(),
        username: std::env::var("USERNAME").ok(),
        ..Default::default()
    };
    collect_with_context(dirs, game, game_dirs, max_log_lines, ctx)
}

fn collect_with_context(
    dirs: &AppDirs,
    game: Game,
    game_dirs: &[PathBuf],
    max_log_lines: usize,
    mut ctx: RedactionContext,
) -> String {
    let input = DiagnosticInput {
        app_version: env!("CARGO_PKG_VERSION").into(),
        build_commit: BUILD_COMMIT.into(),
        game_label: game.label().into(),
        os_summary: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        crash_marker: read_optional(dirs.logs.join("crash-marker")),
        safety_json: read_optional(dirs.state.join("safety.json")),
        prev_log: read_optional(dirs.logs.join("exile-gpui.log.1")),
        current_log: read_optional(dirs.logs.join("exile-gpui.log")),
    };
    ctx.home_dir = Some(dirs.home.to_string_lossy().into_owned());
    ctx.game_dirs = game_dirs
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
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
    fn damaged_logs_keep_readable_lines_and_distinguish_read_errors_from_absence() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = AppDirs::new(temp.path().to_owned(), Game::Poe1);
        dirs.ensure().unwrap();
        fs::write(
            dirs.logs.join("exile-gpui.log"),
            b"before\n\xff POESESSID=secret\nafter",
        )
        .unwrap();
        fs::create_dir(dirs.logs.join("exile-gpui.log.1")).unwrap();
        let report = collect_with_context(&dirs, Game::Poe1, &[], 10, RedactionContext::default());
        assert!(report.contains("before\n� POESESSID=<REDACTED>\nafter"));
        assert!(report.contains("[exile-gpui.log.1 (tail)]\n(unreadable)"));
        assert!(report.contains("[safety.json]\n(missing)"));
    }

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
        let report = collect_with_context(
            &dirs,
            Game::Poe1,
            &[PathBuf::from(r"D:\PrivateGame")],
            10,
            RedactionContext::default(),
        );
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
