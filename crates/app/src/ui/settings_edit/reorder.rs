//! Drag-to-reorder for settings lists: a grip starts the drag, rows accept drops of their own
//! group, and the preview is drawn over the lifted element at its measured size.

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, Context, Div, Entity, Pixels, Point, ScrollHandle, SharedString, Stateful,
    StyleRefinement, Window, canvas, div, point, prelude::*,
};

use super::SettingsWindow;
use crate::ui::theme::{self, Theme};

pub(super) struct DraggedRow {
    group: &'static str,
    index: usize,
    label: SharedString,
    prefix: Option<SharedString>,
    suffix: Option<SharedString>,
    pill: bool,
    /// Last painted bounds of the element the preview copies.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll_frame_pending: Rc<Cell<bool>>,
    /// Offset from the grabbed point's element to the copied element.
    shift: Point<Pixels>,
}

impl DraggedRow {
    pub(super) fn new(group: &'static str, index: usize, label: impl Into<SharedString>) -> Self {
        Self {
            group,
            index,
            label: label.into(),
            prefix: None,
            suffix: None,
            pill: false,
            bounds: Rc::default(),
            scroll_frame_pending: Rc::default(),
            shift: Point::default(),
        }
    }

    pub(super) fn group(&self) -> &'static str {
        self.group
    }

    pub(super) fn index(&self) -> usize {
        self.index
    }

    pub(super) fn prefix(mut self, text: impl Into<SharedString>) -> Self {
        self.prefix = Some(text.into());
        self
    }

    pub(super) fn suffix(mut self, text: impl Into<SharedString>) -> Self {
        self.suffix = Some(text.into());
        self
    }

    pub(super) fn pill(mut self) -> Self {
        self.pill = true;
        self
    }

    /// Record `element`'s painted bounds so the preview can match its size and position.
    pub(super) fn measure<E: ParentElement + Styled>(&self, element: E) -> E {
        let bounds = self.bounds.clone();
        element.relative().child(
            canvas(move |painted, _, _| bounds.set(painted), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
    }

    fn preview(&self, offset: Point<Pixels>, window: &Window) -> Self {
        // `offset` is the cursor inside the grabbed element; shift the preview onto the copied one.
        let grabbed = window.mouse_position() - offset;
        Self {
            label: self.label.clone(),
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            bounds: self.bounds.clone(),
            // Pending scroll callbacks belong to the drag payload, whose lifetime ends on drop.
            scroll_frame_pending: Rc::default(),
            shift: self.bounds.get().origin - grabbed,
            ..*self
        }
    }
}

impl Render for DraggedRow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        let caption = |text: SharedString| {
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(theme.px(11., scale))
                .text_color(theme::DIM_TEXT)
                .child(text)
        };
        let base = if self.pill {
            div()
                .flex()
                .items_center()
                .h(theme.px(24., scale))
                .px(theme.px(9., scale))
                .rounded(theme.px(theme::RADIUS, scale))
                .border(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::ACCENT_BORDER)
                .bg(theme::ACCENT_BG)
                .font_weight(gpui::FontWeight::BOLD)
        } else {
            theme::settings_choice(true, theme, scale)
                .px(theme.px(4., scale))
                .gap(theme.px(6., scale))
        };
        let size = self.bounds.get().size;
        base.when(size.width > Pixels::ZERO, |row| {
            row.w(size.width).h(size.height)
        })
        .ml(self.shift.x)
        .mt(self.shift.y)
        .font_family(theme.font_family.clone())
        .text_size(theme.px(theme::FONT_SIZE, scale))
        .text_color(theme::BONE)
        .opacity(0.9)
        .children(self.prefix.clone().map(caption))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(self.label.clone()),
        )
        .children(self.suffix.clone().map(caption))
    }
}

