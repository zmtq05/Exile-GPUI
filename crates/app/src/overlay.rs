use std::{cell::Cell, rc::Rc};

use crate::ui::{
    startup_window::{StartupInput, StartupWindow},
    theme::{self, Theme},
};
use anyhow::{Result, bail};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize, clamp_into, to_logical},
    input::scene::{Surface, SurfaceKind},
    settings::OverlayKind,
    tree::layout::{Bounds as TreeBounds, fit as tree_fit},
};
use exile_platform::window::{self, WindowMode};
use exile_platform::{Hwnd, capture};
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, Render, Subscription,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowId,
    WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

thread_local! {
    static FLUSH_SCHEDULED: Cell<bool> = const { Cell::new(false) };
}

pub fn guide_rect(
    client: PhysicalRect,
    saved: Option<PhysicalRect>,
    PhysicalSize {
        width: content_width,
        height: content_height,
    }: PhysicalSize,
    font_size: u8,
) -> PhysicalRect {
    let top = i64::from(client.y);
    let bottom = top + i64::from(client.height);
    let default_width = theme::ceil_px(440, font_size);
    let width = if content_width == 0 {
        default_width
    } else {
        content_width
    }
    .min(client.width);
    let center = i64::from(client.x) + i64::from(client.width) / 2;
    let x = match saved {
        None => center - i64::from(width) / 2,
        Some(r) if i64::from(r.center().x) >= center => {
            i64::from(r.x) + i64::from(r.width) - i64::from(width)
        }
        Some(r) => i64::from(r.x),
    };
    let anchor = saved
        .map(|r| i64::from(r.y) + i64::from(r.height))
        .filter(|&anchor| anchor > top)
        .unwrap_or(bottom - (i64::from(client.height) + 25) / 50)
        .min(bottom);
    let height = content_height.min(client.height);
    PhysicalRect {
        x: x.clamp(
            i64::from(client.x),
            i64::from(client.x) + i64::from(client.width - width),
        )
        .min(i64::from(i32::MAX)) as i32,
        y: (anchor - i64::from(height))
            .max(top)
            .min(i64::from(i32::MAX)) as i32,
        width,
        height,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LayoutPlan {
    pub(crate) rect: PhysicalRect,
    pub(crate) factor: f32,
    pub(crate) gap: f32,
}

pub(crate) fn picture_column_rect(
    client: PhysicalRect,
    guide: Option<PhysicalRect>,
    layouts: bool,
    scale: f32,
    sizes: &[(f32, f32, usize)],
    badge_height: f32,
) -> Option<LayoutPlan> {
    let margin = i64::from(client.height / 200);
    let gap = margin as f32;
    // `badge_height`는 그림 배율을 따르지 않는 번호 줄이다. 0이면 줄이 없다.
    let badge_gap = if badge_height > 0. { gap } else { 0. };
    let gaps = gap * sizes.len().saturating_sub(1) as f32 + badge_gap;
    let total_height = sizes.iter().map(|size| size.1).sum::<f32>();
    if total_height <= 0. {
        return None;
    }
    let left = i64::from(client.x);
    let right = left + i64::from(client.width);
    let top = i64::from(client.y);
    let bottom = top + i64::from(client.height);
    let band = i64::from(client.width) * 3 / 10;
    let guide_left = guide.is_some_and(|guide| {
        i64::from(guide.center().x) < left + i64::from(client.width / 2) - band / 2
    });
    let on_left = layouts != guide_left;
    let (band_start, band_end) = if on_left {
        (left, left + band)
    } else {
        (right - band, right)
    };
    let (span_top, span_bottom) = guide
        .filter(|guide| {
            let guide_x = i64::from(guide.x);
            guide_x < band_end && guide_x + i64::from(guide.width) > band_start
        })
        .map_or((top, bottom), |guide| {
            let guide_top = i64::from(guide.y).clamp(top, bottom);
            let guide_bottom = (i64::from(guide.y) + i64::from(guide.height)).clamp(top, bottom);
            if guide_top - top >= bottom - guide_bottom {
                (top, guide_top)
            } else {
                (guide_bottom, bottom)
            }
        });
    let room_height = (span_bottom - span_top - 2 * margin) as f32;
    let room_width = (band - margin) as f32;
    let mut factor = (client.height as f32 / 1080. * scale)
        .min((room_height - gaps - badge_height) / total_height);
    let row_gap = |thumbnails: usize| gap * thumbnails.saturating_sub(1) as f32;
    for &(width, _, thumbnails) in sizes {
        factor = factor.min((room_width - row_gap(thumbnails)) / width);
    }
    let width = sizes
        .iter()
        .map(|&(width, _, thumbnails)| {
            let scaled = width * factor;
            if thumbnails == 0 {
                scaled.round()
            } else {
                scaled.ceil() + row_gap(thumbnails)
            }
        })
        .fold(0., f32::max)
        .min(room_width);
    let height = (total_height * factor + gaps + badge_height).round();
    if factor <= 0. || width < 1. || height < 1. {
        log::debug!(
            "그림 {}장을 둘 자리가 없습니다: 게임 창 {}×{}",
            sizes.len(),
            client.width,
            client.height
        );
        return None;
    }
    let x = if on_left {
        left + margin
    } else {
        right - margin - width as i64
    };
    let y = span_top + (span_bottom - span_top - height as i64) / 2;
    Some(LayoutPlan {
        rect: PhysicalRect {
            x: x as i32,
            y: y as i32,
            width: width as u32,
            height: height as u32,
        },
        factor,
        gap,
    })
}

/// 젬 링크·지도 정보 창을 커서 아래 좌우 중 게임 창 중앙에 가까운 쪽에 우선 배치한다.
/// 아래쪽 경계에 밀려 커서를 덮으면 간격을 확보할 수 있을 때만 커서 위로 옮긴다.
/// 커서를 얻지 못하면 게임 창 가운데에 둔다.
pub fn item_tooltip_rect(
    client: PhysicalRect,
    font_size: u8,
    content_height: u32,
    cursor: Option<PhysicalPoint>,
) -> PhysicalRect {
    const GAP: i32 = 16;
    let width = theme::ceil_px(400, font_size).min(client.width);
    if let Some(cursor) = cursor {
        let at = |x: i32| {
            clamp_into(
                PhysicalRect {
                    x,
                    y: cursor.y.saturating_add(GAP),
                    width,
                    height: content_height,
                },
                client,
            )
        };
        let right = at(cursor.x.saturating_add(GAP));
        let left = at(cursor.x.saturating_sub(GAP).saturating_sub_unsigned(width));
        let cursor_x = i64::from(cursor.x);
        let right_clear = i64::from(right.x) >= cursor_x + i64::from(GAP);
        let left_clear = i64::from(left.x) + i64::from(left.width) <= cursor_x - i64::from(GAP);
        let prefer_left = cursor_x - i64::from(client.x) >= i64::from(client.width / 2);
        let (preferred, preferred_clear, other, other_clear) = if prefer_left {
            (left, left_clear, right, right_clear)
        } else {
            (right, right_clear, left, left_clear)
        };
        let mut rect = if !preferred_clear && other_clear {
            other
        } else {
            preferred
        };
        let above = i64::from(cursor.y) - i64::from(GAP) - i64::from(rect.height);
        if rect.contains(cursor) && above >= i64::from(client.y) {
            rect.y = above as i32;
        }
        return rect;
    }
    let height = content_height.min(client.height);
    PhysicalRect {
        x: client.x.saturating_add_unsigned((client.width - width) / 2),
        y: client
            .y
            .saturating_add_unsigned((client.height - height) / 2),
        width,
        height,
    }
}

pub(crate) fn gem_cut_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let height = u64::from(client.height);
    let edge = i64::from(client.width / 2) - (height * 535).div_ceil(1000) as i64;
    let width = theme::ceil_px(360, font_size).min(client.width);
    let top = (height * 9 / 80) as u32;
    PhysicalRect {
        x: client
            .x
            .saturating_add_unsigned((edge - i64::from(width)).max(0) as u32),
        y: client.y.saturating_add_unsigned(top),
        width,
        height: theme::ceil_px(440, font_size).min(client.height - top),
    }
}

pub(crate) fn tree_drag_rect(
    rect: PhysicalRect,
    start: PhysicalPoint,
    cursor: PhysicalPoint,
) -> PhysicalRect {
    let offset = |origin, start, cursor| {
        (i64::from(origin) + i64::from(cursor) - i64::from(start))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    PhysicalRect {
        x: offset(rect.x, start.x, cursor.x),
        y: offset(rect.y, start.y, cursor.y),
        ..rect
    }
}

const TREE_HEADER_HEIGHT: u32 = 26;
pub(crate) const TREE_CANVAS_MARGIN: f32 = 2.0;

pub(crate) fn tree_header_rect(
    client: PhysicalRect,
    content_width: u32,
    font_size: u8,
) -> PhysicalRect {
    let width = content_width.min(client.width);
    let offset = i64::from((client.width - width) / 2);
    PhysicalRect {
        x: (i64::from(client.x) + offset).min(i64::from(i32::MAX)) as i32,
        y: client.y,
        width,
        height: tree_header_height(font_size),
    }
}

pub(crate) fn tree_header_height(font_size: u8) -> u32 {
    theme::ceil_px(TREE_HEADER_HEIGHT, font_size)
}

pub(crate) fn tree_physical_scale(client_height: u32, tree_scale: u8) -> f32 {
    (client_height as f32 / 10_000.0) * (f32::from(tree_scale) / 100.0)
}

pub(crate) fn tree_canvas_transform(
    bounds: TreeBounds,
    width: f32,
    height: f32,
    margin: f32,
    desired_scale: Option<f32>,
) -> (f32, f32, f32) {
    let fitted = tree_fit(bounds, width, height, margin);
    let scale = match desired_scale {
        Some(desired) if desired > 0.0 => desired.min(fitted.scale),
        _ => fitted.scale,
    };
    let span_x = bounds.max_x - bounds.min_x;
    let span_y = bounds.max_y - bounds.min_y;
    let offset_x = (width - span_x * scale) * 0.5 - bounds.min_x * scale;
    let offset_y = (height - span_y * scale) * 0.5 - bounds.min_y * scale;
    (scale, offset_x, offset_y)
}

pub(crate) fn tree_window_size(bounds: Option<TreeBounds>, phys_scale: f32) -> (u32, u32) {
    let Some(bounds) = bounds.filter(|_| phys_scale > 0.0) else {
        return (1024, 768);
    };
    let span_x = (bounds.max_x - bounds.min_x).max(0.0);
    let span_y = (bounds.max_y - bounds.min_y).max(0.0);
    let pad = TREE_CANVAS_MARGIN * 2.0;
    let width = ((span_x * phys_scale + pad).ceil() as u32).max(1);
    let height = ((span_y * phys_scale + pad).ceil() as u32).max(1);
    // Win32의 너비·높이는 부호 있는 정수다.
    let max = i32::MAX as u32;
    (width.min(max), height.min(max))
}

pub(crate) fn tree_rect_for_size(
    client: PhysicalRect,
    saved: Option<PhysicalRect>,
    (width, height): (u32, u32),
) -> PhysicalRect {
    let centered = |origin, available, size| {
        let offset = (i64::from(available) - i64::from(size)) / 2;
        (i64::from(origin) + offset).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    match saved {
        Some(saved) => PhysicalRect {
            x: saved.x,
            y: saved.y,
            width,
            height,
        },
        None => PhysicalRect {
            x: centered(client.x, client.width, width),
            y: centered(client.y, client.height, height),
            width,
            height,
        },
    }
}

pub(crate) fn tree_anchor_screen(
    rect: PhysicalRect,
    bounds: TreeBounds,
    phys_scale: f32,
    (ax, ay): (f32, f32),
) -> (f32, f32) {
    let (scale, ox, oy) = tree_canvas_transform(
        bounds,
        rect.width as f32,
        rect.height as f32,
        TREE_CANVAS_MARGIN,
        Some(phys_scale),
    );
    // 배율을 왕복해도 반 픽셀 오차가 쌓이지 않도록 tree_rect_for_anchor와 같이 창 안의 시작점을 먼저 반올림한다.
    (
        rect.x as f32 + (ox + ax * scale).round(),
        rect.y as f32 + (oy + ay * scale).round(),
    )
}

pub(crate) fn tree_rect_for_anchor(
    bounds: TreeBounds,
    phys_scale: f32,
    (ax, ay): (f32, f32),
    (sx, sy): (f32, f32),
) -> PhysicalRect {
    let (width, height) = tree_window_size(Some(bounds), phys_scale);
    let (scale, ox, oy) = tree_canvas_transform(
        bounds,
        width as f32,
        height as f32,
        TREE_CANVAS_MARGIN,
        Some(phys_scale),
    );
    let x = (sx - (ox + ax * scale).round()).clamp(i32::MIN as f32, i32::MAX as f32) as i32;
    let y = (sy - (oy + ay * scale).round()).clamp(i32::MIN as f32, i32::MAX as f32) as i32;
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

/// 설정 창의 첫 자리는 작업 영역 가로 중앙·세로 1/8이다. 이후에는 현재 왼쪽 위를 유지한다.
pub fn settings_rect(
    work: PhysicalRect,
    (width, height): (u32, u32),
    current: Option<PhysicalRect>,
) -> PhysicalRect {
    let width = width.min(work.width);
    let height = height.min(work.height);
    let (x, y) = current.map_or_else(
        || {
            (
                work.x.saturating_add(((work.width - width) / 2) as i32),
                work.y.saturating_add((work.height / 8) as i32),
            )
        },
        |rect| (rect.x, rect.y),
    );
    clamp_into(
        PhysicalRect {
            x,
            y,
            width,
            height,
        },
        work,
    )
}

fn hwnd_of(window: &Window) -> Result<Hwnd> {
    let raw = HasWindowHandle::window_handle(window)?.as_raw();
    let RawWindowHandle::Win32(handle) = raw else {
        bail!("not a Win32 window handle: {raw:?}");
    };
    Ok(Hwnd(handle.hwnd.get()))
}

/// 창 루트에 적용할 테마. 오버레이는 종류별 글자 크기·불투명도를, 설정·시작·보정 창 등은 전역 테마를 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowTheme {
    Global,
    Overlay(OverlayKind),
}

impl WindowTheme {
    fn resolve(self, global: &Theme) -> Theme {
        match self {
            Self::Global => global.clone(),
            Self::Overlay(kind) => global.for_overlay(kind),
        }
    }
}

/// 모든 창의 루트에서 테마 글꼴·글자 크기·줄 높이·글자색을 한 번에 적용하는 래퍼.
pub struct OverlayRoot<V: 'static> {
    theme: WindowTheme,
    view: Entity<V>,
    _theme_subscription: Subscription,
}

impl<V: 'static + Render> OverlayRoot<V> {
    pub fn new(theme: WindowTheme, view: Entity<V>, cx: &mut Context<Self>) -> Self {
        Self {
            theme,
            view,
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
        }
    }

    pub fn view(&self) -> &Entity<V> {
        &self.view
    }
}

impl<V: 'static + Render> Render for OverlayRoot<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme.resolve(cx.global::<Theme>());
        let scale = window.scale_factor();
        div()
            .size_full()
            .font(theme.font())
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(theme::LINE_HEIGHT, scale))
            .text_color(theme.colors.text)
            .child(self.view.clone())
    }
}

