use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, RPC_E_CHANGED_MODE, WAIT_OBJECT_0,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHGetKnownFolderPath, ShellExecuteExW,
};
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

/// 처음 실행이면 가드를, 같은 이름의 뮤텍스가 이미 있으면 `None`을, 뮤텍스를 만들지 못하면 오류를 돌려준다.
pub fn single_instance(name: &str) -> windows::core::Result<Option<InstanceGuard>> {
    let name = wide(name);
    // SAFETY: `name`은 NUL로 끝나며 호출 동안 살아 있다.
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }?;
    // SAFETY: `CreateMutexW` 직후 같은 스레드에서 읽는다.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: 방금 받은 핸들이며 가드로 넘기지 않으므로 여기서 닫는다.
        let _ = unsafe { CloseHandle(handle) };
        return Ok(None);
    }
    Ok(Some(InstanceGuard(handle)))
}

pub struct WakeReceiver(HANDLE);

impl Drop for WakeReceiver {
    fn drop(&mut self) {
        // SAFETY: 수신기가 소유한 이벤트 핸들을 한 번만 닫는다.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl WakeReceiver {
    pub fn try_take(&self) -> bool {
        // SAFETY: 수신기를 빌린 동안 이벤트 핸들은 유효하다.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

pub fn create_wake_receiver(name: &str) -> windows::core::Result<WakeReceiver> {
    let name = wide(name);
    // SAFETY: 이름은 NUL로 끝나며 호출 동안 살아 있다.
    let handle = unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }?;
    if handle.is_invalid() {
        return Err(windows::core::Error::from_thread());
    }
    Ok(WakeReceiver(handle))
}

pub fn signal_wake(name: &str) -> bool {
    let name = wide(name);
    // SAFETY: 이름은 NUL로 끝나며 호출 동안 살아 있다.
    let Ok(handle) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) })
    else {
        return false;
    };
    if handle.is_invalid() {
        return false;
    }
    // SAFETY: 방금 연 이벤트 핸들에 신호를 보낸 뒤 한 번만 닫는다.
    unsafe {
        let sent = SetEvent(handle).is_ok();
        let _ = CloseHandle(handle);
        sent
    }
}

/// 사용자의 문서 폴더. OneDrive 등으로 옮긴 위치도 따른다.
pub fn documents_dir() -> Option<PathBuf> {
    // SAFETY: GUID 상수의 주소를 넘기고, 받은 문자열은 아래에서 복사한 뒤 해제한다.
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None) }.ok()?;
    if path.is_null() {
        return None;
    }
    // SAFETY: 성공한 호출이 준 NUL로 끝나는 문자열이며, 해제 전에 복사한다.
    let wide = unsafe { path.as_wide() }.to_vec();
    // SAFETY: `SHGetKnownFolderPath`가 CoTaskMemAlloc으로 잡은 메모리이고 한 번만 해제한다.
    unsafe { CoTaskMemFree(Some(path.0 as *const _)) };
    Some(PathBuf::from(std::ffi::OsString::from_wide(&wide)))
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
    let path_w = folder_target(path)
        .map_err(|error| format!("폴더를 열지 못했습니다 ({}): {error}", path.display()))?;
    shell_open(ShellVerb::Explore, &path_w, None)
        .map_err(|error| format!("폴더를 열지 못했습니다 ({}): {error}", path.display()))
}

/// 탐색기에서 파일을 선택하고, 파일이 아직 없으면 지정한 폴더를 연다.
pub fn reveal_file_or_folder(file: &Path, fallback_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(fallback_dir).map_err(|error| {
        format!(
            "폴더를 열지 못했습니다 ({}): {error}",
            fallback_dir.display()
        )
    })?;
    if !file.is_file() {
        return open_folder(fallback_dir);
    }

    let parameters = std::path::absolute(file)
        .and_then(|path| explorer_select_parameters(&path))
        .map_err(|error| format!("파일을 표시하지 못했습니다 ({}): {error}", file.display()))?;
    shell_open(ShellVerb::Open, &wide("explorer.exe"), Some(&parameters))
        .map_err(|error| format!("파일을 표시하지 못했습니다 ({}): {error}", file.display()))
}

