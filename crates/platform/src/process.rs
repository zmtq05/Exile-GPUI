use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use windows::Win32::{
    Foundation::{ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::GetBinaryTypeW,
    System::Threading::{
        GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, WaitForSingleObject,
    },
    System::WindowsProgramming::{SCS_32BIT_BINARY, SCS_64BIT_BINARY},
};
use windows::core::{Error, HRESULT, HSTRING, Owned, Result};

/// 실행하지 않고 Windows용 32비트 또는 64비트 프로그램인지 확인한다.
pub fn is_windows_executable(path: &Path) -> bool {
    let path = HSTRING::from(path.as_os_str());
    let mut kind = 0;
    // SAFETY: 널 종료 경로와 출력 변수는 호출이 끝날 때까지 유효하다.
    unsafe { GetBinaryTypeW(&path, &mut kind) }.is_ok()
        && matches!(kind, SCS_32BIT_BINARY | SCS_64BIT_BINARY)
}

/// 프로세스 생성 시각. 프로세스가 없거나 조회할 수 없으면 `None`.
pub fn start_time(pid: u32) -> Option<SystemTime> {
    // SAFETY: 단순 값 인자이며 핸들은 상속하지 않는다.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: 방금 열어 소유한 핸들이며 `Owned`가 모든 경로에서 닫는다.
    let handle = unsafe { Owned::new(handle) };
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: 핸들과 네 개의 출력 자리는 호출이 끝날 때까지 유효하다.
    unsafe { GetProcessTimes(*handle, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    // FILETIME은 1601년부터 100 ns 단위다. Unix 기준 시각으로 옮긴다.
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let ticks = ticks.checked_sub(116_444_736_000_000_000)?;
    UNIX_EPOCH.checked_add(Duration::new(
        ticks / 10_000_000,
        (ticks % 10_000_000) as u32 * 100,
    ))
}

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
