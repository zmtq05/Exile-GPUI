use std::{path::Path, sync::Arc};

use anyhow::Context as _;
use exile_core::geometry::PhysicalRect;
use exile_platform::window::{self, WindowMode};
use gpui::{AsyncApp, Context, IntoElement, Render, RenderImage, Styled, Window, img};

use crate::overlay::{
    OverlayWindow, adopt_overlay, guide_hint_rect, open_hidden_overlay, place_overlay_and_measure,
};

pub(crate) struct GuideHintPicture {
    image: Arc<RenderImage>,
    dimensions: (u32, u32),
}

impl GuideHintPicture {
    pub(crate) fn load(path: &Path) -> anyhow::Result<Self> {
        // 고정 GPUI와 앱이 공유하는 image 크레이트에는 JPEG 디코더가 포함된다.
        let mut pixels = image::open(path)
            .with_context(|| format!("그림 힌트를 읽지 못했습니다: {}", path.display()))?
            .into_rgba8();
        // GPUI의 RenderImage는 BGRA다.
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Ok(Self {
            dimensions: pixels.dimensions(),
            image: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        })
    }
}

impl Render for GuideHintPicture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        img(Arc::clone(&self.image)).size_full()
    }
}

pub(crate) struct GuideHintWindow {
    window: OverlayWindow<GuideHintPicture>,
    dimensions: (u32, u32),
    placed: PhysicalRect,
}

impl GuideHintWindow {
    pub(crate) fn open(
        cx: &mut AsyncApp,
        picture: GuideHintPicture,
        screen: PhysicalRect,
        guide: PhysicalRect,
        scale: f32,
        foreground: impl FnOnce() -> bool,
    ) -> anyhow::Result<Option<Self>> {
        let dimensions = picture.dimensions;
        let Some(rect) = guide_hint_rect(screen, guide, dimensions) else {
            return Ok(None);
        };
        let window = cx.update(|cx| open_hidden_overlay(cx, rect, scale, |_, _| picture))?;
        let hint = Self {
            window,
            dimensions,
            placed: rect,
        };
        let hwnd = hint.window.hwnd();
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive) {
            hint.close(cx);
            return Err(error);
        }
        if place_overlay_and_measure(hwnd, rect) != Some(rect) || !foreground() {
            hint.close(cx);
            return Ok(None);
        }
        window::show(hwnd);
        Ok(Some(hint))
    }

    pub(crate) fn place(&mut self, screen: PhysicalRect, guide: PhysicalRect) -> bool {
        let Some(rect) = guide_hint_rect(screen, guide, self.dimensions) else {
            return false;
        };
        if rect == self.placed {
            return true;
        }
        if place_overlay_and_measure(self.window.hwnd(), rect) != Some(rect) {
            return false;
        }
        self.placed = rect;
        true
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        let _ = self.window.handle().update(cx, |view, window, cx| {
            cx.drop_image(Arc::clone(&view.image), Some(window));
        });
        self.window.close(cx);
    }
}
