use std::{rc::Rc, sync::Arc, time::Instant};

use exile_core::{
    geometry::PhysicalRect,
    lab::{self, Availability, Compass, Tracker},
    settings::OverlayKind,
    state::store::utc_civil_secs,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, IntoElement, MouseButton, ObjectFit, Render, RenderImage,
    SharedString, Window, WindowId, div, img, prelude::*, px, rgb, rgba,
};

use super::theme::{self, Theme};
use crate::overlay::{
    OverlayWindow, WindowTheme, open_hidden_overlay, place_overlay_and_measure, try_initial_show,
};
use crate::ui::widgets::is_left_click;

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

pub(crate) struct Snapshot {
    image: Option<Arc<RenderImage>>,
    availability: Availability,
    markers: Vec<Marker>,
    labels: Vec<(usize, String)>,
    highlight_candidates: bool,
}

impl Snapshot {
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
        let mut highlight_candidates = false;
        if availability == Availability::Tracking
            && let (Some(compass), Some(tracker)) = (compass, tracker)
        {
            let current = tracker.current();
            highlight_candidates = current.is_none()
                && tracker
                    .last_entered_name()
                    .zip(area_name)
                    .is_some_and(|(entered, area)| entered.eq_ignore_ascii_case(area));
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
                        fill: if current == Some(index) {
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
            highlight_candidates,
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
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Lab);
        let dpi = window.scale_factor();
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
            .text_size(theme.px(theme::FONT_SIZE, dpi))
            .text_color(theme::TEXT)
            .children(self.snapshot.image.iter().map(|image| {
                img(Arc::clone(image))
                    .size_full()
                    .opacity(theme.background().a)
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
                            .when(
                                self.snapshot.highlight_candidates && marker.matches_area,
                                |room| {
                                    room.border(theme::px(2., dpi))
                                        .border_color(theme::ACCENT)
                                        .debug_selector(move || {
                                            format!("lab-candidate-room-{index}")
                                        })
                                },
                            )
                            .hover(move |room| {
                                room.border(theme::border_width(dpi))
                                    .border_color(theme::BONE)
                            })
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
                                    .bg(theme.background())
                                    .px(theme.px(6., dpi))
                                    .py(theme.px(2., dpi))
                                    .when(marker.matches_area, |label| {
                                        label.text_color(theme::ACCENT)
                                    })
                                    .child(marker.name.clone())
                                    .when(marker.matches_area, |label| {
                                        label.child(" | 길게 클릭해 위치 지정")
                                    }),
                            )
                    }),
            )
            .child(
                div()
                    .id("lab-poelab")
                    .debug_selector(|| "lab-poelab".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(icon)
                    .bg(gpui::Rgba {
                        a: theme.background().a,
                        ..rgb(icon_color)
                    })
                    .border(theme::border_width(dpi))
                    .border_color(theme::LINE_STRONG)
                    .cursor_pointer()
                    .on_click(cx.listener(|view, click: &ClickEvent, window, _| {
                        if is_left_click(click) {
                            (view.on_action)(
                                window.window_handle().window_id(),
                                Action::OpenPoelab,
                            );
                        }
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
            open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::Lab),
                rect,
                dpi,
                |_, _| LabView {
                    snapshot,
                    physical_width: rect.width,
                    hovered: None,
                    pressed: None,
                    on_action: Rc::new(on_action),
                },
            )
        })?;
        let lab = Self {
            window,
            placed: rect,
            has_image,
            stamp,
        };
        let hwnd = lab.window.hwnd();
        match try_initial_show(hwnd, WindowMode::Interactive, rect, foreground) {
            Ok(true) => Ok(Some(lab)),
            result => {
                lab.close(cx);
                result.map(|_| None)
            }
        }
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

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
                    // 커서가 같은 자리의 방에 머물면 GPUI가 호버를 다시 알리지 않는다.
                    let place = |markers: &[Marker], index: usize| {
                        markers.get(index).map(|room| (room.x, room.y, room.dim))
                    };
                    view.hovered = view.hovered.filter(|&index| {
                        let new = place(&snapshot.markers, index);
                        new.is_some() && new == place(&view.snapshot.markers, index)
                    });
                    view.snapshot = snapshot;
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, TestAppContext};

    use super::*;

