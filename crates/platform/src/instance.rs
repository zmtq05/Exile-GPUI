use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONINFORMATION, MB_OK, MessageBoxW, SW_SHOWNORMAL,
};
use windows::core::{PCWSTR, w};

/// 이름 있는 뮤텍스를 쥐고 있는 동안 단일 실행을 유지한다. `Drop`에서 핸들을 닫는다.
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: `single_instance`가 만든, 우리가 소유한 뮤텍스 핸들이다.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// 처음 실행이면 가드를, 같은 이름의 뮤텍스가 이미 있으면 `None`을 돌려준다.
pub fn single_instance(name: &str) -> Option<InstanceGuard> {
    let name = wide(name);
    // SAFETY: `name`은 NUL로 끝나며 호출 동안 살아 있다.
    let handle = match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => handle,
        Err(error) => {
            log::warn!("단일 실행 뮤텍스를 만들지 못했습니다: {error}");
            return None;
        }
    };
    // SAFETY: `CreateMutexW` 직후 같은 스레드에서 읽는다.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: 방금 받은 핸들이며 가드로 넘기지 않으므로 여기서 닫는다.
        let _ = unsafe { CloseHandle(handle) };
        return None;
    }
    Some(InstanceGuard(handle))
}

pub fn message_box(text: &str) {
    let text = wide(text);
    // SAFETY: 문자열은 NUL로 끝나며 호출 동안 살아 있다.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("Exile-GPUI"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// 탐색기로 폴더를 연다.
pub fn open_folder(path: &Path) -> Result<(), String> {
    let path_w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    shell_open(&path_w)
        .map_err(|code| format!("폴더를 열지 못했습니다 ({}): 코드 {code}", path.display()))
}

/// 아이템 메뉴의 HTTPS 주소만 기본 브라우저에 넘긴다.
pub fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") || url.contains('\0') {
        return Err("HTTPS 주소가 아닙니다".into());
    }
    shell_open(&wide(url)).map_err(|code| format!("주소를 열지 못했습니다: 코드 {code}"))
}

fn shell_open(target: &[u16]) -> Result<(), isize> {
    // SAFETY: 문자열은 NUL로 끝나며 호출 동안 살아 있다.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // 32 이하는 실패 코드다.
    let code = result.0 as isize;
    if code > 32 { Ok(()) } else { Err(code) }
}
