use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use exile_core::{
    detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
    geometry::PhysicalRect,
    state::{
        StoreError,
        calibration::{Calibration, StoredCalibration},
        load_or_default,
        store::utc_civil,
        update_atomic,
    },
};
use image::{ImageFormat, RgbaImage};

use crate::{
    dirs::AppDirs,
    session::UiNotice,
    startup_messages::{LogDetail as _, state_recovery_notice},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub entry: CalibrationEntry,
    pub image: Arc<Image>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedTemplate {
    pub rect: PhysicalRect,
    pub image: Image,
}

pub fn project_template(
    template: &Template,
    current: &CaptureContext,
) -> Option<ProjectedTemplate> {
    let rect = template.entry.project_for(current)?;
    let image = template
        .image
        .resize_nearest(rect.width, rect.height)
        .ok()?;
    Some(ProjectedTemplate { rect, image })
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateError {
    pub context: CaptureContext,
    pub missing: bool,
    pub message: String,
}

pub type LoadedTemplates = BTreeMap<String, Vec<Result<Template, TemplateError>>>;

pub fn load_templates(state_dir: &Path) -> (LoadedTemplates, Vec<UiNotice>) {
    let loaded = load_or_default::<Calibration>(&AppDirs::calibration_file_path(state_dir));
    let notices = loaded
        .notices
        .into_iter()
        .map(|notice| state_recovery_notice("state-calibration", &notice))
        .collect();
    let templates = loaded
        .value
        .entries
        .into_iter()
        .map(|(id, stored)| (id, load_latest_per_context(state_dir, stored)))
        .collect();
    (templates, notices)
}

fn load_latest_per_context(
    state_dir: &Path,
    entries: Vec<StoredCalibration>,
) -> Vec<Result<Template, TemplateError>> {
    let mut contexts: Vec<Vec<StoredCalibration>> = Vec::new();
    for stored in entries {
        if let Some(group) = contexts.iter_mut().find(|group| {
            group
                .first()
                .is_some_and(|first| first.entry.is_valid(&stored.entry.context))
        }) {
            group.push(stored);
        } else {
            contexts.push(vec![stored]);
        }
    }
    contexts
        .into_iter()
        .filter_map(|mut group| {
            // A stable sort keeps the first record preferred when timestamps tie.
            group.sort_by(|a, b| b.entry.saved_at.cmp(&a.entry.saved_at));
            let mut candidates = group.into_iter();
            let newest = candidates.next()?;
            Some(load_template(state_dir, newest).or_else(|error| {
                candidates
                    .find_map(|stored| load_template(state_dir, stored).ok())
                    .ok_or(error)
            }))
        })
        .collect()
}

fn png_path(state_dir: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".." {
        return Err("보정 PNG 파일 이름이 올바르지 않습니다".into());
    }
    Ok(AppDirs::calibration_dir_path(state_dir).join(name))
}

fn png_io_failure(operation: &'static str, error: &io::Error) -> String {
    let operation = crate::startup_messages::report_error(operation, error);
    format!(
        "{operation} 실패 ({})",
        crate::startup_messages::io_reason(error.kind())
    )
}

fn calibration_state_failure(error: StoreError) -> String {
    log::warn!("보정 저장 실패: {}", error.log_detail());
    match error {
        StoreError::NotWritable(_) => "calibration.json: 읽기 전용 상태 파일",
        StoreError::Json(_) => "calibration.json: 상태 JSON 기록 실패",
        StoreError::Io(_) | StoreError::SlotOutOfRange(_) => {
            "calibration.json: 상태 파일 저장 실패"
        }
    }
    .into()
}

fn load_template(state_dir: &Path, stored: StoredCalibration) -> Result<Template, TemplateError> {
    let invalid = |message: String| TemplateError {
        context: stored.entry.context.clone(),
        missing: false,
        message,
    };
    let rect = &stored.entry.rect;
    let (width, height) = stored.entry.context.client_size;
    if rect.width == 0
        || rect.height == 0
        || rect.x < 0
        || rect.y < 0
        || rect.x as u64 + rect.width as u64 > width as u64
        || rect.y as u64 + rect.height as u64 > height as u64
    {
        return Err(invalid(
            "보정 영역은 클라이언트 내부의 양수 크기여야 합니다".into(),
        ));
    }
    let path = png_path(state_dir, &stored.png).map_err(invalid)?;
    let file = File::open(path).map_err(|error| TemplateError {
        missing: error.kind() == io::ErrorKind::NotFound,
        ..invalid(png_io_failure("보정 PNG 읽기", &error))
    })?;
    let rgba = image::ImageReader::with_format(io::BufReader::new(file), ImageFormat::Png)
        .decode()
        .map_err(|_| invalid("보정 PNG 해석 실패".into()))?
        .into_rgba8();
    if rgba.width() != stored.entry.rect.width || rgba.height() != stored.entry.rect.height {
        return Err(invalid("PNG 크기와 보정 영역 크기가 다릅니다".into()));
    }
    let (width, height) = rgba.dimensions();
    let mut bgra = rgba.into_raw();
    swap_red_blue(&mut bgra);
    Ok(Template {
        entry: stored.entry,
        image: Arc::new(Image {
            width,
            height,
            bgra,
        }),
    })
}

fn swap_red_blue(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

fn rgba_image(image: &Image) -> Result<RgbaImage, String> {
    if image.width == 0 || image.height == 0 {
        return Err("PNG 크기는 0보다 커야 합니다".into());
    }
    let mut rgba = RgbaImage::from_raw(image.width, image.height, image.bgra.clone())
        .ok_or("이미지 크기와 픽셀 수가 다릅니다")?;
    swap_red_blue(rgba.as_mut());
    Ok(rgba)
}

/// 유효하고 비어 있지 않은 BGRA8 이미지의 PNG 바이트를 돌려준다.
pub fn png_bytes(image: &Image) -> std::io::Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    rgba_image(image)
        .map_err(std::io::Error::other)?
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(std::io::Error::other)?;
    Ok(bytes.into_inner())
}

pub fn save_template(
    state_dir: &Path,
    entry: CalibrationEntry,
    image: &Image,
) -> Result<(), String> {
    save_template_at(state_dir, entry, image, SystemTime::now())
}

fn save_template_at(
    state_dir: &Path,
    entry: CalibrationEntry,
    image: &Image,
    time: SystemTime,
) -> Result<(), String> {
    let prepared = prepare_template_at(state_dir, entry, image, time)?;
    commit_template(state_dir, prepared)
}

struct PreparedTemplate {
    path: PathBuf,
    stored: StoredCalibration,
}

fn prepare_template_at(
    state_dir: &Path,
    entry: CalibrationEntry,
    image: &Image,
    mut time: SystemTime,
) -> Result<PreparedTemplate, String> {
    if (image.width, image.height) != (entry.rect.width, entry.rect.height) {
        return Err("이미지 크기와 보정 영역 크기가 다릅니다".into());
    }
    let rgba = rgba_image(image)?;
    let directory = AppDirs::calibration_dir_path(state_dir);
    fs::create_dir_all(&directory).map_err(|e| png_io_failure("보정 폴더 생성", &e))?;
    let json = AppDirs::calibration_file_path(state_dir);
    let loaded = load_or_default::<Calibration>(&json);
    if !loaded.writable {
        return Err(calibration_state_failure(StoreError::NotWritable(json)));
    }
    let state = loaded.value;

    let (width, height) = entry.context.client_size;
    let scale = entry.context.scale;
    let percent = (f64::from(scale) * 100.0).round();
    let range = if entry.context.hdr { "hdr" } else { "sdr" };
    let method = match entry.context.method {
        CaptureMethod::PrintWindow => "print_window",
        CaptureMethod::BitBlt => "bit_blt",
        CaptureMethod::DxgiDuplication => "dxgi_duplication",
        CaptureMethod::GraphicsCapture => "graphics_capture",
    };
    let id = calibration_png_id(&entry.id);
    let prefix = format!(
        "{id}-{width}x{height}-{percent}-{range}-{method}-{:08x}",
        scale.to_bits()
    );
    let mut temp = tempfile::NamedTempFile::new_in(&directory)
        .map_err(|e| png_io_failure("보정 PNG 임시 파일 생성", &e))?;
    rgba.write_to(&mut temp, ImageFormat::Png).map_err(|e| {
        if let image::ImageError::IoError(error) = e {
            png_io_failure("보정 PNG 저장", &error)
        } else {
            "보정 PNG 인코딩 실패".into()
        }
    })?;
    temp.as_file()
        .sync_all()
        .map_err(|e| png_io_failure("보정 PNG 동기화", &e))?;

    let (name, path) = loop {
        let civil = utc_civil(time);
        let (year, month, day, hour, minute, second) = civil;
        let name =
            format!("{prefix}-{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}.png");
        let path = png_path(state_dir, &name)?;
        if !reserves_png_name(&state, &name) {
            match temp.persist_noclobber(&path) {
                Ok(_) => break (name, path),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    temp = error.file;
                }
                Err(error) => return Err(png_io_failure("보정 PNG 교체", &error.error)),
            }
        }
        if civil == (9999, 12, 31, 23, 59, 59) {
            return Err("PNG 파일 시각 범위를 넘었습니다".into());
        }
        time = time
            .checked_add(Duration::from_secs(1))
            .ok_or("PNG 파일 시각 범위를 넘었습니다")?;
    };
    Ok(PreparedTemplate {
        path,
        stored: StoredCalibration { entry, png: name },
    })
}

fn commit_template(state_dir: &Path, prepared: PreparedTemplate) -> Result<(), String> {
    let PreparedTemplate { path, stored } = prepared;
    let json = AppDirs::calibration_file_path(state_dir);
    let mut previous_pngs = Vec::new();
    let updated = update_atomic::<Calibration>(&json, |state| {
        let Some(entries) = state.entries.get_mut(&stored.entry.id) else {
            state.entries.insert(stored.entry.id.clone(), vec![stored]);
            return;
        };
        let same_context = |entry: &StoredCalibration| entry.entry.is_valid(&stored.entry.context);
        if let Some(first) = entries.iter().position(same_context) {
            previous_pngs.extend(
                entries
                    .extract_if(first + 1.., |entry| same_context(entry))
                    .map(|entry| entry.png),
            );
            previous_pngs.push(std::mem::replace(&mut entries[first], stored).png);
        } else {
            entries.push(stored);
        }
    });
    match updated {
        Ok(state) => {
            for old in previous_pngs {
                remove_unreferenced_png(state_dir, &state, &old);
            }
        }
        Err(error) => {
            remove_png(&path);
            return Err(calibration_state_failure(error));
        }
    }
    Ok(())
}

fn reserves_png_name(state: &Calibration, name: &str) -> bool {
    state.entries.values().flatten().any(|stored| {
        stored.png == name || (cfg!(windows) && stored.png.eq_ignore_ascii_case(name))
    })
}

pub(crate) fn calibration_png_id(id: &str) -> String {
    let sanitized = id.replace(':', "_");
    let id = sanitized.as_str();
    if id.len() <= 64 {
        return sanitized;
    }
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let prefix = &id[..id.floor_char_boundary(32)];
    format!("{prefix}-{hash:016x}")
}

fn remove_unreferenced_png(state_dir: &Path, state: &Calibration, name: &str) {
    let path = match png_path(state_dir, name) {
        Ok(path) => path,
        Err(error) => {
            log::warn!("이전 보정 PNG 삭제 생략: {error}");
            return;
        }
    };
    for reference in state.entries.values().flatten() {
        let Ok(reference_path) = png_path(state_dir, &reference.png) else {
            continue;
        };
        match same_file::is_same_file(&path, &reference_path) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return,
        }
    }
    remove_png(&path);
}