/// `OverlayRoot<V>`로 감싼 GPUI 창 핸들. 호출부는 안쪽 뷰 `V`에 직접 접근한다.
pub struct OverlayHandle<V: 'static>(WindowHandle<OverlayRoot<V>>);

impl<V: 'static> Clone for OverlayHandle<V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V: 'static> Copy for OverlayHandle<V> {}

impl<V: 'static> From<OverlayHandle<V>> for AnyWindowHandle {
    fn from(handle: OverlayHandle<V>) -> Self {
        handle.0.into()
    }
}

impl<V: 'static> std::ops::Deref for OverlayHandle<V> {
    type Target = AnyWindowHandle;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<V: 'static + Render> OverlayHandle<V> {
    pub fn window_id(&self) -> WindowId {
        self.0.window_id()
    }

    pub fn update<C: gpui::AppContext, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut V, &mut Window, &mut Context<V>) -> R,
    ) -> Result<R> {
        self.0.update(cx, |root, window, cx| {
            root.view.update(cx, |view, cx| update(view, window, cx))
        })
    }

    pub fn read_with<C: gpui::AppContext, R>(
        &self,
        cx: &C,
        read: impl FnOnce(&V, &App) -> R,
    ) -> Result<R> {
        self.0
            .read_with(cx, |root, cx| root.view.read_with(cx, read))
    }

    #[cfg(test)]
    pub(crate) fn root<C: gpui::AppContext>(&self, cx: &mut C) -> Result<Entity<V>> {
        self.0.read_with(cx, |root, _| root.view.clone())
    }

    #[cfg(test)]
    pub(crate) fn entity(&self, cx: &App) -> Result<Entity<V>> {
        self.0.entity(cx).map(|root| root.read(cx).view.clone())
    }
}

