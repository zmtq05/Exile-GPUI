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
    !family_names(name).is_empty()
}

/// `name`이라는 family의 모든 지역화 이름. 없거나 조회에 실패하면 비어 있다.
pub fn family_names(name: &str) -> Vec<String> {
    if name.is_empty() {
        return Vec::new();
    }
    find_family_names(name).unwrap_or_else(|error| {
        log::warn!("글꼴 family 조회 실패({name}): {error}");
        Vec::new()
    })
}

fn find_family_names(name: &str) -> windows::core::Result<Vec<String>> {
    // SAFETY: 공유 팩터리를 만들고 출력 자리는 모두 쓸 수 있는 지역 변수다. 이름 버퍼는
    // DirectWrite가 알려 준 길이에 끝 NUL 한 칸을 더한 크기다.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        factory.GetSystemFontCollection(&mut collection, false)?;
        let Some(collection) = collection else {
            return Ok(Vec::new());
        };
        let (mut index, mut exists) = (0u32, false.into());
        collection.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists)?;
        if !exists.as_bool() {
            return Ok(Vec::new());
        }
        let names = collection.GetFontFamily(index)?.GetFamilyNames()?;
        (0..names.GetCount())
            .map(|at| {
                let mut text = vec![0; names.GetStringLength(at)? as usize + 1];
                names.GetString(at, &mut text)?;
                text.pop();
                Ok(String::from_utf16_lossy(&text))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{family_installed, family_names};

    #[test]
    fn a_family_is_found_under_every_name_it_has() {
        let names = family_names("Malgun Gothic");
        assert!(
            names.iter().any(|name| name == "Malgun Gothic"),
            "{names:?}"
        );
        assert!(names.iter().any(|name| name == "맑은 고딕"), "{names:?}");
        assert_eq!(family_names("맑은 고딕"), names);
    }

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
