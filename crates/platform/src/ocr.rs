use exile_core::{detect::Image, rune_ninja::OcrLanguage};
use std::sync::Mutex;

#[derive(Default)]
pub struct OcrEngineCache {
    state: Mutex<Option<(OcrLanguage, OcrEngineHandle)>>,
}

impl OcrEngineCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// 한 엔진에서 RecognizeAsync를 동시에 실행할 수 없어 인식이 끝날 때까지 잠근다.
    pub fn with_engine<R>(
        &self,
        lang: OcrLanguage,
        f: impl FnOnce(&OcrEngineHandle) -> Result<R, OcrError>,
    ) -> Result<R, OcrError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let engine = match guard.as_ref() {
            Some((cached, engine)) if *cached == lang => engine,
            _ => {
                *guard = None;
                &guard.insert((lang, OcrEngineHandle::new(lang)?)).1
            }
        };
        f(engine)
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
    use std::sync::{Arc, Condvar};
    use std::time::Duration;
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

    type Completion<T> = Box<dyn FnOnce(windows::core::Result<T>) + Send>;

    pub(super) fn wait_for_recognition<T: Send + 'static>(
        timeout: Duration,
        register: impl FnOnce(Completion<T>) -> windows::core::Result<()>,
        cancel: impl FnOnce() -> windows::core::Result<()>,
    ) -> Result<T, OcrError> {
        let state = Arc::new((Mutex::new(None), Condvar::new()));
        let callback = Arc::clone(&state);
        let registration = register(Box::new(move |result| {
            crate::ffi_callback(move || {
                *callback.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                callback.1.notify_one();
            });
        }));
        if let Err(error) = registration {
            // RecognizeAsync는 완료 콜백을 등록하기 전에 이미 시작했다.
            let _ = cancel();
            return Err(error.into());
        }

        let result = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let (mut result, _) = state
            .1
            .wait_timeout_while(result, timeout, |result| result.is_none())
            .unwrap_or_else(|e| e.into_inner());
        if let Some(result) = result.take() {
            return Ok(result?);
        }

        // Cancel이 완료 콜백을 즉시 호출할 수 있다.
        drop(result);
        let _ = cancel();
        Err(OcrError::WinRt(format!(
            "OCR 인식 제한 시간({timeout:?})을 초과했습니다"
        )))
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
            let expected = image
                .width
                .checked_mul(image.height)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or(OcrError::ImageTooLarge)?;
            if expected as usize != image.bgra.len() {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                )
                .into());
            }
            let writer = DataWriter::new()?;
            let buffer = writer
                .WriteBytes(&image.bgra)
                .and_then(|()| writer.DetachBuffer());
            let _ = writer.Close();
            let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
                &buffer?,
                BitmapPixelFormat::Bgra8,
                image.width as i32,
                image.height as i32,
                BitmapAlphaMode::Ignore,
            )?;
            let operation = self.0.RecognizeAsync(&bitmap).inspect_err(|_| {
                let _ = bitmap.Close();
            })?;
            // when은 SetCompleted 등록 오류를 바로 반환하고 완료 시 GetResults를 호출한다.
            let result = wait_for_recognition(
                Duration::from_secs(5),
                |completed| {
                    operation.when(move |result| {
                        let _ = bitmap.Close();
                        completed(result);
                    })
                },
                || operation.Cancel(),
            )?;
            let lines = result.Lines()?;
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
#[path = "../tests/support/ocr_dib.rs"]
mod ocr_dib;

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::{Foundation::RECT, Graphics::Gdi::*};

    fn render(sample: &str) -> Image {
        let mut rect = RECT {
            left: 20,
            top: 10,
            right: 800,
            bottom: 100,
        };
        let mut text: Vec<_> = sample.encode_utf16().collect();
        let bytes = ocr_dib::draw(800, 100, "Malgun Gothic", 56, |dc| {
            // SAFETY: 선택된 DIB와 글꼴은 이 호출 동안 유효하고 텍스트와 좌표는 지역 변수다.
            unsafe {
                assert!(PatBlt(dc, 0, 0, 800, 100, WHITENESS).as_bool());
                assert!(DrawTextW(dc, &mut text, &mut rect, DT_SINGLELINE | DT_VCENTER) > 0);
            }
        });
        let pixels = bytes.as_chunks::<4>().0;
        assert!(
            pixels.iter().any(|p| p[..3] != pixels[0][..3]),
            "GDI 시험 이미지에 글자가 없습니다. 입력 {sample:?}"
        );
        Image::new(800, 100, bytes).unwrap()
    }

    #[test]
    #[should_panic(expected = "GDI 시험 이미지에 글자가 없습니다")]
    fn a_blank_dib_is_rejected_before_starting_ocr() {
        render("   ");
    }

    fn has_english(languages: &[String]) -> bool {
        languages.iter().any(|s| s.starts_with("en"))
    }

    fn check_worker_returns(check: impl FnOnce() + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            check();
            let _ = tx.send(());
        });
        if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
            rx.recv_timeout(Duration::from_secs(2))
        {
            panic!("OCR 작업 스레드가 2초 안에 반환되지 않았습니다");
        }
        worker.join().unwrap();
    }

    #[test]
    fn failed_registration_does_not_park_worker() {
        check_worker_returns(|| {
            use windows::Win32::Foundation::E_ILLEGAL_DELEGATE_ASSIGNMENT;
            let error = windows::core::Error::from_hresult(E_ILLEGAL_DELEGATE_ASSIGNMENT);
            let result = native::wait_for_recognition::<()>(
                Duration::from_secs(30),
                |_| Err(error.clone()),
                || {
                    Err(windows::core::Error::from_hresult(
                        windows::Win32::Foundation::E_FAIL,
                    ))
                },
            );
            assert!(
                matches!(result, Err(OcrError::WinRt(message)) if message == error.to_string())
            );
        });
    }

    #[test]
    fn failed_registration_cancels_the_already_started_recognition() {
        let running = std::cell::Cell::new(true);
        let result = native::wait_for_recognition::<()>(
            Duration::ZERO,
            |_| {
                Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                ))
            },
            || {
                assert!(running.replace(false));
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(!running.get());
    }

    #[test]
    fn a_late_result_is_disposed_inside_the_completion_boundary() {
        struct ResultWithFailingDrop;
        impl Drop for ResultWithFailingDrop {
            fn drop(&mut self) {
                panic!("late result failed");
            }
        }
        let mut late = None;
        let result = native::wait_for_recognition(
            Duration::ZERO,
            |completed| {
                late = Some(completed);
                Ok(())
            },
            || Ok(()),
        );
        assert!(result.is_err());
        late.unwrap()(Ok(ResultWithFailingDrop));
    }

    #[test]
    fn timeout_cancels_once_and_ignores_late_completion() {
        check_worker_returns(|| {
            let callback = std::cell::Cell::new(None);
            let result = native::wait_for_recognition(
                Duration::from_millis(10),
                |completed| {
                    callback.set(Some(completed));
                    Ok(())
                },
                || {
                    callback.take().unwrap()(Ok(()));
                    Err(windows::core::Error::from_hresult(
                        windows::Win32::Foundation::E_FAIL,
                    ))
                },
            );
            assert!(callback.take().is_none());
            assert!(
                matches!(result, Err(OcrError::WinRt(message)) if message.contains("제한 시간"))
            );
        });
    }

    #[test]
    fn completion_during_registration_returns_result() {
        let result = native::wait_for_recognition(
            Duration::ZERO,
            |completed| {
                completed(Ok(42));
                Ok(())
            },
            || panic!("완료된 작업을 취소하지 않는다"),
        );
        assert_eq!(result.unwrap(), 42);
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
                    assert_eq!(engine.recognize(&image)?, fresh, "{lang:?} {sample:?}");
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
            assert_eq!(reused, fresh, "{lang:?} {sample:?}");
            assert!(
                reused.replace(' ', "").contains(&sample.replace(' ', "")),
                "언어 {lang:?}, 입력 {sample:?}, 인식 결과 {reused:?}"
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
    fn replacing_shared_cache_drops_old_engine_when_scan_finishes() {
        use std::sync::{Arc, mpsc};
        if available_languages().is_empty() {
            return;
        }
        let cache = Arc::new(OcrEngineCache::new());
        let weak = Arc::downgrade(&cache);
        let worker_cache = Arc::clone(&cache);
        let (entered, started) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            worker_cache
                .with_engine(OcrLanguage::Auto, |_| {
                    entered.send(()).unwrap();
                    wait.recv().unwrap();
                    Ok(())
                })
                .unwrap();
        });
        started.recv().unwrap();
        drop(cache);
        assert!(weak.upgrade().is_some());
        resume.send(()).unwrap();
        worker.join().unwrap();
        assert!(weak.upgrade().is_none());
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
        let mut malformed = render("PERFECT REGAL ORB");
        malformed.bgra.push(1);
        assert!(recognize(&malformed).is_err());
        malformed.bgra.truncate(3);
        assert!(recognize(&malformed).is_err());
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
