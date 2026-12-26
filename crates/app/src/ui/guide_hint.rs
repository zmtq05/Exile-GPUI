use exile_core::input::ActionKey;
use exile_core::input::scene::{DigitRow, DigitTarget, Digits, Surface, SurfaceKind};
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::SystemTime,
};

use exile_core::{
    geometry::PhysicalRect,
    layouts::{LayoutView, MIRROR_KEY, Orientation, RESET_KEY, ROTATE_KEY, ZoneFile},
    settings::OverlayKind,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, Div, Img, IntoElement, MouseButton, Pixels, Render, RenderImage, Rgba,
    SharedString, Styled, Window, div, img, prelude::*, px,
};

use crate::ui::theme::{self, Theme};

use crate::overlay::{
    LayoutPlan, OverlayWindow, WindowTheme, open_hidden_overlay, picture_column_rect,
    place_overlay_and_measure, try_initial_show,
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
        .map_err(|error| {
            if let image::ImageError::IoError(error) = error {
                anyhow::anyhow!("{kind} 읽기 실패 ({:?})", error.kind())
            } else {
                anyhow::anyhow!("{kind} 해석 실패")
            }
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

const THUMB_WEIGHT: f32 = 0.23;
const THUMBS_PER_ROW: usize = 4;

struct Item {
    image: Arc<RenderImage>,
    size: (f32, f32),
    key: Option<u8>,
}

#[derive(Default)]
struct NextClues {
    items: Vec<Item>,
    key: Option<u8>,
}

pub struct GuideHintPictures {
    files: Vec<ZoneFile>,
    items: Vec<Item>,
    next: NextClues,
    keys: DigitRow,
    layouts: bool,
    factor: f32,
    gap: f32,
    on_action: Option<Arc<dyn Fn(u8) + Send + Sync>>,
}

fn oriented(picture: DecodedPicture, orientation: Orientation) -> DecodedPicture {
    if orientation.is_identity() {
        return picture;
    }
    let Some(mut pixels) = picture.image.as_bytes(0).and_then(|bytes| {
        image::RgbaImage::from_raw(picture.width, picture.height, bytes.to_vec())
    }) else {
        return picture;
    };
    if orientation.mirrored {
        image::imageops::flip_horizontal_in_place(&mut pixels);
    }
    let pixels = match orientation.quarter_turns {
        1 => image::imageops::rotate90(&pixels),
        2 => image::imageops::rotate180(&pixels),
        3 => image::imageops::rotate270(&pixels),
        _ => pixels,
    };
    let (width, height) = pixels.dimensions();
    DecodedPicture {
        image: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        width,
        height,
    }
}

/// 배치도로 보여 줄 그림. `view`는 `files`의 위치를 가리킨다.
pub struct LayoutRequest {
    pub files: Vec<ZoneFile>,
    pub view: LayoutView,
}

impl GuideHintPictures {
    pub fn hint(path: &Path) -> anyhow::Result<Self> {
        let picture = load_picture(path, crate::copy::feature::GUIDE_HINT, None)?;
        Ok(Self {
            items: vec![Item {
                size: (picture.width as f32, picture.height as f32),
                image: picture.image,
                key: None,
            }],
            files: Vec::new(),
            next: NextClues::default(),
            keys: DigitRow::default(),
            layouts: false,
            factor: 1.,
            gap: 0.,
            on_action: None,
        })
    }

    pub fn layouts(request: &LayoutRequest) -> anyhow::Result<Self> {
        let load = |index: usize, orientation: Orientation| {
            load_picture(&request.files[index].path, "배치도", None)
                .map(|picture| oriented(picture, orientation))
        };
        let items = request
            .view
            .shown
            .iter()
            .map(|shown| {
                let picture = load(shown.file, shown.orientation)?;
                let weight = if shown.extra { EXTRA_WEIGHT } else { 1. };
                Ok(Item {
                    size: (
                        picture.width as f32 * weight,
                        picture.height as f32 * weight,
                    ),
                    image: picture.image,
                    key: shown.key,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let next = request
            .view
            .next
            .iter()
            .map(|shown| {
                let picture = load(shown.file, shown.orientation)?;
                Ok(Item {
                    size: (
                        picture.width as f32 * THUMB_WEIGHT,
                        picture.height as f32 * THUMB_WEIGHT,
                    ),
                    image: picture.image,
                    key: None,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Self {
            files: request.files.clone(),
            items,
            next: NextClues {
                items: next,
                key: request.view.next_key,
            },
            keys: request.view.keys(),
            layouts: true,
            factor: 1.,
            gap: 0.,
            on_action: None,
        })
    }

    pub fn preview(
        mut self,
        factor: f32,
        gap: f32,
        on_action: impl Fn(u8) + Send + Sync + 'static,
    ) -> Self {
        self.factor = factor;
        self.gap = gap;
        self.on_action = Some(Arc::new(on_action));
        self
    }

    fn sizes(&self) -> Vec<(f32, f32, usize)> {
        let rows = self.next.items.chunks(THUMBS_PER_ROW);
        let mut sizes = Vec::with_capacity(self.items.len() + rows.len());
        sizes.extend(self.items.iter().map(|item| (item.size.0, item.size.1, 0)));
        for row in rows {
            let width = row.iter().map(|item| item.size.0).sum();
            let height = row.iter().map(|item| item.size.1).fold(0., f32::max);
            sizes.push((width, height, row.len()));
        }
        sizes
    }

    /// 창을 연 채 누르고 있는 키는 다시 누를 수 없으므로 조작과 안내에서 뺀다.
    fn withhold(&mut self, held: Option<u8>) {
        if let Some(held) = held {
            self.keys = self.keys.without(held);
        }
    }

    /// 키를 적는 줄이 있는지. 배치도에 그려진 표식을 가리지 않게 그림 밖에 둔다.
    fn has_key_row(&self) -> bool {
        self.next.key.is_some() || self.key_labels().next().is_some()
    }

    /// 보이는 배치도를 함께 바꾸는 키의 표시.
    fn key_labels(&self) -> impl Iterator<Item = &'static str> {
        [
            (MIRROR_KEY, "E 반전"),
            (ROTATE_KEY, "R 회전"),
            (RESET_KEY, "Q 처음부터"),
        ]
        .into_iter()
        .filter(|(key, _)| self.keys.contains(*key))
        .map(|(_, label)| label)
    }

    fn all_images(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.items
            .iter()
            .chain(&self.next.items)
            .map(|item| &item.image)
    }
}

/// 배치도 위 표시의 크기. 글자처럼 글자 크기 단계와 창 배율을 따른다.
#[derive(Clone, Copy)]
struct PillMetrics {
    pad_x: Pixels,
    pad_y: Pixels,
    radius: Pixels,
    border: Pixels,
    inset: Pixels,
    background_alpha: f32,
}

impl PillMetrics {
    fn new(theme: &Theme, scale: f32) -> Self {
        Self {
            pad_x: theme.px(5., scale),
            pad_y: theme.px(PILL_PAD_Y, scale),
            radius: theme::radius(scale),
            border: theme::border_width(scale),
            inset: theme.px(4., scale),
            background_alpha: theme.background().a,
        }
    }
}

fn pill(
    metrics: PillMetrics,
    label: impl Into<SharedString>,
    color: Rgba,
    background: Rgba,
) -> Div {
    div()
        .flex_none()
        .px(metrics.pad_x)
        .py(metrics.pad_y)
        .rounded(metrics.radius)
        .border(metrics.border)
        .border_color(theme::LINE_STRONG)
        .bg(Rgba {
            a: metrics.background_alpha,
            ..background
        })
        .text_color(color)
        .child(label.into())
}

const PILL_PAD_Y: f32 = 1.;

/// 키를 적는 줄의 높이(물리 픽셀). 창 배치와 그리기가 같은 값을 쓴다.
fn badge_height(theme: &Theme) -> f32 {
    let text = (theme::LINE_HEIGHT + 2. * PILL_PAD_Y) * f32::from(theme.font_size);
    (text / theme::FONT_SIZE + 2. * theme::BORDER_WIDTH).ceil()
}

/// 배치도와 그림 힌트의 그림. 오버레이 불투명도를 따른다.
fn shot(image: &Arc<RenderImage>, theme: &Theme) -> Img {
    img(Arc::clone(image)).opacity(theme.background().a)
}

/// 번호 키 표시. 라임은 선택에만 쓰므로(theme.rs) 색 없이 밝기를 뒤집어 다른 표시와 구분한다.
fn key_pill(metrics: PillMetrics, label: impl Into<SharedString>) -> Div {
    pill(metrics, label, theme::BACKGROUND, theme::BONE)
}

impl GuideHintPictures {
    fn act(&self, key: u8) {
        if let Some(on_action) = &self.on_action {
            on_action(key);
        }
    }

    fn picture(
        &self,
        index: usize,
        item: &Item,
        to_logical: f32,
        theme: &Theme,
        metrics: PillMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let interactive = self.on_action.is_some();
        let picture = div()
            .debug_selector(move || format!("layout-picture-{index}"))
            .relative()
            .flex_none()
            .w(px(item.size.0 * to_logical))
            .h(px(item.size.1 * to_logical))
            .child(shot(&item.image, theme).size_full());
        if !interactive {
            return picture;
        }
        let key = item.key;
        picture.when_some(key, |picture, key| {
            picture
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, _, _| view.act(key)),
                )
                .child(
                    div()
                        .debug_selector(move || format!("layout-key-{index}"))
                        .absolute()
                        .top(metrics.inset)
                        .left(metrics.inset)
                        .child(key_pill(metrics, key.to_string())),
                )
        })
    }
}

impl Render for GuideHintPictures {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let to_logical = self.factor / scale;
        let gap = px(self.gap / scale);
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Guide);
        let text_size = theme.px(theme::FONT_SIZE, scale);
        let metrics = PillMetrics::new(theme, scale);
        let pictures: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| self.picture(index, item, to_logical, theme, metrics, cx))
            .collect();
        let next_key = self.next.key;
        let interactive = self.on_action.is_some();
        let rows = self
            .next
            .items
            .chunks(THUMBS_PER_ROW)
            .enumerate()
            .map(|(row, items)| {
                div()
                    .flex()
                    .flex_none()
                    .gap(gap)
                    .children(items.iter().enumerate().map(|(column, item)| {
                        let index = row * THUMBS_PER_ROW + column;
                        shot(&item.image, theme)
                            .debug_selector(move || format!("layout-thumb-{index}"))
                            .flex_shrink_0()
                            .rounded(metrics.radius)
                            .border(metrics.border)
                            .border_color(theme::LINE_STRONG)
                            .w(px(item.size.0 * to_logical))
                            .h(px(item.size.1 * to_logical))
                    }))
            })
            .collect::<Vec<_>>();
        let key_row = (interactive && self.has_key_row()).then(|| {
            div()
                .debug_selector(|| "layout-keys".into())
                .flex()
                .flex_none()
                .max_w_full()
                .overflow_hidden()
                .gap(metrics.inset)
                .h(theme::px(badge_height(theme), scale))
                .line_height(theme.px(theme::LINE_HEIGHT, scale))
                .children(next_key.map(|key| {
                    key_pill(metrics, format!("{key} 다음"))
                        .debug_selector(|| "layout-next-badge".into())
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, _, _, _| view.act(key)),
                        )
                }))
                .children(self.key_labels().map(|label| key_pill(metrics, label)))
        });
        let next = (!rows.is_empty()).then(|| {
            div()
                .debug_selector(|| "layout-next".into())
                .flex()
                .flex_col()
                .flex_none()
                .gap(gap)
                .when_some(next_key.filter(|_| interactive), |next, key| {
                    next.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _, _, _| view.act(key)),
                    )
                })
                .children(rows)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(gap)
            .text_size(text_size)
            .children(pictures)
            .children(key_row)
            .children(next)
    }
}

const _: fn() = || {
    fn send<T: Send>() {}
    send::<LoadedHints>();
};

pub(crate) struct LoadedHints {
    pub(crate) layouts: Option<GuideHintPictures>,
    pub(crate) hint: Option<GuideHintPictures>,
}

impl LoadedHints {
    pub(crate) fn load(layouts: Option<&LayoutRequest>, hint: Option<&Path>) -> Option<Self> {
        let ok_or_warn = |result: anyhow::Result<GuideHintPictures>| {
            result.map_err(|error| log::warn!("{error}")).ok()
        };
        let layouts = layouts
            .filter(|request| !request.view.shown.is_empty())
            .and_then(|request| ok_or_warn(GuideHintPictures::layouts(request)));
        let hint = hint.and_then(|path| ok_or_warn(GuideHintPictures::hint(path)));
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
    sizes: Vec<(f32, f32, usize)>,
    layouts: bool,
    key_row: bool,
    keys: DigitRow,
    files: Vec<ZoneFile>,
    placed: PhysicalRect,
}

impl GuideHintWindow {
    pub(crate) fn surface(&self, owner: ActionKey) -> Option<Surface> {
        let mut surface = self.window.surface()?;
        surface.digits = self.layout_keys(owner);
        Some(surface)
    }

    fn plan(
        sizes: &[(f32, f32, usize)],
        layouts: bool,
        badge_height: f32,
        target: HintTarget,
    ) -> Option<LayoutPlan> {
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
            badge_height,
        )
    }

    fn key_row_space(cx: &mut AsyncApp, key_row: bool) -> f32 {
        if !key_row {
            return 0.;
        }
        cx.update(|cx| badge_height(&cx.global::<Theme>().for_overlay(OverlayKind::Guide)))
    }

    pub(crate) fn open(
        cx: &mut AsyncApp,
        mut pictures: GuideHintPictures,
        target: HintTarget,
        held: Option<u8>,
        scale: f32,
        foreground: impl FnOnce() -> bool,
        on_layout_key: impl Fn(u64, u8) + Send + Sync + 'static,
    ) -> anyhow::Result<Option<Self>> {
        pictures.withhold(held);
        let sizes = pictures.sizes();
        let layouts = pictures.layouts;
        let key_row = pictures.has_key_row();
        let keys = pictures.keys;
        let files = std::mem::take(&mut pictures.files);
        let badge_space = Self::key_row_space(cx, key_row);
        let Some(plan) = Self::plan(&sizes, layouts, badge_space, target) else {
            return Ok(None);
        };
        pictures.factor = plan.factor;
        pictures.gap = plan.gap;
        let window = cx.update(|cx| {
            open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::Guide),
                plan.rect,
                scale,
                |window, _| {
                    if layouts {
                        let id = window.window_handle().window_id().as_u64();
                        pictures.on_action = Some(Arc::new(move |key| on_layout_key(id, key)));
                    }
                    pictures
                },
            )
        })?;
        let hint = Self {
            window,
            sizes,
            layouts,
            key_row,
            keys,
            files,
            placed: plan.rect,
        };
        let hwnd = hint.window.hwnd();
        let mode = if layouts {
            WindowMode::Interactive
        } else {
            WindowMode::Passive
        };
        match try_initial_show(hwnd, SurfaceKind::Layout, mode, plan.rect, None, foreground) {
            Ok(true) => Ok(Some(hint)),
            result => {
                hint.close(cx);
                result.map(|_| None)
            }
        }
    }

    pub(crate) fn place(&mut self, cx: &mut AsyncApp, target: HintTarget) -> bool {
        let badge_space = Self::key_row_space(cx, self.key_row);
        let Some(plan) = Self::plan(&self.sizes, self.layouts, badge_space, target) else {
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

    pub(crate) fn layout_files(&self, window: u64) -> Option<&[ZoneFile]> {
        (self.layouts && self.window.handle().window_id().as_u64() == window)
            .then_some(self.files.as_slice())
    }

    pub(crate) fn is_layout(&self) -> bool {
        self.layouts
    }

    pub(crate) fn layout_keys(&self, owner: ActionKey) -> Option<Digits> {
        self.layouts.then(|| Digits {
            keys: self.keys,
            target: DigitTarget::Layout(self.window.handle().window_id().as_u64(), owner),
            needs_cursor: false,
        })
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        let _ = self.window.handle().update(cx, |view, window, cx| {
            for image in view.all_images() {
                cx.drop_image(Arc::clone(image), Some(window));
            }
        });
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::layouts::{LayoutPick, ShownLayout, Turning};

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
        assert!(GuideHintWindow::plan(&[], false, 0., target).is_none());
        assert!(GuideHintWindow::plan(&[], true, 0., target).is_none());
        let visible = HintTarget {
            guide: Some(PhysicalRect {
                x: 350,
                width: 100,
                ..client
            }),
            ..target
        };
        for (layouts, width) in [(true, 60), (false, 80)] {
            let plan = GuideHintWindow::plan(&[(180., 180., 0)], layouts, 0., visible).unwrap();
            assert_eq!(plan.rect.width, width);
        }
        let hidden_guide = HintTarget {
            guide: None,
            ..target
        };
        assert!(GuideHintWindow::plan(&[(100., 100., 0)], false, 0., hidden_guide).is_none());
        assert!(GuideHintWindow::plan(&[(100., 100., 0)], true, 0., hidden_guide).is_some());
    }

    #[test]
    fn picture_load_failure_omits_the_path_from_the_error_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-dir-xyz/secret-picture.png");
        let Err(error) = GuideHintPictures::hint(&path) else {
            panic!("그림이 없어야 합니다");
        };
        let text = format!("{error:#}");
        assert_eq!(text, "그림 힌트 읽기 실패 (NotFound)");
        assert!(!text.contains("private-dir-xyz"));
        assert!(!text.contains("secret-picture.png"));
    }

    fn request(path: &Path, view: LayoutView) -> LayoutRequest {
        LayoutRequest {
            files: vec![ZoneFile {
                variant: "1".to_owned(),
                turning: Turning::Free,
                path: path.to_owned(),
            }],
            view,
        }
    }

    fn shown(extra: bool, key: Option<u8>, orientation: Orientation) -> ShownLayout {
        ShownLayout {
            file: 0,
            key,
            extra,
            turning: if extra { Turning::Fixed } else { Turning::Free },
            orientation,
        }
    }

    impl GuideHintWindow {
        pub(crate) fn test_layout(cx: &mut gpui::TestAppContext) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("1.png");
            image::RgbImage::new(4, 2).save(&path).unwrap();
            let view = LayoutView {
                shown: vec![shown(false, Some(1), Orientation::default())],
                ..Default::default()
            };
            let mut pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
            Self {
                sizes: pictures.sizes(),
                layouts: pictures.layouts,
                key_row: pictures.has_key_row(),
                keys: pictures.keys,
                files: std::mem::take(&mut pictures.files),
                window: OverlayWindow::test_window(
                    cx,
                    WindowTheme::Overlay(OverlayKind::Guide),
                    pictures,
                ),
                placed: PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 4,
                    height: 2,
                },
            }
        }
    }

    #[test]
    fn geometry_thumbnail_rows_fit_the_window_and_side_band() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("thumb.png");
        image::RgbaImage::new(100, 50).save(&path).unwrap();
        for count in [1, 4, 5] {
            let view = LayoutView {
                shown: vec![shown(false, Some(1), Orientation::default())],
                next: vec![shown(false, None, Orientation::default()); count],
                next_key: Some(2),
                changed: false,
            };
            let pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
            for (width, layout_scale) in [(1920, 100), (1920, 70), (320, 100)] {
                let target = HintTarget {
                    client: PhysicalRect {
                        x: 0,
                        y: 0,
                        width,
                        height: 1080,
                    },
                    guide: None,
                    layout_scale,
                    hint_scale: 100,
                };
                let plan = GuideHintWindow::plan(&pictures.sizes(), true, 0., target).unwrap();
                let badged = GuideHintWindow::plan(&pictures.sizes(), true, 30., target).unwrap();
                // 번호 줄은 그림 배율과 무관하게 높이를 더하고, 높이가 모자라지 않으면 폭은 같다.
                assert!(badged.rect.height > plan.rect.height, "{badged:?} {plan:?}");
                assert_eq!(badged.rect.width, plan.rect.width);
                let n = count.min(4) as f32;
                let row = n * 23. * plan.factor + (n - 1.) * plan.gap;
                let required = (100. * plan.factor).max(row);
                assert_eq!(plan.rect.width, required.ceil() as u32, "{plan:?}");
                assert!(plan.rect.width + 5 <= width * 3 / 10);
            }
        }
    }

    #[test]
    fn next_badge_covers_no_thumbnail_and_every_row_fits_the_window() {
        use gpui::TestAppContext;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("thumb.png");
        image::RgbaImage::new(400, 300).save(&path).unwrap();
        // 게임 창이 낮아 높이가 배율을 정하는 경우와, 넓어서 설정 배율이 정하는 경우.
        for (height, font_size) in [(1080, 14), (2160, 24), (600, 14)] {
            let view = LayoutView {
                shown: vec![shown(false, Some(1), Orientation::default()); 2],
                next: vec![shown(false, None, Orientation::default()); 9],
                next_key: Some(3),
                changed: false,
            };
            let pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
            let target = HintTarget {
                client: PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 3840,
                    height,
                },
                guide: None,
                layout_scale: 100,
                hint_scale: 100,
            };
            let badge = badge_height(&Theme {
                font_family: "Malgun Gothic".into(),
                font_size,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            });
            let plan = GuideHintWindow::plan(&pictures.sizes(), true, badge, target).unwrap();
            let pictures = pictures.preview(plan.factor, plan.gap, |_| {});
            let mut app = TestAppContext::single();
            theme::install_test_theme(&app, "Malgun Gothic", font_size);
            let (_, cx) = app.add_window_view(|_, _| pictures);
            cx.simulate_scale_factor_change(1.);
            cx.simulate_resize(gpui::size(
                gpui::px(plan.rect.width as f32),
                gpui::px(plan.rect.height as f32),
            ));
            cx.run_until_parked();
            let badge = cx.debug_bounds("layout-next-badge").unwrap();
            let first = cx.debug_bounds("layout-thumb-0").unwrap();
            let last = cx.debug_bounds("layout-thumb-8").unwrap();
            assert!(!badge.intersects(&first), "{badge:?} {first:?}");
            assert!(
                last.bottom() <= gpui::px(plan.rect.height as f32 + 1.),
                "{last:?} {plan:?}"
            );
        }
    }

    #[test]
    fn pictures_follow_the_overlay_opacity() {
        use gpui::TestAppContext;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("thumb.png");
        image::RgbaImage::new(100, 100).save(&path).unwrap();
        let view = LayoutView {
            // 곁들임 그림에는 누를 키가 없어 테두리는 다음 그림에만 있다.
            shown: vec![shown(true, None, Orientation::default())],
            next: vec![shown(false, None, Orientation::default())],
            next_key: None,
            changed: false,
        };
        let pictures = GuideHintPictures::layouts(&request(&path, view))
            .unwrap()
            .preview(1., 4., |_| {});
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, "Malgun Gothic", 14);
        app.update(|cx| cx.global_mut::<Theme>().overlay_opacity = 50);
        let (_, cx) = app.add_window_view(|_, _| pictures);
        cx.run_until_parked();
        let alphas: Vec<f32> = cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .filter(|quad| quad.border_widths.top.as_f32() > 0.)
                .map(|quad| quad.border_color.a)
                .collect()
        });
        assert!(!alphas.is_empty());
        assert!(
            alphas.iter().all(|&a| a == theme::LINE_STRONG.a * 0.5),
            "{alphas:?}"
        );
    }

    #[test]
    fn loading_converts_to_bgra_and_shrinks_extra_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.jpg");
        let red: Vec<u8> = [255, 0, 0].repeat(100 * 50);
        image::codecs::jpeg::JpegEncoder::new(std::fs::File::create(&path).unwrap())
            .encode(&red, 100, 50, image::ExtendedColorType::Rgb8)
            .unwrap();
        let view = LayoutView {
            shown: vec![
                shown(false, Some(1), Orientation::default()),
                shown(true, None, Orientation::default()),
            ],
            next: vec![shown(false, None, Orientation::default()); 5],
            next_key: Some(3),
            changed: false,
        };
        let pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
        assert_eq!(
            pictures.sizes(),
            [
                (100., 50., 0),
                (66., 33., 0),
                (92., 11.5, 4),
                (23., 11.5, 1)
            ]
        );
        assert_eq!(
            pictures.keys,
            DigitRow::from_iter([1, 3, ROTATE_KEY, MIRROR_KEY])
        );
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
        let view = LayoutView {
            shown: vec![shown(false, None, Orientation::default())],
            ..LayoutView::default()
        };
        assert!(GuideHintPictures::layouts(&request(&path, view)).is_err());
        assert!(GuideHintPictures::hint(&dir.path().join("none.jpg")).is_err());
    }

    #[test]
    fn turned_layouts_swap_width_and_height_and_move_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.png");
        let mut source = image::RgbImage::new(4, 2);
        source.put_pixel(0, 0, image::Rgb([255, 255, 255]));
        source.save(&path).unwrap();
        let white = |pictures: &GuideHintPictures| {
            let item = &pictures.items[0];
            let width = item.size.0 as usize;
            let bytes = item.image.as_bytes(0).unwrap();
            let at = bytes.chunks(4).position(|pixel| pixel[0] > 200).unwrap();
            (item.size, at % width, at / width)
        };
        let load = |orientation| {
            let view = LayoutView {
                shown: vec![shown(false, None, orientation)],
                ..LayoutView::default()
            };
            white(&GuideHintPictures::layouts(&request(&path, view)).unwrap())
        };
        let turn = Orientation::default().rotated();
        assert_eq!(load(Orientation::default()), ((4., 2.), 0, 0));
        assert_eq!(load(turn), ((2., 4.), 1, 0));
        assert_eq!(load(Orientation::default().mirrored()), ((4., 2.), 3, 0));
        assert_eq!(load(turn.mirrored()), ((2., 4.), 0, 0));
    }

    #[test]
    fn next_clue_preview_inherits_the_same_orientation_as_the_full_picture() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for variant in ["1", "2", "2_1", "2_2", "2_3", "2_3_1"] {
            let path = dir.path().join(format!("{variant}.png"));
            let mut source = image::RgbImage::new(4, 2);
            if variant == "2_3" {
                source.put_pixel(0, 0, image::Rgb([255; 3]));
            }
            source.save(&path).unwrap();
            files.push(ZoneFile {
                variant: variant.to_owned(),
                turning: Turning::Free,
                path,
            });
        }
        let load = |pick: &LayoutPick| {
            GuideHintPictures::layouts(&LayoutRequest {
                view: pick.view(&files),
                files: files.clone(),
            })
            .unwrap()
        };
        for (turn, white_x) in [(ROTATE_KEY, 1usize), (MIRROR_KEY, 3)] {
            let mut pick = LayoutPick::default();
            assert!(pick.press(&files, turn));
            assert!(pick.press(&files, 2));
            let before = load(&pick);
            assert!(pick.press(&files, 3));
            let after = load(&pick);

            let preview = &before.next.items[0];
            let full = &after.items[0];
            let pixels = full.image.as_bytes(0).unwrap();
            assert_eq!(pixels[white_x * 4], 255);
            assert_eq!(preview.image.as_bytes(0).unwrap(), pixels);
            assert_eq!(
                preview.size,
                (full.size.0 * THUMB_WEIGHT, full.size.1 * THUMB_WEIGHT)
            );
        }
    }

    #[test]
    fn every_row_of_next_clues_pages() {
        use std::sync::Mutex;

        use gpui::{Modifiers, TestAppContext, point};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.png");
        image::RgbImage::new(100, 100).save(&path).unwrap();
        let view = LayoutView {
            shown: vec![shown(false, Some(1), Orientation::default())],
            next: vec![shown(false, None, Orientation::default()); 6],
            next_key: Some(3),
            changed: false,
        };
        let pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
        let actions = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&actions);
        let pictures =
            pictures.preview(1., 4., move |action| received.lock().unwrap().push(action));
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, "Malgun Gothic", 14);
        let (_, cx) = app.add_window_view(|_, _| pictures);
        let modifiers = Modifiers::default();
        let next_clues = cx.debug_bounds("layout-next").unwrap();
        let second_row = point(gpui::px(3.), next_clues.bottom() - gpui::px(2.));
        cx.simulate_click(second_row, modifiers);
        assert_eq!(*actions.lock().unwrap(), [3]);
    }

    #[test]
    fn the_key_that_holds_the_layout_open_is_not_offered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.png");
        image::RgbImage::new(4, 2).save(&path).unwrap();
        let view = LayoutView {
            shown: vec![shown(false, None, Orientation::default())],
            ..Default::default()
        };
        let mut pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
        pictures.withhold(None);
        assert_eq!(
            pictures.key_labels().collect::<Vec<_>>(),
            ["E 반전", "R 회전"]
        );
        pictures.withhold(Some(ROTATE_KEY));
        assert_eq!(pictures.key_labels().collect::<Vec<_>>(), ["E 반전"]);
        assert!(!pictures.keys.contains(ROTATE_KEY));
        assert!(pictures.keys.contains(MIRROR_KEY));
    }

    /// 조작 버튼이 그림 안에 있으면 배치도에 그려진 보스와 출입구 표식을 가린다.
    #[test]
    fn key_labels_stay_outside_the_pictures_and_inside_the_window() {
        use gpui::TestAppContext;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.png");
        image::RgbImage::new(600, 600).save(&path).unwrap();
        for (width, height) in [(1280, 720), (1920, 1080)] {
            for count in [1usize, 3] {
                let view = LayoutView {
                    shown: vec![shown(false, Some(1), Orientation::default()); count],
                    next: Vec::new(),
                    next_key: None,
                    changed: true,
                };
                let pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
                assert!(pictures.has_key_row());
                let target = HintTarget {
                    client: PhysicalRect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    guide: None,
                    layout_scale: 70,
                    hint_scale: 100,
                };
                let mut app = TestAppContext::single();
                theme::install_test_theme(&app, "Malgun Gothic", 14);
                let row = app.update(|cx| badge_height(cx.global::<Theme>()));
                let plan = GuideHintWindow::plan(&pictures.sizes(), true, row, target).unwrap();
                let pictures = pictures.preview(plan.factor, plan.gap, |_| {});
                let (_, cx) = app.add_window_view(|_, _| pictures);
                cx.simulate_scale_factor_change(1.);
                cx.simulate_resize(gpui::size(
                    px(plan.rect.width as f32),
                    px(plan.rect.height as f32),
                ));
                cx.run_until_parked();
                let keys = cx.debug_bounds("layout-keys").unwrap();
                let last = ["layout-picture-0", "layout-picture-1", "layout-picture-2"][count - 1];
                let picture = cx.debug_bounds(last).unwrap();
                assert!(picture.bottom() <= keys.top(), "{picture:?} {keys:?}");
                assert!(
                    keys.bottom() <= px(plan.rect.height as f32 + 1.),
                    "{keys:?} {plan:?}"
                );
            }
        }
    }
}
