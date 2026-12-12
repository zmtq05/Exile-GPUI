use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::SystemTime,
};

use exile_core::{geometry::PhysicalRect, layouts::LayoutPicture};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, IntoElement, Render, RenderImage, Styled, Window, div, img, prelude::*, px,
};

use crate::overlay::{
    LayoutPlan, OverlayWindow, adopt_overlay, check_initial_overlay_placement, open_hidden_overlay,
    picture_column_rect, place_overlay_and_measure,
};

const EXTRA_WEIGHT: f32 = 0.66;

const PICTURE_LIMIT: usize = 24;
const PICTURE_BYTES_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct DecodedPicture {
    pub(super) image: Arc<RenderImage>,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl DecodedPicture {
    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

struct CachedPicture {
    path: PathBuf,
    stamp: (SystemTime, u64),
    picture: DecodedPicture,
}

static PICTURES: LazyLock<Mutex<VecDeque<CachedPicture>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));

fn picture_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

pub(super) fn load_picture(
    path: &Path,
    kind: &str,
    limits: Option<image::Limits>,
) -> anyhow::Result<DecodedPicture> {
    let stamp = picture_stamp(path);
    {
        let mut cache = PICTURES.lock().unwrap();
        if let Some(index) = cache.iter().position(|entry| entry.path == path) {
            let entry = cache.remove(index).unwrap();
            if stamp == Some(entry.stamp) {
                let picture = entry.picture.clone();
                cache.push_back(entry);
                if let Some(limits) = &limits {
                    anyhow::ensure!(
                        picture.width <= limits.max_image_width.unwrap_or(u32::MAX)
                            && picture.height <= limits.max_image_height.unwrap_or(u32::MAX),
                        "{kind} 해석 실패"
                    );
                }
                return Ok(picture);
            }
        }
    }

    let decoded = if let Some(limits) = limits {
        let read_error =
            |error: std::io::Error| anyhow::anyhow!("{kind} 읽기 실패 ({:?})", error.kind());
        let mut reader = image::ImageReader::open(path)
            .map_err(read_error)?
            .with_guessed_format()
            .map_err(read_error)?;
        reader.limits(limits);
        reader.decode()
    } else {
        image::open(path)
    };
    let mut pixels = decoded
        .map_err(|error| match error {
            image::ImageError::IoError(error) => {
                anyhow::anyhow!("{kind} 읽기 실패 ({:?})", error.kind())
            }
            _ => anyhow::anyhow!("{kind} 해석 실패"),
        })?
        .into_rgba8();
    // GPUI의 RenderImage는 BGRA다.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let (width, height) = pixels.dimensions();
    let picture = DecodedPicture {
        image: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        width,
        height,
    };
    let picture_bytes = picture.bytes();
    if let Some(stamp) = stamp
        && picture_bytes <= PICTURE_BYTES_LIMIT
        && picture_stamp(path) == Some(stamp)
    {
        let mut cache = PICTURES.lock().unwrap();
        cache.retain(|entry| entry.path != path);
        let mut bytes = cache
            .iter()
            .map(|entry| entry.picture.bytes())
            .sum::<usize>();
        while cache.len() >= PICTURE_LIMIT || bytes + picture_bytes > PICTURE_BYTES_LIMIT {
            bytes -= cache.pop_front().unwrap().picture.bytes();
        }
        cache.push_back(CachedPicture {
            path: path.to_owned(),
            stamp,
            picture: picture.clone(),
        });
    }
    Ok(picture)
}

struct Item {
    image: Arc<RenderImage>,
    size: (f32, f32),
}

pub(crate) struct GuideHintPictures {
    items: Vec<Item>,
    layouts: bool,
    factor: f32,
    gap: f32,
}

