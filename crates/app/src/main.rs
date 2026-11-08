#![windows_subsystem = "windows"]

fn main() {
    if let Err(error) = exile_app::app::run() {
        exile_platform::instance::message_box(&format!("{error:#}"));
    }
}
