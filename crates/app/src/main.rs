#![windows_subsystem = "windows"]

use std::process::ExitCode;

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

fn gui_exit_code(result: anyhow::Result<()>, report_error: impl FnOnce(&str)) -> ExitCode {
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        report_error("프로그램을 시작하지 못했습니다");
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fatal_gui_startup_reports_a_fixed_message_and_returns_failure() {
        let result = Err(
            anyhow::Error::new(std::io::Error::other("private-startup-error"))
                .context("private-startup-path"),
        );
        let code = gui_exit_code(result, |message| {
            assert_eq!(message, "프로그램을 시작하지 못했습니다");
        });
        assert_eq!(code, ExitCode::FAILURE);
    }

    #[test]
    fn successful_gui_run_returns_success_without_reporting_an_error() {
        let code = gui_exit_code(Ok(()), |_| panic!("unexpected startup error"));
        assert_eq!(code, ExitCode::SUCCESS);
    }
}
