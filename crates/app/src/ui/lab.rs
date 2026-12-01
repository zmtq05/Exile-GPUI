//! 미궁 배치 오버레이. 배치 그림 위에 방 마커와 이웃 방 약어, 상태 아이콘을 얹는다.
//! 마우스를 받지만 활성화되지 않는 창이라 게임이 전경을 유지한다.

use std::{rc::Rc, sync::Arc, time::Instant};

use exile_core::{
    geometry::PhysicalRect,
    lab::{self, Availability, Compass, Tracker},
    state::store::utc_civil_secs,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, IntoElement, MouseButton, ObjectFit, Render, RenderImage, SharedString,
    Window, WindowId, div, img, prelude::*, px, rgb, rgba,
};

use super::theme::{self, Theme};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

/// 좌상단 상태 아이콘의 한 변(물리 픽셀).
const ICON_SIZE: u32 = 32;
const PLACE_HOLD_MS: u128 = 250;
const CURRENT: u32 = 0x8F45EEB8;
const VISITED: u32 = 0x33BD64A8;

#[derive(Clone, Copy)]
pub(crate) enum Action {
    OpenPoelab,
    Place(usize),
}

struct Marker {
    x: f32,
    y: f32,
    dim: f32,
    name: SharedString,
    matches_area: bool,
    fill: u32,
}

/// 창을 그릴 때 필요한 값. 추적 상태가 바뀔 때마다 새로 만든다.
pub(crate) struct Snapshot {
    image: Option<Arc<RenderImage>>,
    availability: Availability,
    markers: Vec<Marker>,
    labels: Vec<(usize, String)>,
}

impl Snapshot {
    /// `epoch_day`는 UTC 기준 Unix epoch부터의 날 수다. 날짜가 지난 자료는 마커를 그리지 않는다.
    pub(crate) fn new(
        image: Option<Arc<RenderImage>>,
        compass: Option<&Compass>,
        tracker: Option<&Tracker>,
        area_name: Option<&str>,
        epoch_day: u64,
    ) -> Self {
        let (year, month, day, ..) = utc_civil_secs(epoch_day * 86_400);
        let today = format!("{year:04}{month:02}{day:02}");
        let availability = lab::availability(image.is_some(), compass, &today);
        let mut markers = Vec::new();
        let mut labels = Vec::new();
        if availability == Availability::Tracking
            && let (Some(compass), Some(tracker)) = (compass, tracker)
        {
            markers = compass
                .rooms
                .iter()
                .enumerate()
                .map(|(index, room)| {
                    let (x, y, dim) = lab::marker_rect(room, 1.);
                    Marker {
                        x,
                        y,
                        dim,
                        name: room.name.clone().into(),
                        matches_area: area_name
                            .is_some_and(|name| room.name.eq_ignore_ascii_case(name)),
                        fill: if tracker.current() == Some(index) {
                            CURRENT
                        } else if tracker.visited(index) {
                            VISITED
                        } else {
                            0
                        },
                    }
                })
                .collect();
            labels = tracker.neighbor_labels(compass);
        }
        Self {
            image,
            availability,
            markers,
            labels,
        }
    }
}

struct LabView {
    snapshot: Snapshot,
    physical_width: u32,
    hovered: Option<usize>,
    pressed: Option<(usize, Instant)>,
    on_action: Rc<dyn Fn(WindowId, Action)>,
}

impl Render for LabView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let dpi = window.scale_factor();
        // 배치 그림 한 칸의 논리 픽셀.
        let scale = self.physical_width as f32 / lab::LAYOUT_WIDTH / dpi;
        let icon_color = match self.snapshot.availability {
            Availability::Missing => 0xB73737,
            Availability::ImageOnly => 0xB88716,
            Availability::Tracking => 0x287B40,
        };
        let icon = theme::px(ICON_SIZE as f32, dpi);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x161616))
            .font_family(theme.font_family.clone())
            .text_size(theme.px(theme::FONT_SIZE, dpi))
            .text_color(theme::TEXT)
            .children(self.snapshot.image.iter().map(|image| {
                img(Arc::clone(image))
                    .size_full()
                    .object_fit(ObjectFit::Fill)
            }))
            .children(
                self.snapshot
                    .markers
                    .iter()
                    .enumerate()
                    .map(|(index, marker)| {
                        div()
                            .id(("lab-room", index))
                            .absolute()
                            .left(px(marker.x * scale))
                            .top(px(marker.y * scale))
                            .size(px(marker.dim * scale))
                            .bg(rgba(marker.fill))
                            .hover(|room| room.border_1().border_color(rgb(0xEFEFEF)))
                            .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                                if *hovered {
                                    view.hovered = Some(index);
                                } else if view.hovered == Some(index) {
                                    view.hovered = None;
                                }
                                cx.notify();
                            }))
                            .when(marker.matches_area, |room| {
                                room.cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |view, _, _, _| {
                                            view.pressed = Some((index, Instant::now()));
                                        }),
                                    )
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(move |view, _, window, _| {
                                            if let Some((pressed, start)) = view.pressed.take()
                                                && pressed == index
                                                && start.elapsed().as_millis() >= PLACE_HOLD_MS
                                            {
                                                (view.on_action)(
                                                    window.window_handle().window_id(),
                                                    Action::Place(index),
                                                );
                                            }
                                        }),
                                    )
                                    .on_mouse_up_out(
                                        MouseButton::Left,
                                        cx.listener(move |view, _, _, _| {
                                            if view
                                                .pressed
                                                .is_some_and(|(pressed, _)| pressed == index)
                                            {
                                                view.pressed = None;
                                            }
                                        }),
                                    )
                            })
                    }),
            )
            .children(self.snapshot.labels.iter().map(|(index, label)| {
                let marker = &self.snapshot.markers[*index];
                div()
                    .absolute()
                    .left(px((marker.x - marker.dim / 2.) * scale))
                    .top(px((marker.y - marker.dim / 2.) * scale))
                    .w(px(marker.dim * 2. * scale))
                    .text_center()
                    .text_size(px((marker.dim / 2. * scale).max(8.)))
                    .child(label.clone())
            }))
            .children(
                self.hovered
                    .and_then(|index| self.snapshot.markers.get(index))
                    .map(|marker| {
                        div()
                            .absolute()
                            .top_0()
                            .left(icon)
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .bg(theme::BACKGROUND)
                                    .px(theme.px(6., dpi))
                                    .py(theme.px(2., dpi))
                                    .when(marker.matches_area, |label| {
                                        label.text_color(rgb(0x87E399))
                                    })
                                    .child(marker.name.clone())
                                    .when(marker.matches_area, |label| {
                                        label.child(" · 길게 클릭해 위치 지정")
                                    }),
                            )
                    }),
            )
            .child(
                div()
                    .id("lab-poelab")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(icon)
                    .bg(rgb(icon_color))
                    .border_1()
                    .border_color(rgb(0xEFEFEF))
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, window, _| {
                        (view.on_action)(window.window_handle().window_id(), Action::OpenPoelab);
                    })),
            )
    }
}

