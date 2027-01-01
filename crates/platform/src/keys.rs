use std::time::Duration;

use exile_core::input::ResolvedKey;
use exile_core::settings::{Hotkey, KeyName};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, GetKeyState, GetLastInputInfo, LASTINPUTINFO,
    MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, VIRTUAL_KEY, VK_PAUSE,
};

#[cfg(windows)]
pub(crate) fn async_key_state(code: i32) -> i16 {
    // SAFETY: 가상 키 번호를 값으로 넘긴다. 현재 눌림 여부는 반환값의 부호 비트로 판정한다.
    unsafe { GetAsyncKeyState(code) }
}

#[cfg(windows)]
pub(crate) fn key_held(key: VIRTUAL_KEY) -> bool {
    async_key_state(i32::from(key.0)) < 0
}

// Num Lock과 Shift에 따라 같은 키가 이동 키나 숫자패드 키로 보고된다.
const NUMPAD_SCANS: &[(u8, u16)] = &[
    (b'7', 0x47),
    (b'8', 0x48),
    (b'9', 0x49),
    (b'4', 0x4B),
    (b'5', 0x4C),
    (b'6', 0x4D),
    (b'1', 0x4F),
    (b'2', 0x50),
    (b'3', 0x51),
    (b'0', 0x52),
    (b'.', 0x53),
];

#[cfg(windows)]
pub(crate) fn alternate_virtual_key(index: u16) -> Option<u16> {
    // Pause도 확장 비트 없는 0x45로 들어올 수 있다.
    if index == 0x45 {
        return Some(VK_PAUSE.0);
    }
    let &(c, _) = NUMPAD_SCANS.iter().find(|&&(_, scan)| scan == index)?;
    KeyName::Numpad(c).virtual_key()
}

/// 이동 키와 숫자패드의 스캔 코드와 확장 여부.
///
/// 두 묶음은 확장 비트로만 갈리는데 `MapVirtualKeyW`는 이동 키에 확장 비트가 없는
/// 숫자패드 쪽 코드를 줄 수 있다. 자판 배열과 상관없는 값이라 직접 정한다.
fn fixed_scan(key: KeyName) -> Option<(u16, bool)> {
    let (scan, extended) = match key {
        KeyName::Home => (0x47, true),
        KeyName::Up => (0x48, true),
        KeyName::PageUp => (0x49, true),
        KeyName::Left => (0x4B, true),
        KeyName::Right => (0x4D, true),
        KeyName::End => (0x4F, true),
        KeyName::Down => (0x50, true),
        KeyName::PageDown => (0x51, true),
        KeyName::Insert => (0x52, true),
        KeyName::Delete => (0x53, true),
        KeyName::Numpad(b'*') => (0x37, false),
        KeyName::Numpad(b'-') => (0x4A, false),
        KeyName::Numpad(b'+') => (0x4E, false),
        KeyName::Numpad(b'/') => (0x35, true),
        KeyName::Numpad(c) => {
            let &(_, scan) = NUMPAD_SCANS.iter().find(|&&(key, _)| key == c)?;
            (scan, false)
        }
        KeyName::F(_)
        | KeyName::Letter(_)
        | KeyName::Digit(_)
        | KeyName::Symbol(_)
        | KeyName::CapsLock
        | KeyName::Tab
        | KeyName::Space
        | KeyName::Esc
        | KeyName::Enter => return None,
    };
    Some((scan, extended))
}

/// 단축키를 가상 키와 스캔 코드로 풀어 대응표 색인에 쓸 수 있게 한다.
pub fn resolve(hotkey: &Hotkey) -> Result<ResolvedKey, String> {
    let vk = hotkey
        .key
        .virtual_key()
        .ok_or_else(|| format!("지원하지 않는 키: {:?}", hotkey.key))?;
    let (scan, extended) = match fixed_scan(hotkey.key) {
        Some(fixed) => fixed,
        None => layout_scan(vk).ok_or_else(|| {
            format!(
                "스캔 코드를 찾지 못했습니다: {:?} (가상 키 {vk:#04x})",
                hotkey.key
            )
        })?,
    };
    Ok(ResolvedKey {
        vk,
        scan,
        extended,
        modifiers: hotkey.modifiers.0,
    })
}

#[cfg(windows)]
fn layout_scan(vk: u16) -> Option<(u16, bool)> {
    // SAFETY: 순수 조회 함수이며 포인터를 받지 않는다.
    let mapped = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) };
    let prefix = (mapped >> 8) & 0xFF;
    (mapped != 0).then_some(((mapped & 0xFF) as u16, prefix == 0xE0 || prefix == 0xE1))
}

