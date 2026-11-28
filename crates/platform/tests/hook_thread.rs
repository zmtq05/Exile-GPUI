#![cfg(windows)]

use exile_core::input::build_tables;
use exile_core::settings::Settings;
use exile_platform::Hwnd;
use exile_platform::hook::{GameTarget, HookThread};
use exile_platform::keys::resolve;

#[test]
fn wheel_omni_is_an_immediate_exit_trigger_under_short_long() {
    use exile_core::input::{Action, ActionKey, ActionPhase, Mode, OmniProfile};
    use exile_platform::hook::{Dispatcher, KeyEvent};

    // Exercise the keyboard callback's dispatcher input without installing hooks.
    let settings = Settings::default();
    let mut dispatcher = Dispatcher::new(
        build_tables(&settings, resolve).unwrap(),
        settings.timing.long_press_ms,
        settings.timing.omni_long_press_ms,
    );
    let event = KeyEvent {
        index: resolve(&settings.hotkeys.omni).unwrap().index(),
        pressed: true,
        time: 10,
        injected: false,
        ours: false,
    };
    let verdict = dispatcher
        .on_key(event, true, Mode::Wheel, OmniProfile::ShortLong)
        .unwrap();
    assert!(verdict.consume);
    assert_eq!(
        verdict.action,
        Some(Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Press,
        }),
    );
    assert_eq!(dispatcher.next_deadline(10), None);
    dispatcher.on_deadline(210, |action| panic!("unexpected {action:?}"));
}

#[test]
fn acquire_digit_takes_precedence_over_window_toggle() {
    use exile_core::{
        input::{ActionKey, Mode, OmniProfile},
        settings::Hotkey,
    };
    use exile_platform::hook::{Dispatcher, KeyEvent};
    let mut settings = Settings::default();
    settings.hotkeys.toggle_guide = Some(Hotkey::parse("5").unwrap());
    let mut d = Dispatcher::new(build_tables(&settings, resolve).unwrap(), 1000, 200);
    let key = |d: &mut Dispatcher, pressed, foreground| {
        d.on_key(
            KeyEvent {
                index: 6,
                pressed,
                time: 10,
                injected: false,
                ours: false,
            },
            foreground,
            Mode::Default,
            OmniProfile::Immediate,
        )
        .unwrap()
    };
    d.set_acquire_digits(5, u64::MAX);
    let down = key(&mut d, true, true);
    assert!(down.consume);
    assert_eq!(down.acquire_digit, Some((5, u64::MAX)));
    assert_eq!(down.action, None);
    d.set_acquire_digits(0, 0);
    let repeat = key(&mut d, true, false);
    assert!(repeat.consume && repeat.acquire_digit.is_none() && repeat.action.is_none());
    let up = key(&mut d, false, false);
    assert!(up.consume && up.acquire_digit.is_none() && up.action.is_none());
    for count in [0, 4] {
        d.set_acquire_digits(count, 18);
        assert_eq!(
            key(&mut d, true, true).action.unwrap().key,
            ActionKey::ToggleGuide
        );
        key(&mut d, false, true);
    }
}

#[test]
#[ignore = "대화형 데스크톱 필요: 로컬에서 cargo test -p exile-platform --test hook_thread -- --ignored"]
fn starts_and_stops_cleanly() {
    let (h, rx) = start_hook();
    assert!(!h.initial_foreground());
    h.request_stop();
    wait_until(2_000, || rx.is_closed());
    h.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn dropping_handle_stops_hook_thread() {
    let (h, rx) = start_hook();
    enter_wheel(&h);
    drop(h);
    assert!(rx.is_closed());
}

fn start_hook() -> (
    exile_platform::hook::HookHandle,
    async_channel::Receiver<exile_platform::hook::HookEvent>,
) {
    let settings = Settings::default();
    HookThread::start(
        // 실제 전경 이벤트와 시험 메시지가 간섭하지 않는 대상이다.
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
    let token = h.set_mode(exile_core::input::Mode::Wheel);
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
fn foreground_loss_ends_wheel_mode() {
    use exile_core::input::Mode;
    let (h, rx) = start_hook();
    h.simulate_foreground(true);
    wait_until(2_000, || {
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|e| e == exile_platform::hook::HookEvent::Foreground(true))
    });
    let epoch = enter_wheel(&h);
    h.simulate_foreground(false);
    wait_for_end(&rx, epoch);
    assert_eq!(h.mode(), Mode::Default);
    assert!(!h.stats().mouse_hook_installed);
    assert!(!h.stats().wheel_active);
    h.stop().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn ui_set_mode_default_sends_no_mode_ended() {
    use exile_core::input::Mode;
    use exile_platform::hook::HookEvent;
    let (h, rx) = start_hook();
    enter_wheel(&h);
    h.set_mode(Mode::Default);
    wait_until(2_000, || {
        let stats = h.stats();
        !stats.mouse_hook_installed && !stats.wheel_active
    });
    assert_eq!(h.mode(), Mode::Default);
    // 스레드를 끝내 송신자까지 닫은 뒤 종료 이벤트가 없음을 검사한다.
    h.stop().unwrap();
    assert!(
        !std::iter::from_fn(|| rx.try_recv().ok()).any(|e| matches!(e, HookEvent::ModeEnded(_)))
    );
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn reinstall_in_wheel_restores_mouse_hook_and_keeps_gate() {
    use exile_core::input::Mode;
    let (h, rx) = start_hook();
    enter_wheel(&h);
    let before = h.stats().reinstalls;
    // 게임 전경 복귀는 실제 WinEvent와 같은 재설치 경로를 실행한다.
    h.simulate_foreground(true);
    wait_until(2_000, || {
        let stats = h.stats();
        stats.reinstalls > before && stats.mouse_hook_installed && stats.wheel_active
    });
    assert_eq!(h.mode(), Mode::Wheel);
    h.set_mode(Mode::Default);
    h.stop().unwrap();
    assert!(
        !std::iter::from_fn(|| rx.try_recv().ok())
            .any(|e| matches!(e, exile_platform::hook::HookEvent::ModeEnded(_)))
    );
}

#[test]
#[ignore = "대화형 데스크톱 필요"]
fn idle_timer_ends_installed_wheel_session() {
    use exile_core::input::Mode;
    let (h, rx) = start_hook();
    let entry_requested = std::time::Instant::now();
    let epoch = enter_wheel(&h);
    wait_until(12_000, || h.mode() == Mode::Default);
    assert!(entry_requested.elapsed() >= std::time::Duration::from_millis(9_900));
    wait_for_end(&rx, epoch);
    assert!(!h.stats().mouse_hook_installed);
    assert!(!h.stats().wheel_active);
    h.stop().unwrap();
}
