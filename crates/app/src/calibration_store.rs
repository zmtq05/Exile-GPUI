//! 기준 PNG를 먼저 완성하고 JSON을 바꾼 뒤 이전 PNG를 지운다.
//! 같은 `state_dir`의 저장은 호출자가 직렬화해야 한다.
//! 파일 이름은 캡처 맥락과 UTC 초를 담으며 충돌하면 다음 빈 초를 쓴다.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Cursor},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use exile_core::{
    detect::{CalibrationEntry, CaptureMethod, Image},
    state::{
        StoreError,
        calibration::{Calibration, StoredCalibration},
        load_or_default,
        store::utc_civil,
        update_atomic,
    },
};
use image::{ImageFormat, RgbaImage};

use crate::session::{NoticeLevel, UiNotice};

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub entry: CalibrationEntry,
    pub image: Image,
}

pub type LoadedTemplates = BTreeMap<String, Vec<Result<Template, String>>>;

pub fn load_templates(state_dir: &Path) -> (LoadedTemplates, Vec<UiNotice>) {
    let loaded = load_or_default::<Calibration>(&state_dir.join("calibration.json"));
    let notices = loaded
        .notices
        .into_iter()
        .map(|notice| {
            UiNotice::new(
                notice.file.to_string_lossy(),
                notice.message,
                NoticeLevel::Error,
            )
        })
        .collect();
    let templates = loaded
        .value
        .entries
        .into_iter()
        .map(|(id, mut stored)| {
            retain_latest_per_context(&mut stored);
            let templates = stored
                .into_iter()
                .map(|stored| load_template(state_dir, stored))
                .collect();
            (id, templates)
        })
        .collect();
    (templates, notices)
}

fn retain_latest_per_context(entries: &mut Vec<StoredCalibration>) {
    // 모든 참조는 저장에 필요하다. 읽어서 쓸 때만 중복을 접고 PNG를 해석한다.
    let mut current = 0;
    while current < entries.len() {
        let mut next = current + 1;
        while next < entries.len() {
            if entries[current]
                .entry
                .is_valid(&entries[next].entry.context)
            {
                let duplicate = entries.remove(next);
                // 저장 시각은 초 단위 UTC ISO 형식이므로 문자열 순서가 곧 시간 순서다.
                if duplicate.entry.saved_at > entries[current].entry.saved_at {
                    entries[current] = duplicate;
                }
            } else {
                next += 1;
            }
        }
        current += 1;
    }
}

fn png_path(state_dir: &Path, name: &str) -> Result<PathBuf, String> {
    // JSON을 직접 고쳐도 보정 폴더 밖의 파일을 읽거나 지우지 않는다.
    if name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".." {
        return Err("보정 PNG 파일 이름이 올바르지 않습니다".into());
    }
    Ok(state_dir.join("calibration").join(name))
}

