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

fn start_hook() -> (exile_platform::hook::HookHandle, async_channel::Receiver<exile_platform::hook::HookEvent>) {
    let settings = Settings::default();
    HookThread::start(
        GameTarget { pid: std::process::id(), hwnd: Hwnd(0) },
        build_tables(&settings, resolve).unwrap(),
        &settings.timing,
    ).unwrap()
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn foreground_loss_ends_wheel_mode() {
    use exile_core::input::Mode;
    use exile_platform::hook::HookEvent;
    let (h, rx) = start_hook();
    h.set_mode(Mode::Wheel);
    h.simulate_foreground(false);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(h.mode(), Mode::Default);
    let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(events.iter().filter(|e| **e == HookEvent::ModeEnded(Mode::Wheel)).count(), 1);
    h.stop().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn ui_set_mode_default_sends_no_mode_ended() {
    use exile_core::input::Mode;
    use exile_platform::hook::HookEvent;
    let (h, rx) = start_hook();
    h.set_mode(Mode::Wheel);
    h.set_mode(Mode::Default);
    h.simulate_foreground(false);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(h.mode(), Mode::Default);
    assert!(!std::iter::from_fn(|| rx.try_recv().ok()).any(|e| matches!(e, HookEvent::ModeEnded(_))));
    h.stop().unwrap();
}
