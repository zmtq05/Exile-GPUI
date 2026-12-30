use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

/// 부모의 콘솔에 새로 연결하면 `true`. 이미 연결된 콘솔은 종료할 때까지 그대로 둔다.
pub fn attach_parent_console() -> bool {
    // SAFETY: 부모를 뜻하는 상수만 넘긴다. 핸들 소유권은 받지 않는다.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok()
}
