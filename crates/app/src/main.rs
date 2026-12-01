#![windows_subsystem = "windows"]

fn main() {
    if std::env::args_os().len() > 1 {
        exile_platform::console::attach_parent_console();
        std::process::exit(exile_app::cli::main());
    }
    if let Err(error) = exile_app::app::run() {
        // 로거를 초기화하기 전 오류면 기록되지 않는다.
        log::error!("시작 실패: {error:#}");
        exile_platform::instance::message_box(&format!("{error:#}"));
    }
}