pub(crate) struct LabWindow {
    window: OverlayWindow<LabView>,
    placed: PhysicalRect,
    has_image: bool,
    stamp: (u64, u64),
}

impl LabWindow {
    pub(crate) fn open(
        cx: &mut AsyncApp,
        client: PhysicalRect,
        dpi: f32,
        stamp: (u64, u64),
        snapshot: Snapshot,
        foreground: impl FnOnce() -> bool,
        on_action: impl Fn(WindowId, Action) + 'static,
    ) -> anyhow::Result<Option<Self>> {
        let has_image = snapshot.image.is_some();
        let rect = lab_rect(client, has_image);
        let window = cx.update(|cx| {
            open_hidden_overlay(cx, rect, dpi, |_, _| LabView {
                snapshot,
                physical_width: rect.width,
                hovered: None,
                pressed: None,
                on_action: Rc::new(on_action),
            })
        })?;
        let lab = Self {
            window,
            placed: rect,
            has_image,
            stamp,
        };
        let hwnd = lab.window.hwnd();
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Interactive) {
            lab.close(cx);
            return Err(error);
        }
        if place_overlay_and_measure(hwnd, rect) != Some(rect) || !foreground() {
            lab.close(cx);
            return Ok(None);
        }
        window::show(hwnd);
        Ok(Some(lab))
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    /// 게임 창이나 내용이 바뀌었으면 다시 놓고 그린다. 놓을 수 없으면 `false`.
    pub(crate) fn sync(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        stamp: (u64, u64),
        snapshot: impl FnOnce() -> Snapshot,
    ) -> bool {
        let changed = self.stamp != stamp;
        let snapshot = changed.then(snapshot);
        let has_image = snapshot
            .as_ref()
            .map_or(self.has_image, |snapshot| snapshot.image.is_some());
        let rect = lab_rect(client, has_image);
        let moved = self.placed != rect;
        if moved && place_overlay_and_measure(self.window.hwnd(), rect) != Some(rect) {
            return false;
        }
        self.placed = rect;
        self.has_image = has_image;
        self.stamp = stamp;
        if moved || changed {
            let _ = self.window.handle().update(cx, |view, window, cx| {
                view.physical_width = rect.width;
                if let Some(snapshot) = snapshot {
                    if let Some(old) = &view.snapshot.image
                        && !snapshot
                            .image
                            .as_ref()
                            .is_some_and(|new| Arc::ptr_eq(old, new))
                    {
                        cx.drop_image(Arc::clone(old), Some(window));
                    }
                    view.snapshot = snapshot;
                    view.hovered = None;
                    view.pressed = None;
                }
                cx.notify();
            });
        }
        true
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        let _ = self.window.handle().update(cx, |view, window, cx| {
            if let Some(image) = view.snapshot.image.take() {
                cx.drop_image(image, Some(window));
            }
        });
        self.window.close(cx);
    }
}

/// 게임 클라이언트 하단 중앙. 그림이 없으면 아이콘만 둔다.
fn lab_rect(client: PhysicalRect, has_image: bool) -> PhysicalRect {
    let (width, height) = if has_image {
        lab::layout_size(client.width)
    } else {
        (ICON_SIZE, ICON_SIZE)
    };
    PhysicalRect {
        x: client.x + (client.width as i32 - width as i32) / 2,
        y: client.y + client.height as i32 - height as i32,
        width,
        height,
    }
}