fn load_template(state_dir: &Path, stored: StoredCalibration) -> Result<Template, String> {
    let rect = &stored.entry.rect;
    let (width, height) = stored.entry.context.client_size;
    if rect.width == 0
        || rect.height == 0
        || rect.x < 0
        || rect.y < 0
        || rect.x as u64 + rect.width as u64 > width as u64
        || rect.y as u64 + rect.height as u64 > height as u64
    {
        return Err("보정 영역은 클라이언트 내부의 양수 크기여야 합니다".into());
    }
    let path = png_path(state_dir, &stored.png)?;
    let rgba = image::ImageReader::with_format(
        io::BufReader::new(File::open(&path).map_err(|e| format!("PNG 읽기 실패: {e}"))?),
        ImageFormat::Png,
    )
    .decode()
    .map_err(|e| format!("PNG 해석 실패: {e}"))?
    .into_rgba8();
    if rgba.width() != stored.entry.rect.width || rgba.height() != stored.entry.rect.height {
        return Err("PNG 크기와 보정 영역 크기가 다릅니다".into());
    }
    let (width, height) = rgba.dimensions();
    let mut bgra = rgba.into_raw();
    swap_red_blue(&mut bgra);
    Ok(Template {
        entry: stored.entry,
        image: Image {
            width,
            height,
            bgra,
        },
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
pub fn png_bytes(image: &Image) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    rgba_image(image)
        .expect("PNG로 저장할 이미지는 유효해야 합니다")
        .write_to(&mut bytes, ImageFormat::Png)
        .expect("메모리에 PNG를 기록할 수 있어야 합니다");
    bytes.into_inner()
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
    let directory = state_dir.join("calibration");
    fs::create_dir_all(&directory).map_err(|e| format!("보정 폴더 생성 실패: {e}"))?;
    let json = state_dir.join("calibration.json");
    let loaded = load_or_default::<Calibration>(&json);
    if !loaded.writable {
        return Err(StoreError::NotWritable(json).to_string());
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
    // 반올림한 백분율이 같아도 실제 배율이 다른 PNG는 이름으로 구분한다.
    let prefix = format!(
        "{}-{width}x{height}-{percent}-{range}-{method}-{:08x}",
        entry.id,
        scale.to_bits()
    );
    let (name, path, temporary, mut file) = loop {
        let (year, month, day, hour, minute, second) = utc_civil(time);
        let name =
            format!("{prefix}-{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}.png");
        let path = png_path(state_dir, &name)?;
        let temporary = path.with_extension("png.tmp");
        if !path
            .try_exists()
            .map_err(|e| format!("PNG 경로 확인 실패: {e}"))?
            && !reserves_png_name(&state, &name)
        {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => break (name, path, temporary, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("PNG 임시 파일 생성 실패: {error}")),
            }
        }
        // 같은 초의 현재 PNG를 덮어쓰지 않고 다음 빈 초의 이름을 쓴다.
        time = time
            .checked_add(Duration::from_secs(1))
            .ok_or("PNG 파일 시각 범위를 넘었습니다")?;
    };
    let write = rgba
        .write_to(&mut file, ImageFormat::Png)
        .map_err(|e| format!("PNG 저장 실패: {e}"))
        .and_then(|()| file.sync_all().map_err(|e| format!("PNG 동기화 실패: {e}")));
    drop(file);
    let write = write
        .and_then(|()| fs::rename(&temporary, &path).map_err(|e| format!("PNG 교체 실패: {e}")));
    if let Err(error) = write {
        remove_png(&temporary);
        return Err(error);
    }
    Ok(PreparedTemplate {
        path,
        stored: StoredCalibration { entry, png: name },
    })
}

fn commit_template(state_dir: &Path, prepared: PreparedTemplate) -> Result<(), String> {
    let PreparedTemplate { path, stored } = prepared;
    let json = state_dir.join("calibration.json");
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
            return Err(error.to_string());
        }
    }
    Ok(())
}

fn reserves_png_name(state: &Calibration, name: &str) -> bool {
    state.entries.values().flatten().any(|stored| {
        stored.png == name || (cfg!(windows) && stored.png.eq_ignore_ascii_case(name))
    })
}

fn remove_unreferenced_png(state_dir: &Path, state: &Calibration, name: &str) {
    let path = match png_path(state_dir, name) {
        Ok(path) => path,
        Err(error) => {
            log::warn!("이전 보정 PNG 삭제 생략: {error}");
            return;
        }
    };
    let Ok(candidate) = path.canonicalize() else {
        return;
    };
    // Windows에서 다른 표기의 파일명도 같은 파일로 해석될 수 있다.
    // 남은 참조를 확실하게 확인하지 못하면 원본을 보존한다.
    for reference in state.entries.values().flatten() {
        let Ok(reference_path) = png_path(state_dir, &reference.png) else {
            continue;
        };
        match reference_path.canonicalize() {
            Ok(resolved) if resolved == candidate => return,
            Ok(_) => {}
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
        log::warn!("보정 PNG 삭제 실패: {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use exile_core::{
        detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
        state::{RectJson, calibration::Calibration, load_or_default},
    };
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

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
        super::save_template_at(&dir, entry.clone(), &second, time).unwrap();
        let state = load_or_default::<Calibration>(&dir.join("calibration.json")).value;
        assert_eq!(
            state.entries["vendor"][0].png,
            format!("{prefix}-20240301000000.png")
        );
        assert_eq!(state.entries["vendor"][0].entry, entry);
        assert!(!old.exists());
        let (templates, _) = super::load_templates(&dir);
        assert_eq!(templates["vendor"][0].as_ref().unwrap().image, second);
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