/// GPUI 창과 그 네이티브 핸들. 닫을 때는 `close`만 쓴다. 그래야 `platform`의 미룬 배치도 함께 지운다.
/// 값을 버려도 창은 닫히지 않는다(고정 패널은 앱이 끝날 때까지 산다).
pub struct OverlayWindow<V: 'static> {
    handle: OverlayHandle<V>,
    hwnd: Hwnd,
}

/// GPUI 시험 창에 붙일 진짜 Win32 창. 숨긴 채 만들고 범위를 벗어나면 닫는다.
#[cfg(all(test, windows))]
pub(crate) struct TestHwnd(windows::Win32::Foundation::HWND);

#[cfg(all(test, windows))]
impl TestHwnd {
    pub(crate) fn hidden() -> Self {
        use windows::{
            Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP},
            core::w,
        };
        // SAFETY: 시스템 클래스 STATIC으로 만들고, 넘기는 문자열은 정적이다.
        let native = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        assert!(!native.is_invalid());
        Self(native)
    }

    pub(crate) fn hwnd(&self) -> Hwnd {
        Hwnd(self.0.0 as isize)
    }

    pub(crate) fn is_visible(&self) -> bool {
        // SAFETY: 이 스레드가 만든 창이고 아직 파괴하지 않았다.
        unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.0) }.as_bool()
    }

    /// 화면에서 실제로 `front`의 뒤에 있는지.
    pub(crate) fn is_behind(&self, front: &Self) -> bool {
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumThreadWindows, GetWindowThreadProcessId,
        };
        use windows::core::BOOL;

        unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> BOOL {
            // SAFETY: 열거가 끝날 때까지 이 콜백만 호출자가 넘긴 벡터에 접근한다.
            let order = unsafe { &mut *(param.0 as *mut Vec<HWND>) };
            order.push(hwnd);
            true.into()
        }

        let mut order = Vec::<HWND>::new();
        let param = LPARAM((&raw mut order) as isize);
        // SAFETY: self가 소유한 창과 order는 동기 호출이 끝날 때까지 살아 있다.
        unsafe {
            let thread = GetWindowThreadProcessId(self.0, None);
            assert!(EnumThreadWindows(thread, Some(collect), param).as_bool());
        }
        let position = |hwnd| {
            order
                .iter()
                .position(|&window| window == hwnd)
                .expect("시험 창이 목록에 없다")
        };
        position(self.0) > position(front.0)
    }
}

