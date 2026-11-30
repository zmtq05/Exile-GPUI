//! 오버레이 창 열기와 미룬 배치. 창 활성화·포커스 API는 부르지 않는다(v1 전경 규칙).
//! 일반 설정 창은 오버레이가 아니므로 [`open_settings_window`]로 따로 연다.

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
    /// 미룬 배치를 적용하는 전경 실행기 작업이 이미 예약되어 있는지. UI 스레드에서만 쓴다.
    static FLUSH_SCHEDULED: Cell<bool> = const { Cell::new(false) };
}

/// Keep the guide's bottom edge fixed as its wrapped content changes height.
pub fn guide_rect(
    client: PhysicalRect,
    saved: Option<PhysicalRect>,
    content_height: u32,
) -> PhysicalRect {
    let top = i64::from(client.y);
    let bottom = top + i64::from(client.height);
    let width = saved.map_or(640, |r| r.width).min(client.width);
    let x = saved.map_or(
        i64::from(client.x) + i64::from(client.width - width) / 2,
        |r| i64::from(r.x),
    );
    let anchor = saved
        .map_or(bottom - (i64::from(client.height) + 25) / 50, |r| {
            i64::from(r.y) + i64::from(r.height)
        })
        .clamp((top + 1).min(bottom), bottom);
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

/// 젬 링크 창은 커서 오른쪽 아래에 두고, 커서를 얻지 못하면 가운데에 둔다.
pub fn gem_links_rect(
    client: PhysicalRect,
    font_size: u8,
    content_height: u32,
    cursor: Option<PhysicalPoint>,
) -> PhysicalRect {
    let width = (400 * u32::from(font_size)).div_ceil(14).min(client.width);
    if let Some(cursor) = cursor {
        return clamp_into(
            PhysicalRect {
                x: cursor.x.saturating_add(16),
                y: cursor.y.saturating_add(16),
                width,
                height: content_height,
            },
            client,
        );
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

/// 트리 도식은 저장한 사각형을 우선하고, 없으면 클라이언트 가운데에 둔다.
pub fn tree_rect(client: PhysicalRect, saved: Option<PhysicalRect>) -> PhysicalRect {
    let rect = saved.unwrap_or_else(|| {
        let width = 1024.min(client.width);
        let height = 768.min(client.height);
        PhysicalRect {
            x: client.x.saturating_add_unsigned((client.width - width) / 2),
            y: client
                .y
                .saturating_add_unsigned((client.height - height) / 2),
            width,
            height,
        }
    });
    clamp_into(rect, client)
}

pub(crate) fn tree_drag_rect(
    client: PhysicalRect,
    rect: PhysicalRect,
    start: PhysicalPoint,
    cursor: PhysicalPoint,
) -> PhysicalRect {
    let offset = |origin, start, cursor| {
        (i64::from(origin) + i64::from(cursor) - i64::from(start))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    clamp_into(
        PhysicalRect {
            x: offset(rect.x, start.x, cursor.x),
            y: offset(rect.y, start.y, cursor.y),
            ..rect
        },
        client,
    )
}

pub(crate) const TREE_HEADER_HEIGHT: f32 = 26.0;
pub(crate) const TREE_FOOTER_HEIGHT: f32 = 22.0;
pub(crate) const TREE_GAP: f32 = 4.0;
pub(crate) const TREE_CANVAS_MARGIN: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TreeChrome {
    pub header: u32,
    pub footer: u32,
    pub gap: u32,
    pub min_width: u32,
}

impl TreeChrome {
    pub(crate) fn for_font(font_size: u8) -> Self {
        let ratio = f32::from(font_size) / 14.0;
        Self {
            header: (TREE_HEADER_HEIGHT * ratio).ceil() as u32,
            footer: (TREE_FOOTER_HEIGHT * ratio).ceil() as u32,
            gap: (TREE_GAP * ratio).ceil() as u32,
            min_width: (320.0 * ratio).ceil() as u32,
        }
    }

    pub(crate) fn height(self) -> u32 {
        self.header + self.footer + self.gap * 2
    }

    pub(crate) fn canvas_top(self) -> u32 {
        self.header + self.gap
    }
}

/// 인게임 패시브 트리 기본 배율(`client.height / 10000`)에 사용자 배율(%)을 곱한 물리 스케일.
pub(crate) fn tree_physical_scale(client_height: u32, tree_scale: u8) -> f32 {
    (client_height as f32 / 10_000.0) * (f32::from(tree_scale) / 100.0)
}

/// 캔버스 영역(`width × height`) 안에 도식을 그릴 때의 실제 배율과 오프셋.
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

/// 도식 경계와 물리 배율로 트리 창의 물리 크기를 정한다.
pub(crate) fn tree_window_size(
    client: PhysicalRect,
    bounds: Option<TreeBounds>,
    phys_scale: f32,
    chrome: TreeChrome,
) -> (u32, u32) {
    if client.width == 0 || client.height == 0 {
        return (client.width, client.height);
    }
    let Some(bounds) = bounds.filter(|_| phys_scale > 0.0) else {
        return (1024.min(client.width), 768.min(client.height));
    };
    let span_x = (bounds.max_x - bounds.min_x).max(0.0);
    let span_y = (bounds.max_y - bounds.min_y).max(0.0);
    let pad = TREE_CANVAS_MARGIN * 2.0;
    let width = ((span_x * phys_scale + pad).ceil() as u32)
        .max(chrome.min_width)
        .min(client.width)
        .max(1);
    let height = ((span_y * phys_scale + pad).ceil() as u32)
        .saturating_add(chrome.height())
        .min(client.height)
        .max(1);
    (width, height)
}

/// 저장 위치가 있으면 그 왼쪽 위를 유지하고, 없으면 클라이언트 가운데에 `(width, height)`로 둔다.
pub(crate) fn tree_rect_for_size(
    client: PhysicalRect,
    saved: Option<PhysicalRect>,
    (width, height): (u32, u32),
) -> PhysicalRect {
    let width = width.min(client.width);
    let height = height.min(client.height);
    let rect = match saved {
        Some(saved) => PhysicalRect {
            x: saved.x,
            y: saved.y,
            width,
            height,
        },
        None => PhysicalRect {
            x: client.x.saturating_add_unsigned((client.width - width) / 2),
            y: client
                .y
                .saturating_add_unsigned((client.height - height) / 2),
            width,
            height,
        },
    };
    clamp_into(rect, client)
}

/// 트리 좌표 `(ax, ay)`가 현재 창 사각형에서 그려지는 물리 화면 좌표.
pub(crate) fn tree_anchor_screen(
    rect: PhysicalRect,
    bounds: TreeBounds,
    phys_scale: f32,
    chrome: TreeChrome,
    (ax, ay): (f32, f32),
) -> (f32, f32) {
    let canvas_w = rect.width as f32;
    let canvas_h = rect.height.saturating_sub(chrome.height()) as f32;
    let (scale, ox, oy) = tree_canvas_transform(
        bounds,
        canvas_w,
        canvas_h,
        TREE_CANVAS_MARGIN,
        Some(phys_scale),
    );
    (
        rect.x as f32 + ox + ax * scale,
        (rect.y + chrome.canvas_top() as i32) as f32 + oy + ay * scale,
    )
}

/// 트리 좌표 `(ax, ay)`가 물리 화면 좌표 `(sx, sy)`에 머물도록 새 창 사각형을 계산한다.
pub(crate) fn tree_rect_for_anchor(
    client: PhysicalRect,
    bounds: TreeBounds,
    phys_scale: f32,
    chrome: TreeChrome,
    (ax, ay): (f32, f32),
    (sx, sy): (f32, f32),
) -> PhysicalRect {
    let (width, height) = tree_window_size(client, Some(bounds), phys_scale, chrome);
    let canvas_w = width as f32;
    let canvas_h = height.saturating_sub(chrome.height()) as f32;
    let (scale, ox, oy) = tree_canvas_transform(
        bounds,
        canvas_w,
        canvas_h,
        TREE_CANVAS_MARGIN,
        Some(phys_scale),
    );
    let x = (sx - (ox + ax * scale))
        .round()
        .clamp(i32::MIN as f32, i32::MAX as f32) as i32;
    let y = (sy - chrome.canvas_top() as f32 - (oy + ay * scale))
        .round()
        .clamp(i32::MIN as f32, i32::MAX as f32) as i32;
    clamp_into(
        PhysicalRect {
            x,
            y,
            width,
            height,
        },
        client,
    )
}

/// 설정 창의 초안 크기(물리 px, 설계 §5.11).
const SETTINGS_SIZE: (u32, u32) = (1200, 860);

/// 설정 창의 기본 자리. 게임 클라이언트(`client`)가 비어 있지 않으면 그 가운데에 두고 크기를 맞춘다.
/// 클라이언트가 없거나 비어 있으면 작업 영역(`work`)의 가운데다. 어느 쪽이든 작업 영역 안에 둔다.
pub fn settings_rect(client: Option<PhysicalRect>, work: PhysicalRect) -> PhysicalRect {
    let anchor = client
        .filter(|rect| rect.width != 0 && rect.height != 0)
        .unwrap_or(work);
    let width = SETTINGS_SIZE.0.min(anchor.width);
    let height = SETTINGS_SIZE.1.min(anchor.height);
    let center = anchor.center();
    let rect = PhysicalRect {
        x: center.x.saturating_sub((width / 2) as i32),
        y: center.y.saturating_sub((height / 2) as i32),
        width,
        height,
    };
    clamp_into(clamp_into(rect, anchor), work)
}

/// 창의 Win32 `HWND`.
fn hwnd_of(window: &Window) -> Result<Hwnd> {
    // `Window::window_handle`(GPUI 핸들)이 가려서 트레이트 메서드를 명시해서 부른다.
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
    // 진단 예제는 창을 앱 수명 동안 쓰지만, 예약된 adopt가 실패하면 여기서 닫는다.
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
    let options = WindowOptions {
        kind: WindowKind::PopUp,
        focus: false,
        titlebar: None,
        ..hidden_options(rect, scale)
    };
    open_hidden(cx, options, build)
}

/// 설정 창을 숨긴 채 연다. `WindowKind::PopUp`(`WS_EX_TOOLWINDOW | WS_EX_TOPMOST`)이라 작업 표시줄 단추가 없고
/// 맨 위에 고정된다(Exile-UI의 `+ToolWindow +AlwaysOnTop`과 같은 조합). 오버레이와 달리 `adopt`하지 않으므로
/// 활성화를 막는 스타일이 없다. 호출자가 App 대여 밖에서 `rect`로 배치한 뒤 `window::show_settings_window`로
/// 보이고 활성화한다. 제목 표시줄은 앱이 그린다(`설정` 제목 줄).
pub(crate) fn open_settings_window<V: 'static + Render>(
    cx: &mut App,
    rect: PhysicalRect,
    scale: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Result<OverlayWindow<V>> {
    let options = WindowOptions {
        kind: WindowKind::PopUp,
        is_movable: true,
        titlebar: Some(TitlebarOptions {
            title: Some("설정".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        ..hidden_options(rect, scale)
    };
    open_hidden(cx, options, build)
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

/// Apply native overlay styles on the main thread, outside the App borrow.
pub(crate) fn adopt_overlay(hwnd: Hwnd, mode: WindowMode) -> Result<()> {
    window::adopt(hwnd, mode)?;
    if capture::SCREEN_LEVEL {
        window::exclude_from_capture(hwnd, true).unwrap_or_else(|error| {
            log::warn!("오버레이 캡처 제외 설정 실패({hwnd:?}): {error}");
        });
    }
    Ok(())
}

/// Place a new hidden HWND outside the App borrow. Crossing monitors can change the first rect
/// when GPUI applies the `WM_DPICHANGED` suggestion. Retry once at the destination DPI.
pub(crate) fn place_first_overlay(hwnd: Hwnd, rect: PhysicalRect) -> bool {
    first_placement_matches(rect, || {
        window::place(hwnd, rect);
        window::flush_deferred();
        window::outer_rect(hwnd)
    })
}

fn first_placement_matches(
    rect: PhysicalRect,
    mut place_and_measure: impl FnMut() -> Option<PhysicalRect>,
) -> bool {
    place_and_measure() == Some(rect) || place_and_measure() == Some(rect)
}

/// 창을 닫고 그 HWND의 미처리 배치 요청을 지운다.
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
    fn initial_placement_retries_once_only_if_the_measured_rect_differs() {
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
        for (actual, expected, count) in [
            ([Some(rect), None], true, 1),
            ([Some(different_dpi), Some(rect)], true, 2),
            ([Some(different_dpi), Some(different_dpi)], false, 2),
            ([None, None], false, 2),
        ] {
            let mut measurements = actual.into_iter();
            assert_eq!(
                first_placement_matches(rect, || measurements.next().expect("at most two tries")),
                expected
            );
            assert_eq!(measurements.len(), 2 - count);
        }
    }

    #[test]
    fn settings_rect_uses_work_area_for_empty_clients() {
        let work = PhysicalRect {
            x: -1700,
            y: 100,
            width: 1600,
            height: 1000,
        };
        let expected = PhysicalRect {
            x: -1500,
            y: 170,
            width: 1200,
            height: 860,
        };
        for (width, height) in [(0, 0), (0, 600), (800, 0)] {
            let client = PhysicalRect {
                x: 20,
                y: 40,
                width,
                height,
            };
            assert_eq!(settings_rect(Some(client), work), expected);
        }
    }

    #[test]
    fn tree_rect_default_is_centered_and_capped() {
        let client = PhysicalRect {
            x: -3840,
            y: 20,
            width: 3840,
            height: 2160,
        };
        assert_eq!(
            tree_rect(client, None),
            PhysicalRect {
                x: -2432,
                y: 716,
                width: 1024,
                height: 768
            }
        );
        let small = PhysicalRect {
            width: 800,
            height: 600,
            ..client
        };
        assert_eq!(tree_rect(small, None), small);
    }

    #[test]
    fn tree_rect_saved_wins_and_is_clamped() {
        let client = PhysicalRect {
            x: -1000,
            y: 100,
            width: 1000,
            height: 800,
        };
        let saved = PhysicalRect {
            x: -200,
            y: 0,
            width: 600,
            height: 500,
        };
        assert_eq!(
            tree_rect(client, Some(saved)),
            PhysicalRect {
                x: -600,
                y: 100,
                ..saved
            }
        );
    }

    #[test]
    fn drag_offset_keeps_window_in_client() {
        use exile_core::geometry::PhysicalPoint;

        let client = PhysicalRect {
            x: -800,
            y: 100,
            width: 800,
            height: 600,
        };
        let start = PhysicalRect {
            x: -500,
            y: 250,
            width: 300,
            height: 200,
        };
        let cursor = PhysicalPoint { x: -470, y: 270 };
        assert_eq!(
            tree_drag_rect(client, start, cursor, PhysicalPoint { x: -370, y: 320 }),
            PhysicalRect {
                x: -400,
                y: 300,
                ..start
            }
        );
        assert_eq!(
            tree_drag_rect(client, start, cursor, PhysicalPoint { x: 200, y: -100 }),
            PhysicalRect {
                x: -300,
                y: 100,
                ..start
            }
        );
    }

    #[test]
    fn tree_scale_matches_game_ratio_and_preserves_anchor_across_stage_and_zoom() {
        let client = PhysicalRect {
            x: -3840,
            y: 0,
            width: 3840,
            height: 2160,
        };
        let chrome = TreeChrome::for_font(14);
        let scale100 = tree_physical_scale(client.height, 100);
        assert!((scale100 - 0.216).abs() < 1e-6);

        let stage1 = TreeBounds {
            min_x: -910.0,
            min_y: -4723.0,
            max_x: 1410.0,
            max_y: -2980.0,
        };
        let anchor = (-4.0, -3180.0);
        let size1 = tree_window_size(client, Some(stage1), scale100, chrome);
        let rect1 = tree_rect_for_size(client, None, size1);
        let screen1 = tree_anchor_screen(rect1, stage1, scale100, chrome, anchor);

        // 단계가 커져도 시작 노드(anchor)의 화면 좌표가 그대로 유지된다.
        let stage2 = TreeBounds {
            min_x: -2400.0,
            min_y: -6000.0,
            max_x: 2400.0,
            max_y: -2980.0,
        };
        let rect2 = tree_rect_for_anchor(client, stage2, scale100, chrome, anchor, screen1);
        let screen2 = tree_anchor_screen(rect2, stage2, scale100, chrome, anchor);
        assert!((screen2.0 - screen1.0).abs() <= 1.0);
        assert!((screen2.1 - screen1.1).abs() <= 1.0);

        // 배율을 바꿔도 시작 노드(anchor)의 화면 좌표가 그대로 유지된다.
        let scale110 = tree_physical_scale(client.height, 110);
        let rect_zoomed = tree_rect_for_anchor(client, stage1, scale110, chrome, anchor, screen1);
        let screen_zoomed = tree_anchor_screen(rect_zoomed, stage1, scale110, chrome, anchor);
        assert!((screen_zoomed.0 - screen1.0).abs() <= 1.0);
        assert!((screen_zoomed.1 - screen1.1).abs() <= 1.0);
        assert!(rect_zoomed.width > rect1.width);
        assert!(rect_zoomed.height > rect1.height);
    }

    #[test]
    fn gem_links_rect_is_centered_and_clamped() {
        let client = PhysicalRect {
            x: -1200,
            y: 100,
            width: 1000,
            height: 600,
        };
        assert_eq!(
            gem_links_rect(client, 14, 170, None),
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
        assert_eq!(gem_links_rect(small, 28, 170, None), small);
    }

    #[test]
    fn gem_links_rect_scales_and_clamps_at_the_first_press_cursor() {
        let client = PhysicalRect {
            x: -1200,
            y: 100,
            width: 1000,
            height: 600,
        };
        let cursor = Some(PhysicalPoint { x: -1120, y: 175 });
        let tall = gem_links_rect(client, 15, 170, cursor);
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
            gem_links_rect(client, 15, 1, cursor),
            PhysicalRect { height: 1, ..tall }
        );
        assert_eq!(
            gem_links_rect(client, 28, 170, Some(PhysicalPoint { x: -201, y: 699 })),
            PhysicalRect {
                x: -1000,
                y: 530,
                width: 800,
                height: 170,
            }
        );
    }
}
