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

use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};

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
        let mut cache = PICTURES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = cache.iter().position(|entry| entry.path == path)
            && let Some(entry) = cache.remove(index)
            && stamp == Some(entry.stamp)
        {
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
        let mut cache = PICTURES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|entry| entry.path != path);
        let mut bytes = cache
            .iter()
            .map(|entry| entry.picture.bytes())
            .sum::<usize>();
        while cache.len() >= PICTURE_LIMIT || bytes + picture_bytes > PICTURE_BYTES_LIMIT {
            let Some(entry) = cache.pop_front() else {
                break;
            };
            bytes -= entry.picture.bytes();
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

    /// 배치도를 여는 데 쓰는 키는 조작에 쓸 수 없으므로 안내에서도 뺀다.
    fn withhold(&mut self, openers: DigitRow) {
        self.keys = self.keys.without(openers);
    }

    /// 배치도의 표식을 가리지 않게 그림 밖에 둘 단추와 키 안내의 수.
    fn key_count(&self) -> usize {
        usize::from(self.next.key.is_some()) + self.key_labels().count()
    }

    fn key_labels(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        [
            (MIRROR_KEY, "E", "반전"),
            (ROTATE_KEY, "R", "회전"),
            (RESET_KEY, "Q", "처음부터"),
        ]
        .into_iter()
        .filter(|(key, _, _)| self.keys.contains(*key))
        .map(|(_, key, action)| (key, action))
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
    scale: f32,
    border: Pixels,
    inset: Pixels,
}

impl PillMetrics {
    fn new(theme: &Theme, scale: f32) -> Self {
        Self {
            pad_x: theme.px(5., scale),
            pad_y: theme.px(PILL_PAD_Y, scale),
            scale,
            border: theme::border_width(scale),
            inset: theme.px(4., scale),
        }
    }
}

/// 키 배지의 글자는 게임 위 밝은 글자에 쓰는 대비 보정에서 제외한다.
pub(super) fn key_pill_colors(theme: &Theme) -> (Rgba, Rgba) {
    (
        theme.colors.text.alpha(theme.background().a),
        theme.colors.on_accent,
    )
}

fn key_pill(theme: &Theme, metrics: PillMetrics, label: impl Into<SharedString>) -> Div {
    let (background, text) = key_pill_colors(theme);
    div()
        .flex_none()
        .px(metrics.pad_x)
        .py(metrics.pad_y)
        .rounded(theme.radius(theme::Radius::Key, metrics.scale))
        .border(metrics.border)
        .border_color(theme.colors.line_strong)
        .bg(background)
        .text_color(text)
        .child(label.into())
}

const PILL_PAD_Y: f32 = 1.;

const KEY_GAP: f32 = 4.;
const KEY_CELL: f32 = 66.;

struct KeyGrid {
    columns: usize,
    height: u32,
    font_size: u8,
}

/// 그림 폭에 맞는 열 수와 조작 영역의 높이(물리 픽셀). 창 배치와 그리기에 함께 쓴다.
fn key_grid(width: u32, count: usize, font_size: u8) -> KeyGrid {
    // 키와 두 글자, 마지막 칸은 ‘처음부터’까지. 한 칸도 안 들어갈 때만 안내 글자를 줄인다.
    let span = |n: usize| KEY_CELL * n as f32 + 2. * theme::TEXT_SUB + 2. * KEY_GAP;
    let max_font = (width as f32 * theme::FONT_SIZE / span(1)) as u8;
    let font_size = font_size.min(max_font.max(1));
    let fits = |n| width >= theme::whole_px(span(n), font_size);
    let columns = if fits(count) {
        count
    } else if fits(2) {
        2
    } else {
        1
    };
    let rows = count.div_ceil(columns) as u32;
    let height = rows * theme::whole_px(theme::BUTTON_HEIGHT, font_size)
        + (rows + 1) * theme::whole_px(KEY_GAP, font_size);
    KeyGrid {
        columns,
        height,
        font_size,
    }
}

/// 배치도와 이미지 가이드의 그림. 오버레이 불투명도를 따른다.
fn shot(image: &Arc<RenderImage>, theme: &Theme) -> Img {
    img(Arc::clone(image)).opacity(theme.background().a)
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
                        .child(key_pill(theme, metrics, key.to_string())),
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
                            .rounded(theme.radius(theme::Radius::Control, scale))
                            .border(metrics.border)
                            .border_color(theme.colors.line_strong)
                            .w(px(item.size.0 * to_logical))
                            .h(px(item.size.1 * to_logical))
                    }))
            })
            .collect::<Vec<_>>();
        let key_count = self.key_count();
        let key_row = (interactive && key_count != 0).then(|| {
            let width = (f32::from(window.viewport_size().width) * scale).round() as u32;
            let KeyGrid {
                columns,
                height,
                font_size,
            } = key_grid(width, key_count, theme.font_size);
            let theme = &Theme {
                font_size,
                ..theme.clone()
            };
            let next = next_key.map(|key| {
                widgets::button("다음", widgets::ButtonKind::Normal, theme, scale)
                    .flex_row_reverse()
                    .gap(theme.px(KEY_GAP, scale))
                    .child(widgets::key_combo(&key.to_string(), theme, scale))
                    .debug_selector(|| "layout-next-badge".into())
                    .pressable(
                        "layout-next-button",
                        true,
                        cx.listener(move |view, _, _, _| view.act(key)),
                    )
                    .into_any_element()
            });
            let hints = self.key_labels().map(|(key, action)| {
                widgets::hint_pair(
                    &[widgets::HintInput::Key(key)],
                    div()
                        .debug_selector(move || format!("layout-hint:{action}"))
                        .child(action),
                    theme,
                    scale,
                )
                .into_any_element()
            });
            let mut controls = next
                .into_iter()
                .chain(hints)
                .enumerate()
                .map(|(i, control)| {
                    if columns == 2 && key_count > 2 && i % 2 == 0 {
                        div()
                            .flex()
                            .w(theme.px(KEY_CELL + KEY_GAP, scale))
                            .child(control)
                            .into_any_element()
                    } else {
                        control
                    }
                });
            let gap = theme.px(KEY_GAP, scale);
            div()
                .debug_selector(|| "layout-keys".into())
                .flex()
                .flex_col()
                .flex_none()
                .gap(gap)
                .p(gap)
                .h(theme::px(height as f32, scale))
                .rounded(theme.radius(theme::Radius::Control, scale))
                .bg(theme.background())
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.text)
                .children((0..key_count.div_ceil(columns)).map(|_| {
                    div()
                        .flex()
                        .items_center()
                        .gap(gap * 2.)
                        .h(theme.px(theme::BUTTON_HEIGHT, scale))
                        .children(controls.by_ref().take(columns))
                }))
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
    key_count: usize,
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
        keys: Option<(usize, u8)>,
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
        let mut low = 0;
        let mut high = target.client.height;
        let mut height = 0;
        let mut best = None;
        while low < high {
            if let Some(mut plan) = picture_column_rect(
                target.client,
                target.guide,
                layouts,
                percent as f32 / 100.,
                sizes,
                height as f32,
            ) {
                let needed = keys.map_or(0, |(count, size)| {
                    key_grid(plan.rect.width, count, size).height
                });
                if needed == height {
                    return Some(plan);
                }
                // 보통은 필요한 높이로 한 번만 다시 배치한다.
                if needed > height {
                    low = height + 1;
                    height = if needed < high {
                        needed
                    } else {
                        low.midpoint(high)
                    };
                    continue;
                }
                // 그림 폭에 맞춰 안내 글자까지 작아졌다면 남는 높이를 그림에 돌려준다.
                let extra = height - needed;
                plan.rect.height -= extra;
                plan.rect.y = plan.rect.y.saturating_add((extra / 2) as i32);
                best = Some(plan);
            }
            high = height;
            height = low.midpoint(high);
        }
        best
    }

    fn key_rows(cx: &mut AsyncApp, count: usize) -> Option<(usize, u8)> {
        (count != 0).then(|| {
            let size = cx.update(|cx| cx.global::<Theme>().font_sizes().of(OverlayKind::Guide));
            (count, size)
        })
    }

    pub(crate) async fn open(
        cx: &mut AsyncApp,
        mut pictures: GuideHintPictures,
        target: HintTarget,
        openers: DigitRow,
        scale: f32,
        foreground: impl FnOnce() -> bool,
        on_layout_key: impl Fn(u64, u8) + Send + Sync + 'static,
    ) -> anyhow::Result<Option<Self>> {
        pictures.withhold(openers);
        let sizes = pictures.sizes();
        let layouts = pictures.layouts;
        let key_count = pictures.key_count();
        let keys = pictures.keys;
        let files = std::mem::take(&mut pictures.files);
        let key_rows = Self::key_rows(cx, key_count);
        let Some(plan) = Self::plan(&sizes, layouts, key_rows, target) else {
            return Ok(None);
        };
        pictures.factor = plan.factor;
        pictures.gap = plan.gap;
        let window = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::Guide),
            plan.rect,
            scale,
            move |window, _| {
                if layouts {
                    let id = window.window_handle().window_id().as_u64();
                    pictures.on_action = Some(Arc::new(move |key| on_layout_key(id, key)));
                }
                pictures
            },
        )
        .await?;
        let hint = Self {
            window,
            sizes,
            layouts,
            key_count,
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
        let key_rows = Self::key_rows(cx, self.key_count);
        let Some(plan) = Self::plan(&self.sizes, self.layouts, key_rows, target) else {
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
        assert!(GuideHintWindow::plan(&[], false, None, target).is_none());
        assert!(GuideHintWindow::plan(&[], true, None, target).is_none());
        let visible = HintTarget {
            guide: Some(PhysicalRect {
                x: 350,
                width: 100,
                ..client
            }),
            ..target
        };
        for (layouts, width) in [(true, 60), (false, 80)] {
            let plan = GuideHintWindow::plan(&[(180., 180., 0)], layouts, None, visible).unwrap();
            assert_eq!(plan.rect.width, width);
        }
        let hidden_guide = HintTarget {
            guide: None,
            ..target
        };
        assert!(GuideHintWindow::plan(&[(100., 100., 0)], false, None, hidden_guide).is_none());
        assert!(GuideHintWindow::plan(&[(100., 100., 0)], true, None, hidden_guide).is_some());
    }

    #[test]
    fn picture_load_failure_omits_the_path_from_the_error_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-dir-xyz/secret-picture.png");
        let Err(error) = GuideHintPictures::hint(&path) else {
            panic!("그림이 없어야 합니다");
        };
        let text = format!("{error:#}");
        assert_eq!(text, "이미지 가이드 읽기 실패 (NotFound)");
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
                key_count: pictures.key_count(),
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
                let plan = GuideHintWindow::plan(&pictures.sizes(), true, None, target).unwrap();
                let badged = GuideHintWindow::plan(
                    &pictures.sizes(),
                    true,
                    Some((pictures.key_count(), 14)),
                    target,
                )
                .unwrap();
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
            let keys = Some((pictures.key_count(), font_size));
            let plan = GuideHintWindow::plan(&pictures.sizes(), true, keys, target).unwrap();
            let pictures = pictures.preview(plan.factor, plan.gap, |_| {});
            let mut app = TestAppContext::single();
            theme::install_test_theme(&app, "Malgun Gothic", font_size);
            let (_, mut cx) = app.add_window_view(|_, _| pictures);
            cx.simulate_scale_factor_change(1.);
            cx.simulate_resize(gpui::size(
                gpui::px(plan.rect.width as f32),
                gpui::px(plan.rect.height as f32),
            ));
            cx.run_until_parked_with_frame();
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
        let (_, mut cx) = app.add_window_view(|_, _| pictures);
        cx.run_until_parked_with_frame();
        let alphas: Vec<f32> = cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .filter(|quad| quad.border_widths.top.as_f32() > 0.)
                .map(|quad| quad.border_color.a)
                .collect()
        });
        let border = cx.update(|_, cx| cx.global::<Theme>().colors.line_strong);
        assert!(!alphas.is_empty());
        assert!(alphas.iter().all(|&a| a == border.a * 0.5), "{alphas:?}");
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
        let (_, mut cx) = app.add_window_view(|_, _| pictures);
        let modifiers = Modifiers::default();
        let next_clues = cx.debug_bounds("layout-next").unwrap();
        let second_row = point(gpui::px(3.), next_clues.bottom() - gpui::px(2.));
        cx.simulate_click(second_row, modifiers);
        assert_eq!(*actions.lock().unwrap(), [3]);
    }

    #[test]
    fn rotated_layout_keeps_keycaps_and_only_pages_on_next() {
        use gpui::{Modifiers, TestAppContext};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clue.png");
        image::RgbImage::new(600, 600).save(&path).unwrap();
        // 단서를 고르기 전에 회전하면 다음 쪽과 처음부터가 함께 보인다.
        let view = LayoutView {
            shown: vec![
                shown(false, Some(1), Orientation::default()),
                shown(false, Some(2), Orientation::default()),
                shown(true, None, Orientation::default()),
            ],
            next: vec![shown(false, None, Orientation::default()); 2],
            next_key: Some(3),
            changed: true,
        };
        let pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
        let target = HintTarget {
            client: PhysicalRect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            guide: None,
            layout_scale: 50,
            hint_scale: 100,
        };
        let sizes = pictures.sizes();
        let large = GuideHintWindow::plan(
            &sizes,
            true,
            Some((pictures.key_count(), 48)),
            HintTarget {
                layout_scale: 100,
                ..target
            },
        )
        .unwrap();
        let keys = key_grid(large.rect.width, pictures.key_count(), 48);
        let shown = sizes.iter().map(|size| size.1).sum::<f32>() * large.factor
            + large.gap * sizes.len() as f32
            + keys.height as f32;
        assert_eq!(large.rect.height, shown.round() as u32, "{large:?}");
        assert!(large.rect.width > 160, "{large:?}");

        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, "Malgun Gothic", 14);
        let row = Some((pictures.key_count(), 14));
        let plan = GuideHintWindow::plan(&pictures.sizes(), true, row, target).unwrap();
        assert_eq!(plan.rect.width, 200);
        let actions = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&actions);
        let pictures = pictures.preview(plan.factor, plan.gap, move |key| {
            received.lock().unwrap().push(key)
        });
        let (_, mut cx) = app.add_window_view(|_, _| pictures);
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(px(200.), px(plan.rect.height as f32)));
        cx.run_until_parked_with_frame();

        let keys = cx.debug_bounds("layout-keys").unwrap();
        let page = cx.debug_bounds("layout-next-badge").unwrap();
        let thumbs = cx.debug_bounds("layout-next").unwrap();
        assert!(cx.debug_bounds("layout-picture-2").unwrap().bottom() <= keys.top());
        assert!(keys.bottom() <= thumbs.top());
        assert!(thumbs.bottom() <= px(plan.rect.height as f32 + 1.));
        assert_eq!(
            cx.debug_bounds("keycap:E:E").unwrap().left(),
            cx.debug_bounds("keycap:Q:Q").unwrap().left(),
        );
        for id in [
            "keycap:E:E",
            "layout-hint:반전",
            "keycap:R:R",
            "layout-hint:회전",
            "keycap:Q:Q",
            "layout-hint:처음부터",
        ] {
            let hint = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
            assert!(
                hint.left() >= px(0.) && hint.right() <= px(200.),
                "{id}: {hint:?}"
            );
            assert!(
                hint.top() >= keys.top() && hint.bottom() <= keys.bottom(),
                "{id}: {hint:?}"
            );
            assert!(!page.intersects(&hint));
            cx.simulate_click(hint.center(), Modifiers::default());
        }
        assert!(actions.lock().unwrap().is_empty());
        cx.simulate_click(page.center(), Modifiers::default());
        assert_eq!(*actions.lock().unwrap(), [3]);

        cx.simulate_resize(gpui::size(px(300.), px(plan.rect.height as f32)));
        cx.run_until_parked_with_frame();
        let page = cx.debug_bounds("layout-next-badge").unwrap();
        let reset = cx.debug_bounds("layout-hint:처음부터").unwrap();
        assert!(page.top() <= reset.top() && reset.bottom() <= page.bottom());
        assert!(reset.right() <= px(300.));

        // 한 줄에 한 동작만 남아도 가장 긴 설명과 다음 버튼이 잘리지 않는다.
        for (width, font_size) in [(200., 48), (76., 14)] {
            cx.update(|_, cx| cx.global_mut::<Theme>().font_size = font_size);
            cx.simulate_resize(gpui::size(px(width), px(1080.)));
            cx.run_until_parked_with_frame();
            let keys = cx.debug_bounds("layout-keys").unwrap();
            let page = cx.debug_bounds("layout-next-badge").unwrap();
            let reset = cx.debug_bounds("layout-hint:처음부터").unwrap();
            assert!(reset.right() <= px(width), "{width} {font_size}: {reset:?}");
            assert!(page.right() <= px(width) && page.bottom() <= reset.top());
            assert!(reset.bottom() <= keys.bottom());
            assert!(keys.bottom() <= cx.debug_bounds("layout-next").unwrap().top());
        }
        assert!(cx.debug_bounds("keycap:3:3").is_some());
    }

    #[test]
    fn keys_that_open_a_layout_are_not_offered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("z 1.png");
        image::RgbImage::new(4, 2).save(&path).unwrap();
        let view = LayoutView {
            shown: vec![shown(false, None, Orientation::default())],
            ..Default::default()
        };
        let mut pictures = GuideHintPictures::layouts(&request(&path, view)).unwrap();
        pictures.withhold(DigitRow::default());
        assert_eq!(
            pictures.key_labels().collect::<Vec<_>>(),
            [("E", "반전"), ("R", "회전")]
        );
        pictures.withhold(DigitRow::from_iter([ROTATE_KEY]));
        assert_eq!(pictures.key_labels().collect::<Vec<_>>(), [("E", "반전")]);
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
                assert_eq!(pictures.key_count(), 3);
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
                let row = Some((pictures.key_count(), 14));
                let plan = GuideHintWindow::plan(&pictures.sizes(), true, row, target).unwrap();
                let pictures = pictures.preview(plan.factor, plan.gap, |_| {});
                let (_, mut cx) = app.add_window_view(|_, _| pictures);
                cx.simulate_scale_factor_change(1.);
                cx.simulate_resize(gpui::size(
                    px(plan.rect.width as f32),
                    px(plan.rect.height as f32),
                ));
                cx.run_until_parked_with_frame();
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