#[cfg(all(test, windows))]
impl Drop for TestHwnd {
    fn drop(&mut self) {
        window::forget(self.hwnd());
        // SAFETY: 이 스레드가 만든 창을 한 번만 닫는다.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0) };
    }
}

impl<V: 'static + Render> OverlayWindow<V> {
    #[cfg(test)]
    pub(crate) fn test_window(cx: &mut gpui::TestAppContext, theme: WindowTheme, view: V) -> Self {
        let handle = cx.add_window(move |_, cx| {
            let view = cx.new(|_| view);
            OverlayRoot::new(theme, view, cx)
        });
        Self {
            handle: OverlayHandle(handle),
            hwnd: Hwnd(0),
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn with_test_hwnd(self, hwnd: Hwnd) -> Self {
        Self { hwnd, ..self }
    }

    #[cfg(test)]
    pub(crate) fn open_test_window(
        app: &gpui::TestAppContext,
        theme: WindowTheme,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> Result<Self> {
        let handle = app
            .application_handle()
            .open_window(Default::default(), |window, cx| {
                let view = cx.new(|cx| build(window, cx));
                cx.new(|cx| OverlayRoot::new(theme, view, cx))
            })?;
        Ok(Self {
            handle: OverlayHandle(handle),
            hwnd: Hwnd(0),
        })
    }

    #[cfg(test)]
    #[expect(clippy::disallowed_methods, reason = "시험 플랫폼에는 HWND가 없다")]
    pub(crate) async fn open_async_test_window(
        cx: &mut AsyncApp,
        theme: WindowTheme,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    ) -> Result<Self> {
        let handle = cx
            .open_window(Default::default(), move |window, cx| {
                let view = cx.new(|cx| build(window, cx));
                cx.new(|cx| OverlayRoot::new(theme, view, cx))
            })
            .await?;
        Ok(Self {
            handle: OverlayHandle(handle),
            hwnd: Hwnd(0),
        })
    }

    pub(crate) fn adopt(
        self,
        cx: &mut AsyncApp,
        mode: WindowMode,
        kind: Option<SurfaceKind>,
    ) -> Result<Self> {
        if let Err(error) = adopt_overlay(self.hwnd, mode, kind) {
            self.close(cx);
            return Err(error);
        }
        Ok(self)
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        window::surface(self.hwnd)
    }

    pub fn handle(&self) -> OverlayHandle<V> {
        self.handle
    }

    pub fn hwnd(&self) -> Hwnd {
        self.hwnd
    }

    pub fn close<C: gpui::AppContext>(self, cx: &mut C) {
        close_window(cx, &self.handle.0, Some(self.hwnd));
    }
}

/// `overlay_check`용 창을 열고 물리 픽셀 좌표에 배치한다.
pub async fn open_overlay<V: 'static + Render>(
    cx: &mut AsyncApp,
    mode: WindowMode,
    rect: PhysicalRect,
    scale: f32,
    show: bool,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Result<OverlayWindow<V>> {
    let opened = open_hidden_overlay(cx, WindowTheme::Global, rect, scale, build).await?;
    let opened = opened.adopt(cx, mode, None)?;
    let hwnd = opened.hwnd();
    place_overlay_and_measure(hwnd, rect);
    if show && let Err(error) = window::try_show(hwnd) {
        opened.close(cx);
        return Err(error.into());
    }
    Ok(opened)
}

pub(crate) async fn open_hidden_overlay<V: 'static + Render>(
    cx: &mut AsyncApp,
    theme: WindowTheme,
    rect: PhysicalRect,
    scale: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Result<OverlayWindow<V>> {
    let (opened, ()) = open_hidden_overlay_with(cx, theme, rect, scale, move |window, cx| {
        (build(window, cx), ())
    })
    .await?;
    Ok(opened)
}

pub(crate) async fn open_hidden_overlay_with<V: 'static + Render, T: 'static>(
    cx: &mut AsyncApp,
    theme: WindowTheme,
    rect: PhysicalRect,
    scale: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> (V, T) + 'static,
) -> Result<(OverlayWindow<V>, T)> {
    open_hidden(cx, theme, overlay_options(rect, scale), build).await
}

pub(crate) async fn open_subscribed<V, E>(
    cx: &mut AsyncApp,
    kind: OverlayKind,
    surface: SurfaceKind,
    scale: f32,
    rect: impl FnOnce(u8) -> PhysicalRect,
    build: impl FnOnce(&mut Context<V>) -> V + 'static,
    mut on_event: impl FnMut(gpui::WindowId, &E) + 'static,
) -> Result<(OverlayWindow<V>, gpui::Subscription, u8)>
where
    V: 'static + Render + gpui::EventEmitter<E>,
    E: 'static,
{
    let font_size = cx.read_app(|cx| cx.global::<Theme>().font_sizes().of(kind));
    let (opened, subscription) = open_hidden_overlay_with(
        cx,
        WindowTheme::Overlay(kind),
        rect(font_size),
        scale,
        move |window, cx| {
            let id = Window::window_handle(window).window_id();
            let subscription =
                cx.subscribe(&cx.entity(), move |_, _, event, _| on_event(id, event));
            (build(cx), subscription)
        },
    )
    .await?;
    let opened = opened.adopt(cx, WindowMode::Interactive, Some(surface))?;
    Ok((opened, subscription, font_size))
}

pub(crate) async fn open_settings_window<V: 'static + Render>(
    cx: &mut AsyncApp,
    rect: PhysicalRect,
    scale: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Result<OverlayWindow<V>> {
    let (opened, ()) = open_hidden(
        cx,
        WindowTheme::Global,
        settings_options(rect, scale),
        move |window, cx| (build(window, cx), ()),
    )
    .await?;
    Ok(opened)
}

/// DPI 반올림으로 요청과 몇 픽셀 다른 것은 받아들이고, 창 전체가 작업 영역 안에 있는지만 본다.
fn check_startup_placement(measured: Option<PhysicalRect>, area: PhysicalRect) -> Result<()> {
    anyhow::ensure!(
        measured.is_some_and(|rect| clamp_into(rect, area) == rect),
        "시작 창을 작업 영역 안에 배치하지 못했습니다"
    );
    Ok(())
}

fn overlay_options(rect: PhysicalRect, scale: f32) -> WindowOptions {
    WindowOptions {
        kind: WindowKind::PopUp,
        focus: false,
        titlebar: None,
        ..hidden_options(rect, scale)
    }
}

fn settings_options(rect: PhysicalRect, scale: f32) -> WindowOptions {
    WindowOptions {
        // WindowKind::Normal exposes the Windows taskbar over borderless fullscreen PoE (owner report 2026-11-26).
        kind: WindowKind::PopUp,
        is_movable: true,
        titlebar: Some(TitlebarOptions {
            title: Some(crate::copy::feature::SETTINGS.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        ..hidden_options(rect, scale)
    }
}

fn hidden_options(rect: PhysicalRect, scale: f32) -> WindowOptions {
    let logical = to_logical(rect, scale);
    WindowOptions {
        show: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(logical.x), px(logical.y)),
            size: size(px(logical.width), px(logical.height)),
        })),
        ..Default::default()
    }
}

/// 본 UI보다 먼저 뜨는 창. 다른 오버레이처럼 게임 전경과 작업 표시줄을 건드리지 않고 게임 위에 보인다.
/// 닫기는 입력으로만 전하고 창은 그대로 둔다. 시작 흐름이 이 창의 입력을 기다리므로, 보이지 못하면
/// 창을 닫고 오류를 돌려준다. `near`는 같은 모니터에 띄울 게임 창이다.
pub(crate) async fn open_startup_window(
    cx: &mut AsyncApp,
    view: StartupWindow,
    inputs: async_channel::Sender<StartupInput>,
    near: Option<Hwnd>,
) -> Result<OverlayWindow<StartupWindow>> {
    let (area, scale) = window::settings_work_area(near)?;
    let PhysicalSize { width, height } =
        StartupWindow::physical_size(cx.update(|cx| cx.global::<Theme>().font_size));
    let rect = clamp_into(
        PhysicalRect {
            x: area.x + (area.width.saturating_sub(width) / 2) as i32,
            y: area.y + (area.height / 8) as i32,
            width,
            height,
        },
        area,
    );
    let opened = open_hidden_overlay(cx, WindowTheme::Global, rect, scale, move |window, cx| {
        window.on_window_should_close(cx, move |_, _| {
            let _ = inputs.try_send(StartupInput::Close);
            false
        });
        view
    })
    .await?;
    let hwnd = opened.hwnd();
    let shown = adopt_overlay(hwnd, WindowMode::Interactive, None).and_then(|()| {
        check_startup_placement(place_overlay_and_measure(hwnd, rect), area)?;
        Ok(window::try_show(hwnd)?)
    });
    if let Err(error) = shown {
        opened.close(cx);
        return Err(error);
    }
    Ok(opened)
}

#[expect(
    clippy::disallowed_methods,
    reason = "유일한 창 생성 진입점: 숨김 PopUp 정책과 루트 글꼴을 한 곳에서 강제한다"
)]
async fn open_hidden<V: 'static + Render, T: 'static>(
    cx: &mut AsyncApp,
    theme: WindowTheme,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> (V, T) + 'static,
) -> Result<(OverlayWindow<V>, T)> {
    let result = Rc::new(Cell::new(None));
    let built = Rc::clone(&result);
    let handle = cx
        .open_window(options, move |window, cx| {
            let hwnd = hwnd_of(window);
            let view = cx.new(|cx| {
                let (view, extra) = build(window, cx);
                built.set(Some((hwnd, extra)));
                view
            });
            cx.new(|cx| OverlayRoot::new(theme, view, cx))
        })
        .await?;
    let Some((hwnd, extra)) = result.take() else {
        close_window(cx, &handle, None);
        return Err(anyhow::anyhow!("GPUI 창 루트를 만들지 못했습니다"));
    };
    let hwnd = hwnd.inspect_err(|_| close_window(cx, &handle, None))?;

    // GPUI applies the initial rect only on its activation path when show is
    // false. The caller must place the native window before it is shown.
    Ok((
        OverlayWindow {
            handle: OverlayHandle(handle),
            hwnd,
        },
        extra,
    ))
}

