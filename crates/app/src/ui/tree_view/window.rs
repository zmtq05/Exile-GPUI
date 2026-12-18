use std::time::{Duration, Instant};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    tree::layout::Bounds as TreeBounds,
};
use exile_platform::{
    game,
    hook::right_button_held,
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::AsyncApp;

use super::{
    TreeTarget,
    view::{TreeHeaderView, TreeView},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure, tree_drag_rect,
    tree_header_rect, tree_physical_scale, tree_rect_for_anchor, tree_rect_for_size,
    tree_window_size,
};

pub(super) struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
    pub(super) next: Instant,
    button_was_up: bool,
}

impl Drag {
    /// The window's new position once a right-button drag ends.
    pub(super) fn right_button(
        active: &mut Option<Self>,
        rect: PhysicalRect,
        down: bool,
        point: PhysicalPoint,
    ) -> Option<PhysicalRect> {
        if down {
            *active = Some(Self {
                start: point,
                rect,
                next: Instant::now() + Duration::from_millis(16),
                button_was_up: false,
            });
            return None;
        }
        let drag = active.take()?;
        Some(tree_drag_rect(drag.rect, drag.start, point))
    }

    fn poll(
        active: &mut Option<Self>,
        now: Instant,
        is_held: impl FnOnce() -> Option<bool>,
    ) -> Option<(PhysicalRect, PhysicalPoint)> {
        let drag = active.as_mut()?;
        if now < drag.next {
            return None;
        }
        drag.next = now + Duration::from_millis(16);
        if is_held() == Some(false) {
            if drag.button_was_up {
                *active = None;
            } else {
                drag.button_was_up = true;
            }
            return None;
        }
        drag.button_was_up = false;
        Some((drag.rect, drag.start))
    }
}

pub(super) struct TreeWindow {
    pub(super) window: OverlayWindow<TreeView>,
    header: OverlayWindow<TreeHeaderView>,
    header_rect: Option<PhysicalRect>,
    pub(super) header_width: Option<u32>,
    header_font: (u8, f32),
    pub(super) rect: PhysicalRect,
    // A DPI transition can leave the physical bounds different from the requested rect.
    applied_rect: Option<PhysicalRect>,
    pub(super) bounds: Option<TreeBounds>,
    pub(super) anchor: Option<(f32, f32)>,
    client_height: u32,
    tree_scale: u8,
    visible: bool,
    pub(super) alt_held: bool,
    pub(super) drag: Option<Drag>,
    /// `W` is held: the window shows the whole stage at the side of the client instead of
    /// following the game tree.
    pub(super) overview: bool,
}

