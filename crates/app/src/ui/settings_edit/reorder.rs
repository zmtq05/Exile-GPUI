use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, Context, Div, Pixels, Point, ScrollHandle, SharedString, Stateful,
    StyleRefinement, Window, canvas, div, point, prelude::*,
};

use super::SettingsWindow;
use crate::ui::theme::{self, Theme};
use crate::ui::widgets;

/// 입력칸이나 버튼을 제외하고 순서를 바꿀 수 있는 영역에만 쓴다.
pub(super) fn drag_surface(enabled: bool, theme: &Theme, scale: f32) -> Div {
    widgets::settings_choice(false, theme, scale).when(enabled, |row| {
        widgets::settings_control_hover(row, false, theme)
    })
}

#[derive(Clone)]
pub(super) struct DraggedRow {
    group: SharedString,
    index: usize,
    label: SharedString,
    prefix: Option<SharedString>,
    suffix: Option<SharedString>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll_frame_pending: Rc<Cell<bool>>,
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

    pub(super) fn row(self, row: Div, enabled: bool) -> Stateful<Div> {
        let id = SharedString::from(format!("{}-{}-drag", self.group, self.index));
        self.bind(row.id(id), enabled)
    }

    pub(super) fn bind(self, row: Stateful<Div>, enabled: bool) -> Stateful<Div> {
        row.when(enabled, |row| {
            let bounds = self.bounds.clone();
            row.relative()
                .child(
                    canvas(move |painted, _, _| bounds.set(painted), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
                // GPUI의 Windows 백엔드는 Grab을 기본 화살표로 표시한다.
                .when_else(
                    cfg!(windows),
                    |row| row.cursor_pointer(),
                    |row| row.cursor_grab(),
                )
                .on_drag(self, |drag, _, _, cx| cx.new(|_| drag.clone()))
        })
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
            // 순서 변경은 왼쪽 버튼을 놓을 때만 확정한다.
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn draggable_rows_use_a_supported_windows_cursor_only_when_enabled() {
        for (enabled, expected) in [(true, Some(gpui::CursorStyle::PointingHand)), (false, None)] {
            let mut row = DraggedRow::new("files", 0, "game.exe").row(div(), enabled);
            assert_eq!(row.style().mouse_cursor, expected);
        }
    }
}
