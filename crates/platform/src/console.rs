use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

/// 부모 프로세스의 콘솔에 붙는다. 성공하면 `true`.
pub fn attach_parent_console() -> bool {
    // SAFETY: 인자는 상수다.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok()
}