fn remove_png(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!("보정 PNG 삭제 실패: {}", error.log_detail());
    }
}

#[cfg(test)]
mod tests {
    use exile_core::{
        detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
        state::{RectJson, calibration::Calibration, load_or_default},
    };
    use std::{
        fs, io,
        time::{Duration, UNIX_EPOCH},
    };

    #[test]
    fn png_io_failure_hides_path_and_names_the_reason_in_korean() {
        let error = io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private-dir-xyz/secret.png",
        );
        for operation in ["보정 PNG 삭제", "실패 캡처 PNG 저장"] {
            let text = super::png_io_failure(operation, &error);
            assert_eq!(text, format!("{operation} 실패 (접근 거부)"));
            assert!(!text.contains("private-dir-xyz"));
        }
    }

    fn entry() -> CalibrationEntry {
        CalibrationEntry {
            id: "vendor".into(),
            rect: RectJson {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            context: CaptureContext {
                method: CaptureMethod::GraphicsCapture,
                hdr: false,
                client_size: (1920, 1080),
                scale: 1.0,
            },
            saved_at: "2026-11-17T01:02:03Z".into(),
        }
    }

    #[test]
    fn projected_template_matches_the_new_region_only_for_compatible_capture() {
        let mut entry = entry();
        entry.rect = RectJson {
            x: 30,
            y: 60,
            width: 6,
            height: 3,
        };
        let mut current = CaptureContext {
            client_size: (2560, 1440),
            ..entry.context.clone()
        };
        let template = super::Template {
            entry,
            image: Image::new(6, 3, vec![42; 6 * 3 * 4]).unwrap().into(),
        };
        let projected = super::project_template(&template, &current).unwrap();
        assert_eq!((projected.rect.x, projected.rect.y), (40, 80));
        assert_eq!((projected.rect.width, projected.rect.height), (8, 4));
        assert_eq!(
            projected.image,
            Image::new(8, 4, vec![42; 8 * 4 * 4]).unwrap()
        );

        current.hdr = true;
        assert!(super::project_template(&template, &current).is_none());
        current.hdr = false;
        current.method = CaptureMethod::BitBlt;
        assert!(super::project_template(&template, &current).is_none());
    }

    #[test]
    fn rune_ninja_separate_templates() {
        use exile_core::rune_ninja::RUNESHAPING_ID;
        let dir = tempfile::tempdir().unwrap();
        for (id, value) in [
            ("runeshaping", 1),
            (RUNESHAPING_ID, 2),
            ("builtin_runeshaping", 3),
        ] {
            let mut target = entry();
            target.id = id.into();
            super::save_template_at(
                dir.path(),
                target,
                &Image::new(1, 1, vec![value; 4]).unwrap(),
                UNIX_EPOCH,
            )
            .unwrap();
        }
        let (templates, notices) = super::load_templates(dir.path());
        assert!(notices.is_empty());
        for (id, value) in [
            ("runeshaping", 1),
            (RUNESHAPING_ID, 2),
            ("builtin_runeshaping", 3),
        ] {
            assert_eq!(
                *templates[id][0].as_ref().unwrap().image,
                Image::new(1, 1, vec![value; 4]).unwrap()
            );
        }
    }
    #[test]
    fn same_second_saves_keep_complete_png_referenced() {
        let dir = std::env::temp_dir().join(format!(
            "exile-calibration-collision-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let entry = entry();
        let time = UNIX_EPOCH + Duration::from_secs(1_709_251_199);
        let first = Image::new(1, 1, vec![1, 2, 3, 4]).unwrap();
        let second = Image::new(1, 1, vec![5, 6, 7, 8]).unwrap();
        super::save_template_at(&dir, entry.clone(), &first, time).unwrap();
        let prefix = "vendor-1920x1080-100-sdr-graphics_capture-3f800000";
        let old = dir.join(format!("calibration/{prefix}-20240229235959.png"));
        assert!(old.is_file());
        let occupied = dir.join(format!("calibration/{prefix}-20240301000000.png"));
        fs::write(&occupied, b"unreferenced file").unwrap();
        super::save_template_at(&dir, entry.clone(), &second, time).unwrap();
        let state = load_or_default::<Calibration>(&dir.join("calibration.json")).value;
        assert_eq!(
            state.entries["vendor"][0].png,
            format!("{prefix}-20240301000001.png")
        );
        assert_eq!(state.entries["vendor"][0].entry, entry);
        assert!(!old.exists());
        assert_eq!(fs::read(occupied).unwrap(), b"unreferenced file");
        assert_eq!(fs::read_dir(dir.join("calibration")).unwrap().count(), 2);
        let (templates, _) = super::load_templates(&dir);
        assert_eq!(*templates["vendor"][0].as_ref().unwrap().image, second);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn newer_format_installed_after_png_preparation_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!(
            "exile-calibration-newer-between-writes-{}",
            std::process::id()
        ));
        let image = Image::new(1, 1, vec![1, 2, 3, 4]).unwrap();
        super::save_template(&dir, entry(), &image).unwrap();
        let json = dir.join("calibration.json");
        let old = load_or_default::<Calibration>(&json).value;
        let old_png = dir.join("calibration").join(&old.entries["vendor"][0].png);
        let old_bytes = fs::read(&old_png).unwrap();
        let prepared = super::prepare_template_at(&dir, entry(), &image, UNIX_EPOCH).unwrap();
        let prepared_png = prepared.path.clone();
        assert!(prepared_png.is_file());
        let future = b"{\"format_version\":3,\"future\":true}\r\n";
        fs::write(&json, future).unwrap();

        let result = super::commit_template(&dir, prepared);
        assert_eq!(fs::read(&json).unwrap(), future);
        assert!(result.is_err());
        assert!(!prepared_png.exists());
        assert_eq!(fs::read(old_png).unwrap(), old_bytes);
        fs::remove_dir_all(dir).unwrap();
    }
}
