//! 시스템에 설치된 글꼴 family 조회.
//!
//! GPUI의 `TextSystem::all_font_names`는 현재 로캘의 이름만 준다(한국어 Windows에서는 `맑은 고딕`만 있고
//! `Malgun Gothic`은 없다). DirectWrite의 `FindFamilyName`은 family의 모든 지역화 이름으로 찾는다.
//! 없는 이름을 대체 글꼴로 조용히 바꾸는 판정이 아니라 설치 여부만 본다.

use windows::Win32::Foundation::ERROR_INVALID_DATA;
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
    if name.is_empty() || name.contains('\0') {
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
            .map(|at| read_name(names.GetStringLength(at)?, |text| names.GetString(at, text)))
            .collect()
    }
}

fn read_name(
    length: u32,
    read: impl FnOnce(&mut [u16]) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    const MAX_FAMILY_NAME_UNITS: u32 = 65_535;
    if !(1..=MAX_FAMILY_NAME_UNITS).contains(&length) {
        return Err(ERROR_INVALID_DATA.into());
    }
    let mut text = vec![0; length as usize + 1];
    text[length as usize] = u16::MAX;
    read(&mut text)?;
    if text.pop() != Some(0) || text.contains(&0) {
        return Err(ERROR_INVALID_DATA.into());
    }
    Ok(String::from_utf16(&text)?)
}

#[cfg(test)]
mod tests {
    use super::{family_installed, family_names, read_name};
    use windows::Win32::Foundation::E_FAIL;

    #[test]
    fn invalid_lengths_fail_before_allocating_or_reading() {
        for len in [0, 65536, u32::MAX] {
            assert!(read_name(len, |_| panic!("invalid length")).is_err());
        }
        let longest = read_name(65535, |text| {
            assert_eq!(text.len(), 65536);
            text[..65535].fill(u16::from(b'A'));
            text[65535] = 0;
            Ok(())
        })
        .unwrap();
        assert_eq!(longest.len(), 65535);
    }

    #[test]
    fn missing_terminator_is_not_supplied_by_the_output_buffer() {
        let result = read_name(1, |text| {
            text[0] = u16::from(b'A');
            Ok(())
        });
        assert!(result.is_err(), "{result:?}");
    }

    #[test]
    fn failed_or_malformed_localized_names_are_not_returned() {
        assert_eq!(
            read_name(1, |_| Err(E_FAIL.into())).unwrap_err().code(),
            E_FAIL
        );
        for units in [[65, 66], [0xd800, 0], [0, 0]] {
            assert!(
                read_name(1, |text| {
                    text.copy_from_slice(&units);
                    Ok(())
                })
                .is_err()
            );
        }
    }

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
        for name in [
            "No Such Font Exile Probe",
            "",
            "Arial\0missing",
            "맑은 고딕\0",
        ] {
            assert!(!family_installed(name), "{name}");
        }
    }
}
