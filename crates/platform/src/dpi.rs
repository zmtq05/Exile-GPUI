use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetThreadDpiAwarenessContext,
    SetProcessDpiAwarenessContext,
};

/// 프로세스를 Per-Monitor V2 DPI 인식으로 만든다. 창을 만들기 전에 부른다.
/// GPUI의 `windows-manifest` 기능이 실행 파일에 넣는 매니페스트가 이미 Per-Monitor V2를 선언하므로
/// 보통은 설정되어 있다. 이때 `SetProcessDpiAwarenessContext`는 `E_ACCESSDENIED`로 실패하므로 부르지 않는다.
pub fn enable_per_monitor_v2() -> windows::core::Result<()> {
    static ENABLED: AtomicBool = AtomicBool::new(false);
    if ENABLED.load(Ordering::Acquire) {
        return Ok(());
    }

    // 호출 스레드만 DPI 설정을 바꿨을 수 있다. 새 스레드는 프로세스 기본값으로 시작한다.
    std::thread::Builder::new()
        .spawn(enable_default)?
        .join()
        .map_err(|_| E_FAIL)??;
    ENABLED.store(true, Ordering::Release);
    Ok(())
}

fn enable_default() -> windows::core::Result<()> {
    if is_per_monitor_v2() {
        return Ok(());
    }
    // SAFETY: 인자는 상수 컨텍스트 값이다.
    match unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        Err(_) if is_per_monitor_v2() => Ok(()),
        result => result,
    }
}

/// 이 스레드의 DPI 인식이 Per-Monitor V2인지. `enable_per_monitor_v2`가 실패했어도(이미 설정됨 등)
/// 실제 상태를 알려 준다.
pub fn is_per_monitor_v2() -> bool {
    // SAFETY: 인자가 없고 반환된 컨텍스트는 소유하지 않는다.
    is_v2(unsafe { GetThreadDpiAwarenessContext() })
}

fn is_v2(context: DPI_AWARENESS_CONTEXT) -> bool {
    // SAFETY: 시스템이 돌려준 컨텍스트와 상수 값을 비교한다.
    !context.is_invalid()
        && unsafe {
            AreDpiAwarenessContextsEqual(context, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        }
        .as_bool()
}

#[cfg(test)]
#[test]
fn null_and_per_monitor_v1_are_not_v2() {
    use windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE;

    assert!(!is_v2(DPI_AWARENESS_CONTEXT::default()));
    assert!(!is_v2(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE));
    assert!(is_v2(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2));
}
