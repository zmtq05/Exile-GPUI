//! 단축키를 누르는 동안 뜨는 클릭 통과 그림 창. 가이드 페이지의 그림 힌트(가이드 옆 한 장)와
//! 현재 지역의 배치 그림(게임 창 왼쪽 가장자리에 세로로 쌓은 여러 장)은 각각 따로 연다.

use std::{path::Path, sync::Arc};

use anyhow::Context as _;
use exile_core::{geometry::PhysicalRect, layouts::LayoutPicture};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, IntoElement, Render, RenderImage, Styled, Window, div, img, prelude::*, px,
};

use crate::overlay::{
    LayoutPlan, OverlayWindow, adopt_overlay, guide_hint_rect, layout_column_rect,
    open_hidden_overlay, place_overlay_and_measure,
};

/// 원본은 `x` 그림을 다른 그림의 2/3 크기로 그린다.
const EXTRA_WEIGHT: f32 = 0.66;

struct Item {
    image: Arc<RenderImage>,
    /// 원본 그림의 픽셀 크기에 가중치를 곱한 크기.
    size: (f32, f32),
}

/// 한 창에 보이는 그림들. 창의 루트 뷰이기도 하다.
pub(crate) struct GuideHintPictures {
    items: Vec<Item>,
    /// 그림 한 장짜리(가이드 힌트)인지, 지역 배치 그림 줄인지.
    layouts: bool,
    /// 원본 그림 한 픽셀이 화면에서 차지하는 물리 픽셀 수.
    factor: f32,
    /// 그림 사이의 물리 픽셀 간격.
    gap: f32,
}

impl GuideHintPictures {
    /// 그림 파일을 읽는다. 각 항목은 `(경로, x 그림 여부)`다.
    pub(crate) fn load(files: &[(&Path, bool)], layouts: bool) -> anyhow::Result<Self> {
        let items = files
            .iter()
            .map(|&(path, extra)| {
                // image 크레이트의 `jpeg` 기능(앱 Cargo.toml에 명시)으로 JPEG를 디코딩한다.
                let mut pixels = image::open(path)
                    .with_context(|| format!("그림을 읽지 못했습니다: {}", path.display()))?
                    .into_rgba8();
                // GPUI의 RenderImage는 BGRA다.
                for pixel in pixels.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                let weight = if extra { EXTRA_WEIGHT } else { 1. };
                let (width, height) = pixels.dimensions();
                Ok(Item {
                    size: (width as f32 * weight, height as f32 * weight),
                    image: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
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

/// 단축키 한 번에 읽은 그림들. 한쪽을 읽지 못해도 다른 쪽은 보여 준다.
pub(crate) struct LoadedHints {
    pub(crate) layouts: Option<GuideHintPictures>,
    pub(crate) hint: Option<GuideHintPictures>,
}

impl LoadedHints {
    /// 읽은 그림이 하나도 없으면 `None`.
    pub(crate) fn load(layouts: &[LayoutPicture], hint: Option<&Path>) -> Option<Self> {
        let ok_or_warn = |result: anyhow::Result<GuideHintPictures>| {
            result.map_err(|error| log::warn!("{error:#}")).ok()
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

/// 그림 창을 놓을 때 쓰는 화면 사각형들. 가이드 창이 보이지 않으면 `monitor`와 `guide`가 없다.
#[derive(Clone, Copy)]
pub(crate) struct HintTarget {
    pub(crate) client: PhysicalRect,
    pub(crate) monitor: Option<PhysicalRect>,
    pub(crate) guide: Option<PhysicalRect>,
}

pub(crate) struct GuideHintWindow {
    window: OverlayWindow<GuideHintPictures>,
    sizes: Vec<(f32, f32)>,
    layouts: bool,
    placed: PhysicalRect,
}

impl GuideHintWindow {
    /// 가이드 힌트는 가이드 창이 있어야 놓을 수 있다. 놓을 수 없으면 `None`.
    fn plan(sizes: &[(f32, f32)], layouts: bool, target: HintTarget) -> Option<LayoutPlan> {
        if layouts {
            return layout_column_rect(target.client, sizes);
        }
        let (width, height) = *sizes.first()?;
        let rect = guide_hint_rect(
            target.monitor?,
            target.guide?,
            (width.round() as u32, height.round() as u32),
        )?;
        Some(LayoutPlan {
            rect,
            factor: rect.width as f32 / width,
            gap: 0.,
        })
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
        if place_overlay_and_measure(hwnd, plan.rect) != Some(plan.rect) || !foreground() {
            hint.close(cx);
            return Ok(None);
        }
        window::show(hwnd);
        Ok(Some(hint))
    }

    /// 가이드나 게임 창이 움직였으면 다시 놓는다. 놓을 수 없으면 `false`.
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
    fn loading_converts_to_bgra_and_shrinks_extra_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.jpg");
        let red: Vec<u8> = [255, 0, 0].repeat(100 * 50);
        image::codecs::jpeg::JpegEncoder::new(std::fs::File::create(&path).unwrap())
            .encode(&red, 100, 50, image::ExtendedColorType::Rgb8)
            .unwrap();
        let pictures = GuideHintPictures::load(&[(&path, false), (&path, true)], true).unwrap();
        assert_eq!(pictures.sizes(), [(100., 50.), (66., 33.)]);
        let pixel = pictures.items[0].image.as_bytes(0).unwrap();
        assert!(
            pixel[2] > 200 && pixel[0] < 50,
            "BGRA 순서: {:?}",
            &pixel[..4]
        );
        assert!(GuideHintPictures::load(&[(&dir.path().join("none.jpg"), false)], false).is_err());
    }
}