pub(crate) fn adopt_overlay(hwnd: Hwnd, mode: WindowMode, kind: Option<SurfaceKind>) -> Result<()> {
    window::adopt(hwnd, mode, kind)?;
    if capture::SCREEN_LEVEL {
        window::exclude_from_capture(hwnd, true).unwrap_or_else(|error| {
            log::warn!("오버레이 캡처 제외 설정 실패({hwnd:?}): {error}");
        });
    }
    Ok(())
}

/// Place an HWND outside the App borrow. If GPUI applies a different `WM_DPICHANGED`
/// suggestion, retry once at the destination DPI. Return the last measured physical rect.
pub(crate) fn place_overlay_and_measure(hwnd: Hwnd, rect: PhysicalRect) -> Option<PhysicalRect> {
    measure_placement_with_retry(rect, || {
        window::place(hwnd, rect);
        window::flush_deferred();
        window::outer_rect(hwnd)
    })
}

pub(crate) fn check_initial_overlay_placement(
    requested: PhysicalRect,
    measured: Option<PhysicalRect>,
    foreground: bool,
) -> Result<bool> {
    if !foreground {
        return Ok(false);
    }
    anyhow::ensure!(
        measured == Some(requested),
        "오버레이 창을 요청한 위치에 배치하지 못했습니다"
    );
    Ok(true)
}

