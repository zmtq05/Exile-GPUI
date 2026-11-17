//! 기준 PNG를 먼저 완성하고 JSON을 바꾼 뒤 이전 PNG를 지운다.
//! 같은 `state_dir`의 저장은 호출자가 직렬화해야 한다.
//! 파일 이름은 UTC 초 단위이며 충돌하면 다음 빈 초를 쓴다. `saved_at`은 바꾸지 않는다.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Cursor},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use exile_core::{
    detect::{CalibrationEntry, Image},
    state::{
        calibration::{Calibration, StoredCalibration},
        load_or_default,
        store::utc_civil,
        update_atomic,
    },
};
use image::{ImageFormat, RgbaImage};

use crate::session::UiNotice;

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub entry: CalibrationEntry,
    pub image: Image,
}

pub fn load_templates(
    state_dir: &Path,
) -> (BTreeMap<String, Result<Template, String>>, Vec<UiNotice>) {
    let loaded = load_or_default::<Calibration>(&state_dir.join("calibration.json"));
    let notices = loaded
        .notices
        .into_iter()
        .map(|notice| UiNotice {
            key: notice.file.to_string_lossy().into_owned(),
            text: notice.message,
        })
        .collect();
    let templates = loaded
        .value
        .entries
        .into_iter()
        .map(|(id, stored)| {
            let template = load_template(state_dir, stored);
            (id, template)
        })
        .collect();
    (templates, notices)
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
    mut time: SystemTime,
) -> Result<(), String> {
    if (image.width, image.height) != (entry.rect.width, entry.rect.height) {
        return Err("이미지 크기와 보정 영역 크기가 다릅니다".into());
    }
    let rgba = rgba_image(image)?;
    let directory = state_dir.join("calibration");
    fs::create_dir_all(&directory).map_err(|e| format!("보정 폴더 생성 실패: {e}"))?;
    let (name, path, temporary, mut file) = loop {
        let (year, month, day, hour, minute, second) = utc_civil(time);
        let name = format!(
            "{}-{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}.png",
            entry.id
        );
        let path = png_path(state_dir, &name)?;
        let temporary = path.with_extension("png.tmp");
        if !path
            .try_exists()
            .map_err(|e| format!("PNG 경로 확인 실패: {e}"))?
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
    let mut old = None;
    let result = update_atomic::<Calibration>(&state_dir.join("calibration.json"), |state| {
        old = state
            .entries
            .insert(entry.id.clone(), StoredCalibration { entry, png: name });
    });
    if let Err(error) = result {
        remove_png(&path);
        return Err(error.to_string());
    }
    if let Some(old) = old {
        match png_path(state_dir, &old.png) {
            Ok(old_path) if old_path != path => remove_png(&old_path),
            Ok(_) => {}
            Err(error) => log::warn!("이전 보정 PNG 삭제 생략: {error}"),
        }
    }
    Ok(())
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

    #[test]
    fn same_second_saves_keep_complete_png_referenced() {
        let dir = std::env::temp_dir().join(format!(
            "exile-calibration-collision-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let entry = CalibrationEntry {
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
        };
        let time = UNIX_EPOCH + Duration::from_secs(1_709_251_199);
        let first = Image::new(1, 1, vec![1, 2, 3, 4]).unwrap();
        let second = Image::new(1, 1, vec![5, 6, 7, 8]).unwrap();
        super::save_template_at(&dir, entry.clone(), &first, time).unwrap();
        let old = dir.join("calibration/vendor-20240229235959.png");
        assert!(old.is_file());
        super::save_template_at(&dir, entry.clone(), &second, time).unwrap();
        let state = load_or_default::<Calibration>(&dir.join("calibration.json")).value;
        assert_eq!(state.entries["vendor"].png, "vendor-20240301000000.png");
        assert_eq!(state.entries["vendor"].entry, entry);
        assert!(!old.exists());
        let (templates, _) = super::load_templates(&dir);
        assert_eq!(templates["vendor"].as_ref().unwrap().image, second);
        fs::remove_dir_all(dir).unwrap();
    }
}
