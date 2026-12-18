use exile_core::{detect::Image, rune_ninja::OcrLanguage};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub struct OcrEngineCache {
    state: Mutex<Option<(OcrLanguage, OcrEngineHandle)>>,
    clear_epoch: AtomicU64,
}

impl OcrEngineCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// 한 엔진에서 동시에 RecognizeAsync를 실행할 수 없어 스캔 전체를 직렬화한다.
    pub fn with_engine<R>(
        &self,
        lang: OcrLanguage,
        f: impl FnOnce(&OcrEngineHandle) -> Result<R, OcrError>,
    ) -> Result<R, OcrError> {
        let epoch = self.clear_epoch.load(Ordering::Acquire);
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_none_or(|(cached, _)| *cached != lang) {
            *guard = None;
            *guard = Some((lang, OcrEngineHandle::new(lang)?));
        }
        let result = f(&guard.as_ref().unwrap().1);
        if self.clear_epoch.load(Ordering::Acquire) != epoch {
            *guard = None;
        }
        result
    }

    /// 스캔 중이면 작업 스레드가 끝날 때 해제한다.
    pub fn clear(&self) {
        self.clear_epoch.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.state.try_lock() {
            *guard = None;
        }
    }

    /// 잠겨 있거나 비어 있으면 None을 반환한다.
    pub fn cached_language(&self) -> Option<OcrLanguage> {
        self.state.try_lock().ok()?.as_ref().map(|(lang, _)| *lang)
    }
}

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
        #[cfg(test)]
        pub(super) fn identity(&self) -> OcrEngine {
            self.0.clone()
        }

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
    fn has_english(languages: &[String]) -> bool {
        languages.iter().any(|s| s.starts_with("en"))
    }

    #[test]
    fn cache_switches_languages_and_reuses_engine() {
        use OcrLanguage::*;
        let cache = OcrEngineCache::new();
        for (lang, sample) in [
            (Auto, "PERFECT REGAL ORB"),
            (Korean, "완벽한 제왕의 오브"),
            (English, "PERFECT REGAL ORB"),
            (Auto, "PERFECT REGAL ORB"),
        ] {
            let image = render(sample);
            let fresh = match OcrEngineHandle::new(lang) {
                Ok(engine) => engine.recognize(&image).unwrap(),
                Err(OcrError::NoLanguage) => {
                    assert!(matches!(
                        cache.with_engine(lang, |_| Ok(())),
                        Err(OcrError::NoLanguage)
                    ));
                    assert!(cache.state.lock().unwrap().is_none());
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            let first = cache
                .with_engine(lang, |engine| {
                    assert_eq!(engine.recognize(&image)?, fresh);
                    Ok(engine.identity())
                })
                .unwrap();
            let reused = cache
                .with_engine(lang, |engine| {
                    assert_eq!(first, engine.identity());
                    engine.recognize(&image)
                })
                .unwrap();
            assert_eq!(cache.cached_language(), Some(lang));
            assert_eq!(reused, fresh);
            assert!(
                reused.replace(' ', "").contains(&sample.replace(' ', "")),
                "{reused}"
            );
        }
    }

    #[test]
    fn cache_serializes_four_workers() {
        use OcrLanguage::*;
        let cache = OcrEngineCache::default();
        let languages = available_languages();
        if languages.is_empty() {
            return;
        }
        let image = render("PERFECT REGAL ORB");
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for lang in [Auto, Auto, Korean, English] {
                let mixed = if languages.iter().any(|s| s.starts_with(lang.as_str())) {
                    lang
                } else {
                    Auto
                };
                let (cache, image, barrier) = (&cache, &image, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    for language in [Auto, mixed] {
                        let text = cache.with_engine(language, |e| e.recognize(image)).unwrap();
                        assert_eq!(text.trim(), "PERFECT REGAL ORB");
                    }
                });
            }
        });
    }

    #[test]
    fn clear_returns_before_scan_finishes() {
        if available_languages().is_empty() {
            return;
        }
        let cache = OcrEngineCache::new();
        cache
            .with_engine(OcrLanguage::Auto, |_| {
                std::thread::scope(|scope| scope.spawn(|| cache.clear()).join().unwrap());
                assert!(cache.state.try_lock().is_err());
                Ok(())
            })
            .unwrap();
        assert!(cache.state.lock().unwrap().is_none());
    }

    #[test]
    fn unsupported_tag_has_no_language() {
        use windows::{Globalization::Language, Media::Ocr::OcrEngine, core::HSTRING};
        crate::winrt::initialize().unwrap();
        let try_tag = |tag: &str| -> Result<(), OcrError> {
            let language = Language::CreateLanguage(&HSTRING::from(tag))?;
            OcrEngine::IsLanguageSupported(&language)?
                .then_some(())
                .ok_or(OcrError::NoLanguage)
        };
        assert!(matches!(try_tag("zz-ZZ"), Err(OcrError::NoLanguage)));
    }

    #[test]
    fn recognition_errors_keep_engine_usable() {
        if available_languages().is_empty() {
            return;
        }
        let cache = OcrEngineCache::new();
        let recognize =
            |image: &Image| cache.with_engine(OcrLanguage::Auto, |e| e.recognize(image));
        let mut image = Image {
            width: 0,
            height: 1,
            bgra: vec![0; 4],
        };
        assert!(matches!(recognize(&image), Err(OcrError::EmptyImage)));
        image.width = u32::MAX;
        assert!(matches!(recognize(&image), Err(OcrError::ImageTooLarge)));
        assert_eq!(cache.cached_language(), Some(OcrLanguage::Auto));
        assert_eq!(
            recognize(&render("PERFECT REGAL ORB")).unwrap().trim(),
            "PERFECT REGAL ORB"
        );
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