fn explorer_select_parameters(path: &Path) -> std::io::Result<Vec<u16>> {
    // 탐색기는 /select, 뒤의 경로에만 따옴표가 필요하다.
    let mut parameters: Vec<u16> = "/select,\"".encode_utf16().collect();
    for unit in path.as_os_str().encode_wide() {
        if unit == 0 || unit == u16::from(b'"') {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        parameters.push(unit);
    }
    parameters.extend([u16::from(b'"'), 0]);
    Ok(parameters)
}

fn folder_target(path: &Path) -> std::io::Result<Vec<u16>> {
    let mut target: Vec<u16> = path.as_os_str().encode_wide().collect();
    if target.contains(&0) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    if !std::fs::metadata(path)?.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    target.push(0);
    Ok(target)
}

/// 아이템 메뉴의 HTTPS 주소만 기본 브라우저에 넘긴다.
pub fn open_url(url: &str) -> Result<(), String> {
    if !valid_https_url(url) {
        return Err("HTTPS 주소가 아닙니다".into());
    }
    shell_open(ShellVerb::Open, &wide(url), None)
        .map_err(|error| format!("주소를 열지 못했습니다: {error}"))
}

fn valid_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.len() > 2_048 {
        return false;
    }
    let mut bytes = rest.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            if !bytes.next().is_some_and(|b| b.is_ascii_hexdigit())
                || !bytes.next().is_some_and(|b| b.is_ascii_hexdigit())
            {
                return false;
            }
        } else if !byte.is_ascii_alphanumeric() && !b"-._~:/?#[]!$&'()*+,;=".contains(&byte) {
            return false;
        }
    }

    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Keep the raw authority checks before URL parsing normalizes the input.
    if authority.is_empty() || authority.ends_with(':') || authority.contains('%') {
        return false;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.host() {
        Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) => true,
        Some(url::Host::Domain(host)) => {
            let host = host.strip_suffix('.').unwrap_or(host);
            host.len() <= 253
                && host.split('.').all(|label| {
                    let bytes = label.as_bytes();
                    bytes.len() <= 63
                        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
                        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
                        && bytes
                            .iter()
                            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
                })
        }
        None => false,
    }
}

enum ShellVerb {
    Open,
    Explore,
}

fn shell_open(verb: ShellVerb, target: &[u16], parameters: Option<&[u16]>) -> Result<(), String> {
    with_shell_sta(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // 작업자에는 메시지 루프가 없으므로 셸이 요청을 인수할 때까지 기다린다.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: match verb {
                ShellVerb::Open => w!("open"),
                ShellVerb::Explore => w!("explore"),
            },
            lpFile: PCWSTR(target.as_ptr()),
            lpParameters: parameters.map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: 호출부의 문자열은 NUL로 끝나며 동기 호출 동안 살아 있다.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|error| error.to_string())
    })
}

