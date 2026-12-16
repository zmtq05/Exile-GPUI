//! 세로 스크롤바와, 본문에 스크롤바를 붙인 스크롤 영역.

use std::cell::RefCell;

use gpui::{
    Bounds, Corners, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, ScrollHandle, Stateful, UniformListScrollHandle, canvas, div, fill, point, prelude::*,
    px, size,
};

use super::super::theme;

/// 스크롤바 히트 영역 너비(물리 px 기준).
pub const TRACK_WIDTH: f32 = 10.0;
const THUMB_WIDTH: f32 = 4.0;
const MIN_THUMB_HEIGHT: f32 = 20.0;
const INSET_Y: f32 = 2.0;

#[derive(Clone)]
struct ActiveDrag {
    prefix: &'static str,
    handle: ScrollHandle,
    track_top: f32,
    travel: f32,
    grab_offset: f32,
    max_y: f32,
}

thread_local! {
    static ACTIVE_DRAG: RefCell<Option<ActiveDrag>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ThumbMetrics {
    track_top: f32,
    track_height: f32,
    thumb_top: f32,
    thumb_height: f32,
    travel: f32,
}

fn thumb_metrics(
    bounds_top: f32,
    bounds_height: f32,
    inset_y: f32,
    min_thumb: f32,
    viewport_height: f32,
    offset_y: f32,
    max_y: f32,
) -> Option<ThumbMetrics> {
    if max_y <= 0.5 || viewport_height <= 0.0 {
        return None;
    }
    let track_top = bounds_top + inset_y;
    let track_height = (bounds_height - inset_y * 2.0).max(0.0);
    if track_height <= 1.0 {
        return None;
    }
    let content_height = viewport_height + max_y;
    let thumb_height = ((viewport_height / content_height) * track_height)
        .clamp(min_thumb.min(track_height), track_height);
    let travel = (track_height - thumb_height).max(0.0);
    let ratio = (-offset_y / max_y).clamp(0.0, 1.0);
    let thumb_top = track_top + ratio * travel;
    Some(ThumbMetrics {
        track_top,
        track_height,
        thumb_top,
        thumb_height,
        travel,
    })
}

fn offset_from_thumb_top(thumb_top: f32, track_top: f32, travel: f32, max_y: f32) -> f32 {
    if travel <= 0.0 || max_y <= 0.0 {
        return 0.0;
    }
    let ratio = ((thumb_top - track_top) / travel).clamp(0.0, 1.0);
    -(ratio * max_y)
}

/// 내용이 넘칠 때만 표시되는 클릭·드래그 세로 스크롤바.
/// `relative()` 컨테이너 안에서 `overflow_y_scroll().track_scroll(handle)` 형제 뒤에 배치한다.
pub fn vertical_scrollbar(handle: &ScrollHandle, prefix: &'static str, scale: f32) -> Div {
    let track_w = theme::px(TRACK_WIDTH, scale);
    let thumb_w = theme::px(THUMB_WIDTH, scale);
    let inset_y = theme::px(INSET_Y, scale);
    let min_thumb = theme::px(MIN_THUMB_HEIGHT, scale);
    let handle = handle.clone();

    div()
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(track_w)
        .debug_selector(move || format!("{prefix}-scrollbar"))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, (), window, _cx| {
                    let max_y = f32::from(handle.max_offset().y);
                    let viewport_h = f32::from(handle.bounds().size.height);
                    let offset_y = f32::from(handle.offset().y);
                    let Some(metrics) = thumb_metrics(
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.height),
                        f32::from(inset_y),
                        f32::from(min_thumb),
                        viewport_h,
                        offset_y,
                        max_y,
                    ) else {
                        return;
                    };

                    let thumb_x = bounds.origin.x + (bounds.size.width - thumb_w) * 0.5;
                    let radius = thumb_w * 0.5;
                    let track_bounds = Bounds {
                        origin: point(thumb_x, px(metrics.track_top)),
                        size: size(thumb_w, px(metrics.track_height)),
                    };
                    let thumb_bounds = Bounds {
                        origin: point(thumb_x, px(metrics.thumb_top)),
                        size: size(thumb_w, px(metrics.thumb_height)),
                    };
                    window.paint_quad(
                        fill(track_bounds, theme::SCROLL_TRACK).corner_radii(Corners::all(radius)),
                    );
                    window.paint_quad(
                        fill(thumb_bounds, theme::SCROLL_THUMB).corner_radii(Corners::all(radius)),
                    );

                    let down_handle = handle.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || event.button != MouseButton::Left
                            || !bounds.contains(&event.position)
                        {
                            return;
                        }
                        let click_y = f32::from(event.position.y);
                        let on_thumb = click_y >= metrics.thumb_top
                            && click_y <= metrics.thumb_top + metrics.thumb_height;
                        let grab_offset = if on_thumb {
                            click_y - metrics.thumb_top
                        } else {
                            let half = metrics.thumb_height * 0.5;
                            let next_y = offset_from_thumb_top(
                                click_y - half,
                                metrics.track_top,
                                metrics.travel,
                                max_y,
                            );
                            let off = down_handle.offset();
                            down_handle.set_offset(point(off.x, px(next_y)));
                            half
                        };
                        ACTIVE_DRAG.with(|slot| {
                            *slot.borrow_mut() = Some(ActiveDrag {
                                prefix,
                                handle: down_handle.clone(),
                                track_top: metrics.track_top,
                                travel: metrics.travel,
                                grab_offset,
                                max_y,
                            });
                        });
                        window.refresh();
                        cx.stop_propagation();
                    });

                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let updated = ACTIVE_DRAG.with(|slot| {
                            let mut borrow = slot.borrow_mut();
                            let Some(drag) = borrow.as_ref() else {
                                return false;
                            };
                            if drag.prefix != prefix {
                                return false;
                            }
                            if event.pressed_button != Some(MouseButton::Left) {
                                *borrow = None;
                                return false;
                            }
                            let next_y = offset_from_thumb_top(
                                f32::from(event.position.y) - drag.grab_offset,
                                drag.track_top,
                                drag.travel,
                                drag.max_y,
                            );
                            let off = drag.handle.offset();
                            drag.handle.set_offset(point(off.x, px(next_y)));
                            true
                        });
                        if updated {
                            window.refresh();
                        }
                    });

                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        ACTIVE_DRAG.with(|slot| {
                            let mut borrow = slot.borrow_mut();
                            if borrow.as_ref().is_some_and(|drag| drag.prefix == prefix) {
                                *borrow = None;
                            }
                        });
                    });
                },
            )
            .size_full(),
        )
}

