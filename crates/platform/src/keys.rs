use std::time::Duration;

use exile_core::input::ResolvedKey;
use exile_core::settings::{Hotkey, KeyName};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, GetLastInputInfo, LASTINPUTINFO, MAPVK_VK_TO_VSC_EX,
    MapVirtualKeyW, VK_OEM_3,
};

fn virtual_key(key: KeyName) -> Result<u16, String> {
    match key {
        KeyName::F(n @ 1..=24) => Ok(0x70 + u16::from(n) - 1),
        KeyName::Letter(c @ b'A'..=b'Z') => Ok(u16::from(c)),
        KeyName::Digit(d @ 0..=9) => Ok(0x30 + u16::from(d)),
        KeyName::CapsLock => Ok(0x14),
        KeyName::Tab => Ok(0x09),
        KeyName::Space => Ok(0x20),
        KeyName::Esc => Ok(0x1B),
        KeyName::Enter => Ok(0x0D),
        KeyName::Backtick => Ok(VK_OEM_3.0),
        other => Err(format!("지원하지 않는 키: {other:?}")),
    }
}

/// 단축키를 가상 키와 스캔 코드로 풀어 대응표 색인에 쓸 수 있게 한다.
pub fn resolve(hotkey: &Hotkey) -> Result<ResolvedKey, String> {
    let vk = virtual_key(hotkey.key)?;
    // SAFETY: 순수 조회 함수이며 포인터를 받지 않는다.
    let mapped = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) };
    if mapped == 0 {
        return Err(format!(
            "스캔 코드를 찾지 못했습니다: {:?} (가상 키 {vk:#04x})",
            hotkey.key
        ));
    }
    let prefix = (mapped >> 8) & 0xFF;
    Ok(ResolvedKey {
        vk,
        scan: (mapped & 0xFF) as u16,
        extended: prefix == 0xE0 || prefix == 0xE1,
        modifiers: hotkey.modifiers.0,
    })
}

/// 첫 누름에서 고정된 단축키의 본체 키가 아직 눌려 있는지 확인한다.
pub fn key_is_down(key: KeyName) -> bool {
    // SAFETY: 가상 키만 넘겨 현재 상태를 상위 비트로 읽는다.
    virtual_key(key).is_ok_and(|vk| unsafe { GetAsyncKeyState(i32::from(vk)) < 0 })
}

/// `GetKeyNameTextW`의 `lParam`. 스캔 코드는 비트 16–23, 확장 비트는 비트 24다.
/// `index`는 훅 대응표 색인(`scan | extended << 8`)이다.
pub fn key_name_param(index: u16) -> i32 {
    let scan = i32::from(index & 0xFF);
    let extended = i32::from(index >> 8 & 1);
    scan << 16 | extended << 24
}

/// 이름이 없으면 `0x3A`처럼 기록 색인을 쓴다.
pub fn input_key_label(name: &str, index: u16) -> String {
    if name.is_empty() {
        format!("{index:#04X}")
    } else {
        name.to_owned()
    }
}

/// 최근 입력 표시용 키 이름. 표시할 때만 부르고 훅 콜백에서는 부르지 않는다.
pub fn input_key_name(index: u16) -> String {
    let mut buffer = [0u16; 64];
    // SAFETY: 버퍼는 이 호출 동안만 빌려 주고 길이를 함께 넘긴다.
    let len = unsafe { GetKeyNameTextW(key_name_param(index), &mut buffer) };
    let len = usize::try_from(len).unwrap_or(0).min(buffer.len());
    input_key_label(&String::from_utf16_lossy(&buffer[..len]), index)
}

/// 지금의 로컬 시각을 자정부터의 밀리초로 돌려준다(`hook::tick_ms`와 같은 시점의 표시용).
pub fn local_ms_of_day() -> u32 {
    // SAFETY: 인자가 없고 값만 돌려준다.
    let now = unsafe { GetLocalTime() };
    ((u32::from(now.wHour) * 60 + u32::from(now.wMinute)) * 60 + u32::from(now.wSecond)) * 1000
        + u32::from(now.wMilliseconds)
}

/// 현재 Windows 세션에서 키보드·마우스의 마지막 입력 이후 지난 시간.
pub fn last_input_age() -> Option<Duration> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: 쓰기 가능한 구조체가 호출 동안 유효하고 cbSize가 초기화되어 있다.
    unsafe { GetLastInputInfo(&mut info).as_bool() }
        // SAFETY: GetTickCount에는 인자가 없고 값만 돌려준다.
        .then(|| {
            Duration::from_millis(u64::from(
                unsafe { GetTickCount() }.wrapping_sub(info.dwTime),
            ))
        })
}
