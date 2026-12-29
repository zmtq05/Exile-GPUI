use std::time::{Duration, Instant};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    tree::layout::Bounds as TreeBounds,
};
use exile_platform::{
    game,
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::AsyncApp;

use super::{
    TreeLayout, TreeTarget,
    view::{TreeHeaderView, TreeView},
};
use crate::overlay::{
    OverlayWindow, WindowTheme, adopt_overlay, open_hidden_overlay, open_hidden_overlay_with,
    place_overlay_and_measure, tree_drag_rect, tree_header_height, tree_header_rect,
    tree_physical_scale, tree_rect_for_anchor, tree_rect_for_size, tree_window_size,
};

pub(super) fn restored_rect(
    client: PhysicalRect,
    saved: Option<PhysicalRect>,
    size: (u32, u32),
    work_area: impl FnOnce(PhysicalRect) -> Option<PhysicalRect>,
) -> PhysicalRect {
    let rect = tree_rect_for_size(client, saved, size);
    if saved.is_none() {
        return rect;
    }
    // 화면 가장자리에 드래그할 수 있는 부분이 남아 있으면 사용자가 정한 위치를 유지한다.
    let visible = |start: i32, length: u32, origin: i32, span: u32| {
        let end = (i64::from(start) + i64::from(length)).min(i64::from(origin) + i64::from(span));
        end - i64::from(start.max(origin)) >= i64::from(length.min(32))
    };
    if work_area(rect).is_some_and(|area| {
        visible(rect.x, rect.width, area.x, area.width)
            && visible(rect.y, rect.height, area.y, area.height)
    }) {
        rect
    } else {
        tree_rect_for_size(client, None, size)
    }
}

impl TreeTarget<'_> {
    pub(super) fn restored_rect(&self, size: (u32, u32)) -> PhysicalRect {
        #[cfg(windows)]
        return restored_rect(self.client, self.saved, size, |rect| {
            window::work_area_for_rect(rect).ok()
        });
        #[cfg(not(windows))]
        tree_rect_for_size(self.client, self.saved, size)
    }
}