fn with_shell_sta(open: impl FnOnce() -> Result<(), String> + Send) -> Result<(), String> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: S_OK와 S_FALSE 모두 초기화한 스레드에서 한 번 해제한다.
            unsafe { CoUninitialize() };
        }
    }

    // SAFETY: 셸 확장이 요구하는 STA를 요청한다. 성공한 경우에만 가드를 만든다.
    let initialize =
        || unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let run = move |status: windows::core::HRESULT| {
        status.ok().map_err(|error| error.to_string())?;
        let _apartment = Apartment;
        open()
    };
    let status = initialize();
    if status != RPC_E_CHANGED_MODE {
        return run(status);
    }

    // 캡처 등으로 MTA인 작업자는 전환할 수 없다. 이 경우에만 새 STA를 쓴다.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .spawn_scoped(scope, move || run(initialize()))
            .map_err(|error| error.to_string())?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::ErrorKind;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn wake_signal_is_consumed_once_and_requires_a_live_receiver() {
        let name = format!(r"Local\Exile-GPUI-wake-test-{}", std::process::id());
        assert!(!signal_wake(&name));
        let wake = create_wake_receiver(&name).unwrap();
        assert!(!wake.try_take());
        assert!(signal_wake(&name));
        assert!(wake.try_take());
        assert!(!wake.try_take());
        drop(wake);
        assert!(!signal_wake(&name));
    }

    #[test]
    fn mutex_failure_is_not_reported_as_already_running() {
        use windows::Win32::System::Threading::CreateEventW;

        let name = format!(r"Local\Exile-GPUI-event-{}", std::process::id());
        let wide_name = wide(&name);
        // SAFETY: `wide_name`은 NUL로 끝나며 호출 동안 살아 있다.
        let event =
            unsafe { CreateEventW(None, false, false, PCWSTR(wide_name.as_ptr())) }.unwrap();
        // 같은 이름의 이벤트가 있으면 뮤텍스 생성은 OS 오류로 실패한다.
        assert!(single_instance(&name).is_err());
        // SAFETY: 이 테스트가 만든 이벤트 핸들이다.
        unsafe { CloseHandle(event) }.unwrap();
    }

    #[test]
    fn explorer_select_parameters_quote_only_the_file_path() {
        let file = Path::new(r"C:\맵 기록, PoE\map-runs.csv");
        assert_eq!(
            explorer_select_parameters(file).unwrap(),
            wide(r#"/select,"C:\맵 기록, PoE\map-runs.csv""#)
        );
        for file in [Path::new("bad\"name.csv"), Path::new("bad\0name.csv")] {
            assert_eq!(
                explorer_select_parameters(file).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn shell_extensions_run_in_sta_without_changing_the_callers_apartment() {
        use windows::Win32::System::Com::{
            APTTYPE_CURRENT, APTTYPE_MAINSTA, APTTYPE_MTA, APTTYPE_STA, COINIT_MULTITHREADED,
            CoGetApartmentType,
        };

        fn apartment() -> windows::Win32::System::Com::APTTYPE {
            let mut kind = APTTYPE_CURRENT;
            // SAFETY: 두 출력값은 호출 동안 유효하다.
            unsafe { CoGetApartmentType(&mut kind, &mut Default::default()) }.unwrap();
            kind
        }
        std::thread::spawn(|| {
            let check = || {
                assert!(matches!(apartment(), APTTYPE_STA | APTTYPE_MAINSTA));
                Ok(())
            };
            with_shell_sta(|| with_shell_sta(check)).unwrap();
            // SAFETY: 셸 호출이 모두 끝난 새 스레드에서 MTA를 시작한다.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .unwrap();
            with_shell_sta(check).unwrap();
            assert_eq!(apartment(), APTTYPE_MTA);
            // SAFETY: 같은 스레드에서 위의 MTA 초기화를 해제한다.
            unsafe { CoUninitialize() };
        })
        .join()
        .unwrap();
    }

    #[test]
    fn missing_shell_target_reports_failure_without_opening_a_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.txt");
        let target = wide(missing.to_str().unwrap());
        assert!(shell_open(ShellVerb::Open, &target, None).is_err());
    }

    #[test]
    fn https_validation_accepts_menu_links_and_optional_port() {
        for url in [
            "https://www.poewiki.net/wiki/Rogue's_equipment#Job_Tools%23",
            "https://poedb.tw/kr/Mj%C3%B6lner#ModifiersCalc",
            "https://www.craftofexile.com/?game=poe1",
            "https://www.poelab.com/",
            "https://blight.raelys.com/",
            "https://clusters.poetools.dev/",
            "https://vilsol.github.io/timeless-jewels/tree?jewel=2&conqueror=Kaom&seed=12345&mode=seed",
            "https://siveran.github.io/calc.html",
            "https://example.test:443?q=%2f",
            "https://[2001:db8::1]:443/",
        ] {
            assert!(valid_https_url(url), "{url:?}");
        }
    }

    #[test]
    fn https_validation_rejects_malformed_or_forbidden_input() {
        for url in [
            "http://example.test/",
            "https://",
            "https:///path",
            "https://?q=1",
            "https://:443/",
            "https://example..test/",
            "https://-example.test/",
            "https://example.test:/",
            "https://example.test:65536/",
            "https://example.test:+443/",
            "https://[invalid]/",
            "https://user:pass@example.test/",
            "https://example.test/%",
            "https://example.test/%2",
            "https://example.test/%ZG",
            "https://example.test/with space",
            "https://example.test/\r\n",
            "https://example.test/\u{7f}",
            "https://example.test/\0",
            "https://example.test/\"",
            "https://example.test\\path",
            "https://example.test/ö",
            "https://example.test/{path}",
        ] {
            assert!(!valid_https_url(url), "{url:?}");
        }
    }

    #[test]
    fn https_validation_limits_the_original_url_to_2048_bytes() {
        let base = "https://example.test/";
        let mut url = base.to_owned();
        url.push_str(&"a".repeat(2_048 - base.len()));
        assert!(valid_https_url(&url));
        url.push('a');
        assert!(!valid_https_url(&url));
    }

    #[test]
    fn folder_target_validates_before_calling_shell() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("exile-folder-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("file");
        fs::write(&file, b"fixture").unwrap();
        let folder = folder_target(&dir);
        let ordinary_file = folder_target(&file);
        let missing = folder_target(&dir.join("missing"));
        let with_nul = folder_target(&dir.join("sub\0path"));
        fs::remove_file(file).unwrap();
        fs::remove_dir(&dir).unwrap();

        assert!(
            folder
                .unwrap()
                .into_iter()
                .eq(dir.as_os_str().encode_wide().chain([0]))
        );
        assert_eq!(ordinary_file.unwrap_err().kind(), ErrorKind::NotADirectory);
        assert_eq!(missing.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(with_nul.unwrap_err().kind(), ErrorKind::InvalidInput);
    }
}