impl GuideHintPictures {
    pub(crate) fn load(files: &[(&Path, bool)], layouts: bool) -> anyhow::Result<Self> {
        let kind = if layouts {
            "배치도"
        } else {
            "그림 힌트"
        };
        let items = files
            .iter()
            .map(|&(path, extra)| {
                let picture = load_picture(path, kind, None)?;
                let weight = if extra { EXTRA_WEIGHT } else { 1. };
                let (width, height) = (picture.width, picture.height);
                Ok(Item {
                    size: (width as f32 * weight, height as f32 * weight),
                    image: picture.image,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Self {
            items,
            layouts,
            factor: 1.,
            gap: 0.,
        })
    }

    fn sizes(&self) -> Vec<(f32, f32)> {
        self.items.iter().map(|item| item.size).collect()
    }
}

impl Render for GuideHintPictures {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let to_logical = self.factor / scale;
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(self.gap / scale))
            .children(self.items.iter().map(|item| {
                img(Arc::clone(&item.image))
                    .flex_shrink_0()
                    .w(px(item.size.0 * to_logical))
                    .h(px(item.size.1 * to_logical))
            }))
    }
}

pub(crate) struct LoadedHints {
    pub(crate) layouts: Option<GuideHintPictures>,
    pub(crate) hint: Option<GuideHintPictures>,
}

impl LoadedHints {
    pub(crate) fn load(layouts: &[LayoutPicture], hint: Option<&Path>) -> Option<Self> {
        let ok_or_warn = |result: anyhow::Result<GuideHintPictures>| {
            result.map_err(|error| log::warn!("{error}")).ok()
        };
        let layouts = (!layouts.is_empty())
            .then(|| {
                let files: Vec<_> = layouts
                    .iter()
                    .map(|picture| (picture.path.as_path(), picture.extra))
                    .collect();
                ok_or_warn(GuideHintPictures::load(&files, true))
            })
            .flatten();
        let hint =
            hint.and_then(|path| ok_or_warn(GuideHintPictures::load(&[(path, false)], false)));
        (layouts.is_some() || hint.is_some()).then_some(Self { layouts, hint })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HintTarget {
    pub(crate) layout_scale: u32,
    pub(crate) hint_scale: u32,
    pub(crate) client: PhysicalRect,
    pub(crate) guide: Option<PhysicalRect>,
}

pub(crate) struct GuideHintWindow {
    window: OverlayWindow<GuideHintPictures>,
    sizes: Vec<(f32, f32)>,
    layouts: bool,
    placed: PhysicalRect,
}

impl GuideHintWindow {
    fn plan(sizes: &[(f32, f32)], layouts: bool, target: HintTarget) -> Option<LayoutPlan> {
        if !layouts {
            target.guide?;
        }
        let percent = if layouts {
            target.layout_scale
        } else {
            target.hint_scale
        };
        picture_column_rect(
            target.client,
            target.guide,
            layouts,
            percent as f32 / 100.,
            sizes,
        )
    }

    pub(crate) fn open(
        cx: &mut AsyncApp,
        mut pictures: GuideHintPictures,
        target: HintTarget,
        scale: f32,
        foreground: impl FnOnce() -> bool,
    ) -> anyhow::Result<Option<Self>> {
        let sizes = pictures.sizes();
        let layouts = pictures.layouts;
        let Some(plan) = Self::plan(&sizes, layouts, target) else {
            return Ok(None);
        };
        pictures.factor = plan.factor;
        pictures.gap = plan.gap;
        let window = cx.update(|cx| open_hidden_overlay(cx, plan.rect, scale, |_, _| pictures))?;
        let hint = Self {
            window,
            sizes,
            layouts,
            placed: plan.rect,
        };
        let hwnd = hint.window.hwnd();
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive) {
            hint.close(cx);
            return Err(error);
        }
        let measured = place_overlay_and_measure(hwnd, plan.rect);
        match check_initial_overlay_placement(plan.rect, measured, foreground()) {
            Ok(true) => {
                if let Err(error) = window::try_show(hwnd) {
                    hint.close(cx);
                    return Err(error.into());
                }
                Ok(Some(hint))
            }
            result => {
                hint.close(cx);
                result.map(|_| None)
            }
        }
    }

    pub(crate) fn place(&mut self, cx: &mut AsyncApp, target: HintTarget) -> bool {
        let Some(plan) = Self::plan(&self.sizes, self.layouts, target) else {
            return false;
        };
        if plan.rect == self.placed {
            return true;
        }
        if place_overlay_and_measure(self.window.hwnd(), plan.rect) != Some(plan.rect) {
            return false;
        }
        self.placed = plan.rect;
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.factor = plan.factor;
            view.gap = plan.gap;
            cx.notify();
        });
        true
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        let _ = self.window.handle().update(cx, |view, window, cx| {
            for item in &view.items {
                cx.drop_image(Arc::clone(&item.image), Some(window));
            }
        });
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_need_pictures_and_a_visible_guide() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 800,
            height: 600,
        };
        let target = HintTarget {
            layout_scale: 60,
            hint_scale: 80,
            client,
            guide: Some(client),
        };
        assert!(GuideHintWindow::plan(&[], false, target).is_none());
        assert!(GuideHintWindow::plan(&[], true, target).is_none());
        let visible = HintTarget {
            guide: Some(PhysicalRect {
                x: 350,
                width: 100,
                ..client
            }),
            ..target
        };
        for (layouts, width) in [(true, 60), (false, 80)] {
            let plan = GuideHintWindow::plan(&[(180., 180.)], layouts, visible).unwrap();
            assert_eq!(plan.rect.width, width);
        }
        let hidden_guide = HintTarget {
            guide: None,
            ..target
        };
        assert!(GuideHintWindow::plan(&[(100., 100.)], false, hidden_guide).is_none());
        assert!(GuideHintWindow::plan(&[(100., 100.)], true, hidden_guide).is_some());
    }

    #[test]
    fn picture_load_failure_omits_the_path_from_the_error_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-dir-xyz/secret-picture.png");
        let Err(error) = GuideHintPictures::load(&[(&path, false)], false) else {
            panic!("그림이 없어야 합니다");
        };
        let text = format!("{error:#}");
        assert_eq!(text, "그림 힌트 읽기 실패 (NotFound)");
        assert!(!text.contains("private-dir-xyz"));
        assert!(!text.contains("secret-picture.png"));
    }

    #[test]
    fn loading_converts_to_bgra_and_shrinks_extra_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.jpg");
        let red: Vec<u8> = [255, 0, 0].repeat(100 * 50);
        image::codecs::jpeg::JpegEncoder::new(std::fs::File::create(&path).unwrap())
            .encode(&red, 100, 50, image::ExtendedColorType::Rgb8)
            .unwrap();
        let pictures = GuideHintPictures::load(&[(&path, false), (&path, true)], true).unwrap();
        assert_eq!(pictures.sizes(), [(100., 50.), (66., 33.)]);
        assert!(Arc::ptr_eq(
            &pictures.items[0].image,
            &pictures.items[1].image
        ));
        let pixel = pictures.items[0].image.as_bytes(0).unwrap();
        assert!(
            pixel[2] > 200 && pixel[0] < 50,
            "BGRA 순서: {:?}",
            &pixel[..4]
        );
        fs::write(&path, b"invalid").unwrap();
        assert!(GuideHintPictures::load(&[(&path, false)], true).is_err());
        assert!(GuideHintPictures::load(&[(&dir.path().join("none.jpg"), false)], false).is_err());
    }
}
