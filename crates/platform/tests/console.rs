#![cfg(windows)]

use exile_platform::console::attach_parent_console;
use windows::Win32::System::Console::GetConsoleCP;

#[test]
fn attaching_again_preserves_the_initial_console() {
    // SAFETY: 이 테스트 프로세스의 콘솔 코드 페이지만 읽는다.
    let code_page = || unsafe { GetConsoleCP() };
    let before = code_page();
    let attached = attach_parent_console();
    let after = code_page();
    if attached {
        assert_eq!(before, 0);
        assert_ne!(after, 0);
    } else {
        assert_eq!(after, before);
    }
    assert!(!attach_parent_console());
    assert_eq!(code_page(), after);
}
