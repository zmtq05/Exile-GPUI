use std::time::Duration;

use exile_core::input::ResolvedKey;
use exile_core::settings::{Hotkey, KeyName};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, GetLastInputInfo, LASTINPUTINFO, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
};

/// `VK_OEM_3`(미국 배열의 `` ` `` 키).
const VK_OEM_3: u16 = 0xC0;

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
        KeyName::Backtick => Ok(VK_OEM_3),
        other @ (KeyName::F(_) | KeyName::Letter(_) | KeyName::Digit(_)) => {
            Err(format!("지원하지 않는 키: {other:?}"))
        }
    }
}

/// 단축키를 가상 키와 스캔 코드로 풀어 대응표 색인에 쓸 수 있게 한다.
#[cfg(windows)]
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
#[cfg(windows)]
pub fn input_key_name(index: u16) -> String {
    let mut buffer = [0u16; 64];
    // SAFETY: 버퍼는 이 호출 동안만 빌려 주고 길이를 함께 넘긴다.
    let len = unsafe { GetKeyNameTextW(key_name_param(index), &mut buffer) };
    let len = usize::try_from(len).unwrap_or(0).min(buffer.len());
    input_key_label(&String::from_utf16_lossy(&buffer[..len]), index)
}

/// 지금의 로컬 시각을 자정부터의 밀리초로 돌려준다(`hook::tick_ms`와 같은 시점의 표시용).
#[cfg(windows)]
pub fn local_ms_of_day() -> u32 {
    // SAFETY: 인자가 없고 값만 돌려준다.
    let now = unsafe { GetLocalTime() };
    ((u32::from(now.wHour) * 60 + u32::from(now.wMinute)) * 60 + u32::from(now.wSecond)) * 1000
        + u32::from(now.wMilliseconds)
}

/// 현재 Windows 세션에서 키보드·마우스의 마지막 입력 이후 지난 시간.
#[cfg(windows)]
pub fn last_input_age() -> Option<Duration> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: 쓰기 가능한 구조체가 호출 동안 유효하고 cbSize가 초기화되어 있다.
    unsafe { GetLastInputInfo(&mut info).as_bool() }.then(|| {
        Duration::from_millis(u64::from(
            // SAFETY: GetTickCount에는 인자가 없고 값만 돌려준다.
            unsafe { GetTickCount() }.wrapping_sub(info.dwTime),
        ))
    })
}

/// Windows의 `MapVirtualKeyW`가 미국 배열에서 주는 것과 같은 스캔 코드로 푼다.
#[cfg(not(windows))]
pub fn resolve(hotkey: &Hotkey) -> Result<ResolvedKey, String> {
    const LETTERS: [u8; 26] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    const F13_TO_F24: [u8; 12] = [
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x76,
    ];
    let vk = virtual_key(hotkey.key)?;
    let scan = match vk {
        0x70..=0x79 => 0x3B + (vk - 0x70) as u8,
        0x7A => 0x57,
        0x7B => 0x58,
        0x7C..=0x87 => F13_TO_F24[usize::from(vk - 0x7C)],
        0x41..=0x5A => LETTERS[usize::from(vk - 0x41)],
        0x31..=0x39 => 0x02 + (vk - 0x31) as u8,
        0x30 => 0x0B,
        0x14 => 0x3A,
        0x09 => 0x0F,
        0x20 => 0x39,
        0x1B => 0x01,
        0x0D => 0x1C,
        VK_OEM_3 => 0x29,
        _ => return Err(format!("스캔 코드를 찾지 못했습니다: {:?}", hotkey.key)),
    };
    Ok(ResolvedKey {
        vk,
        scan: u16::from(scan),
        extended: false,
        modifiers: hotkey.modifiers.0,
    })
}

#[cfg(not(windows))]
pub fn input_key_name(index: u16) -> String {
    input_key_label("", index)
}

/// 시간대 정보 없이 UTC 기준으로 돌려준다.
#[cfg(not(windows))]
pub fn local_ms_of_day() -> u32 {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (since_epoch.as_millis() % 86_400_000) as u32
}

#[cfg(not(windows))]
pub fn last_input_age() -> Option<Duration> {
    None
}
