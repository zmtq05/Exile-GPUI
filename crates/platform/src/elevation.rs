// 원본: mttzzz/poe2-oracle 25b75b5 crates/poe2-oracle/src/platform/elevation.rs, MIT OR Apache-2.0
//! 프로세스가 관리자 권한(상승된 토큰)으로 도는지 확인한다.
//!
//! 게임만 관리자 권한이면 Windows(UIPI)가 이 프로그램의 훅 수신과 `SendInput`을 조용히 막는다.
//! 호출하는 쪽이 이 값으로 알림을 띄운다. 원본의 `game_keys_blocked`는 게임 창에서 PID를 찾는
//! 방식이라 가져오지 않고, 토큰 조회만 PID를 받는 함수로 고쳐 가져왔다.

use std::sync::LazyLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::Owned;

/// 이 프로세스가 관리자 권한인지. 실행 중에 바뀔 수 없으므로 한 번만 묻는다.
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
    // SAFETY: `process`는 열린 핸들이고 `token`은 쓸 수 있는 자리다.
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
    Ok(elevation.TokenIsElevated != 0)
}
