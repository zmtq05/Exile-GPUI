#![cfg(windows)]

use exile_core::input::build_tables;
use exile_core::settings::Settings;
use exile_platform::Hwnd;
use exile_platform::hook::{GameTarget, HookThread};
use exile_platform::keys::resolve;

#[test]
#[ignore = "대화형 데스크톱 필요: 로컬에서 cargo test -p exile-platform --test hook_thread -- --ignored"]
fn starts_and_stops_cleanly() {
    let tables = build_tables(&Settings::default(), resolve).unwrap();
    let (h, _rx) = HookThread::start(
        GameTarget {
            pid: std::process::id(),
            hwnd: Hwnd(0),
        },
        tables,
        &Settings::default().timing,
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(h.stop().is_ok());
}
