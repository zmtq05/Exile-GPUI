use std::time::Duration;

use windows::Win32::{
    Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};
use windows::core::{Error, HRESULT, Owned, Result};

/// 프로세스가 이미 없거나 대기 중 끝나면 `true`, 시간이 지나면 `false`.
pub fn wait_process_exit(pid: u32, timeout: Duration) -> Result<bool> {
    // SAFETY: 단순 값 인자이며 핸들은 상속하지 않는다.
    let handle = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(handle) => handle,
        Err(error) if error.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) => {
            return Ok(true);
        }
        Err(error) => return Err(error),
    };
    // SAFETY: 방금 열어 소유한 핸들이며 `Owned`가 모든 경로에서 닫는다.
    let handle = unsafe { Owned::new(handle) };
    // INFINITE는 예약된 값이므로 유한 대기의 상한에서 뺀다.
    let millis = timeout.as_millis().min(u128::from(INFINITE - 1)) as u32;
    // SAFETY: 핸들은 대기가 끝날 때까지 살아 있고 SYNCHRONIZE 권한으로 열었다.
    match unsafe { WaitForSingleObject(*handle, millis) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(Error::from_thread()),
    }
}
