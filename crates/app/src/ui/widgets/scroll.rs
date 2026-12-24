use std::{
    cell::{Cell, RefCell},
    ops::Range,
};

use gpui::{
    App, Bounds, Corners, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollEvent, ScrollHandle, Stateful, UniformListScrollHandle, Window,
    canvas, div, fill, point, prelude::*, px, size, uniform_list,
};

use super::super::theme;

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

pub fn scroll_area_with(body: Stateful<Div>, handle: &ScrollHandle, scrollbar: Div) -> Div {
    scroll_area_bare(body, handle).child(scrollbar)
}

/// 스크롤바를 그리지 않는 [`scroll_area`].
#[expect(
    clippy::disallowed_methods,
    reason = "바깥 영역이 함께 움직이지 않게 막는 공용 자리"
)]
pub fn scroll_area_bare(body: Stateful<Div>, handle: &ScrollHandle) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(inner_scroll_first(handle))
        .child(body.min_h_0().overflow_y_scroll().track_scroll(handle))
}

/// 한 줄에 다 들어가지 않는 탭 줄. 열린 탭 `active`가 늘 보이게 민다. 휠은 부르는 쪽이 탭을 바꾸는 데 쓴다.
#[expect(
    clippy::disallowed_methods,
    reason = "열린 탭에 맞춰 밀 뿐, 휠로 따로 움직이지 않는 공용 자리"
)]
pub fn tab_strip(tabs: Stateful<Div>, handle: &ScrollHandle, active: usize) -> Stateful<Div> {
    handle.scroll_to_item(active);
    tabs.overflow_x_scroll().track_scroll(handle)
}

/// 높이가 같은 줄이 많은 목록. 보이는 줄만 만들고, [`scroll_area`]처럼 오른쪽 끝에 스크롤바를 겹친다.
#[expect(
    clippy::disallowed_methods,
    reason = "바깥 영역이 함께 움직이지 않게 막는 공용 자리"
)]
pub fn uniform_scroll_area<R: IntoElement>(
    id: &'static str,
    count: usize,
    rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
    handle: &UniformListScrollHandle,
    scale: f32,
) -> Div {
    let base = handle.0.borrow().base_handle.clone();
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(inner_scroll_first(&base))
        .child(
            uniform_list(id, count, rows)
                .track_scroll(handle)
                .flex_1()
                .min_h_0()
                .pr(theme::px(TRACK_WIDTH, scale)),
        )
        .child(vertical_scrollbar(&base, id, scale))
}

/// 휠이 `handle`의 영역을 움직였으면 바깥 영역은 움직이지 않게 한다. 이미 끝에 있었을 때만 넘긴다.
///
/// 버블 단계는 나중에 그린 요소부터 돌므로 스크롤하는 요소보다 앞에 둔다. GPUI는 겹친 영역을 모두
/// 움직이고 전파를 멈추지 않으며, 다음 프레임에야 위치를 범위 안으로 되돌린다:
/// <https://github.com/zed-industries/zed/pull/64594>
fn inner_scroll_first(handle: &ScrollHandle) -> impl IntoElement + use<> {
    let handle = handle.clone();
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let before = Cell::new(None);
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| match phase {
                DispatchPhase::Capture => before.set(Some(handle.offset().y)),
                DispatchPhase::Bubble => {
                    let Some(before) = before.take() else {
                        return;
                    };
                    let after = handle.offset();
                    let y = after.y.clamp(-handle.max_offset().y, Pixels::ZERO);
                    if y != after.y {
                        handle.set_offset(point(after.x, y));
                    }
                    if y != before {
                        cx.stop_propagation();
                    }
                }
            });
        },
    )
    .absolute()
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
