use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use windows::Win32::{
    Foundation::{
        E_UNEXPECTED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, WAIT_EVENT, WAIT_FAILED,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Storage::FileSystem::GetBinaryTypeW,
    System::Threading::{
        GetCurrentProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_ACCESS_RIGHTS,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    },
    System::WindowsProgramming::{SCS_32BIT_BINARY, SCS_64BIT_BINARY},
};
use windows::core::{Error, HRESULT, HSTRING, Owned, Result};

/// 실행하지 않고 Windows용 32비트 또는 64비트 프로그램인지 확인한다.
pub fn is_windows_executable(path: &Path) -> bool {
    let path = HSTRING::from(path.as_os_str());
    if path.is_empty() || path.contains(&0) {
        return false;
    }
    let mut kind = 0;
    // SAFETY: 널 종료 경로와 출력 변수는 호출이 끝날 때까지 유효하다.
    unsafe { GetBinaryTypeW(&path, &mut kind) }.is_ok()
        && matches!(kind, SCS_32BIT_BINARY | SCS_64BIT_BINARY)
}

fn open_process(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Owned<HANDLE>> {
    // SAFETY: 상속하지 않는 새 핸들을 열고 성공한 경우에만 Owned로 넘겨 한 번 닫는다.
    unsafe { Ok(Owned::new(OpenProcess(access, false, pid)?)) }
}

pub(crate) fn open_for_query(pid: u32) -> Result<Owned<HANDLE>> {
    open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
}

/// 프로세스 생성 시각. 프로세스가 없거나 조회할 수 없으면 `None`.
pub fn start_time(pid: u32) -> Option<SystemTime> {
    let handle = open_for_query(pid).ok()?;
    // FILETIME은 1601년부터 100 ns 단위다. Unix 기준 시각으로 옮긴다.
    let ticks = creation_time(*handle)
        .ok()?
        .checked_sub(116_444_736_000_000_000)?;
    UNIX_EPOCH.checked_add(Duration::new(
        ticks / 10_000_000,
        (ticks % 10_000_000) as u32 * 100,
    ))
}

/// 재시작할 때 PID와 함께 넘기는 현재 프로세스의 생성 시각(FILETIME).
pub fn current_process_creation_time() -> Result<u64> {
    // SAFETY: 현재 프로세스의 의사 핸들이다. 닫지 않는다.
    creation_time(unsafe { GetCurrentProcess() })
}

fn creation_time(handle: HANDLE) -> Result<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: 핸들과 네 개의 출력 자리는 호출이 끝날 때까지 유효하다.
    unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// 프로세스가 이미 없거나 대기 중 끝나면 `true`, 시간이 지나면 `false`.
pub fn wait_process_exit(pid: u32, timeout: Duration) -> Result<bool> {
    wait_for_exit(pid, None, timeout)
}

/// PID가 재사용됐다면 원래 프로세스는 이미 끝났다.
pub fn wait_process_instance_exit(pid: u32, created: u64, timeout: Duration) -> Result<bool> {
    wait_for_exit(pid, Some(created), timeout)
}

fn wait_for_exit(pid: u32, created: Option<u64>, timeout: Duration) -> Result<bool> {
    let mut access = PROCESS_SYNCHRONIZE;
    if created.is_some() {
        access |= PROCESS_QUERY_LIMITED_INFORMATION;
    }
    let handle = match open_process(pid, access) {
        Ok(handle) => handle,
        Err(error) if error.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) => {
            return Ok(true);
        }
        Err(error) => return Err(error),
    };
    // 생성 시각을 확인한 핸들로 기다려야 그 사이 PID가 재사용돼도 안전하다.
    if let Some(expected) = created
        && creation_time(*handle)? != expected
    {
        return Ok(true);
    }
    let millis = wait_millis(timeout);
    // SAFETY: 핸들은 대기가 끝날 때까지 살아 있고 SYNCHRONIZE 권한으로 열었다.
    wait_result(unsafe { WaitForSingleObject(*handle, millis) })
}

fn wait_result(status: WAIT_EVENT) -> Result<bool> {
    match status {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        WAIT_FAILED => Err(Error::from_thread()),
        _ => Err(Error::from_hresult(E_UNEXPECTED)),
    }
}

fn wait_millis(timeout: Duration) -> u32 {
    timeout
        .as_nanos()
        .div_ceil(1_000_000)
        .min(u128::from(INFINITE - 1)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wait_failed_reads_the_thread_error() {
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, SetLastError, WAIT_ABANDONED};
        // SAFETY: 이 테스트 스레드의 마지막 오류만 설정한다.
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        assert_eq!(
            wait_result(WAIT_FAILED).unwrap_err().code(),
            ERROR_ACCESS_DENIED.to_hresult()
        );
        assert_eq!(
            wait_result(WAIT_ABANDONED).unwrap_err().code(),
            E_UNEXPECTED
        );
        assert!(!wait_result(WAIT_TIMEOUT).unwrap());
        assert!(wait_result(WAIT_OBJECT_0).unwrap());
    }

    #[test]
    fn finite_waits_round_up_without_reaching_the_infinite_sentinel() {
        assert_eq!(wait_millis(Duration::ZERO), 0);
        assert_eq!(wait_millis(Duration::from_nanos(1)), 1);
        assert_eq!(wait_millis(Duration::from_micros(1_001)), 2);
        assert_eq!(wait_millis(Duration::from_secs(15)), 15_000);
        assert_eq!(wait_millis(Duration::MAX), INFINITE - 1);
    }

    #[test]
    fn restart_waits_only_for_the_process_that_created_the_token() {
        let pid = std::process::id();
        let created = current_process_creation_time().unwrap();
        assert!(!wait_process_instance_exit(pid, created, Duration::ZERO).unwrap());
        assert!(wait_process_instance_exit(pid, created - 1, Duration::ZERO).unwrap());
        assert!(wait_process_instance_exit(u32::MAX, created, Duration::ZERO).unwrap());
    }
}
