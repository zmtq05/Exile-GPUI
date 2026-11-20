//! 시스템에 설치된 글꼴 family 조회.
//!
//! GPUI의 `TextSystem::all_font_names`는 현재 로캘의 이름만 준다(한국어 Windows에서는 `맑은 고딕`만 있고
//! `Malgun Gothic`은 없다). DirectWrite의 `FindFamilyName`은 family의 모든 지역화 이름으로 찾는다.
//! 없는 이름을 대체 글꼴로 조용히 바꾸는 판정이 아니라 설치 여부만 본다.

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory,
};
use windows::core::HSTRING;

/// 시스템 글꼴 모음에 `name`이라는 family가 있는지(어떤 지역화 이름이든). 조회에 실패하면 `false`.
pub fn family_installed(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let found = (|| -> windows::core::Result<bool> {
        // SAFETY: 공유 팩터리를 만들고 출력 자리는 모두 쓸 수 있는 지역 변수다.
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false)?;
            let Some(collection) = collection else {
                return Ok(false);
            };
            let (mut index, mut exists) = (0u32, false.into());
            collection.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists)?;
            Ok(exists.as_bool())
        }
    })();
    match found {
        Ok(found) => found,
        Err(error) => {
            log::warn!("글꼴 family 조회 실패({name}): {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::family_installed;

    /// 이 시험은 실제 시스템 글꼴에 의존한다(Windows 기본 `Malgun Gothic`/`맑은 고딕`, `Arial`).
    #[test]
    fn localized_and_english_names_of_one_family_are_both_installed() {
        for name in ["Malgun Gothic", "맑은 고딕", "malgun gothic", "Arial"] {
            assert!(family_installed(name), "{name}");
        }
        for name in ["No Such Font Exile Probe", ""] {
            assert!(!family_installed(name), "{name}");
        }
    }
}