/// 처리 중인 키 메시지에서 `name` 글자를 찍는 숫자패드 키가 눌려 있는지 본다.
/// GPUI는 숫자패드와 글자쇠의 같은 글자를 구분하지 않는다.
#[cfg(windows)]
pub fn numpad_down(name: &str) -> bool {
    let &[c] = name.as_bytes() else {
        return false;
    };
    KeyName::Numpad(c)
        .virtual_key()
        // SAFETY: 가상 키 번호를 값으로 넘겨 이 스레드의 키 상태만 읽는다.
        .is_some_and(|vk| unsafe { GetKeyState(i32::from(vk)) } < 0)
}

#[cfg(not(windows))]
pub fn numpad_down(_: &str) -> bool {
    false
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
    if usize::from(index) >= exile_core::input::KEYS {
        return input_key_label("", index);
    }
    let mut buffer = [0u16; 64];
    // SAFETY: 버퍼는 이 호출 동안만 빌려 주고 길이를 함께 넘긴다.
    let len = unsafe { GetKeyNameTextW(key_name_param(index), &mut buffer) };
    name_from_buffer(index, &buffer, len)
}

#[cfg(windows)]
fn name_from_buffer(index: u16, buffer: &[u16], len: i32) -> String {
    let len = usize::try_from(len).unwrap_or(0);
    if len == 0 || buffer.get(len) != Some(&0) || buffer[..len].contains(&0) {
        return input_key_label("", index);
    }
    String::from_utf16(&buffer[..len]).unwrap_or_else(|_| input_key_label("", index))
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
fn layout_scan(vk: u16) -> Option<(u16, bool)> {
    const LETTERS: [u16; 26] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18,
        0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    const F13_TO_F24: [u16; 12] = [
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x76,
    ];
    let scan = match vk {
        0x70..=0x79 => 0x3B + (vk - 0x70),
        0x7A => 0x57,
        0x7B => 0x58,
        0x7C..=0x87 => F13_TO_F24[usize::from(vk - 0x7C)],
        0x41..=0x5A => LETTERS[usize::from(vk - 0x41)],
        0x31..=0x39 => 0x02 + (vk - 0x31),
        0x30 => 0x0B,
        0x14 => 0x3A,
        0x09 => 0x0F,
        0x20 => 0x39,
        0x1B => 0x01,
        0x0D => 0x1C,
        0xBD => 0x0C,
        0xBB => 0x0D,
        0xDB => 0x1A,
        0xDD => 0x1B,
        0xBA => 0x27,
        0xDE => 0x28,
        0xC0 => 0x29,
        0xDC => 0x2B,
        0xBC => 0x33,
        0xBE => 0x34,
        0xBF => 0x35,
        _ => return None,
    };
    Some((scan, false))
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn hook_recovers_registered_numpad_digits_and_decimal_only_without_extension() {
        for name in [
            "Num0", "Num1", "Num2", "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9",
            "NumDot",
        ] {
            let key = resolve(&Hotkey::parse(name).unwrap()).unwrap();
            assert_eq!(alternate_virtual_key(key.index()), Some(key.vk), "{name}");
            assert_eq!(alternate_virtual_key(key.index() | 0x100), None, "{name}");
        }
    }

    #[test]
    fn hook_checks_pause_but_no_alternate_for_numpad_operators() {
        for name in ["NumMul", "NumSub", "NumAdd", "NumDiv"] {
            let key = resolve(&Hotkey::parse(name).unwrap()).unwrap();
            assert_eq!(alternate_virtual_key(key.index()), None, "{name}");
        }
        assert_eq!(alternate_virtual_key(0x45), Some(VK_PAUSE.0));
        assert_eq!(alternate_virtual_key(0x145), None);
    }

    #[test]
    fn truncated_or_invalid_key_names_use_the_actual_index() {
        let f = u16::from(b'F');
        for (buffer, len) in [
            (&[][..], 0),
            (&[f, 0][..], -1),
            (&[f, 0][..], i32::MAX),
            (&[f][..], 1),
            (&[f, 0, f, 0][..], 3),
            (&[0xd83d, 0][..], 1),
        ] {
            assert_eq!(
                name_from_buffer(0x11d, buffer, len),
                "0x11D",
                "{buffer:?} {len}"
            );
        }
        assert_eq!(name_from_buffer(0x11d, &[0xd834, 0xdd1e, 0], 2), "𝄞");
    }
}
