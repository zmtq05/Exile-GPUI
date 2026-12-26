use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, Context, Div, Entity, Pixels, Point, ScrollHandle, SharedString, Stateful,
    StyleRefinement, Window, canvas, div, point, prelude::*,
};

use super::SettingsWindow;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets;

#[derive(Clone)]
pub(super) struct DraggedRow {
    group: SharedString,
    index: usize,
    label: SharedString,
    prefix: Option<SharedString>,
    suffix: Option<SharedString>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll_frame_pending: Rc<Cell<bool>>,
    shift: Point<Pixels>,
}

impl DraggedRow {
    pub(super) fn new(
        group: impl Into<SharedString>,
        index: usize,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            group: group.into(),
            index,
            label: label.into(),
            prefix: None,
            suffix: None,
            bounds: Rc::default(),
            scroll_frame_pending: Rc::default(),
            shift: Point::default(),
        }
    }

    pub(super) fn prefix(mut self, text: impl Into<SharedString>) -> Self {
        self.prefix = Some(text.into());
        self
    }

    pub(super) fn suffix(mut self, text: impl Into<SharedString>) -> Self {
        self.suffix = Some(text.into());
        self
    }

    pub(super) fn measure<E: ParentElement + Styled>(&self, element: E) -> E {
        let bounds = self.bounds.clone();
        element.relative().child(
            canvas(move |painted, _, _| bounds.set(painted), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
    }

    fn preview(&self, offset: Point<Pixels>, window: &Window) -> Self {
        let grabbed = window.mouse_position() - offset;
        Self {
            group: self.group.clone(),
            label: self.label.clone(),
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            bounds: self.bounds.clone(),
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
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .child(text)
        };
        let base = widgets::settings_choice(true, theme, scale)
            .pl(theme.px(6., scale))
            .pr(theme.px(4., scale))
            .gap(theme.px(6., scale));
        let size = self.bounds.get().size;
        base.when(size.width > Pixels::ZERO, |row| {
            row.w(size.width).h(size.height)
        })
        .ml(self.shift.x)
        .mt(self.shift.y)
        .font(theme.font())
        .text_size(theme.px(theme::FONT_SIZE, scale))
        .text_color(theme.colors.text)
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

pub(super) const GRIP_WIDTH: f32 = 10.;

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
        .debug_selector(move || id)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(theme.px(GRIP_WIDTH, scale))
        .self_stretch()
        .text_color(if selected {
            theme.colors.text
        } else {
            theme.colors.muted_text
        })
        .child(widgets::icon(
            widgets::Icon::Grip,
            theme.px(GRIP_WIDTH, scale),
        ))
        .when(enabled, |grip| {
            grip.cursor_grab()
                .group_hover(row_group, |style| style.text_color(theme.colors.text))
                .hover(|style| style.text_color(theme.colors.text))
                .on_drag(row, start_drag)
        })
}

/// 위아래로 옮기는 줄이 놓을 자리를 보이려고 비워 두는 테두리.
pub(super) fn reorder_frame(row: Div, scale: f32) -> Div {
    let line = theme::px(2., scale);
    row.border_t(line)
        .border_b(line)
        .border_color(gpui::transparent_black())
}

pub(super) fn drop_target(
    row: Div,
    group: impl Into<SharedString>,
    index: usize,
    vertical: bool,
    scale: f32,
    cx: &Context<SettingsWindow>,
    on_move: impl Fn(&mut SettingsWindow, usize, usize, &mut Window, &mut Context<SettingsWindow>)
    + 'static,
) -> Div {
    let group: SharedString = group.into();
    let drop_group = group.clone();
    let line = theme::px(2., scale);
    let row = if vertical {
        reorder_frame(row, scale)
    } else {
        row.border_l(line).border_r(line)
    };
    row.group(format!("{group}-{index}-row"))
        .border_color(gpui::transparent_black())
        .drag_over::<DraggedRow>(move |style, dragged, _, cx| {
            if dragged.group != group || dragged.index == index {
                return style;
            }
            let style = style.border_color(cx.global::<Theme>().colors.accent);
            let zero = gpui::px(0.);
            match (vertical, dragged.index < index) {
                (true, true) => style.border_t(zero).pt(line),
                (true, false) => style.border_b(zero).pb(line),
                (false, true) => style.border_l(zero).pl(line),
                (false, false) => style.border_r(zero).pr(line),
            }
        })
        .capture_any_mouse_up(|event, window, cx| {
            // 순서 변경은 손잡이를 잡은 왼쪽 버튼을 놓을 때만 확정한다.
            if event.button != gpui::MouseButton::Left {
                cx.stop_active_drag(window);
            }
        })
        .on_drop(cx.listener(move |this, dragged: &DraggedRow, window, cx| {
            if dragged.group == drop_group && dragged.index != index {
                on_move(this, dragged.index, index, window, cx);
            }
        }))
}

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

pub(in crate::ui::settings_window) fn move_item<T>(
    rows: &mut Vec<T>,
    from: usize,
    to: usize,
) -> bool {
    if from == to || from >= rows.len() || to >= rows.len() {
        return false;
    }
    let row = rows.remove(from);
    rows.insert(to, row);
    true
}