impl TreeWindow {
    pub(super) fn open(
        cx: &mut AsyncApp,
        view: TreeView,
        target: &TreeTarget<'_>,
        ticket: u64,
    ) -> anyhow::Result<Option<Self>> {
        let bounds = view.stage.main.bounds;
        let anchor = view.stage.main.anchor;
        let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
        let size = tree_window_size(bounds, phys_scale);
        let rect = tree_rect_for_size(target.client, target.saved, size);
        let opened = cx.update(|cx| open_hidden_overlay(cx, rect, target.scale, |_, _| view))?;
        let header = opened
            .handle()
            .update(cx, |tree, window, cx| {
                (
                    cx.entity(),
                    TreeHeaderView::content_width(tree, window, cx, target.scale),
                )
            })
            .and_then(|(tree, width)| {
                let rect = tree_header_rect(target.client, width, target.font_size);
                cx.update(|cx| {
                    open_hidden_overlay(cx, rect, target.scale, |_, _| TreeHeaderView { tree })
                })
                .map(|header| (header, width, rect))
            });
        let (header, header_width, header_rect) = match header {
            Ok(header) => header,
            Err(error) => {
                opened.close(cx);
                return Err(error);
            }
        };
        let mut tree = Self {
            window: opened,
            header,
            header_rect: None,
            header_width: Some(header_width),
            header_font: (target.font_size, target.scale),
            rect,
            applied_rect: None,
            bounds,
            anchor,
            client_height: target.client.height,
            tree_scale: target.tree_scale,
            visible: false,
            alt_held: false,
            drag: None,
            overview: false,
        };
        let hwnd = tree.window.hwnd();
        let header_hwnd = tree.header.hwnd();
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive)
            .and_then(|()| adopt_overlay(header_hwnd, WindowMode::Passive))
        {
            tree.close(cx);
            return Err(error);
        }
        if place_overlay_and_measure(hwnd, rect) != Some(rect) {
            tree.close(cx);
            anyhow::bail!("트리 도식 창을 요청한 위치에 배치하지 못했습니다");
        }
        tree.applied_rect = Some(rect);
        if game::foreground_pid() != Some(target.pid) || target.hook.ticket() != ticket {
            tree.close(cx);
            return Ok(None);
        }
        if let Err(error) = tree.show() {
            tree.close(cx);
            return Err(error);
        }
        tree.place_header(header_rect);
        if !target.hook.enter(ticket) {
            tree.close(cx);
            return Ok(None);
        }
        Ok(Some(tree))
    }

    fn show(&mut self) -> anyhow::Result<()> {
        window::try_show(self.window.hwnd())?;
        self.visible = true;
        Ok(())
    }

    fn place_header(&mut self, rect: PhysicalRect) -> bool {
        if self.header_rect == Some(rect) {
            return false;
        }
        let hwnd = self.header.hwnd();
        let hidden = self.header_rect.is_none();
        let result = window::place_now(hwnd, rect).and_then(|()| {
            if hidden {
                window::try_show(hwnd)
            } else {
                Ok(())
            }
        });
        if let Err(error) = result {
            log::warn!("트리 도식 헤더를 배치하거나 표시하지 못했습니다: {error}");
            window::hide(hwnd);
            self.header_rect = None;
            return false;
        }
        self.header_rect = Some(rect);
        hidden
    }

    fn sync_header(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>) -> bool {
        let header_font = (target.font_size, target.scale);
        let width = match self.header_width {
            Some(width) if self.header_font == header_font => width,
            _ => match self.header.handle().update(cx, |header, window, cx| {
                TreeHeaderView::content_width(header.tree.read(cx), window, cx, target.scale)
            }) {
                Ok(width) => {
                    self.header_width = Some(width);
                    self.header_font = header_font;
                    width
                }
                Err(error) => {
                    log::warn!("트리 도식 헤더 너비를 갱신하지 못했습니다: {error}");
                    self.hide_header();
                    return false;
                }
            },
        };
        self.place_header(tree_header_rect(target.client, width, target.font_size))
    }

    fn hide_header(&mut self) {
        if self.header_rect.take().is_some() {
            window::hide(self.header.hwnd());
        }
    }

    fn hide(&mut self) {
        self.hide_header();
        if std::mem::replace(&mut self.visible, false) {
            self.applied_rect = None;
            window::hide(self.window.hwnd());
        }
    }

    fn update_layout(&mut self, cx: &mut AsyncApp, target: &TreeTarget<'_>, scale: u8) -> bool {
        if self.client_height == target.client.height && self.tree_scale == scale {
            return false;
        }
        self.client_height = target.client.height;
        self.tree_scale = scale;
        if let Err(error) = self.window.handle().update(cx, |view, _, cx| {
            view.client_height = target.client.height;
            view.tree_scale = scale;
            cx.notify();
        }) {
            log::warn!("트리 도식 크기를 갱신하지 못했습니다: {error}");
        }
        true
    }

    pub(super) fn place_final(
        &mut self,
        cx: &mut AsyncApp,
        target: &TreeTarget<'_>,
        rect: PhysicalRect,
        scale: u8,
    ) -> Option<PhysicalRect> {
        let place = self.visible && !self.alt_held;
        let actual = if place {
            let measured = place_overlay_and_measure(self.window.hwnd(), rect);
            self.applied_rect = measured.filter(|&actual| actual == rect);
            measured?
        } else {
            rect
        };
        if let Some(drag) = &mut self.drag {
            drag.rect = tree_drag_rect(
                PhysicalRect {
                    width: actual.width,
                    height: actual.height,
                    ..drag.rect
                },
                PhysicalPoint {
                    x: self.rect.x,
                    y: self.rect.y,
                },
                PhysicalPoint {
                    x: actual.x,
                    y: actual.y,
                },
            );
        }
        self.rect = actual;
        self.update_layout(cx, target, scale);
        Some(actual)
    }

    pub(super) fn sync(
        &mut self,
        cx: &mut AsyncApp,
        target: &TreeTarget<'_>,
    ) -> anyhow::Result<bool> {
        let layout_changed = self.update_layout(cx, target, target.tree_scale);
        let now = Instant::now();
        let rect = if self.overview {
            overview_rect(target.client, self.bounds)
        } else if let Some((rect, start)) =
            Drag::poll(&mut self.drag, now, || right_button_held(target.pid))
        {
            cursor_physical().map_or(self.rect, |cursor| tree_drag_rect(rect, start, cursor))
        } else if self.drag.is_some() {
            self.rect
        } else {
            let size = if layout_changed {
                let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
                tree_window_size(self.bounds, phys_scale)
            } else {
                (self.rect.width, self.rect.height)
            };
            tree_rect_for_size(target.client, target.saved, size)
        };
        self.rect = rect;
        if self.alt_held {
            self.hide();
            return Ok(false);
        }
        let hwnd = self.window.hwnd();
        let raised = !self.visible;
        if raised {
            let Some(actual) = place_overlay_and_measure(hwnd, rect) else {
                anyhow::bail!("트리 도식 창의 복원 위치를 확인하지 못했습니다");
            };
            self.applied_rect = (actual == rect).then_some(rect);
            if game::foreground_pid() != Some(target.pid) {
                return Ok(false);
            }
            self.show()?;
        } else {
            sync_visible_placement(&mut self.applied_rect, rect, |rect| {
                place_overlay_and_measure(hwnd, rect)
            });
        }
        Ok(self.sync_header(cx, target) || raised)
    }

    pub(super) fn close(mut self, cx: &mut AsyncApp) {
        self.hide();
        self.header.close(cx);
        self.window.close(cx);
    }
}

