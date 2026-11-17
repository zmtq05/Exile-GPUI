#![windows_subsystem = "windows"]

fn main() {
    if std::env::args_os().len() > 1 {
        exile_platform::console::attach_parent_console();
        std::process::exit(exile_app::cli::main());
    }
    if let Err(error) = exile_app::app::run() {
        exile_platform::instance::message_box(&format!("{error:#}"));
    }
}
