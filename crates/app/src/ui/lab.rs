use crate::ui::widgets::Pressable as _;
use exile_core::input::scene::{Surface, SurfaceKind};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    lab::{self, Availability, Compass, Tracker},
    settings::OverlayKind,
    state::store::utc_civil_secs,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, FontWeight, IntoElement, MouseButton, ObjectFit, Render, RenderImage, Rgba,
    SharedString, Window, WindowId, div, img, prelude::*, px, relative,
};

use super::theme::{self, Theme};
use crate::overlay::{
    OverlayWindow, WindowTheme, open_hidden_overlay, place_overlay_and_measure, try_initial_show,
};
use crate::ui::widgets;

const CURSOR_GAP: i32 = 12;
const CARD_PADDING_Y: f32 = 10.;
const EMPTY_WIDTH: f32 = 340.;
const EMPTY_HEIGHT: f32 = 114.;
const ICON_SIZE: u32 = 32;
/// Poelab 버튼 안 브라우저 아이콘의 크기(물리 픽셀).
const LINK_ICON: f32 = 18.;
const PLACE_HOLD: Duration = Duration::from_millis(250);
/// 누르는 동안 방 아래에 차오르는 막대의 높이(물리 픽셀).
const HOLD_BAR: f32 = 3.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LabMode {
    Empty,
    Layout,
    Pending,
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    OpenPoelab,
    ConfirmImage(u64),
    DiscardImage(u64),
    Place(usize),
}

struct Marker {
    x: f32,
    y: f32,
    dim: f32,
    name: SharedString,
    matches_area: bool,
    fill: Rgba,
}

pub(crate) struct Snapshot {
    image: Option<Arc<RenderImage>>,
    pending_token: Option<u64>,
    availability: Availability,
    markers: Vec<Marker>,
    labels: Vec<(usize, String)>,
    highlight_candidates: bool,
}

impl Snapshot {
    fn mode(&self) -> LabMode {
        if self.pending_token.is_some() {
            LabMode::Pending
        } else if self.image.is_some() {
            LabMode::Layout
        } else {
            LabMode::Empty
        }
    }

    pub(crate) fn pending(image: Arc<RenderImage>, token: u64) -> Self {
        Self {
            pending_token: Some(token),
            ..Self::new(Some(image), None, None, None, 0)
        }
    }

    fn poelab_label(&self) -> &'static str {
        match self.availability {
            Availability::Missing => "Poelab 열기 (오늘 배치도 필요)",
            Availability::ImageOnly => "Poelab 열기 (배치도만 표시)",
            Availability::Tracking => "Poelab 열기 (위치 추적 가능)",
        }
    }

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
                            theme::LAB_CURRENT
                        } else if tracker.visited(index) {
                            theme::LAB_VISITED
                        } else {
                            gpui::transparent_black().into()
                        },
                    }
                })
                .collect();
            labels = tracker.neighbor_labels(compass);
        }
        Self {
            image,
            pending_token: None,
            availability,
            markers,
            labels,
            highlight_candidates,
        }
    }
}

struct PoelabHint(gpui::Entity<LabView>);

impl Render for PoelabHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Lab);
        let label = self.0.read(cx).snapshot.poelab_label();
        // 툴팁은 루트 뷰 바깥 레이어에서 그려지므로 글꼴을 직접 지정한다.
        widgets::panel(theme, scale)
            .font(theme.font())
            .debug_selector(move || format!("lab-poelab-hint:{label}"))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.muted_text)
            .whitespace_nowrap()
            .child(label)
    }
}

struct LabView {
    snapshot: Snapshot,
    physical_width: u32,
    physical_height: u32,
    hovered: Option<usize>,
    pressed: Option<(usize, Instant)>,
    on_action: Rc<dyn Fn(WindowId, Action)>,
}