pub(crate) fn try_initial_show(
    hwnd: Hwnd,
    kind: SurfaceKind,
    mode: WindowMode,
    rect: PhysicalRect,
    raised: Option<u64>,
    foreground: impl FnOnce() -> bool,
) -> Result<bool> {
    adopt_overlay(hwnd, mode, Some(kind))?;
    let measured = place_overlay_and_measure(hwnd, rect);
    if !check_initial_overlay_placement(rect, measured, foreground())? {
        return Ok(false);
    }
    window::try_show_at(hwnd, raised)?;
    Ok(true)
}

fn measure_placement_with_retry(
    rect: PhysicalRect,
    mut place_and_measure: impl FnMut() -> Option<PhysicalRect>,
) -> Option<PhysicalRect> {
    let measured = place_and_measure();
    if measured == Some(rect) {
        measured
    } else {
        place_and_measure()
    }
}

fn close_window<C: gpui::AppContext, V: 'static + Render>(
    cx: &mut C,
    handle: &WindowHandle<V>,
    hwnd: Option<Hwnd>,
) {
    if let Some(hwnd) = hwnd {
        window::forget(hwnd);
    }
    if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
        log::warn!("closing overlay window failed: {error}");
    }
}

/// `rect`(물리 픽셀)로의 이동·크기 변경을 요청한다. `window::place`가 대기열에 넣기만 하고,
/// 적용(`window::flush_deferred`)은 한 번만 예약한다. `cx.defer`는 `App` 대여가 아직 호출 스택에 있는
/// 효과 처리 안에서 돌아서(`gpui/src/app.rs:2067`) 그 안의 `SetWindowPos`가 GPUI의 `on_resize`를
/// `RefCell already borrowed`로 버리게 한다(실행으로 확인). 그래서 전경 실행기 작업으로 예약한다.
/// 적용 중에 대기열이 다시 채워졌으면 그 적용도 이어서 예약한다.
pub fn request_place(cx: &mut App, hwnd: Hwnd, rect: PhysicalRect) {
    window::place(hwnd, rect);
    schedule_flush(cx);
}

