use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// 프로세스를 Per-Monitor V2 DPI 인식으로 만든다. 창을 만들기 전에 부른다.
pub fn enable_per_monitor_v2() -> windows::core::Result<()> {
    // SAFETY: 인자는 상수 컨텍스트 값이다.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
}
