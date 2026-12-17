// 원본: mttzzz/poe2-oracle 25b75b5 crates/poe2-oracle/src/platform/game_window.rs, MIT OR Apache-2.0
//! 실행 중인 게임 찾기와 창 기하. 원본은 창 제목 `"Path of Exile 2"`로 찾지만 카카오 창 제목은
//! 확인하지 않았으므로(설계 Q20) 프로세스 이름으로 찾는다. 좌표는 모두 물리 픽셀이다.
//! `app`이 창을 만들기 전에 `dpi::enable_per_monitor_v2`를 불러야 한다.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use exile_core::game::Game as GameKind;
use exile_core::paths::install_game;
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClientRect, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, Owned, PWSTR};

use crate::{Hwnd, PhysicalRect};

/// 찾은 게임: 프로세스, 그 프로세스의 주 창, 실행 파일 경로.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub pid: u32,
    pub hwnd: Hwnd,
    pub exe_path: PathBuf,
}

impl Game {
    /// 실행 파일의 부모 폴더 이름으로 판정한다. 실행 파일 이름은 두 게임이 같다.
    pub fn install_game_guess(&self) -> Option<GameKind> {
        self.exe_path.parent().and_then(install_game)
    }
}

/// `path`의 파일 이름이 `names` 중 하나와 ASCII 대소문자 무시로 같은지. 폴더 이름은 보지 않는다.
pub fn exe_name_matches(path: &Path, names: &[String]) -> bool {
    path.file_name().is_some_and(|file| {
        names
            .iter()
            .any(|name| file.eq_ignore_ascii_case(name.as_str()))
    })
}

/// 프로세스 이름이 `exe_names` 중 하나인 프로세스의 보이는 최상위 창 가운데 클라이언트 영역이
/// 가장 큰 창을 가진 게임. 맞는 프로세스나 창이 없으면 `None`.
///
/// 실행 파일 경로를 읽지 못하는 프로세스는 건너뛴다. `exe_path`를 모르는 `Game`은 로그 경로를
/// 만들 수 없어서 쓸 수 없다.
pub fn find_game(exe_names: &[String]) -> Option<Game> {
    let candidates = matching_processes(exe_names);
    if candidates.is_empty() {
        return None;
    }
    let mut search = WindowSearch {
        candidates: &candidates,
        best: None,
    };
    // SAFETY: `search`는 호출이 끝날 때까지 살아 있고 콜백 말고는 건드리지 않는다. 콜백이 중단
    // 오류(`Err`)를 돌려주지 않으므로 반환값은 무시한다.
    let _ = unsafe { EnumWindows(Some(collect_window), LPARAM((&raw mut search) as isize)) };
    let (_, hwnd, index) = search.best?;
    let (pid, exe_path) = candidates.into_iter().nth(index)?;
    Some(Game {
        pid,
        hwnd: Hwnd(hwnd.0 as isize),
        exe_path,
    })
}

/// 일치하는 이름의 프로세스가 하나라도 실행 중인지 확인한다.
/// 프로세스 열거가 실패하면 자동 종료를 막기 위해 생존으로 간주한다.
pub fn is_process_running(exe_names: &[String]) -> bool {
    scan_matching_processes(exe_names, |_| true).unwrap_or(true)
}

fn matching_processes(exe_names: &[String]) -> Vec<(u32, PathBuf)> {
    let mut found = Vec::new();
    let _ = scan_matching_processes(exe_names, |pid| {
        if let Some(path) = image_path(pid)
            && exe_name_matches(&path, exe_names)
        {
            found.push((pid, path));
        }
        false
    });
    found
}