fn start_drag(
    row: &DraggedRow,
    offset: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DraggedRow> {
    let preview = row.preview(offset, window);
    cx.new(|_| preview)
}

/// Make `element` itself draggable (for elements too small for a grip).
pub(super) fn drag_whole(element: Stateful<Div>, row: DraggedRow, enabled: bool) -> Stateful<Div> {
    element.when(enabled, |element| element.on_drag(row, start_drag))
}

/// Grip that starts a row drag; faint until its row is hovered or selected.
pub(super) fn grip(
    row: DraggedRow,
    enabled: bool,
    selected: bool,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let id = format!("{}-{}-handle", row.group, row.index);
    let row_group = format!("{}-{}-row", row.group, row.index);
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(theme.px(10., scale))
        .self_stretch()
        .text_size(theme.px(10., scale))
        .text_color(if selected {
            theme::MUTED_TEXT
        } else {
            theme::LINE_STRONG
        })
        .child("⋮⋮")
        .group_hover(row_group, |style| style.text_color(theme::MUTED_TEXT))
        .when(enabled, |grip| {
            grip.cursor_grab()
                .hover(|style| style.text_color(theme::BONE))
                .on_drag(row, start_drag)
        })
}

/// Accept drops from the same group; a 2px accent line marks where the row will land.
pub(super) fn drop_target(
    row: Div,
    group: &'static str,
    index: usize,
    vertical: bool,
    scale: f32,
    cx: &Context<SettingsWindow>,
    on_move: impl Fn(&mut SettingsWindow, usize, usize, &mut Window, &mut Context<SettingsWindow>)
    + 'static,
) -> Div {
    let line = theme::px(2., scale);
    let row = if vertical {
        row.border_t(line).border_b(line)
    } else {
        row.border_l(line).border_r(line)
    };
    row.group(format!("{group}-{index}-row"))
        .border_color(gpui::transparent_black())
        .drag_over::<DraggedRow>(move |style, dragged, _, _| {
            if dragged.group != group || dragged.index == index {
                return style;
            }
            // Keep the box size: the unlit side trades its border for padding.
            let style = style.border_color(theme::ACCENT);
            let zero = gpui::px(0.);
            match (vertical, dragged.index < index) {
                (true, true) => style.border_t(zero).pt(line),
                (true, false) => style.border_b(zero).pb(line),
                (false, true) => style.border_l(zero).pl(line),
                (false, false) => style.border_r(zero).pr(line),
            }
        })
        .on_drop(cx.listener(move |this, dragged: &DraggedRow, window, cx| {
            if dragged.group == group && dragged.index != index {
                on_move(this, dragged.index, index, window, cx);
            }
        }))
}

/// Scroll `handle` while a row is dragged within `edge` of its top or bottom.
pub(super) fn auto_scroll(
    handle: &ScrollHandle,
    edge: Pixels,
) -> impl Fn(StyleRefinement, &DraggedRow, &mut Window, &mut App) -> StyleRefinement + 'static {
    let handle = handle.clone();
    move |style, dragged, window, _| {
        if !dragged.scroll_frame_pending.get()
            && edge_scroll_offset(&handle, edge, window.mouse_position()).is_some()
        {
            dragged.scroll_frame_pending.set(true);
            let pending = Rc::downgrade(&dragged.scroll_frame_pending);
            let handle = handle.clone();
            window.on_next_frame(move |window, cx| {
                if let Some(pending) = pending.upgrade() {
                    pending.set(false);
                    if cx.has_active_drag()
                        && let Some(offset) =
                            edge_scroll_offset(&handle, edge, window.mouse_position())
                    {
                        handle.set_offset(offset);
                        // Repaint the drop indicator and schedule another step if still at the edge.
                        window.refresh();
                    }
                }
            });
        }
        style
    }
}

fn edge_scroll_offset(
    handle: &ScrollHandle,
    edge: Pixels,
    position: Point<Pixels>,
) -> Option<Point<Pixels>> {
    let bounds = handle.bounds();
    if !bounds.contains(&position) {
        return None;
    }
    let step = if position.y < bounds.top() + edge {
        edge / 3.
    } else if position.y > bounds.bottom() - edge {
        -edge / 3.
    } else {
        return None;
    };
    let offset = handle.offset();
    let next = (offset.y + step).clamp(-handle.max_offset().y, Pixels::ZERO);
    (next != offset.y).then_some(point(offset.x, next))
}

/// Move one item so it lands at `to`, shifting the rows in between.
pub(super) fn move_item<T>(rows: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from == to || from >= rows.len() || to >= rows.len() {
        return false;
    }
    let row = rows.remove(from);
    rows.insert(to, row);
    true
}
