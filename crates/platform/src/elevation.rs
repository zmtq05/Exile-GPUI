// 원본: mttzzz/poe2-oracle 25b75b5 crates/poe2-oracle/src/platform/elevation.rs, MIT OR Apache-2.0
//! 프로세스가 관리자 권한(상승된 토큰)으로 도는지 확인한다.
//!
//! 게임만 관리자 권한이면 Windows(UIPI)가 이 프로그램의 훅 수신과 `SendInput`을 조용히 막는다.

use std::sync::LazyLock;

use windows::Win32::Foundation::{ERROR_INVALID_DATA, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::Owned;

static SELF_ELEVATED: LazyLock<bool> = LazyLock::new(|| {
    // SAFETY: 현재 프로세스의 의사 핸들이다. 닫지 않는다.
    token_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
});

/// 프로세스 `pid`가 관리자 권한인지 토큰의 `TokenElevation`으로 읽는다.
///
/// Windows가 프로세스나 토큰을 열어 주지 않으면 오류를 돌려준다. 관리자 권한이 아닌 프로그램에는
/// 관리자 권한 프로그램의 토큰이 보이지 않는 경우가 있어서, 호출하는 쪽이 `ERROR_ACCESS_DENIED`를
/// 관리자 권한으로 볼지 정한다.
pub fn is_elevated(pid: u32) -> windows::core::Result<bool> {
    // SAFETY: 일반 인자이고, 성공한 핸들은 `Owned`가 모든 경로에서 닫는다.
    let process =
        unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?) };
    token_elevated(*process)
}

/// 이 프로세스가 관리자 권한인지. 토큰을 읽지 못하면 `false`.
pub fn self_elevated() -> bool {
    *SELF_ELEVATED
}

fn token_elevated(process: HANDLE) -> windows::core::Result<bool> {
    let mut token = HANDLE::default();
    // SAFETY: process는 호출자가 유지하는 핸들이거나 현재 프로세스의 의사 핸들이다.
    // token은 호출 중에만 쓰는 출력 자리다.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token)? };
    // SAFETY: 방금 성공해서 우리가 소유한 핸들이다.
    let token = unsafe { Owned::new(token) };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut written = 0u32;
    // SAFETY: 버퍼 포인터와 길이가 `TOKEN_ELEVATION`과 맞는다.
    unsafe {
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut written,
        )?;
    }
    elevation_value(elevation, written)
}

fn elevation_value(elevation: TOKEN_ELEVATION, written: u32) -> windows::core::Result<bool> {
    if written as usize != size_of::<TOKEN_ELEVATION>() {
        return Err(ERROR_INVALID_DATA.to_hresult().into());
    }
    Ok(elevation.TokenIsElevated != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_incomplete_token_result_never_decides_elevation() {
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        for value in [0, 1] {
            let elevation = TOKEN_ELEVATION {
                TokenIsElevated: value,
            };
            assert_eq!(elevation_value(elevation, size).unwrap(), value != 0);
            for written in [0, size - 1, size + 1, u32::MAX] {
                assert!(elevation_value(elevation, written).is_err());
            }
        }
    }

    #[test]
    fn failed_open_does_not_affect_the_current_process_token() {
        let pid = std::process::id();
        let initial = is_elevated(pid).unwrap();
        assert!(is_elevated(0).is_err());
        assert_eq!(is_elevated(pid).unwrap(), initial);
        assert_eq!(self_elevated(), initial);
    }
}