fn scan_matching_processes(
    exe_names: &[String],
    mut stop_on_match: impl FnMut(u32) -> bool,
) -> windows::core::Result<bool> {
    if exe_names.is_empty() {
        return Ok(false);
    }
    let wide_names: Vec<Vec<u16>> = exe_names
        .iter()
        .map(|name| name.encode_utf16().collect())
        .collect();
    // SAFETY: 일반 인자. 성공한 스냅샷 핸들은 `Owned`가 닫는다.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    // SAFETY: 방금 성공해서 우리가 소유한 핸들이다.
    let snapshot = unsafe { Owned::new(snapshot) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry.dwSize`를 채웠다.
    unsafe { Process32FirstW(*snapshot, &mut entry) }?;
    loop {
        if process_name_matches(&entry.szExeFile, &wide_names) && stop_on_match(entry.th32ProcessID)
        {
            return Ok(true);
        }
        // SAFETY: 위와 같다.
        if !process_next_continues(unsafe { Process32NextW(*snapshot, &mut entry) })? {
            return Ok(false);
        }
    }
}

fn process_next_continues(result: windows::core::Result<()>) -> windows::core::Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => Ok(false),
        Err(err) => Err(err),
    }
}

fn process_name_matches(exe_file: &[u16], names: &[Vec<u16>]) -> bool {
    let len = exe_file
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(exe_file.len());
    let file = &exe_file[..len];
    names.iter().any(|name| {
        name.len() == file.len()
            && name.iter().zip(file).all(|(&a, &b)| {
                a == b || (a <= 0x7f && b <= 0x7f && (a as u8).eq_ignore_ascii_case(&(b as u8)))
            })
    })
}

fn image_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: 일반 인자.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: 방금 성공해서 우리가 소유한 핸들이다.
    let process = unsafe { Owned::new(process) };
    let mut buffer = [0u16; 32768];
    let mut len = buffer.len() as u32;
    // SAFETY: `buffer`는 `len`개를 담고, `len`은 쓴 길이로 갱신된다.
    unsafe {
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
}

struct WindowSearch<'a> {
    candidates: &'a [(u32, PathBuf)],
    best: Option<(u64, HWND, usize)>,
}

unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `find_game`이 넘긴, 호출 동안 살아 있는 `WindowSearch`다.
    let search = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
    // SAFETY: 아래 호출은 임의의 `hwnd`를 받아도 안전하다.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return true.into();
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return true.into();
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Some(index) = search.candidates.iter().position(|(p, _)| *p == pid) else {
            return true.into();
        };
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return true.into();
        }
        let area = (rect.right - rect.left).max(0) as u64 * (rect.bottom - rect.top).max(0) as u64;
        if search.best.is_none_or(|(best, _, _)| area > best) {
            search.best = Some((area, hwnd, index));
        }
    }
    true.into()
}

fn to_hwnd(hwnd: Hwnd) -> HWND {
    HWND(hwnd.0 as *mut _)
}

/// 창의 클라이언트 영역을 화면 물리 좌표로.
pub fn client_rect(hwnd: Hwnd) -> windows::core::Result<PhysicalRect> {
    let hwnd = to_hwnd(hwnd);
    let mut rect = RECT::default();
    // SAFETY: `rect`는 쓸 수 있는 자리다.
    unsafe { GetClientRect(hwnd, &mut rect)? };
    let mut origin = POINT::default();
    // SAFETY: 위와 같다.
    if !unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool() {
        return Err(windows::core::Error::from_thread());
    }
    Ok(PhysicalRect {
        x: origin.x,
        y: origin.y,
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    })
}

/// 창의 DPI 배율(`GetDpiForWindow / 96`). 창이 없으면 `1.0`.
pub fn dpi_scale(hwnd: Hwnd) -> f32 {
    // SAFETY: 잘못된 창이면 0을 돌려줄 뿐이다.
    let dpi = unsafe { GetDpiForWindow(to_hwnd(hwnd)) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// 게임 창이 아직 있고 그 창이 여전히 `game.pid`의 것인지. 프로세스가 끝나거나 PID가 다른
/// 프로세스에 재사용되었으면 `false`.
pub fn is_alive(game: &Game) -> bool {
    let hwnd = to_hwnd(game.hwnd);
    // SAFETY: 잘못된 창이어도 안전하다.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let mut pid = 0u32;
    // SAFETY: `pid`는 쓸 수 있는 자리다.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == game.pid
}

/// 전경 창을 가진 프로세스의 PID. 전경 창이 없거나(보안 데스크톱 등) 알 수 없으면 `None`.
pub fn foreground_pid() -> Option<u32> {
    // SAFETY: 인자가 없다.
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid`는 쓸 수 있는 자리다.
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// 전경 앱이 Direct3D 독점 전체 화면인지. 셸 알림 상태(`SHQueryUserNotificationState`)로 읽으므로
/// 게임이 전경일 때만 게임의 상태다. 읽지 못하면 `false`.
pub fn foreground_exclusive_fullscreen() -> bool {
    // SAFETY: 인자가 없다.
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_next_distinguishes_exhaustion_from_errors() {
        use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
        use windows::core::Error;

        assert!(process_next_continues(Ok(())).unwrap());
        assert!(
            !process_next_continues(Err(Error::from_hresult(ERROR_NO_MORE_FILES.to_hresult())))
                .unwrap()
        );

        let code = ERROR_ACCESS_DENIED.to_hresult();
        let error = process_next_continues(Err(Error::from_hresult(code))).unwrap_err();
        assert_eq!(error.code(), code);
    }

    #[test]
    fn detects_the_current_executable_by_name_without_a_window() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        assert!(is_process_running(&[name.to_ascii_uppercase()]));
        assert!(is_process_running(&[name.to_ascii_lowercase()]));
    }

    #[test]
    fn ignores_empty_lists_and_nonmatching_executable_names() {
        assert!(!is_process_running(&[]));
        assert!(!is_process_running(&[String::new()]));
    }
}
