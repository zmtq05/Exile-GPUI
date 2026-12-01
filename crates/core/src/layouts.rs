//! 지역 배치 그림(원본 Act-Decoder)의 파일 이름 규칙과 지역별 목록.
//!
//! 파일은 `<지역 ID> <변형>.jpg`이다. 변형은 `1`, `2`처럼 한 장씩 보이는 그림, `x`처럼 덧붙는 작은 그림,
//! `1_1`처럼 원본이 고른 그림 아래에서만 보이는 하위 그림이다. 우리는 하위 그림을 고르지 않으므로
//! 최상위 변형(숫자 한 자리와 `x`)만 보여 준다.

use std::path::{Path, PathBuf};

/// 팩 안의 폴더.
pub const DIR: &str = "layouts";
/// 팩 루트의 Exile-UI MIT 고지.
pub const NOTICE: &str = "NOTICE-Exile-UI-layouts.txt";
const EXTENSION: &str = ".jpg";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutFile<'a> {
    pub zone: &'a str,
    pub variant: &'a str,
}

impl LayoutFile<'_> {
    /// 하위 그림이 아닌, 지역을 열면 바로 보이는 그림.
    pub fn is_top_level(&self) -> bool {
        matches!(self.variant.as_bytes(), [b'0'..=b'9' | b'x'])
    }
}

/// `<지역 ID> <변형>.jpg`. 지역 ID는 영문·숫자·`_`, 변형은 `_`로 이은 숫자 또는 `x`다.
pub fn parse_file_name(file: &str) -> Option<LayoutFile<'_>> {
    let (zone, variant) = file.strip_suffix(EXTENSION)?.split_once(' ')?;
    let zone_ok = !zone.is_empty() && zone.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let variant_ok = variant
        .split('_')
        .all(|part| part == "x" || (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())));
    (zone_ok && variant_ok).then_some(LayoutFile { zone, variant })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutPicture {
    pub path: PathBuf,
    /// `x` 그림. 원본은 이 그림을 다른 그림의 2/3 크기로 그린다.
    pub extra: bool,
}

/// `dir`에서 지역의 최상위 그림을 `1, 2, …, x` 순서로 모은다. 폴더가 없으면 빈 목록이다.
pub fn zone_pictures(dir: &Path, zone: &str) -> Vec<LayoutPicture> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let file = parse_file_name(name.to_str()?)?;
            (file.zone.eq_ignore_ascii_case(zone) && file.is_top_level())
                .then(|| (file.variant.to_owned(), entry.path()))
        })
        .collect();
    found.sort_by(|a, b| (a.0 == "x", &a.0).cmp(&(b.0 == "x", &b.0)));
    found
        .into_iter()
        .map(|(variant, path)| LayoutPicture {
            path,
            extra: variant == "x",
        })
        .collect()
}