/// 패널의 우측 내부 여백(10px) 안쪽에 스크롤바를 배치해 본문 우측 끝선을 다른 요소와 맞춘다.
pub fn vertical_scrollbar_in_gutter(
    handle: &ScrollHandle,
    prefix: &'static str,
    scale: f32,
) -> Div {
    vertical_scrollbar(handle, prefix, scale).right(-theme::px(TRACK_WIDTH, scale))
}

/// `body`를 세로로 스크롤하고 오른쪽 끝에 스크롤바를 겹친다. 스크롤바가 글자를 덮지 않게 `body`에
/// 오른쪽 여백 [`TRACK_WIDTH`]를 둔다. 높이를 채울지는 부르는 쪽이 `flex_1`로 정한다.
pub fn scroll_area(
    body: Stateful<Div>,
    handle: &ScrollHandle,
    prefix: &'static str,
    scale: f32,
) -> Div {
    scroll_area_with(body, handle, vertical_scrollbar(handle, prefix, scale))
}

/// 패널의 우측 안쪽 여백에 스크롤바를 두는 [`scroll_area`]. `body`에 오른쪽 여백이 필요 없다.
pub fn scroll_area_in_gutter(
    body: Stateful<Div>,
    handle: &ScrollHandle,
    prefix: &'static str,
    scale: f32,
) -> Div {
    scroll_area_with(
        body,
        handle,
        vertical_scrollbar_in_gutter(handle, prefix, scale),
    )
}

/// 스크롤바에 따로 처리를 붙여야 할 때 쓰는 [`scroll_area`].
pub fn scroll_area_with(body: Stateful<Div>, handle: &ScrollHandle, scrollbar: Div) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(body.min_h_0().overflow_y_scroll().track_scroll(handle))
        .child(scrollbar)
}

/// `uniform_list`의 내부 `ScrollHandle`에 연결되는 세로 스크롤바.
pub fn uniform_list_scrollbar(
    handle: &UniformListScrollHandle,
    prefix: &'static str,
    scale: f32,
) -> Div {
    let base = handle.0.borrow().base_handle.clone();
    vertical_scrollbar(&base, prefix, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_metrics_hides_when_content_fits_and_tracks_scroll_position() {
        assert!(thumb_metrics(0.0, 200.0, 2.0, 20.0, 200.0, 0.0, 0.0).is_none());

        let top = thumb_metrics(10.0, 204.0, 2.0, 20.0, 200.0, 0.0, 200.0).unwrap();
        assert!((top.thumb_height - 100.0).abs() < 0.01);
        assert!((top.thumb_top - 12.0).abs() < 0.01);

        let bottom = thumb_metrics(10.0, 204.0, 2.0, 20.0, 200.0, -200.0, 200.0).unwrap();
        assert!((bottom.thumb_top - 112.0).abs() < 0.01);
    }

    #[test]
    fn offset_from_thumb_top_clamps_to_bounds() {
        assert!((offset_from_thumb_top(12.0, 12.0, 100.0, 300.0) - 0.0).abs() < 0.01);
        assert!((offset_from_thumb_top(62.0, 12.0, 100.0, 300.0) + 150.0).abs() < 0.01);
        assert!((offset_from_thumb_top(200.0, 12.0, 100.0, 300.0) + 300.0).abs() < 0.01);
    }
}
