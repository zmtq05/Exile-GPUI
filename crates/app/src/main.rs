#![windows_subsystem = "windows"]
#![cfg_attr(
    not(test),
    warn(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::exit,
    )
)]

use std::process::ExitCode;

#[cfg(windows)]
use exile_app::app::PublicStartupError;

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("exile-gpui는 Windows에서만 실행됩니다");
    ExitCode::FAILURE
}

#[cfg(windows)]
fn main() -> ExitCode {
    if std::env::args_os().len() > 1 {
        exile_platform::console::attach_parent_console();
        return u8::try_from(exile_app::cli::main())
            .map(ExitCode::from)
            .unwrap_or(ExitCode::FAILURE);
    }
    gui_exit_code(exile_app::app::run(), |message| {
        log::error!("{message}");
        exile_platform::instance::message_box(message);
    })
}

#[cfg(windows)]
fn gui_exit_code(result: anyhow::Result<()>, report_error: impl FnOnce(&str)) -> ExitCode {
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    if let Some(public) = error.downcast_ref::<PublicStartupError>() {
        report_error(&public.to_string());
    } else {
        report_error("앱을 시작하지 못했습니다");
    }
    ExitCode::FAILURE
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use exile_core::{datapack::DATAPACK_FORMAT, game::Game};

    #[test]
    fn tray_can_load_the_embedded_window_icon() {
        exile_platform::tray::validate_resource_icon(exile_app::ui::icons::APP_ICON_ID).unwrap();
    }

    #[test]
    fn pack_startup_failures_report_distinct_redacted_recovery_instructions() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("private-home");
        let pack = temp.path().join("private-pack");
        let launch = || {
            exile_app::app::load_local_pack(temp.path(), &home, Game::Poe1, Some(&pack)).map(|_| ())
        };
        let mut messages = Vec::new();
        for (meta, advice) in [
            (None, "폴더에 풀어 넣으세요"),
            (
                Some(format!(r#"{{"format_version":{}}}"#, DATAPACK_FORMAT + 1)),
                "앱을 최신 버전으로 업데이트하세요",
            ),
        ] {
            if let Some(meta) = meta {
                std::fs::create_dir(&pack).unwrap();
                std::fs::write(pack.join("meta.json"), meta).unwrap();
            }
            let code = gui_exit_code(launch(), |message| {
                assert!(message.contains(advice));
                assert!(!message.contains("private-"));
                assert!(!message.contains(&temp.path().display().to_string()));
                messages.push(message.to_owned());
            });
            assert_eq!(code, ExitCode::FAILURE);
        }
        assert_eq!(messages.len(), 2);
        assert_ne!(messages[0], messages[1]);
    }

    #[test]
    fn fatal_gui_startup_reports_a_fixed_message_and_returns_failure() {
        let result = Err(
            anyhow::Error::new(std::io::Error::other("private-startup-error"))
                .context("private-startup-path"),
        );
        let code = gui_exit_code(result, |message| {
            assert_eq!(message, "앱을 시작하지 못했습니다");
        });
        assert_eq!(code, ExitCode::FAILURE);
    }

    #[test]
    fn successful_gui_run_returns_success_without_reporting_an_error() {
        let code = gui_exit_code(Ok(()), |_| panic!("unexpected startup error"));
        assert_eq!(code, ExitCode::SUCCESS);
    }
}
