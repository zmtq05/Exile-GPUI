use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    GetThreadDpiAwarenessContext, SetProcessDpiAwarenessContext,
};

/// 프로세스를 Per-Monitor V2 DPI 인식으로 만든다. 창을 만들기 전에 부른다.
/// GPUI의 `windows-manifest` 기능이 실행 파일에 넣는 매니페스트가 이미 Per-Monitor V2를 선언하므로
/// 보통은 설정되어 있다. 이때 `SetProcessDpiAwarenessContext`는 `E_ACCESSDENIED`로 실패하므로 부르지 않는다.
pub fn enable_per_monitor_v2() -> windows::core::Result<()> {
    if is_per_monitor_v2() {
        return Ok(());
    }
    // SAFETY: 인자는 상수 컨텍스트 값이다.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
}

/// 이 스레드의 DPI 인식이 Per-Monitor V2인지. `enable_per_monitor_v2`가 실패했어도(이미 설정됨 등)
/// 실제 상태를 알려 준다.
pub fn is_per_monitor_v2() -> bool {
    // SAFETY: 인자가 없거나 상수 컨텍스트 값이다.
    unsafe {
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
    }
    .as_bool()
}
