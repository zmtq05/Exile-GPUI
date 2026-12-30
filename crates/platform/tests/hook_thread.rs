#![cfg(windows)]

use exile_core::input::build_tables;
use exile_core::settings::Settings;
use exile_platform::Hwnd;
use exile_platform::hook::{GameTarget, HookHandle, HookInbox, HookThread};
use exile_platform::keys::resolve;

#[test]
#[ignore = "대화형 데스크톱 필요: 로컬에서 cargo test -p exile-platform --test hook_thread -- --ignored"]
fn starts_and_stops_cleanly() {
    let (h, inbox) = start_hook();
    assert!(!h.initial_foreground());
    let active = h.mode_guard(h.mode_ticket());
    assert!(active());
    h.request_stop();
    h.request_stop();
    assert!(!active());
    assert!(!h.enter_tree(h.mode_ticket()));
    assert!(h.enter_wheel(h.mode_ticket()).is_none());
    wait_until(2_000, || {
        inbox.events.is_closed() && inbox.records.is_closed()
    });
    h.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn dropping_handle_stops_hook_thread() {
    let (h, inbox) = start_hook();
    enter_wheel(&h);
    let stats = h.shared_stats();
    let active = h.mode_guard(h.mode_ticket());
    drop(h);
    assert!(inbox.events.is_closed() && inbox.records.is_closed());
    assert!(!active());
    assert_eq!(
        stats.mouse_state.load(std::sync::atomic::Ordering::Acquire),
        0
    );
}

fn start_hook() -> (HookHandle, HookInbox) {
    let settings = Settings::default();
    HookThread::start(
        GameTarget {
            pid: u32::MAX,
            hwnd: Hwnd(0),
        },
        build_tables(&settings, resolve).unwrap(),
        &settings.timing,
    )
    .unwrap()
}

fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    while !predicate() {
        assert!(
            std::time::Instant::now() < deadline,
            "훅 스레드 처리 기한 초과"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn enter_wheel(h: &exile_platform::hook::HookHandle) -> u32 {
    let token = h.enter_wheel(h.mode_ticket()).unwrap();
    wait_until(2_000, || {
        let stats = h.stats();
        stats.mouse_hook_installed && stats.wheel_active
    });
    exile_platform::hook::wheel_epoch(token)
}

fn wait_for_end(rx: &async_channel::Receiver<exile_platform::hook::HookEvent>, epoch: u32) {
    use exile_platform::hook::{EndedMode, HookEvent};
    wait_until(2_000, || {
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|e| e == HookEvent::ModeEnded(EndedMode::Wheel { epoch }))
    });
    assert!(
        !std::iter::from_fn(|| rx.try_recv().ok()).any(|e| matches!(e, HookEvent::ModeEnded(_)))
    );
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn ui_set_mode_default_sends_no_mode_ended() {
    use exile_core::input::Mode;
    use exile_platform::hook::HookEvent;
    let (h, inbox) = start_hook();
    enter_wheel(&h);
    h.set_mode(Mode::Default);
    wait_until(2_000, || {
        let stats = h.stats();
        !stats.mouse_hook_installed && !stats.wheel_active
    });
    assert_eq!(h.mode(), Mode::Default);
    h.join().unwrap();
    assert!(
        !std::iter::from_fn(|| inbox.events.try_recv().ok())
            .any(|e| matches!(e, HookEvent::ModeEnded(_)))
    );
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn idle_timer_ends_installed_wheel_session() {
    use exile_core::input::Mode;
    let (h, inbox) = start_hook();
    let entry_requested = std::time::Instant::now();
    let epoch = enter_wheel(&h);
    wait_until(12_000, || h.mode() == Mode::Default);
    assert!(entry_requested.elapsed() >= std::time::Duration::from_millis(9_900));
    wait_for_end(&inbox.events, epoch);
    assert!(!h.stats().mouse_hook_installed);
    assert!(!h.stats().wheel_active);
    h.join().unwrap();
}
