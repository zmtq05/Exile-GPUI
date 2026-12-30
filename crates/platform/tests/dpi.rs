#![cfg(windows)]

use exile_platform::dpi::{enable_per_monitor_v2, is_per_monitor_v2};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_UNAWARE,
    SetThreadDpiAwarenessContext,
};

#[test]
fn thread_override_does_not_change_process_setup() {
    std::thread::spawn(|| {
        // SAFETY: 이 스레드는 호출 직후 종료하며 설정을 다른 스레드에 넘기지 않는다.
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        assert!(!previous.is_invalid());
        enable_per_monitor_v2().unwrap();
    })
    .join()
    .unwrap();
    assert!(is_per_monitor_v2());
    std::thread::spawn(|| {
        // SAFETY: 이 테스트 전용 스레드에서만 상수 컨텍스트를 적용한다.
        let previous = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
        assert!(!previous.is_invalid());
        assert!(!is_per_monitor_v2());
        let result = enable_per_monitor_v2();
        assert!(!is_per_monitor_v2());
        // SAFETY: 같은 스레드에서 성공한 호출이 돌려준 컨텍스트다.
        let replaced = unsafe { SetThreadDpiAwarenessContext(previous) };
        assert!(!replaced.is_invalid());
        assert!(is_per_monitor_v2());
        result.unwrap();
    })
    .join()
    .unwrap();
    assert!(is_per_monitor_v2());
    enable_per_monitor_v2().unwrap();
}
