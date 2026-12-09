use std::cell::Cell;

use anyhow::{Result, bail};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, clamp_into, to_logical},
    tree::layout::{Bounds as TreeBounds, fit as tree_fit},
};
use exile_platform::window::{self, WindowMode};
use exile_platform::{Hwnd, capture};
use gpui::{
    App, AppContext as _, Bounds, Context, Render, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px,
    size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

thread_local! {
    static FLUSH_SCHEDULED: Cell<bool> = const { Cell::new(false) };
}

/// The guide is as large as its content. Its bottom edge stays fixed, and so does the side
/// nearer the client's edge: the left edge on the left half, the right edge on the right
/// half; unsaved, it is centred.
pub fn guide_rect(
    client: PhysicalRect,
    saved: Option<PhysicalRect>,
    (content_width, content_height): (u32, u32),
    font_size: u8,
) -> PhysicalRect {
    let top = i64::from(client.y);
    let bottom = top + i64::from(client.height);
    let default_width = (440 * u32::from(font_size)).div_ceil(14);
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
    let height = content_height.min((anchor - top) as u32);
    PhysicalRect {
        x: x.clamp(
            i64::from(client.x),
            i64::from(client.x) + i64::from(client.width - width),
        )
        .min(i64::from(i32::MAX)) as i32,
        y: (anchor - i64::from(height)).min(i64::from(i32::MAX)) as i32,
        width,
        height,
    }
}

pub(crate) fn guide_hint_rect(
    screen: PhysicalRect,
    guide: PhysicalRect,
    (image_width, image_height): (u32, u32),
) -> Option<PhysicalRect> {
    let top = i64::from(screen.y);
    let bottom = top + i64::from(screen.height);
    let guide_top = i64::from(guide.y);
    let guide_bottom = guide_top + i64::from(guide.height);
    let above = i64::from(guide.center().y) >= top + i64::from(screen.height / 2);
    let anchor = (if above { guide_top } else { guide_bottom }).clamp(top, bottom);
    let room = (if above { anchor - top } else { bottom - anchor }) as u64;
    // The guide is only as wide as its text; a picture still gets a quarter of the screen.
    let width = u64::from(guide.width.max(screen.width / 4).min(screen.width))
        .min(room * u64::from(image_width) / u64::from(image_height)) as u32;
    if width == 0 {
        log::debug!("그림 힌트를 둘 자리가 없습니다: 가이드 위·아래 여유 {room}px");
        return None;
    }
    let height =
        (u64::from(width) * u64::from(image_height) / u64::from(image_width)).max(1) as u32;
    let y = if above {
        anchor - i64::from(height)
    } else {
        anchor
    };
    Some(clamp_into(
        PhysicalRect {
            x: guide.x,
            y: y as i32,
            width,
            height,
        },
        screen,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LayoutPlan {
    pub(crate) rect: PhysicalRect,
    pub(crate) factor: f32,
    pub(crate) gap: f32,
}

pub(crate) fn layout_column_rect(client: PhysicalRect, sizes: &[(f32, f32)]) -> Option<LayoutPlan> {
    let margin = (client.height / 200) as f32;
    let gap = margin;
    let gaps = gap * sizes.len().saturating_sub(1) as f32;
    let total_height = sizes.iter().map(|size| size.1).sum::<f32>();
    let widest = sizes.iter().map(|size| size.0).fold(0., f32::max);
    if total_height <= 0. || widest <= 0. {
        return None;
    }
    let factor = (client.height as f32 / 1080.)
        .min((client.height as f32 - 2. * margin - gaps) / total_height)
        .min((client.width as f32 - 2. * margin) / widest);
    let width = (widest * factor).round();
    let height = (total_height * factor + gaps).round();
    if factor <= 0. || width < 1. || height < 1. {
        log::debug!(
            "지역 배치 그림을 둘 자리가 없습니다: 게임 창 {}×{}, 그림 {}장",
            client.width,
            client.height,
            sizes.len()
        );
        return None;
    }
    Some(LayoutPlan {
        rect: PhysicalRect {
            x: client.x.saturating_add(margin as i32),
            y: client
                .y
                .saturating_add(((client.height as f32 - height) / 2.) as i32),
            width: width as u32,
            height: height as u32,
        },
        factor,
        gap,
    })
}

/// 아이템 위에 띄우는 툴팁 창(젬 링크·지도 정보)의 공용 배치. 커서 아래, 게임 창 가운데에
/// 가까운 쪽 옆에 두고 커서를 가리지 않는 쪽을 고른다. 인벤토리(화면 오른쪽) 아이템이면
/// 커서 왼쪽에 열린다. 커서를 얻지 못하면 가운데에 둔다.
pub fn item_tooltip_rect(
    client: PhysicalRect,
    font_size: u8,
    content_height: u32,
    cursor: Option<PhysicalPoint>,
) -> PhysicalRect {
    const GAP: i32 = 16;
    let width = (400 * u32::from(font_size)).div_ceil(14).min(client.width);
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
        return if !preferred_clear && other_clear {
            other
        } else {
            preferred
        };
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
    let available_width = if edge > 0 { edge as u32 } else { client.width };
    let width = (360 * u32::from(font_size))
        .div_ceil(14)
        .min(available_width);
    let top = (height * 9 / 80) as u32;
    PhysicalRect {
        x: client
            .x
            .saturating_add_unsigned((edge - i64::from(width)).max(0) as u32),
        y: client.y.saturating_add_unsigned(top),
        width,
        height: (440 * u32::from(font_size))
            .div_ceil(14)
            .min(client.height - top),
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

const TREE_HEADER_HEIGHT: f32 = 26.0;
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
        height: (TREE_HEADER_HEIGHT * (f32::from(font_size) / 14.0)).ceil() as u32,
    }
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
    (
        rect.x as f32 + ox + ax * scale,
        rect.y as f32 + oy + ay * scale,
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
    let x = (sx - (ox + ax * scale))
        .round()
        .clamp(i32::MIN as f32, i32::MAX as f32) as i32;
    let y = (sy - (oy + ay * scale))
        .round()
        .clamp(i32::MIN as f32, i32::MAX as f32) as i32;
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
    match HasWindowHandle::window_handle(window)?.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(Hwnd(handle.hwnd.get())),
        other => bail!("not a Win32 window handle: {other:?}"),
    }
}

/// GPUI 창과 그 네이티브 핸들. 닫을 때는 `close`만 쓴다. 그래야 `platform`의 미룬 배치도 함께 지운다.
/// 값을 버려도 창은 닫히지 않는다(고정 패널은 앱이 끝날 때까지 산다).
pub struct OverlayWindow<V: 'static> {
    handle: WindowHandle<V>,
    hwnd: Hwnd,
}

impl<V: 'static + Render> OverlayWindow<V> {
    pub fn handle(&self) -> WindowHandle<V> {
        self.handle
    }

    pub fn hwnd(&self) -> Hwnd {
        self.hwnd
    }

    pub fn close<C: gpui::AppContext>(self, cx: &mut C) {
        close_window(cx, &self.handle, Some(self.hwnd));
    }
}

/// `overlay_check`용 창을 열고 전경 작업에서 `adopt` → 배치를 한다.
/// `show`가 true일 때만 이어서 보인다. 이 함수는 `App` 대여 아래(GPUI 콜백, `update`)에서 불리므로,
/// 창 프로시저로 메시지를 동기로 보내는 `window` 호출을 여기서 직접 하지 않는다.
/// `adopt`가 실패하면 그 작업이 로그를 남기고 창을 닫는다. `rect`는 화면 물리 픽셀이고
/// `scale`(DPI 배율)로 GPUI의 논리 픽셀로 바꾼다. 반환 시점에는 아직 `adopt`가 끝나지 않았다.
pub fn open_overlay<V: 'static + Render>(
    cx: &mut App,
    mode: WindowMode,
    rect: PhysicalRect,
    scale: f32,
    show: bool,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<OverlayWindow<V>> {
    let opened = open_hidden_overlay(cx, rect, scale, build)?;
    let hwnd = opened.hwnd();
    let handle = opened.handle();
    cx.spawn(async move |cx| {
        if let Err(error) = adopt_overlay(hwnd, mode) {
            log::error!("adopt({hwnd:?}) failed: {error}");
            OverlayWindow { handle, hwnd }.close(cx);
            return;
        }
        cx.update(|cx| request_place(cx, hwnd, rect));
        window::flush_deferred();
        if show {
            window::show(hwnd);
        }
    })
    .detach();
    Ok(opened)
}

pub(crate) fn open_hidden_overlay<V: 'static + Render>(
    cx: &mut App,
    rect: PhysicalRect,
    scale: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<OverlayWindow<V>> {
    open_hidden(cx, overlay_options(rect, scale), build)
}

pub(crate) fn open_settings_window<V: 'static + Render>(
    cx: &mut App,
    rect: PhysicalRect,
    scale: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<OverlayWindow<V>> {
    open_hidden(cx, settings_options(rect, scale), build)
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
            title: Some("설정".into()),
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

#[expect(
    clippy::disallowed_methods,
    reason = "유일한 창 생성 진입점: 숨김 PopUp 정책을 한 곳에서 강제한다"
)]
fn open_hidden<V: 'static + Render>(
    cx: &mut App,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<OverlayWindow<V>> {
    let mut hwnd = None;
    let handle = cx.open_window(options, |window, cx| {
        hwnd = Some(hwnd_of(window));
        cx.new(|cx| build(window, cx))
    })?;
    let hwnd = match hwnd {
        Some(Ok(hwnd)) => hwnd,
        Some(Err(error)) => {
            close_window(cx, &handle, None);
            return Err(error);
        }
        None => bail!("open_window did not build the root view"),
    };

    // GPUI applies the initial rect only on its activation path when show is
    // false. The caller must place the native window before it is shown.
    Ok(OverlayWindow { handle, hwnd })
}

pub(crate) fn adopt_overlay(hwnd: Hwnd, mode: WindowMode) -> Result<()> {
    window::adopt(hwnd, mode)?;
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

/// A lost foreground cancels the first show even if placement also failed.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_column_hugs_the_left_edge_centered_and_shrinks_the_whole_stack_to_fit() {
        let client = PhysicalRect {
            x: 100,
            y: 50,
            width: 1920,
            height: 1080,
        };
        let plan = layout_column_rect(client, &[(256., 256.), (256., 256.), (169., 169.)]).unwrap();
        assert_eq!((plan.factor, plan.gap), (1., 5.));
        assert_eq!(
            plan.rect,
            PhysicalRect {
                x: 105,
                y: 50 + (1080 - 691) / 2,
                width: 256,
                height: 691,
            }
        );
        let tall = layout_column_rect(client, &[(660., 660.); 3]).unwrap();
        assert!(tall.factor < 1.);
        assert_eq!(tall.rect.y, 50 + (1080 - tall.rect.height as i32) / 2);
        assert!(tall.rect.height <= 1080 - 10);
        assert_eq!(tall.rect.width, (660. * tall.factor).round() as u32);
        let big = PhysicalRect {
            height: 2160,
            width: 3840,
            ..client
        };
        assert_eq!(layout_column_rect(big, &[(256., 256.)]).unwrap().factor, 2.);
        assert!(layout_column_rect(client, &[]).is_none());
        let tiny = PhysicalRect {
            height: 1,
            width: 1,
            ..client
        };
        assert!(layout_column_rect(tiny, &[(256., 256.)]).is_none());
    }

    #[test]
    fn picture_hint_fits_next_to_the_guide_on_either_half_of_the_monitor() {
        let screen = PhysicalRect {
            x: -800,
            y: -120,
            width: 800,
            height: 600,
        };
        let upper = PhysicalRect {
            x: -700,
            y: -30,
            width: 400,
            height: 80,
        };
        assert_eq!(
            guide_hint_rect(screen, upper, (600, 300)),
            Some(PhysicalRect {
                y: 50,
                height: 200,
                ..upper
            })
        );
        let narrow = PhysicalRect {
            width: 100,
            ..upper
        };
        assert_eq!(
            guide_hint_rect(screen, narrow, (600, 300)).map(|rect| rect.width),
            Some(200)
        );
        let lower = PhysicalRect { y: 380, ..upper };
        assert_eq!(
            guide_hint_rect(screen, lower, (300, 600)),
            Some(PhysicalRect {
                x: lower.x,
                y: -120,
                width: 250,
                height: 500,
            })
        );
    }

    #[test]
    fn gem_cut_aligns_with_the_game_gemcutting_edge() {
        let client = PhysicalRect {
            x: -1920,
            y: 20,
            width: 1920,
            height: 1080,
        };
        let rect = gem_cut_rect(client, 14);
        assert_eq!(rect.x + rect.width as i32, client.x + 960 - 578);
        assert_eq!(rect.y, client.y + 121);
    }

    #[test]
    fn placement_retries_once_and_returns_the_last_measurement() {
        let rect = PhysicalRect {
            x: -200,
            y: 50,
            width: 300,
            height: 100,
        };
        let different_dpi = PhysicalRect {
            width: 450,
            height: 150,
            ..rect
        };
        let adjusted = PhysicalRect {
            x: rect.x - 20,
            height: 125,
            ..different_dpi
        };
        for (actual, expected, count) in [
            ([Some(rect), None], Some(rect), 1),
            ([Some(different_dpi), Some(rect)], Some(rect), 2),
            ([Some(different_dpi), Some(adjusted)], Some(adjusted), 2),
            ([Some(different_dpi), None], None, 2),
            ([None, Some(rect)], Some(rect), 2),
        ] {
            let mut measurements = actual.into_iter();
            assert_eq!(
                measure_placement_with_retry(rect, || measurements
                    .next()
                    .expect("at most two tries")),
                expected
            );
            assert_eq!(measurements.len(), 2 - count);
        }
    }

    #[test]
    fn first_overlay_show_distinguishes_foreground_loss_from_final_placement_failure() {
        let rect = PhysicalRect {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        };
        let mismatch = PhysicalRect { width: 201, ..rect };
        let mut attempts = [Some(mismatch), Some(mismatch)].into_iter();
        let measured = measure_placement_with_retry(rect, || attempts.next().unwrap());
        assert_eq!(attempts.len(), 0);
        assert!(check_initial_overlay_placement(rect, measured, true).is_err());
        assert!(check_initial_overlay_placement(rect, None, true).is_err());
        assert!(!check_initial_overlay_placement(rect, measured, false).unwrap());
        assert!(!check_initial_overlay_placement(rect, Some(rect), false).unwrap());
        assert!(check_initial_overlay_placement(rect, Some(rect), true).unwrap());
    }

    #[test]
    fn tree_rect_centers_default_size_even_when_bigger_than_client() {
        let client = PhysicalRect {
            x: -3840,
            y: 20,
            width: 800,
            height: 600,
        };
        let scale = tree_physical_scale(client.height, 100);
        let size = tree_window_size(None, scale);
        assert_eq!(
            tree_rect_for_size(client, None, size),
            PhysicalRect {
                x: -3952,
                y: -64,
                width: 1024,
                height: 768,
            }
        );
    }

    #[test]
    fn tree_rect_keeps_saved_position_outside_client() {
        let client = PhysicalRect {
            x: -1000,
            y: 100,
            width: 1000,
            height: 800,
        };
        let saved = PhysicalRect {
            x: 80,
            y: -50,
            width: 600,
            height: 500,
        };
        assert_eq!(
            tree_rect_for_size(client, Some(saved), (1300, 550)),
            PhysicalRect {
                width: 1300,
                height: 550,
                ..saved
            }
        );
    }

    #[test]
    fn tree_drag_rect_follows_cursor_beyond_client() {
        let start = PhysicalRect {
            x: -500,
            y: 250,
            width: 300,
            height: 200,
        };
        let cursor = PhysicalPoint { x: -470, y: 270 };
        assert_eq!(
            tree_drag_rect(start, cursor, PhysicalPoint { x: 200, y: -100 }),
            PhysicalRect {
                x: 170,
                y: -120,
                ..start
            }
        );
    }

    #[test]
    fn tree_header_centers_at_client_top_and_clamps_to_client_width() {
        let client = PhysicalRect {
            x: 40,
            y: 100,
            width: 800,
            height: 600,
        };
        assert_eq!(
            tree_header_rect(client, 300, 14),
            PhysicalRect {
                x: 290,
                y: 100,
                width: 300,
                height: 26,
            }
        );
        assert_eq!(
            tree_header_rect(client, 900, 15),
            PhysicalRect {
                height: 28,
                ..client
            }
        );
        let client = PhysicalRect {
            x: -1200,
            y: -500,
            ..client
        };
        assert_eq!(
            tree_header_rect(client, 300, 14),
            PhysicalRect {
                x: -950,
                y: -500,
                width: 300,
                height: 26,
            }
        );
    }

    #[test]
    fn tree_window_fits_only_the_canvas() {
        let bounds = TreeBounds {
            min_x: -80.0,
            min_y: -100.0,
            max_x: 80.0,
            max_y: 100.0,
        };
        assert_eq!(tree_window_size(Some(bounds), 1.0), (164, 204));
    }

    #[test]
    fn tree_scale_and_stage_preserve_anchor_even_when_zoom_exceeds_client() {
        let client = PhysicalRect {
            x: -3840,
            y: 0,
            width: 600,
            height: 2160,
        };
        let scale100 = tree_physical_scale(client.height, 100);
        assert!((scale100 - 0.216).abs() < 1e-6);

        let stage1 = TreeBounds {
            min_x: -910.0,
            min_y: -4723.0,
            max_x: 1410.0,
            max_y: -2980.0,
        };
        let anchor = (-4.0, -3180.0);
        let size1 = tree_window_size(Some(stage1), scale100);
        let rect1 = tree_rect_for_size(client, None, size1);
        let screen1 = tree_anchor_screen(rect1, stage1, scale100, anchor);

        let stage2 = TreeBounds {
            min_x: -2400.0,
            min_y: -6000.0,
            max_x: 2400.0,
            max_y: -2980.0,
        };
        let rect2 = tree_rect_for_anchor(stage2, scale100, anchor, screen1);
        let screen2 = tree_anchor_screen(rect2, stage2, scale100, anchor);
        assert!((screen2.0 - screen1.0).abs() <= 1.0);
        assert!((screen2.1 - screen1.1).abs() <= 1.0);

        let scale200 = tree_physical_scale(client.height, 200);
        let rect_zoomed = tree_rect_for_anchor(stage1, scale200, anchor, screen1);
        let screen_zoomed = tree_anchor_screen(rect_zoomed, stage1, scale200, anchor);
        assert!((screen_zoomed.0 - screen1.0).abs() <= 1.0);
        assert!((screen_zoomed.1 - screen1.1).abs() <= 1.0);
        assert!(rect_zoomed.width > client.width);
        assert!(rect_zoomed.x < client.x);
        assert!(rect_zoomed.height > rect1.height);
    }

    #[test]
    fn item_tooltip_rect_is_centered_and_clamped() {
        let client = PhysicalRect {
            x: -1200,
            y: 100,
            width: 1000,
            height: 600,
        };
        assert_eq!(
            item_tooltip_rect(client, 14, 170, None),
            PhysicalRect {
                x: -900,
                y: 315,
                width: 400,
                height: 170
            }
        );
        let small = PhysicalRect {
            width: 300,
            height: 160,
            ..client
        };
        assert_eq!(item_tooltip_rect(small, 28, 170, None), small);
    }

    #[test]
    fn item_tooltip_rect_scales_and_clamps_at_the_first_press_cursor() {
        let client = PhysicalRect {
            x: -1200,
            y: 100,
            width: 1000,
            height: 600,
        };
        let cursor = Some(PhysicalPoint { x: -1120, y: 175 });
        let tall = item_tooltip_rect(client, 15, 170, cursor);
        assert_eq!(
            tall,
            PhysicalRect {
                x: -1104,
                y: 191,
                width: 429,
                height: 170,
            }
        );
        assert_eq!(
            item_tooltip_rect(client, 15, 1, cursor),
            PhysicalRect { height: 1, ..tall }
        );
        assert_eq!(
            item_tooltip_rect(client, 28, 170, Some(PhysicalPoint { x: -201, y: 699 })),
            PhysicalRect {
                x: -1017,
                y: 530,
                width: 800,
                height: 170,
            }
        );
    }

    #[test]
    fn item_tooltip_rect_opens_toward_the_client_center_and_avoids_the_cursor() {
        let client = PhysicalRect {
            x: 100,
            y: 0,
            width: 1000,
            height: 800,
        };
        let rect = |x, y| item_tooltip_rect(client, 14, 200, Some(PhysicalPoint { x, y }));
        // 오른쪽 절반: 커서 왼쪽에 16px 띄운다.
        assert_eq!(
            rect(900, 100),
            PhysicalRect {
                x: 484,
                y: 116,
                width: 400,
                height: 200,
            }
        );
        // 가운데 바로 오른쪽도 왼쪽 우선이다.
        assert_eq!(rect(600, 100).x, 184);
        // 왼쪽 절반: 커서 오른쪽에 16px 띄운다.
        assert_eq!(rect(599, 100).x, 615);
        // 커서가 게임 창 밖이어도 게임 창 안쪽으로 연다.
        assert_eq!(rect(1200, 100).x, 700);
        assert_eq!(rect(50, 100).x, 100);
        // 양쪽 모두 커서를 덮으면 우선 쪽을 게임 창 안으로 민다.
        let tight = PhysicalRect {
            width: 600,
            ..client
        };
        let tight_x = |x| item_tooltip_rect(tight, 14, 200, Some(PhysicalPoint { x, y: 100 })).x;
        assert_eq!(tight_x(420), 100);
        assert_eq!(tight_x(380), 300);
        // 아래쪽 경계는 기존처럼 게임 창 안으로 올린다.
        assert_eq!(rect(900, 790).y, 600);
    }

    #[test]
    fn map_info_over_an_inventory_item_opens_left_of_the_cursor() {
        // 지도 정보도 젬 링크와 같은 공용 배치를 쓴다. 인벤토리는 화면 오른쪽이므로
        // 커서 왼쪽에 열려 아이템과 커서를 가리지 않는다.
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        for (x, y) in [(1300, 600), (1700, 620), (1890, 820)] {
            let cursor = PhysicalPoint { x, y };
            let rect = item_tooltip_rect(client, 14, 360, Some(cursor));
            assert!(rect.x >= client.x, "{rect:?}");
            assert!(rect.x + rect.width as i32 <= x - 16, "{x}: {rect:?}");
            assert!(rect.y + rect.height as i32 <= 1080, "{rect:?}");
        }
    }

    #[test]
    fn window_options_always_open_hidden_popups() {
        let rect = PhysicalRect {
            x: 100,
            y: 50,
            width: 400,
            height: 300,
        };
        let overlay = overlay_options(rect, 1.0);
        assert_eq!(overlay.kind, WindowKind::PopUp);
        assert!(!overlay.show);
        assert!(!overlay.focus);
        assert!(overlay.titlebar.is_none());
        assert_eq!(
            overlay.window_background,
            WindowBackgroundAppearance::Transparent
        );

        let settings = settings_options(rect, 1.0);
        assert_eq!(settings.kind, WindowKind::PopUp);
        assert!(!settings.show);
        assert!(settings.is_movable);
        assert!(settings.titlebar.is_some());
    }
}