    #[test]
    fn lost_lab_position_outlines_matching_rooms_until_placement() {
        let compass = Compass {
            date: None,
            difficulty: "Merciless".into(),
            rooms: ["Candidate", "Candidate", "Other"]
                .into_iter()
                .enumerate()
                .map(|(index, name)| lab::Room {
                    id: index.to_string(),
                    name: name.into(),
                    x: 100. + 100. * index as f32,
                    y: 100.,
                    exits: Vec::new(),
                })
                .collect(),
        };
        let mut tracker = Tracker::start(&compass, "labyrinth", Some("Other"), Some(1));
        assert_eq!(tracker.current(), Some(2));
        tracker.on_area(&compass, "labyrinth", Some(2));
        tracker.on_entered(&compass, "Candidate");
        assert_eq!(tracker.current(), None);

        let image = Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]));
        let snapshot = |tracker: &Tracker, area| {
            Snapshot::new(
                Some(Arc::clone(&image)),
                Some(&compass),
                Some(tracker),
                area,
                0,
            )
        };
        assert!(!snapshot(&tracker, None).highlight_candidates);
        assert!(!snapshot(&tracker, Some("Other")).highlight_candidates);
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let placed = Rc::new(RefCell::new(Vec::new()));
        let actions = Rc::clone(&placed);
        let (view, cx) = app.add_window_view(|_, _| LabView {
            snapshot: snapshot(&tracker, Some("Candidate")),
            physical_width: 470,
            hovered: None,
            pressed: None,
            on_action: Rc::new(move |_, action| actions.borrow_mut().push(action)),
        });
        cx.simulate_resize(gpui::size(px(470.), px(222.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("lab-candidate-room-0").is_some());
        let second = cx.debug_bounds("lab-candidate-room-1").unwrap().center();
        assert!(cx.debug_bounds("lab-candidate-room-2").is_none());
        assert!(cx.update(|_, cx| view.read(cx).hovered.is_none()));

        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(second, MouseButton::Left, modifiers);
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                let (index, start) = view.pressed.as_mut().unwrap();
                assert_eq!(*index, 1);
                *start -= std::time::Duration::from_millis(250);
            });
        });
        cx.simulate_mouse_up(second, MouseButton::Left, modifiers);
        assert!(matches!(placed.borrow().as_slice(), [Action::Place(1)]));
        assert!(tracker.place(&compass, 1, "Candidate"));
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.snapshot = snapshot(&tracker, Some("Candidate"));
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("lab-candidate-room-0").is_none());
        assert!(cx.debug_bounds("lab-candidate-room-1").is_none());
    }

    #[test]
    fn refreshed_layout_keeps_the_hovered_room() {
        let compass = Compass {
            date: None,
            difficulty: "Merciless".into(),
            rooms: vec![lab::Room {
                id: "0".into(),
                name: "Candidate".into(),
                x: 100.,
                y: 100.,
                exits: Vec::new(),
            }],
        };
        let tracker = Tracker::start(&compass, "labyrinth", Some("Candidate"), Some(0));
        let image = Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]));
        let tracking = || {
            Snapshot::new(
                Some(Arc::clone(&image)),
                Some(&compass),
                Some(&tracker),
                Some("Candidate"),
                0,
            )
        };
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        };
        let placed = lab_rect(client, true);
        let view = LabView {
            snapshot: tracking(),
            physical_width: placed.width,
            hovered: Some(0),
            pressed: None,
            on_action: Rc::new(|_, _| {}),
        };
        let mut lab = LabWindow {
            window: OverlayWindow::test_window(
                &mut app,
                WindowTheme::Overlay(OverlayKind::Lab),
                view,
            ),
            placed,
            has_image: true,
            stamp: (0, 0),
        };
        let view = lab.window.handle().root(&mut app).unwrap();

        assert!(lab.sync(&mut app.to_async(), client, (1, 0), tracking));
        assert_eq!(app.read(|cx| view.read(cx).hovered), Some(0));
        let mut other = compass.clone();
        other.rooms[0].x = 300.;
        let moved = || {
            Snapshot::new(
                Some(Arc::clone(&image)),
                Some(&other),
                Some(&tracker),
                Some("Candidate"),
                0,
            )
        };
        assert!(lab.sync(&mut app.to_async(), client, (2, 0), moved));
        assert_eq!(app.read(|cx| view.read(cx).hovered), None);
        app.update(|cx| view.update(cx, |view, _| view.hovered = Some(0)));
        let untracked = || Snapshot::new(Some(Arc::clone(&image)), None, None, None, 0);
        assert!(lab.sync(&mut app.to_async(), client, (3, 0), untracked));
        assert_eq!(app.read(|cx| view.read(cx).hovered), None);
    }

    #[test]
    fn poelab_button_requires_a_left_button_press_and_release() {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, "Malgun Gothic", 14);
        let actions = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&actions);
        let (_, cx) = app.add_window_view(|_, _| LabView {
            snapshot: Snapshot::new(None, None, None, None, 0),
            physical_width: ICON_SIZE,
            hovered: None,
            pressed: None,
            on_action: Rc::new(move |_, action| received.borrow_mut().push(action)),
        });
        let center = cx.debug_bounds("lab-poelab").unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.simulate_mouse_down(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
        assert!(actions.borrow().is_empty());

        cx.simulate_click(center, modifiers);
        assert!(matches!(actions.borrow().as_slice(), [Action::OpenPoelab]));
    }
}
