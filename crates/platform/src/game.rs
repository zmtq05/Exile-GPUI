// 원본: mttzzz/poe2-oracle 25b75b5 crates/poe2-oracle/src/platform/game_window.rs, MIT OR Apache-2.0
//! 실행 중인 게임 찾기와 창 기하. 원본은 창 제목 `"Path of Exile 2"`로 찾지만 카카오 창 제목은
//! 확인하지 않았으므로(설계 Q20) 프로세스 이름으로 찾는다. 좌표는 모두 물리 픽셀이다.
//! `app`이 창을 만들기 전에 `dpi::enable_per_monitor_v2`를 불러야 한다.

use std::cell::Cell;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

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
    GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, Owned, PWSTR};

pub use crate::types::{Game, exe_name_matches};
use crate::{Hwnd, PhysicalRect};

/// 프로세스 이름이 `exe_names` 중 하나인 프로세스의 보이는 최상위 창 가운데 클라이언트 영역이
/// 가장 큰 창을 가진 게임. 맞는 프로세스나 창이 없으면 `None`.
///
/// 실행 파일 경로를 읽지 못하는 프로세스는 건너뛴다. `exe_path`를 모르는 `Game`은 로그 경로를
/// 만들 수 없어서 쓸 수 없다.
pub fn find_game(exe_names: &[String]) -> Option<Game> {
    let candidates = matching_processes(exe_names).ok()?;
    if candidates.is_empty() {
        return None;
    }
    let search = WindowSearch {
        candidates: &candidates,
        best: Cell::new(None),
    };
    // SAFETY: EnumWindows는 동기 호출이다. 공유 참조를 넘기며 결과만 Cell로 갱신한다.
    unsafe { EnumWindows(Some(collect_window), LPARAM((&raw const search) as isize)) }.ok()?;
    let (_, hwnd, index) = search.best.get()?;
    let (pid, exe_path) = candidates.into_iter().nth(index)?;
    if window_pid(hwnd) != Some(pid) {
        return None;
    }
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

fn matching_processes(exe_names: &[String]) -> windows::core::Result<Vec<(u32, PathBuf)>> {
    let mut found = Vec::new();
    scan_matching_processes(exe_names, |pid| {
        if let Some(path) = image_path(pid)
            && exe_name_matches(&path, exe_names)
        {
            found.push((pid, path));
        }
        false
    })?;
    Ok(found)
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
    let Some(len) = exe_file
        .iter()
        .position(|&c| c == 0)
        .filter(|&len| len != 0)
    else {
        return false;
    };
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
    decoded_image_path(&buffer, len as usize)
}

fn decoded_image_path(buffer: &[u16], len: usize) -> Option<PathBuf> {
    if len == 0 || buffer.get(len) != Some(&0) || buffer[..len].contains(&0) {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buffer[..len])))
}

struct WindowSearch<'a> {
    candidates: &'a [(u32, PathBuf)],
    best: Cell<Option<(u64, HWND, usize)>>,
}

fn client_area(rect: RECT) -> u64 {
    let rect = crate::window::from_rect(rect);
    u64::from(rect.width) * u64::from(rect.height)
}

unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    crate::ffi_callback(|| {
        // SAFETY: find_game이 동기 호출 동안 유지하는 WindowSearch의 주소다.
        let Some(search) = (unsafe { (lparam.0 as *const WindowSearch).as_ref() }) else {
            return BOOL(0);
        };
        search.consider(hwnd);
        true.into()
    })
}

impl WindowSearch<'_> {
    fn consider(&self, hwnd: HWND) {
        let Some(pid) = window_pid(hwnd) else { return };
        let Some(index) = self.candidates.iter().position(|(p, _)| *p == pid) else {
            return;
        };
        // SAFETY: 창 핸들은 값으로 넘긴다. 소유자가 없으면 GetWindow가 null을 반환한다.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
                return;
            }
        }
        let Ok(style) = crate::window::style(hwnd, GWL_EXSTYLE) else {
            return;
        };
        if style & WS_EX_TOOLWINDOW.0 != 0 {
            return;
        }
        let mut rect = RECT::default();
        // SAFETY: rect는 호출 동안 쓸 수 있고 사라진 창은 건너뛴다.
        if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
            return;
        }
        let area = client_area(rect);
        if self.best.get().is_none_or(|(best, _, _)| area > best) {
            self.best.set(Some((area, hwnd, index)));
        }
    }
}