fn schedule_flush(cx: &mut App) {
    if FLUSH_SCHEDULED.replace(true) {
        return;
    }
    cx.spawn(async |cx| {
        FLUSH_SCHEDULED.set(false);
        window::flush_deferred();
        if window::has_deferred() {
            cx.update(schedule_flush);
        }
    })
    .detach();
}

/// Visibility is independent of whether a visible window's rectangle could be read.
pub(crate) enum TransientPlacement {
    Hidden,
    Shown(Option<PhysicalRect>),
}

impl TransientPlacement {
    pub(crate) fn is_visible(&self) -> bool {
        match self {
            Self::Hidden => false,
            Self::Shown(_) => true,
        }
    }

    pub(crate) fn rect(&self) -> Option<PhysicalRect> {
        match self {
            Self::Hidden => None,
            Self::Shown(rect) => *rect,
        }
    }

    pub(crate) fn needs_placement(&self, rect: PhysicalRect) -> bool {
        rect.width != 0 && rect.height != 0 && self.rect() != Some(rect)
    }

    /// 배치 전에 전경을 확인하는 창도 최초 표시 직전에 다시 확인한다.
    pub(crate) fn place_in_foreground(
        &mut self,
        hwnd: Hwnd,
        rect: PhysicalRect,
        foreground: impl Fn() -> bool,
    ) -> bool {
        self.needs_placement(rect) && foreground() && self.place(hwnd, rect, foreground)
    }

    pub(crate) fn hide(&mut self, hwnd: Hwnd) {
        if self.is_visible() {
            *self = Self::Hidden;
            window::hide(hwnd);
        }
    }

    /// Returns true only on the transition to visible.
    pub(crate) fn place(
        &mut self,
        hwnd: Hwnd,
        rect: PhysicalRect,
        foreground: impl FnOnce() -> bool,
    ) -> bool {
        if !self.needs_placement(rect) {
            return false;
        }
        let measured = place_overlay_and_measure(hwnd, rect);
        if let Self::Shown(actual) = self {
            *actual = measured;
            return false;
        }
        if measured != Some(rect) || !foreground() {
            return false;
        }
        if let Err(error) = window::try_show(hwnd) {
            log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
            return false;
        }
        *self = Self::Shown(measured);
        true
    }
}

#[cfg(test)]
mod tests;
