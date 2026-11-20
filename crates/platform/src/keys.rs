use exile_core::input::ResolvedKey;
use exile_core::settings::{Hotkey, KeyName};
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, VK_OEM_3};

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