pub(super) fn window_pid(hwnd: HWND) -> Option<u32> {
    if hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: pid는 쓰기 가능한 지역 변수다. 조회가 실패하면 출력값을 사용하지 않는다.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (thread != 0 && pid != 0).then_some(pid)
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
        ..crate::window::from_rect(rect)
    })
}

/// 창의 DPI 배율(`GetDpiForWindow / 96`). 창이 없으면 `1.0`.
pub fn dpi_scale(hwnd: Hwnd) -> f32 {
    // SAFETY: 잘못된 창이면 0을 돌려줄 뿐이다.
    let dpi = unsafe { GetDpiForWindow(to_hwnd(hwnd)) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// 창의 현재 소유 프로세스가 기록한 PID와 일치하는지 확인한다.
pub fn is_alive(game: &Game) -> bool {
    window_pid(to_hwnd(game.hwnd)) == Some(game.pid)
}

/// 전경 창을 가진 프로세스의 PID. 전경 창이 없거나(보안 데스크톱 등) 알 수 없으면 `None`.
pub fn foreground_pid() -> Option<u32> {
    // SAFETY: 인자가 없다. 전경 창이 없으면 window_pid가 null을 거른다.
    window_pid(unsafe { GetForegroundWindow() })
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
    fn client_area_handles_extreme_or_reversed_edges_inside_enumeration() {
        let rect = RECT {
            left: i32::MIN,
            top: i32::MIN,
            right: i32::MAX,
            bottom: i32::MAX,
        };
        assert_eq!(client_area(rect), u64::from(u32::MAX).pow(2));
        assert_eq!(
            client_area(RECT {
                top: 1,
                bottom: -1,
                ..rect
            }),
            0
        );
    }

    #[test]
    fn incomplete_process_names_are_not_matches() {
        let names = vec![vec![65], vec![]];
        assert!(!process_name_matches(&[65], &names));
        assert!(!process_name_matches(&[0; 3], &names));
        assert!(process_name_matches(&[65, 0, 66], &names));
    }

    #[test]
    fn invalid_search_context_stops_enumeration_and_null_window_is_skipped() {
        let search = WindowSearch {
            candidates: &[],
            best: Cell::new(None),
        };
        // SAFETY: 널 문맥은 역참조하지 않으며 두 번째 호출의 search는 호출 동안 살아 있다.
        unsafe {
            assert!(!collect_window(HWND::default(), LPARAM(0)).as_bool());
            assert!(
                collect_window(HWND::default(), LPARAM((&raw const search) as isize)).as_bool()
            );
        }
        assert!(search.best.get().is_none());
        assert_eq!(window_pid(HWND::default()), None);
        assert!(!is_alive(&Game {
            pid: 0,
            hwnd: Hwnd(0),
            exe_path: PathBuf::new()
        }));
    }

    #[test]
    fn reported_path_length_excludes_the_terminator_and_must_fit() {
        let actual = std::env::current_exe().unwrap();
        assert_eq!(image_path(std::process::id()).unwrap(), actual);
        assert!(decoded_image_path(&[], 0).is_none());
        assert!(decoded_image_path(&[0], 0).is_none());
        assert!(decoded_image_path(&[65, 0], usize::MAX).is_none());
        assert!(decoded_image_path(&[65, 0], 2).is_none());
        assert!(decoded_image_path(&[65, 66], 1).is_none());
        assert!(decoded_image_path(&[65, 0, 66, 0], 3).is_none());
        assert_eq!(
            decoded_image_path(&[65, 0, 66], 1),
            Some(PathBuf::from("A"))
        );
    }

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