/// The window rect that puts the stage's class start under `point` at the current scale, so a
/// middle click on the game tree's start circle aligns the diagram after the game resets its view.
/// A click outside the game client (another monitor) moves nothing.
pub(super) fn rect_centering_start(
    client: PhysicalRect,
    bounds: Option<TreeBounds>,
    anchor: Option<(f32, f32)>,
    phys_scale: f32,
    point: PhysicalPoint,
) -> Option<PhysicalRect> {
    if !client.contains(point) {
        return None;
    }
    let cursor = (point.x as f32, point.y as f32);
    if let (Some(bounds), Some(anchor)) = (bounds, anchor) {
        return Some(tree_rect_for_anchor(bounds, phys_scale, anchor, cursor));
    }
    let (width, height) = tree_window_size(bounds, phys_scale);
    let corner = |at: i32, size: u32| {
        (i64::from(at) - i64::from(size / 2)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    Some(PhysicalRect {
        x: corner(point.x, width),
        y: corner(point.y, height),
        width,
        height,
    })
}

/// Where the `W` overview shows the whole stage: a wide build spans half the client's width at
/// the bottom centre, a tall one fills 90% of the height (at most a third of the width) at the
/// left edge, so the game tree stays visible beside it.
pub(super) fn overview_rect(client: PhysicalRect, bounds: Option<TreeBounds>) -> PhysicalRect {
    let (span_x, span_y) = bounds.map_or((4., 3.), |b| {
        ((b.max_x - b.min_x).max(1.), (b.max_y - b.min_y).max(1.))
    });
    let (client_w, client_h) = (client.width as f32, client.height as f32);
    let wide = span_x / span_y >= 1.25;
    let scale = if wide {
        client_w / 2. / span_x
    } else {
        (client_h * 0.9 / span_y).min(client_w / 3. / span_x)
    };
    let width = (span_x * scale).round().clamp(1., client_w.max(1.)) as u32;
    let height = (span_y * scale).round().clamp(1., client_h.max(1.)) as u32;
    let at = |origin: i32, offset: u32| {
        (i64::from(origin) + i64::from(offset)).min(i64::from(i32::MAX)) as i32
    };
    let (x, y) = if wide {
        (
            at(client.x, client.width.saturating_sub(width) / 2),
            at(client.y, client.height.saturating_sub(height)),
        )
    } else {
        (
            client.x,
            at(client.y, client.height.saturating_sub(height) / 2),
        )
    };
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

fn sync_visible_placement(
    applied: &mut Option<PhysicalRect>,
    requested: PhysicalRect,
    place: impl FnOnce(PhysicalRect) -> Option<PhysicalRect>,
) {
    if *applied != Some(requested) {
        *applied = place(requested).filter(|&actual| actual == requested);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_placement_retries_until_measured_bounds_match() {
        let previous = PhysicalRect {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
        };
        let requested = PhysicalRect {
            x: 1920,
            ..previous
        };
        let dpi_adjusted = PhysicalRect {
            width: 450,
            height: 300,
            ..requested
        };
        let mut applied = Some(previous);
        let mut attempts = 0;
        let mut place = |rect| {
            assert_eq!(rect, requested);
            attempts += 1;
            Some(if attempts == 1 { dpi_adjusted } else { rect })
        };

        sync_visible_placement(&mut applied, requested, &mut place);
        assert_eq!(applied, None);
        sync_visible_placement(&mut applied, requested, &mut place);
        assert_eq!(applied, Some(requested));
        sync_visible_placement(&mut applied, requested, &mut place);
        assert_eq!(attempts, 2);
    }

    #[test]
    fn drag_stops_without_button_up_event() {
        let now = Instant::now();
        let point = PhysicalPoint { x: 0, y: 0 };
        let rect = PhysicalRect {
            x: 0,
            y: 0,
            width: 20,
            height: 20,
        };
        let mut active = Some(Drag {
            start: point,
            rect,
            next: now,
            button_was_up: false,
        });
        assert!(Drag::poll(&mut active, now, || Some(true)).is_some());

        let first_up = active.as_ref().unwrap().next;
        assert!(Drag::poll(&mut active, first_up, || Some(false)).is_none());
        assert!(active.is_some());

        let second_up = active.as_ref().unwrap().next;
        assert!(Drag::poll(&mut active, second_up, || Some(false)).is_none());
        assert!(active.is_none());
    }
}