impl Render for LabView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Lab);
        let dpi = window.scale_factor();
        let layout = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_size(theme.px(theme::FONT_SIZE, dpi))
            .text_color(theme.colors.text);
        if self.snapshot.mode() == LabMode::Empty {
            let mut font_size = theme.font_size;
            while font_size > 1
                && (theme::whole_px(EMPTY_WIDTH, font_size) > self.physical_width
                    || theme::whole_px(EMPTY_HEIGHT, font_size) > self.physical_height)
            {
                font_size -= 1;
            }
            let theme = &Theme {
                font_size,
                ..theme.clone()
            };
            return widgets::panel(theme, dpi)
                .debug_selector(|| "lab-empty-card".into())
                .size_full()
                .overflow_hidden()
                .px(theme.px(12., dpi))
                .py(theme.px(CARD_PADDING_Y, dpi))
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(6., dpi))
                        .child(
                            div()
                                .flex_shrink_0()
                                .size(theme.px(18., dpi))
                                .rounded(theme.radius(theme::Radius::Control, dpi))
                                .bg(theme::LAB_MISSING)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(theme.colors.text)
                                .debug_selector(|| "lab-status-missing".into())
                                .child(widgets::icon(widgets::Icon::Close, theme.px(12., dpi))),
                        )
                        .child(
                            div()
                                .text_size(theme.px(theme::TEXT_HEAD, dpi))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.colors.text)
                                .child("미궁 배치도 없음"),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "lab-empty-guide".into())
                        .text_size(theme.px(theme::TEXT_SUB, dpi))
                        .line_height(theme.px(17., dpi))
                        .text_color(theme.colors.muted_text)
                        .child(crate::ui::keep_all::keep_all(
                            "Poelab에서 배치 그림과 추적 자료를 복사하면 가져옵니다.",
                        )),
                )
                .child(
                    widgets::button("Poelab 열기", widgets::ButtonKind::Primary, theme, dpi)
                        .w_full()
                        .flex_row_reverse()
                        .gap(theme.px(5., dpi))
                        .child(
                            widgets::icon(widgets::Icon::Browser, theme.px(14., dpi))
                                .debug_selector(|| "lab-poelab-icon".into()),
                        )
                        .debug_selector(|| "lab-poelab".into())
                        .pressable(
                            "lab-poelab",
                            true,
                            cx.listener(|view, _, window, _| {
                                (view.on_action)(
                                    window.window_handle().window_id(),
                                    Action::OpenPoelab,
                                );
                            }),
                        )
                        .role(gpui::Role::Button)
                        .aria_label(self.snapshot.poelab_label()),
                );
        }
        if let Some(token) = self.snapshot.pending_token {
            const WARNING: &str = "그림만 저장하면 기존 위치 추적 자료가 삭제됩니다.";
            let span = WARNING.chars().count() as f32 * theme::TEXT_SUB;
            let max_font = (self.physical_width as f32 * theme::FONT_SIZE / span) as u8;
            let theme = &Theme {
                font_size: theme.font_size.min(max_font.max(1)),
                ..theme.clone()
            };
            let button = |id: &'static str, label: &'static str, kind, action| {
                widgets::button(label, kind, theme, dpi)
                    .debug_selector(move || id.into())
                    .pressable(
                        (id, token),
                        true,
                        cx.listener(move |view, _, window, _| {
                            (view.on_action)(window.window_handle().window_id(), action);
                        }),
                    )
                    .role(gpui::Role::Button)
                    .aria_label(label)
            };
            return layout
                .flex()
                .flex_col()
                .bg(theme.background())
                .gap(theme.px(4., dpi))
                .pb(theme.px(4., dpi))
                .children(self.snapshot.image.iter().map(|image| {
                    img(Arc::clone(image))
                        .debug_selector(|| "lab-preview".into())
                        .opacity(theme.background().a)
                        .w_full()
                        .min_h_0()
                        .flex_1()
                        .object_fit(ObjectFit::Contain)
                }))
                .child(
                    div()
                        .text_center()
                        .text_size(theme.px(theme::TEXT_SUB, dpi))
                        .child(WARNING),
                )
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .gap(theme.px(6., dpi))
                        .child(button(
                            "lab-confirm-image",
                            "그림만 저장",
                            widgets::ButtonKind::Primary,
                            Action::ConfirmImage(token),
                        ))
                        .child(button(
                            "lab-discard-image",
                            crate::copy::action::CANCEL,
                            widgets::ButtonKind::Quiet,
                            Action::DiscardImage(token),
                        )),
                );
        }
        let scale = self.physical_width as f32 / lab::LAYOUT_WIDTH / dpi;
        let (icon_color, mark, status) = match self.snapshot.availability {
            Availability::Missing => (
                theme::LAB_MISSING,
                widgets::Icon::Close,
                "lab-status-missing",
            ),
            Availability::ImageOnly => (
                theme::LAB_IMAGE_ONLY,
                widgets::Icon::Minus,
                "lab-status-image",
            ),
            Availability::Tracking => (
                theme::LAB_TRACKING,
                widgets::Icon::Check,
                "lab-status-tracking",
            ),
        };
        let now = cx.background_executor().now();
        let held = self.pressed.map(|(index, start)| {
            let fill = now
                .saturating_duration_since(start)
                .div_duration_f32(PLACE_HOLD)
                .min(1.);
            (index, fill)
        });
        if held.is_some_and(|(_, fill)| fill < 1.) {
            window.request_animation_frame();
        }
        let icon = theme::px(ICON_SIZE as f32, dpi);
        layout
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
                            .bg(marker.fill)
                            .children(held.filter(|held| held.0 == index).map(|(_, fill)| {
                                div()
                                    .debug_selector(|| "lab-hold".into())
                                    .absolute()
                                    .left_0()
                                    .bottom_0()
                                    .h(theme::px(HOLD_BAR, dpi))
                                    .w(relative(fill))
                                    .bg(theme.colors.positive)
                            }))
                            .when(
                                self.snapshot.highlight_candidates && marker.matches_area,
                                |room| {
                                    room.border(theme::px(2., dpi))
                                        .border_color(theme.colors.accent)
                                        .debug_selector(move || {
                                            format!("lab-candidate-room-{index}")
                                        })
                                },
                            )
                            .hover(move |room| {
                                room.border(theme::border_width(dpi))
                                    .border_color(theme.colors.text)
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
                                        cx.listener(move |view, _, _, cx| {
                                            let now = cx.background_executor().now();
                                            view.pressed = Some((index, now));
                                            cx.notify();
                                        }),
                                    )
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(move |view, _, window, cx| {
                                            cx.notify();
                                            let now = cx.background_executor().now();
                                            if let Some((pressed, start)) = view.pressed.take()
                                                && pressed == index
                                                && now.saturating_duration_since(start)
                                                    >= PLACE_HOLD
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
                                        cx.listener(move |view, _, _, cx| {
                                            if view
                                                .pressed
                                                .is_some_and(|(pressed, _)| pressed == index)
                                            {
                                                view.pressed = None;
                                                cx.notify();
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
                                        label.text_color(theme.colors.accent_text)
                                    })
                                    .child(marker.name.clone())
                                    .when(marker.matches_area, |label| {
                                        label.flex().items_center().gap(theme.px(6., dpi)).child(
                                            widgets::hint_pair(
                                                &[widgets::HintInput::Hold(
                                                    widgets::MousePart::Left,
                                                )],
                                                "위치 지정",
                                                theme,
                                                dpi,
                                            ),
                                        )
                                    }),
                            )
                    }),
            )
            .child(
                div()
                    .debug_selector(|| "lab-poelab".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(icon)
                    .bg(Rgba {
                        a: theme.background().a,
                        ..icon_color
                    })
                    .border(theme::border_width(dpi))
                    .border_color(theme.colors.line_strong)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        widgets::icon(widgets::Icon::Browser, theme::px(LINK_ICON, dpi))
                            .text_color(theme.colors.text)
                            .debug_selector(|| "lab-poelab-icon".into()),
                    )
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .bottom_0()
                            .rounded(theme.radius(theme::Radius::Control, dpi))
                            .bg(theme.colors.settings_chrome)
                            .text_color(theme.colors.text)
                            .debug_selector(move || status.into())
                            .child(widgets::icon(mark, theme::px(13., dpi))),
                    )
                    .cursor_pointer()
                    .hover(|button| button.border_color(theme.colors.text))
                    .pressable(
                        "lab-poelab",
                        true,
                        cx.listener(|view, _, window, _| {
                            (view.on_action)(
                                window.window_handle().window_id(),
                                Action::OpenPoelab,
                            );
                        }),
                    )
                    .role(gpui::Role::Button)
                    .aria_label(self.snapshot.poelab_label())
                    .tooltip({
                        let lab = cx.entity();
                        move |_, cx| cx.new(|_| PoelabHint(lab.clone())).into()
                    }),
            )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LabTarget {
    pub(crate) client: PhysicalRect,
    pub(crate) read_cursor: fn() -> Option<PhysicalPoint>,
}