pub(super) struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
    pub(super) next: Instant,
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
            });
            return None;
        }
        let drag = active.take()?;
        Some(tree_drag_rect(drag.rect, drag.start, point))
    }

    pub(super) fn cancel(active: &mut Option<Self>, rect: &mut PhysicalRect) {
        if let Some(drag) = active.take() {
            // 다음 sync 전에 들어온 입력도 드래그 미리 보기 전의 위치에서 시작한다.
            *rect = drag.rect;
        }
    }

    fn poll(
        &mut self,
        now: Instant,
        cursor: impl FnOnce() -> Option<PhysicalPoint>,
    ) -> Option<PhysicalRect> {
        if now < self.next {
            return None;
        }
        self.next = now + Duration::from_millis(16);
        Some(tree_drag_rect(self.rect, self.start, cursor()?))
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

#[cfg(all(test, windows))]
impl super::TreeOverlay {
    pub(crate) fn test_open(&mut self, app: &mut gpui::TestAppContext, rect: PhysicalRect) {
        let session = super::tests::session_for("header");
        let (pair, tref) = super::selected_tree(&session, None).unwrap();
        let data = super::TreeData::from_json(
            br#"{"nodes":{"1":{"group":1}},"groups":{"1":{"x":0,"y":0}},"constants":{"orbitRadii":[],"skillsPerOrbit":[]}}"#,
        ).unwrap();
        let view = TreeView::new(&session, pair, &tref, data.into(), 100, 100, rect.height);
        let window = OverlayWindow::test_window(app, WindowTheme::Global, view);
        let tree = window.handle().update(app, |_, _, cx| cx.entity()).unwrap();
        let header = OverlayWindow::test_window(app, WindowTheme::Global, TreeHeaderView { tree });
        self.window = Some(TreeWindow {
            window,
            header,
            header_rect: None,
            header_width: None,
            header_font: (14, 1.),
            rect,
            applied_rect: None,
            bounds: None,
            anchor: None,
            client_height: rect.height,
            tree_scale: 100,
            visible: true,
            alt_held: false,
            drag: None,
            overview: false,
        });
    }
}

impl TreeWindow {
    pub(super) fn layout(&self) -> TreeLayout {
        TreeLayout {
            bounds: self.bounds,
            anchor: self.anchor,
            scale: tree_physical_scale(self.client_height, self.tree_scale),
        }
    }

    pub(super) async fn open(
        cx: &mut AsyncApp,
        view: TreeView,
        target: &TreeTarget<'_>,
        ticket: u64,
    ) -> anyhow::Result<Option<Self>> {
        let bounds = view.stage.main.bounds;
        let anchor = view.stage.main.anchor;
        let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
        let size = tree_window_size(bounds, phys_scale);
        let rect = target.restored_rect(size);
        let scale = target.scale;
        let (opened, (tree, header_width)) =
            open_hidden_overlay_with(cx, WindowTheme::Global, rect, scale, move |window, cx| {
                let width = TreeHeaderView::content_width(&view, window, cx, scale);
                (view, (cx.entity(), width))
            })
            .await?;
        let header_rect = tree_header_rect(target.client, header_width, target.font_size);
        let header =
            match open_hidden_overlay(cx, WindowTheme::Global, header_rect, scale, move |_, _| {
                TreeHeaderView { tree }
            })
            .await
            {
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
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Passive, None)
            .and_then(|()| adopt_overlay(header_hwnd, WindowMode::Passive, None))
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
        let placed = place_overlay_and_measure(hwnd, rect) == Some(rect);
        if !placed || (hidden && window::try_show(hwnd).is_err()) {
            log::warn!("트리 도식 헤더를 배치하거나 표시하지 못했습니다");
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
        let rect = if self.overview {
            overview_rect(target.client, tree_header_height(target.font_size))
        } else if let Some(drag) = &mut self.drag {
            drag.poll(Instant::now(), cursor_physical)
                .unwrap_or(self.rect)
        } else {
            let size = if layout_changed {
                let phys_scale = tree_physical_scale(target.client.height, target.tree_scale);
                tree_window_size(self.bounds, phys_scale)
            } else {
                (self.rect.width, self.rect.height)
            };
            target.restored_rect(size)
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

/// Where the `W` overview shows the whole stage: one fixed panel at the left edge, half the
/// client's width and 90% of the height under the tree header, centred vertically there. Every
/// build opens in the same place at the same size, the diagram fits inside the panel, and the
/// header and the game tree to the right stay visible.
pub(super) fn overview_rect(client: PhysicalRect, header_height: u32) -> PhysicalRect {
    let header = header_height.min(client.height.saturating_sub(1));
    let area_h = client.height - header;
    let width = (client.width / 2).max(1);
    let height = ((area_h as f32 * 0.9).round() as u32).clamp(1, area_h.max(1));
    let y = (i64::from(client.y) + i64::from(header) + i64::from(area_h.saturating_sub(height) / 2))
        .min(i64::from(i32::MAX)) as i32;
    PhysicalRect {
        x: client.x,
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
impl TreeWindow {
    pub(super) fn test_open(
        app: &mut gpui::TestAppContext,
        view: TreeView,
        target: &TreeTarget<'_>,
    ) -> Self {
        let client_height = target.client.height;
        let tree_scale = target.tree_scale;
        let layout = TreeLayout::new(
            &view.stage.main,
            tree_physical_scale(client_height, tree_scale),
        );
        let window = OverlayWindow::test_window(app, WindowTheme::Global, view);
        let tree = window.handle().root(app).unwrap();
        Self {
            window,
            header: OverlayWindow::test_window(app, WindowTheme::Global, TreeHeaderView { tree }),
            header_rect: None,
            header_width: None,
            header_font: (target.font_size, target.scale),
            rect: target.restored_rect(layout.size()),
            applied_rect: None,
            bounds: layout.bounds,
            anchor: layout.anchor,
            client_height,
            tree_scale,
            visible: false,
            alt_held: false,
            drag: None,
            overview: false,
        }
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
    fn queued_click_after_drag_cancel_uses_the_original_rect() {
        let original = PhysicalRect {
            x: 100,
            y: 200,
            width: 320,
            height: 320,
        };
        let mut active = None;
        let start = PhysicalPoint { x: 10, y: 40 };
        let click = PhysicalPoint { x: 310, y: 240 };
        assert_eq!(Drag::right_button(&mut active, original, true, start), None);
        let drag = active.as_mut().unwrap();
        let mut rect = drag.poll(drag.next, || Some(click)).unwrap();
        assert_ne!(rect, original);

        Drag::cancel(&mut active, &mut rect);
        assert_eq!(Drag::right_button(&mut active, rect, false, click), None);
        assert_eq!(Drag::right_button(&mut active, rect, true, click), None);
        assert_eq!(
            Drag::right_button(&mut active, rect, false, click),
            Some(original)
        );
    }

    #[test]
    fn drag_follows_cursor_until_the_right_button_release() {
        let rect = PhysicalRect {
            x: 100,
            y: 200,
            width: 20,
            height: 20,
        };
        let mut active = None;
        let start = PhysicalPoint { x: 10, y: 40 };
        assert_eq!(Drag::right_button(&mut active, rect, true, start), None);

        let drag = active.as_mut().unwrap();
        let first = drag.next;
        let second = first + Duration::from_millis(16);
        let first_shown = drag
            .poll(first, || Some(PhysicalPoint { x: 20, y: 30 }))
            .unwrap_or(rect);
        let shown = drag
            .poll(second, || Some(PhysicalPoint { x: 30, y: 20 }))
            .unwrap_or(first_shown);
        assert_eq!(
            ((first_shown.x, first_shown.y), (shown.x, shown.y)),
            ((110, 190), (120, 180)),
            "오른쪽 버튼을 떼기 전까지 도식이 커서를 따라야 한다"
        );

        let release = PhysicalPoint { x: 35, y: 25 };
        assert_eq!(
            Drag::right_button(&mut active, shown, false, release),
            Some(PhysicalRect {
                x: 125,
                y: 185,
                ..rect
            })
        );
    }
}
