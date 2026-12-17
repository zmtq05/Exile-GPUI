use exile_core::{detect::Image, rune_ninja::OcrLanguage};

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("사용 가능한 OCR 언어가 없습니다")]
    NoLanguage,
    #[error("빈 OCR 이미지입니다")]
    EmptyImage,
    #[error("OCR 이미지 크기 제한을 초과했습니다")]
    ImageTooLarge,
    #[error("WinRT OCR 오류: {0}")]
    WinRt(String),
    #[error("OCR을 지원하지 않는 플랫폼입니다")]
    Unsupported,
}

#[cfg(windows)]
pub use native::{OcrEngineHandle, available_languages};
#[cfg(windows)]
mod native {
    use super::*;
    use crate::winrt::initialize;
    use windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        core::HSTRING,
    };
    impl From<windows::core::Error> for OcrError {
        fn from(error: windows::core::Error) -> Self {
            Self::WinRt(error.to_string())
        }
    }
    pub struct OcrEngineHandle(OcrEngine);
    fn languages() -> windows::core::Result<Vec<String>> {
        initialize()?;
        let list = OcrEngine::AvailableRecognizerLanguages()?;
        (0..list.Size()?)
            .map(|i| Ok(list.GetAt(i)?.LanguageTag()?.to_string()))
            .collect()
    }
    pub fn available_languages() -> Vec<String> {
        languages().unwrap_or_else(|e| {
            log::warn!("OCR 언어 조회 실패: {e}");
            Vec::new()
        })
    }
    impl OcrEngineHandle {
        pub fn new(lang: OcrLanguage) -> Result<Self, OcrError> {
            initialize()?;
            let try_tag = |tag: &str| -> Result<Option<Self>, OcrError> {
                let language = Language::CreateLanguage(&HSTRING::from(tag))?;
                if !OcrEngine::IsLanguageSupported(&language)? {
                    return Ok(None);
                }
                match OcrEngine::TryCreateFromLanguage(&language) {
                    Ok(engine) => Ok(Some(Self(engine))),
                    Err(e) if e.code().is_ok() => Ok(None),
                    Err(e) => Err(e.into()),
                }
            };
            match lang {
                OcrLanguage::Auto => {
                    for tag in ["ko", "en"] {
                        if let Some(engine) = try_tag(tag)? {
                            return Ok(engine);
                        }
                    }
                    OcrEngine::TryCreateFromUserProfileLanguages()
                        .map(Self)
                        .map_err(|e| {
                            if e.code().is_ok() {
                                OcrError::NoLanguage
                            } else {
                                e.into()
                            }
                        })
                }
                OcrLanguage::Korean | OcrLanguage::English => {
                    try_tag(lang.as_str())?.ok_or(OcrError::NoLanguage)
                }
            }
        }

        /// WinRT 완료를 기다리므로 작업 스레드에서 호출한다.
        pub fn recognize(&self, image: &Image) -> Result<String, OcrError> {
            initialize()?;
            if image.width == 0 || image.height == 0 || image.bgra.is_empty() {
                return Err(OcrError::EmptyImage);
            }
            let limit = OcrEngine::MaxImageDimension()?;
            if image.width.max(image.height) > limit {
                return Err(OcrError::ImageTooLarge);
            }
            let writer = DataWriter::new()?;
            writer.WriteBytes(&image.bgra)?;
            let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
                &writer.DetachBuffer()?,
                BitmapPixelFormat::Bgra8,
                image.width as i32,
                image.height as i32,
                BitmapAlphaMode::Ignore,
            )?;
            let lines = self.0.RecognizeAsync(&bitmap)?.join()?.Lines()?;
            let mut text = String::new();
            for i in 0..lines.Size()? {
                if i != 0 {
                    text.push('\n');
                }
                text.push_str(&lines.GetAt(i)?.Text()?.to_string());
            }
            Ok(text)
        }
    }
}

#[cfg(not(windows))]
pub struct OcrEngineHandle;
#[cfg(not(windows))]
pub fn available_languages() -> Vec<String> {
    Vec::new()
}
#[cfg(not(windows))]
impl OcrEngineHandle {
    pub fn new(_: OcrLanguage) -> Result<Self, OcrError> {
        Err(OcrError::Unsupported)
    }
    pub fn recognize(&self, _: &Image) -> Result<String, OcrError> {
        Err(OcrError::Unsupported)
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows::{
        Win32::{Foundation::RECT, Graphics::Gdi::*},
        core::w,
    };

    fn render(text: &str) -> Image {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 800,
                biHeight: -100,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let mut rect = RECT {
            left: 20,
            top: 10,
            right: 800,
            bottom: 100,
        };
        let mut text: Vec<_> = text.encode_utf16().collect();
        // SAFETY: DC와 선택된 객체는 이 스레드에서만 사용한다. DIB 포인터를 확인하고
        // GDI 쓰기를 완료한 후 픽셀을 복사하며 원래 객체를 복구한 뒤 해제한다.
        unsafe {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.is_invalid());
            let bitmap =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            assert!(!bits.is_null());
            let font = CreateFontW(
                -56,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Malgun Gothic"),
            );
            assert!(!font.is_invalid());
            let old_bitmap = SelectObject(dc, bitmap.into());
            let old_font = SelectObject(dc, font.into());
            assert!(!old_bitmap.is_invalid() && !old_font.is_invalid());
            assert!(PatBlt(dc, 0, 0, 800, 100, WHITENESS).as_bool());
            assert!(DrawTextW(dc, &mut text, &mut rect, DT_SINGLELINE | DT_VCENTER) > 0);
            GdiFlush().ok().unwrap();
            let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), 800 * 100 * 4).to_vec();
            SelectObject(dc, old_font);
            SelectObject(dc, old_bitmap);
            let _ = DeleteObject(font.into());
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            Image::new(800, 100, bytes).unwrap()
        }
    }
    #[test]
    fn korean_only_skips_english() {
        assert!(!has_english(&["ko-KR".into()]));
        assert!(has_english(&["en-US".into()]));
    }
    fn has_english(languages: &[String]) -> bool {
        languages.iter().any(|s| s.starts_with("en"))
    }
    #[test]
    fn ocr_recognizes_rendered_text() {
        let languages = available_languages();
        eprintln!("OCR languages {languages:?}");
        if has_english(&languages) {
            let engine = OcrEngineHandle::new(OcrLanguage::English).unwrap();
            let text = engine
                .recognize(&render("3x Perfect Regal Orb"))
                .unwrap()
                .to_uppercase();
            eprintln!("{text}");
            assert!(text.contains("PERFECT") && text.contains("REGAL"));
        }
        if languages.iter().any(|s| s.starts_with("ko")) {
            let ko = OcrEngineHandle::new(OcrLanguage::Korean).unwrap();
            let text = ko.recognize(&render("완벽한 제왕의 오브")).unwrap();
            eprintln!("{text}");
            assert!(text.replace(' ', "").contains("완벽한제왕의오브"));
        }
    }
}