pub(crate) struct LabWindow {
    window: OverlayWindow<LabView>,
    placed: PhysicalRect,
    mode: LabMode,
    cursor: Option<PhysicalPoint>,
    stamp: (u64, u64),
}

impl LabWindow {
    #[cfg(test)]
    pub(crate) fn test_open(app: &mut gpui::TestAppContext) -> Self {
        let placed = lab_rect(
            PhysicalRect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            None,
            LabMode::Empty,
            theme::FONT_SIZE as u8,
        );
        let view = LabView {
            snapshot: Snapshot::new(None, None, None, None, 0),
            physical_width: placed.width,
            physical_height: placed.height,
            hovered: None,
            pressed: None,
            on_action: Rc::new(|_, _| {}),
        };
        Self {
            window: OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::Lab), view),
            placed,
            mode: LabMode::Empty,
            cursor: None,
            stamp: (0, 0),
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn with_test_hwnd(self, hwnd: exile_platform::Hwnd) -> Self {
        Self {
            window: self.window.with_test_hwnd(hwnd),
            ..self
        }
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub(crate) async fn open(
        cx: &mut AsyncApp,
        target: LabTarget,
        dpi: f32,
        stamp: (u64, u64),
        snapshot: Snapshot,
        foreground: impl FnOnce() -> bool,
        on_action: impl Fn(WindowId, Action) + 'static,
    ) -> anyhow::Result<Option<Self>> {
        let mode = snapshot.mode();
        let font_size = cx.update(|cx| cx.global::<Theme>().font_sizes().of(OverlayKind::Lab));
        let cursor = if mode == LabMode::Empty {
            (target.read_cursor)()
        } else {
            None
        };
        let rect = lab_rect(target.client, cursor, mode, font_size);
        let window = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::Lab),
            rect,
            dpi,
            move |_, _| LabView {
                snapshot,
                physical_width: rect.width,
                physical_height: rect.height,
                hovered: None,
                pressed: None,
                on_action: Rc::new(on_action),
            },
        )
        .await?;
        let lab = Self {
            window,
            placed: rect,
            mode,
            cursor,
            stamp,
        };
        let hwnd = lab.window.hwnd();
        match try_initial_show(
            hwnd,
            SurfaceKind::Layout,
            WindowMode::Interactive,
            rect,
            None,
            foreground,
        ) {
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
        target: LabTarget,
        stamp: (u64, u64),
        snapshot: impl FnOnce() -> Snapshot,
    ) -> bool {
        let changed = self.stamp != stamp;
        let snapshot = changed.then(snapshot);
        let mode = snapshot.as_ref().map_or(self.mode, Snapshot::mode);
        let font_size = cx.update(|cx| cx.global::<Theme>().font_sizes().of(OverlayKind::Lab));
        let cursor = match mode {
            LabMode::Empty if self.mode == LabMode::Empty => self.cursor,
            LabMode::Empty => (target.read_cursor)(),
            LabMode::Layout | LabMode::Pending => None,
        };
        let rect = lab_rect(target.client, cursor, mode, font_size);
        let moved = self.placed != rect;
        if moved && place_overlay_and_measure(self.window.hwnd(), rect) != Some(rect) {
            return false;
        }
        self.placed = rect;
        self.mode = mode;
        self.cursor = cursor;
        self.stamp = stamp;
        if moved || changed {
            let _ = self.window.handle().update(cx, |view, window, cx| {
                view.physical_width = rect.width;
                view.physical_height = rect.height;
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

fn lab_rect(
    client: PhysicalRect,
    cursor: Option<PhysicalPoint>,
    mode: LabMode,
    font_size: u8,
) -> PhysicalRect {
    match mode {
        LabMode::Layout | LabMode::Pending => {
            let (width, height) = lab::layout_size(client.width);
            PhysicalRect {
                x: client.x + (client.width as i32 - width as i32) / 2,
                y: client.y + client.height as i32 - height as i32,
                width,
                height,
            }
        }
        LabMode::Empty => {
            let width = theme::whole_px(EMPTY_WIDTH, font_size).min(client.width.max(1));
            let height = theme::whole_px(EMPTY_HEIGHT, font_size).min(client.height.max(1));
            let client_right = client.x + client.width as i32;
            let client_bottom = client.y + client.height as i32;
            let max_x = (client_right - width as i32).max(client.x);
            let max_y = (client_bottom - height as i32).max(client.y);
            if let Some(cursor) = cursor {
                let right = cursor.x + CURSOR_GAP;
                let x = if right <= max_x {
                    right
                } else {
                    cursor.x - CURSOR_GAP - width as i32
                };
                let button_center =
                    theme::whole_px(CARD_PADDING_Y + theme::BUTTON_HEIGHT / 2., font_size) as i32;
                let bottom = if cursor.y + button_center <= client_bottom {
                    cursor.y + button_center
                } else {
                    cursor.y - CURSOR_GAP
                };
                return PhysicalRect {
                    x: x.clamp(client.x, max_x),
                    y: (bottom - height as i32).clamp(client.y, max_y),
                    width,
                    height,
                };
            }
            let x = (client.x + (client.width as i32 - width as i32) / 2).clamp(client.x, max_x);
            let bottom_margin = (client.height / 25).max(theme::whole_px(16., font_size));
            let y = (client_bottom - bottom_margin as i32 - height as i32).clamp(client.y, max_y);
            PhysicalRect {
                x,
                y,
                width,
                height,
            }
        }
    }
}

/// `tests/ui_shots.rs`가 게임 없이 그리는 지도. 방 `hovered`에 커서를 둔 모습이다.
#[cfg(debug_assertions)]
pub fn gallery(
    image: image::RgbaImage,
    compass: &Compass,
    tracker: &Tracker,
    area_name: &str,
    hovered: usize,
    width: u32,
) -> impl Render + use<> {
    let image = Arc::new(RenderImage::new([image::Frame::new(image)]));
    let physical_height = (f64::from(width) * f64::from(lab::LAYOUT_HEIGHT)
        / f64::from(lab::LAYOUT_WIDTH))
    .round() as u32;
    LabView {
        snapshot: Snapshot::new(
            Some(image),
            Some(compass),
            Some(tracker),
            Some(area_name),
            0,
        ),
        physical_width: width,
        physical_height,
        hovered: Some(hovered),
        pressed: None,
        on_action: Rc::new(|_, _| {}),
    }
}

#[cfg(debug_assertions)]
pub fn gallery_empty(font_size: u8) -> ((u32, u32), impl Render + use<>) {
    let size = (
        theme::whole_px(EMPTY_WIDTH, font_size),
        theme::whole_px(EMPTY_HEIGHT, font_size),
    );
    let view = LabView {
        snapshot: Snapshot::new(None, None, None, None, 0),
        physical_width: size.0,
        physical_height: size.1,
        hovered: None,
        pressed: None,
        on_action: Rc::new(|_, _| {}),
    };
    (size, view)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use std::time::Duration;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;

    fn one_room() -> Compass {
        Compass {
            date: None,
            difficulty: "Merciless".into(),
            rooms: vec![lab::Room {
                id: "0".into(),
                name: "Candidate".into(),
                x: 100.,
                y: 100.,
                exits: Vec::new(),
            }],
        }
    }

    type Placed = Rc<RefCell<Vec<Action>>>;

    fn test_image() -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]))
    }

    #[gpui::test]
    fn pending_image_buttons_apply_to_the_previewed_import(app: &mut TestAppContext) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 48);
        let snapshot = Snapshot::pending(test_image(), 37);
        assert!(snapshot.markers.is_empty());
        let actions = Placed::default();
        let received = Rc::clone(&actions);
        let (_, mut cx) = app.add_window_view(|_, _| LabView {
            snapshot,
            physical_width: 470,
            physical_height: 222,
            hovered: None,
            pressed: None,
            on_action: Rc::new(move |_, action| received.borrow_mut().push(action)),
        });
        let size = gpui::size(px(470.), px(222.));
        cx.simulate_resize(size);
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("lab-poelab").is_none());
        let preview = cx.debug_bounds("lab-preview").unwrap();
        assert!(preview.size.height >= size.height / 2.);
        for id in ["lab-confirm-image", "lab-discard-image"] {
            let button = cx.debug_bounds(id).expect(id);
            assert!(button.top() >= preview.bottom() && button.bottom() <= size.height);
            assert!(button.left() >= px(0.) && button.right() <= size.width);
            cx.simulate_click(button.center(), Modifiers::default());
        }
        assert!(matches!(
            actions.borrow().as_slice(),
            [Action::ConfirmImage(37), Action::DiscardImage(37)]
        ));
    }

    fn show_lab(app: &mut TestAppContext) -> (VisualTestContext, Placed) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let compass = one_room();
        let tracker = Tracker::start(&compass, "labyrinth", Some("Candidate"), Some(0));
        let image = Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]));
        let snapshot = Snapshot::new(
            Some(image),
            Some(&compass),
            Some(&tracker),
            Some("Candidate"),
            0,
        );
        let placed = Placed::default();
        let actions = Rc::clone(&placed);
        let (_, cx) = app.add_window_view(|_, _| LabView {
            snapshot,
            physical_width: 470,
            physical_height: 222,
            hovered: None,
            pressed: None,
            on_action: Rc::new(move |_, action| actions.borrow_mut().push(action)),
        });
        cx.simulate_resize(gpui::size(px(470.), px(222.)));
        cx.run_until_parked_with_frame();
        (cx, placed)
    }

    fn room_center(cx: &mut VisualTestContext) -> gpui::Point<gpui::Pixels> {
        let (x, y, dim) = lab::marker_rect(&one_room().rooms[0], 1.);
        let dpi = cx.update(|window, _| window.scale_factor());
        let scale = 470. / lab::LAYOUT_WIDTH / dpi;
        gpui::point(px((x + dim / 2.) * scale), px((y + dim / 2.) * scale))
    }

    #[test]
    fn the_placing_hold_follows_the_scheduler_clock_and_shows_progress() {
        let mut app = TestAppContext::single();
        let (ref mut cx, placed) = show_lab(&mut app);
        let center = room_center(cx);
        let modifiers = Modifiers::default();
        assert!(cx.debug_bounds("lab-hold").is_none());

        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(249));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
        let nearly = cx.debug_bounds("lab-hold").expect("누르는 동안 진행 막대");
        cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
        cx.run_until_parked_with_frame();
        assert!(placed.borrow().is_empty());
        assert!(cx.debug_bounds("lab-hold").is_none());

        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(125));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
        let half = cx.debug_bounds("lab-hold").unwrap();
        assert!(half.size.width < nearly.size.width);
        cx.advance_clock(Duration::from_millis(125));
        cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
        assert!(matches!(placed.borrow().as_slice(), [Action::Place(0)]));
    }

    #[test]
    fn poelab_status_mark_fits_each_button_without_relying_on_color() {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let (view, ref mut cx) = app.add_window_view(|_, _| LabView {
            snapshot: Snapshot::new(Some(test_image()), None, None, None, 0),
            physical_width: 470,
            physical_height: 222,
            hovered: None,
            pressed: None,
            on_action: Rc::new(|_, _| {}),
        });
        cx.simulate_resize(gpui::size(px(470.), px(222.)));
        for (availability, status) in [
            (Availability::Missing, "lab-status-missing"),
            (Availability::ImageOnly, "lab-status-image"),
            (Availability::Tracking, "lab-status-tracking"),
        ] {
            view.update(cx, |v, cx| {
                v.snapshot.availability = availability;
                cx.notify();
            });
            cx.run_until_parked_with_frame();
            let button = cx.debug_bounds("lab-poelab").unwrap();
            let mark = cx.debug_bounds(status).expect(status);
            assert!(
                mark.size.width > px(0.)
                    && mark.right() <= button.right()
                    && mark.bottom() <= button.bottom()
            );
        }
    }

    #[test]
    fn the_poelab_button_answers_the_pointer_with_a_hint() {
        let mut app = TestAppContext::single();
        let (ref mut cx, _) = show_lab(&mut app);
        let bounds = cx.debug_bounds("lab-poelab").unwrap();
        let edge = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let scaled = bounds.scale(window.scale_factor());
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| quad.bounds == scaled)
                    .map(|quad| (quad.background.as_solid(), quad.border_color))
                    .collect::<Vec<_>>()
            })
        };
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        let hovered = edge(cx);
        let outside = gpui::point(px(200.), px(100.));
        cx.simulate_mouse_move(outside, None, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert_ne!(edge(cx), hovered);
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        cx.advance_clock(Duration::from_secs(1));
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds("lab-poelab-hint:Poelab 열기 (위치 추적 가능)")
                .is_some()
        );
        cx.update(|window, cx| {
            window
                .root::<LabView>()
                .flatten()
                .unwrap()
                .update(cx, |view, cx| {
                    view.snapshot.availability = Availability::ImageOnly;
                    cx.notify();
                })
        });
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("lab-status-image").is_some());
        assert!(
            cx.debug_bounds("lab-poelab-hint:Poelab 열기 (배치도만 표시)")
                .is_some()
        );
    }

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
        let (view, mut cx) = app.add_window_view(|_, _| LabView {
            snapshot: snapshot(&tracker, Some("Candidate")),
            physical_width: 470,
            physical_height: 222,
            hovered: None,
            pressed: None,
            on_action: Rc::new(move |_, action| actions.borrow_mut().push(action)),
        });
        cx.simulate_resize(gpui::size(px(470.), px(222.)));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("lab-candidate-room-0").is_some());
        let second = cx.debug_bounds("lab-candidate-room-1").unwrap().center();
        assert!(cx.debug_bounds("lab-candidate-room-2").is_none());
        assert!(cx.update(|_, cx| view.read(cx).hovered.is_none()));

        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(second, MouseButton::Left, modifiers);
        cx.advance_clock(Duration::from_millis(250));
        cx.simulate_mouse_up(second, MouseButton::Left, modifiers);
        assert!(matches!(placed.borrow().as_slice(), [Action::Place(1)]));
        assert!(tracker.place(&compass, 1, "Candidate"));
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.snapshot = snapshot(&tracker, Some("Candidate"));
                cx.notify();
            });
        });
        cx.run_until_parked_with_frame();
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
        let target = LabTarget {
            client,
            read_cursor: || None,
        };
        let placed = lab_rect(client, None, LabMode::Layout, 14);
        let view = LabView {
            snapshot: tracking(),
            physical_width: placed.width,
            physical_height: placed.height,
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
            mode: LabMode::Layout,
            cursor: None,
            stamp: (0, 0),
        };
        let view = lab.window.handle().root(&mut app).unwrap();

        assert!(lab.sync(&mut app.to_async(), target, (1, 0), tracking));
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
        assert!(lab.sync(&mut app.to_async(), target, (2, 0), moved));
        assert_eq!(app.read(|cx| view.read(cx).hovered), None);
        app.update(|cx| view.update(cx, |view, _| view.hovered = Some(0)));
        let untracked = || Snapshot::new(Some(Arc::clone(&image)), None, None, None, 0);
        assert!(lab.sync(&mut app.to_async(), target, (3, 0), untracked));
        assert_eq!(app.read(|cx| view.read(cx).hovered), None);
    }

    #[test]
    fn poelab_button_requires_a_left_button_press_and_release() {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, "Malgun Gothic", 14);
        let actions = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&actions);
        let (_, mut cx) = app.add_window_view(|_, _| LabView {
            snapshot: Snapshot::new(Some(test_image()), None, None, None, 0),
            physical_width: 470,
            physical_height: 222,
            hovered: None,
            pressed: None,
            on_action: Rc::new(move |_, action| received.borrow_mut().push(action)),
        });
        cx.simulate_resize(gpui::size(px(470.), px(222.)));
        cx.run_until_parked_with_frame();
        let center = cx.debug_bounds("lab-poelab").unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.simulate_mouse_down(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
        cx.run_frame();
        assert!(actions.borrow().is_empty());

        let icon = cx.debug_bounds("lab-poelab-icon").expect("브라우저 아이콘");
        let off = icon.center() - center;
        assert!(off.x.abs() <= px(0.5) && off.y.abs() <= px(0.5), "{off:?}");

        cx.simulate_click(center, modifiers);
        assert!(matches!(actions.borrow().as_slice(), [Action::OpenPoelab]));
    }

    #[gpui::test]
    fn empty_card_fits_and_opens_poelab_across_font_sizes(app: &mut TestAppContext) {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        };
        for (font_size, viewport) in [
            (14, client),
            (20, client),
            (48, client),
            (
                48,
                PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 400,
                    height: 160,
                },
            ),
        ] {
            theme::install_test_theme(app, theme::FONT_FAMILY, font_size);
            let rect = lab_rect(viewport, None, LabMode::Empty, font_size);
            let actions = Placed::default();
            let received = Rc::clone(&actions);
            let (_, mut cx) = app.add_window_view(|_, _| LabView {
                snapshot: Snapshot::new(None, None, None, None, 0),
                physical_width: rect.width,
                physical_height: rect.height,
                hovered: None,
                pressed: None,
                on_action: Rc::new(move |_, action| received.borrow_mut().push(action)),
            });
            let size = gpui::size(px(rect.width as f32), px(rect.height as f32));
            cx.simulate_resize(size);
            cx.run_until_parked_with_frame();

            let card = cx.debug_bounds("lab-empty-card").expect("empty card");
            let status = cx.debug_bounds("lab-status-missing").expect("status");
            let guide = cx.debug_bounds("lab-empty-guide").expect("guide");
            let button = cx.debug_bounds("lab-poelab").expect("button");
            let icon = cx.debug_bounds("lab-poelab-icon").expect("icon");
            for (name, bounds) in [
                ("status", status),
                ("guide", guide),
                ("button", button),
                ("icon", icon),
            ] {
                assert!(
                    bounds.size.width > px(0.)
                        && bounds.size.height > px(0.)
                        && bounds.left() >= card.left()
                        && bounds.top() >= card.top()
                        && bounds.right() <= card.right()
                        && bounds.bottom() <= card.bottom(),
                    "font={font_size} rect={rect:?} {name}={bounds:?} card={card:?}"
                );
            }
            assert!(
                status.bottom() <= guide.top() && guide.bottom() <= button.top(),
                "font={font_size} status={status:?} guide={guide:?} button={button:?}"
            );
            cx.simulate_click(button.center(), Modifiers::default());
            assert!(matches!(actions.borrow().as_slice(), [Action::OpenPoelab]));
        }
    }

    #[test]
    fn empty_card_without_a_cursor_clears_the_xp_bar_and_clamps_to_client() {
        let client = PhysicalRect {
            x: 100,
            y: 50,
            width: 1920,
            height: 1080,
        };
        let rect = lab_rect(client, None, LabMode::Empty, 14);
        assert_eq!(rect.width, theme::whole_px(EMPTY_WIDTH, 14));
        assert_eq!(rect.height, theme::whole_px(EMPTY_HEIGHT, 14));
        let bottom_margin = (client.height / 25).max(theme::whole_px(16., 14));
        assert_eq!(
            rect.y + rect.height as i32,
            client.y + client.height as i32 - bottom_margin as i32
        );
        assert_eq!(
            rect.x,
            client.x + (client.width as i32 - rect.width as i32) / 2
        );

        let tiny = PhysicalRect {
            x: 40,
            y: 20,
            width: 200,
            height: 80,
        };
        let clamped = lab_rect(tiny, None, LabMode::Empty, 14);
        assert_eq!(clamped, tiny);

        let layout = lab_rect(client, None, LabMode::Layout, 14);
        let pending = lab_rect(client, None, LabMode::Pending, 14);
        let (lw, lh) = lab::layout_size(client.width);
        assert_eq!(layout.width, lw);
        assert_eq!(layout.height, lh);
        assert_eq!(
            layout.y + layout.height as i32,
            client.y + client.height as i32
        );
        assert_eq!(pending, layout);
    }

    #[test]
    fn empty_card_flips_at_client_edges_and_clamps_on_small_screens() {
        let client = PhysicalRect {
            x: -100,
            y: 50,
            width: 1280,
            height: 720,
        };
        let card =
            |client, x, y| lab_rect(client, Some(PhysicalPoint { x, y }), LabMode::Empty, 14);
        let middle = card(client, 400, 400);
        assert_eq!(middle.x, 412);
        assert_eq!(middle.y + middle.height as i32, 423);
        let right = card(client, 1179, 400);
        assert_eq!(right.x + right.width as i32, 1167);
        let bottom = card(client, 400, 769);
        assert_eq!(bottom.y + bottom.height as i32, 757);
        let top_left = card(client, -100, 50);
        assert_eq!((top_left.x, top_left.y), (-88, 50));
        let tiny = PhysicalRect {
            width: 200,
            height: 80,
            ..client
        };
        assert_eq!(card(tiny, 90, 125), tiny);
    }

    #[cfg(windows)]
    #[test]
    fn empty_lab_keeps_its_anchor_until_an_image_arrives() {
        use crate::overlay::TestHwnd;

        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        };
        let native = TestHwnd::hidden();
        window::adopt(
            native.hwnd(),
            WindowMode::Interactive,
            Some(SurfaceKind::Layout),
        )
        .unwrap();
        let target = LabTarget {
            client,
            read_cursor: || Some(PhysicalPoint { x: 400, y: 300 }),
        };
        let mut lab = LabWindow::test_open(&mut app).with_test_hwnd(native.hwnd());
        window::place_now(native.hwnd(), lab.placed).unwrap();
        window::try_show(native.hwnd()).unwrap();
        let mut cx = app.to_async();
        assert!(lab.sync(&mut cx, target, (1, 0), || Snapshot::pending(
            test_image(),
            9
        )));
        let layout = lab_rect(client, None, LabMode::Layout, 14);
        assert_eq!(lab.placed, layout);
        assert!(lab.sync(&mut cx, target, (2, 0), || Snapshot::new(
            None, None, None, None, 0
        )));
        let initial = lab.placed;
        assert_eq!(initial.x, 412);
        let moved = LabTarget {
            read_cursor: || Some(PhysicalPoint { x: 900, y: 500 }),
            ..target
        };
        assert!(lab.sync(&mut cx, moved, (2, 0), || unreachable!()));
        assert_eq!(lab.placed, initial);
        assert!(lab.sync(&mut cx, moved, (3, 0), || Snapshot::new(
            None, None, None, None, 0
        )));
        assert_eq!(lab.placed, initial);
        assert!(lab.sync(&mut cx, moved, (4, 0), || Snapshot::new(
            Some(test_image()),
            None,
            None,
            None,
            0
        )));
        assert_eq!(lab.placed, layout);
        lab.close(&mut cx);
    }
}
