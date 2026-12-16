use super::{
    SessionModel,
    theme::{self, Theme},
    widgets::{self, is_left_click, vertical_scrollbar_in_gutter},
};
use crate::{
    omni::{Purchase, ShownPurchase},
    overlay::{
        OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure, request_place,
    },
    save_queue::SaveQueue,
};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, clamp_into, physical_height_ceil},
    guide::SpanKind,
    state::{AppState, Loaded, to_json_bytes},
};
use exile_platform::{
    mouse_pos::{cursor_physical, primary_button_down},
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, Context, Entity, MouseButton, Render, ScrollHandle, SharedString, Subscription,
    Window, div, prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
};

pub fn popup_rect(
    client: PhysicalRect,
    width: u32,
    content_height: u32,
    saved: Option<PhysicalRect>,
) -> (PhysicalRect, bool) {
    let overflow = content_height > client.height;
    let height = if overflow {
        client.height.saturating_sub(16).max(1)
    } else {
        content_height
    };
    let width = width.min(client.width);
    let x = saved.map_or_else(
        || client.x.saturating_add_unsigned((client.width - width) / 2),
        |r| r.x,
    );
    let y = saved.map_or_else(
        || {
            client.y.saturating_add_unsigned(if overflow {
                8
            } else {
                (u64::from(client.height) * 15 / 100) as u32
            })
        },
        |r| r.y,
    );
    (
        clamp_into(
            PhysicalRect {
                x,
                y,
                width,
                height,
            },
            client,
        ),
        overflow,
    )
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Toggle(usize),
    Close,
    Drag(PhysicalPoint),
    Release(PhysicalPoint),
}

#[derive(Clone, Copy)]
struct Drag {
    start: PhysicalPoint,
    rect: PhysicalRect,
    released: Option<PhysicalPoint>,
}
impl Drag {
    fn at(self, cursor: PhysicalPoint, client: PhysicalRect) -> PhysicalRect {
        clamp_into(
            PhysicalRect {
                x: self
                    .rect
                    .x
                    .saturating_add(cursor.x.saturating_sub(self.start.x)),
                y: self
                    .rect
                    .y
                    .saturating_add(cursor.y.saturating_sub(self.start.y)),
                ..self.rect
            },
            client,
        )
    }

    fn sample(
        drag: &mut Option<Self>,
        client: PhysicalRect,
        cursor: PhysicalPoint,
        down: bool,
    ) -> Option<(PhysicalRect, bool)> {
        let initial = (*drag)?;
        let rect = initial.at(cursor, client);
        if !down {
            *drag = None;
        }
        Some((rect, !down && rect != initial.rect))
    }
}

struct Label {
    text: SharedString,
    color: gpui::Rgba,
    carry_start: Option<usize>,
    checked: bool,
}
pub struct AcquireView {
    purchase: Rc<Purchase>,
    labels: Vec<Label>,
    attribute_summary: Option<SharedString>,
    scroll: ScrollHandle,
    background_pressed: bool,
    client_width: u32,
    measured: Rc<Cell<(u32, u32)>>,
    input: Rc<dyn Fn(u64, Input)>,
    _theme: Subscription,
}
impl AcquireView {
    pub fn new(
        model: Entity<SessionModel>,
        purchase: Rc<Purchase>,
        client_width: u32,
        measured: Rc<Cell<(u32, u32)>>,
        input: Rc<dyn Fn(u64, Input)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = &model.read(cx).session;
        let pack = session.pack();
        let attribute_summary = session.active_pob().and_then(|pob| {
            let selection = &session.active_state().skill_set_selection;
            let sets = pob
                .skill_sets
                .iter()
                .zip(selection)
                .filter_map(|(set, &selected)| selected.then_some(set));
            super::gem_cut::attribute_summary_text(&exile_core::gem_cut::attribute_summary(
                sets, pack,
            ))
        });
        let labels = purchase
            .rows
            .iter()
            .map(|row| {
                let name = &pack.names.gems[&row.gem].ko;
                let carry_start = (row.original_act < purchase.act).then_some(name.len());
                let text = if carry_start.is_some() {
                    format!("{name} | {}막", row.original_act).into()
                } else {
                    SharedString::new(name.as_str())
                };
                Label {
                    text,
                    color: theme::span_color(SpanKind::Gem(pack.gems[&row.gem].color)),
                    carry_start,
                    checked: purchase.act > 1,
                }
            })
            .collect();
        Self {
            purchase,
            labels,
            attribute_summary,
            scroll: ScrollHandle::new(),
            background_pressed: false,
            client_width,
            measured,
            input,
            _theme: cx.observe_global::<Theme>(|_, cx| cx.notify()),
        }
    }

    pub fn toggle_row(&mut self, index: usize, cx: &mut Context<Self>) {
        self.labels[index].checked = !self.labels[index].checked;
        cx.notify();
    }

    fn released(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if std::mem::take(&mut self.background_pressed)
            && let Some(p) = cursor_physical()
        {
            (self.input)(self.purchase.generation, Input::Release(p));
        }
    }
}
impl Render for AcquireView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let width = (240 * u32::from(theme.font_size))
            .div_ceil(14)
            .min(self.client_width);
        let id = self.purchase.generation;
        let checked = self.labels.iter().filter(|row| row.checked).count();
        let total = self.labels.len();
        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_shrink_0()
            .when(total == 0, |body| {
                body.child(widgets::empty_state("획득 목록이 없습니다", theme, scale))
            });
        for (i, label) in self.labels.iter().enumerate() {
            if i > 0 {
                let divider = widgets::divider(scale);
                body = body.child(
                    if label.carry_start.is_some() && self.labels[i - 1].carry_start.is_none() {
                        divider.my(theme.px(3., scale))
                    } else {
                        divider
                    },
                );
            }
            let input = Rc::clone(&self.input);
            let mut text = gpui::StyledText::new(label.text.clone());
            if let Some(start) = label.carry_start {
                text = text.with_highlights([(
                    start..label.text.len(),
                    gpui::HighlightStyle {
                        color: Some(theme::MUTED_TEXT.into()),
                        ..Default::default()
                    },
                )]);
            }
            let name = div()
                .min_w_0()
                .flex_1()
                .text_color(label.color)
                .when(label.checked, |name| name.opacity(0.55))
                .child(text);
            body = body.child(
                div()
                    .id(("purchase-row", i))
                    .debug_selector(move || format!("purchase-row-{i}"))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(theme.px(6., scale))
                    .px(theme.px(4., scale))
                    .py(theme.px(2., scale))
                    .rounded(theme.px(theme::RADIUS, scale))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::FILL_STRONG))
                    .when(i < 9, |row| {
                        row.child(widgets::keycap_sm(
                            ["1", "2", "3", "4", "5", "6", "7", "8", "9"][i],
                            theme,
                            scale,
                        ))
                    })
                    .child(widgets::checkbox(label.checked, theme, scale))
                    .child(name)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |event, _, _| {
                        if is_left_click(event) {
                            input(id, Input::Toggle(i));
                        }
                    }),
            );
        }
        let measured = Rc::clone(&self.measured);
        let scroll = self.scroll.clone();
        let top_padding = theme.px(6., scale);
        let bottom_padding = theme.px(8., scale);
        let chrome = top_padding + bottom_padding + theme::px(2. * theme::BORDER_WIDTH, scale);
        let list = div()
            .id("purchase-scroll")
            .debug_selector(|| "purchase-scroll".into())
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .child(body);
        let close = Rc::clone(&self.input);
        let header = widgets::overlay_header("획득 표시", None, theme, scale)
            .child(div().flex_1())
            .child(
                div()
                    .debug_selector(move || format!("acquire-header-count:{checked}/{total}"))
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(if checked == total && total > 0 {
                        theme::BONE
                    } else {
                        theme::MUTED_TEXT
                    })
                    .child(format!("{checked}/{total}")),
            )
            .child(
                widgets::header_close(theme, scale)
                    .id("purchase-close")
                    .debug_selector(|| "purchase-close".into())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |event, _, _| {
                        if is_left_click(event) {
                            close(id, Input::Close);
                        }
                    }),
            );
        widgets::panel_frame(theme, scale)
            .gap_0()
            .w(theme::px(width as f32, scale))
            .h_full()
            .on_children_prepainted(move |bounds, _, _| {
                // Placement needs the full body height even when the viewport clips it.
                if let Some(body) = scroll.bounds_for_item(0) {
                    let height = bounds[0].size.height + body.size.height + chrome;
                    measured.set((width, physical_height_ceil(height.into(), scale)));
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, _, _| {
                    if let Some(point) = cursor_physical() {
                        view.background_pressed = true;
                        (view.input)(id, Input::Drag(point));
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::released))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::released))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .child(header)
                    .when_some(self.attribute_summary.clone(), |header, summary| {
                        header.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .px(theme.px(theme::PADDING, scale))
                                .pt(top_padding)
                                .text_color(theme::MUTED_TEXT)
                                .text_size(theme.px(theme::TEXT_SM, scale))
                                .debug_selector(|| format!("gem-attributes-{summary}"))
                                .child(summary),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(theme.px(theme::PADDING, scale))
                    .pt(top_padding)
                    .pb(bottom_padding)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .child(vertical_scrollbar_in_gutter(&self.scroll, "acquire", scale)),
                    ),
            )
    }
}

pub(crate) struct PopupPosition<'a> {
    pub saved: &'a mut Loaded<AppState>,
    pub queue: &'a RefCell<Option<SaveQueue>>,
    pub file: &'a Path,
    pub active_slot: u8,
    pub latest: &'a mut Option<u64>,
}

impl PopupPosition<'_> {
    fn layout(
        &mut self,
        client: PhysicalRect,
        size: (u32, u32),
        drag: &mut Option<Drag>,
        sample: Option<(PhysicalPoint, bool)>,
    ) -> (PhysicalRect, bool) {
        let saved = self
            .saved
            .value
            .window_rects
            .get("acquire_popup")
            .cloned()
            .map(Into::into);
        let (mut rect, overflow) = popup_rect(client, size.0, size.1, saved);
        if let Some((cursor, down)) = sample
            && let Some((moved, released)) = Drag::sample(drag, client, cursor, down)
        {
            rect = clamp_into(
                PhysicalRect {
                    x: moved.x,
                    y: moved.y,
                    ..rect
                },
                client,
            );
            if released {
                self.saved
                    .value
                    .window_rects
                    .insert("acquire_popup".into(), rect.into());
                if self.saved.writable
                    && let Some(queue) = self.queue.borrow().as_ref()
                {
                    self.saved.value.active_slot = self.active_slot;
                    *self.latest =
                        Some(queue.request(self.file.to_owned(), to_json_bytes(&self.saved.value)));
                }
            }
        }
        (rect, overflow)
    }
}

pub(crate) type PopupPlacement = ((PhysicalRect, bool), Option<ShownPurchase>);

pub(crate) struct AcquireWindow {
    window: OverlayWindow<AcquireView>,
    hook: Option<std::rc::Weak<exile_platform::hook::HookHandle>>,
    digits: u8,
    pub generation: u64,
    measured: Rc<Cell<(u32, u32)>>,
    client_width: u32,
    needs_initial_placement: bool,
    placed: Option<PhysicalRect>,
    drag: Option<Drag>,
}
impl AcquireWindow {
    pub fn open(
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        purchase: Rc<Purchase>,
        client: PhysicalRect,
        scale: f32,
        hook: Option<&Rc<exile_platform::hook::HookHandle>>,
        input: &Rc<dyn Fn(u64, Input)>,
    ) -> anyhow::Result<Self> {
        let generation = purchase.generation;
        let digits = purchase.rows.len().min(9) as u8;
        let measured = Rc::new(Cell::new((0, 0)));
        let opened = cx.update(|cx| {
            open_hidden_overlay(
                cx,
                PhysicalRect {
                    width: 240.min(client.width),
                    height: 1,
                    ..client
                },
                scale,
                |_, cx| {
                    AcquireView::new(
                        model.clone(),
                        purchase,
                        client.width,
                        Rc::clone(&measured),
                        Rc::clone(input),
                        cx,
                    )
                },
            )
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        if measured.get().1 == 0 {
            opened.close(cx);
            anyhow::bail!("획득함 목록 크기를 측정하지 못했습니다");
        }
        Ok(Self {
            window: opened,
            hook: hook.map(Rc::downgrade),
            digits,
            generation,
            measured,
            client_width: client.width,
            needs_initial_placement: true,
            placed: None,
            drag: None,
        })
    }
    pub fn toggle(&self, index: usize, cx: &mut AsyncApp) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.toggle_row(index, cx);
        });
    }
    pub fn start_drag(&mut self, start: PhysicalPoint) {
        self.drag = self.placed.map(|rect| Drag {
            start,
            rect,
            released: None,
        });
    }
    pub fn release(&mut self, point: PhysicalPoint) {
        if let Some(drag) = &mut self.drag {
            drag.released = Some(point);
        }
    }
    pub fn visible(&self) -> bool {
        self.placed.is_some()
    }
    pub fn restore_digits(&self) {
        if self.visible()
            && let Some(hook) = self.hook.as_ref().and_then(std::rc::Weak::upgrade)
        {
            hook.set_acquire_digits(self.digits, self.generation);
        }
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    fn set_visible(&self, visible: bool) -> bool {
        change_visibility(
            visible,
            self.digits,
            |count| {
                if let Some(hook) = self.hook.as_ref().and_then(std::rc::Weak::upgrade) {
                    hook.set_acquire_digits(count, self.generation);
                }
            },
            |visible| {
                let hwnd = self.window.hwnd();
                if visible {
                    if let Err(error) = window::try_show(hwnd) {
                        log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                        return false;
                    }
                } else {
                    window::hide(hwnd);
                }
                true
            },
        )
    }
    pub fn hide(&mut self) {
        self.drag = None;
        if self.placed.take().is_some() {
            self.set_visible(false);
        }
    }
    pub fn close(mut self, cx: &mut AsyncApp) {
        self.hide();
        self.window.close(cx);
    }
    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        mut position: PopupPosition<'_>,
        foreground: impl Fn() -> bool,
    ) -> anyhow::Result<Option<PopupPlacement>> {
        if self.client_width != client.width {
            self.client_width = client.width;
            let _ = self.window.handle().update(cx, |view, _, cx| {
                view.client_width = client.width;
                cx.notify();
            });
        }
        let sample = self.drag.and_then(|drag| {
            let down = drag.released.is_none() && primary_button_down();
            let cursor = drag.released.or_else(cursor_physical);
            if cursor.is_none() && !down {
                self.drag = None;
            }
            cursor.map(|cursor| (cursor, down))
        });
        let (rect, overflow) = position.layout(client, self.measured.get(), &mut self.drag, sample);
        let mut shown = None;
        if self.placed != Some(rect) {
            if self.needs_initial_placement {
                anyhow::ensure!(
                    place_overlay_and_measure(self.window.hwnd(), rect) == Some(rect),
                    "획득함 팝업을 요청한 위치에 배치하지 못했습니다"
                );
                self.needs_initial_placement = false;
            } else {
                cx.update(|cx| request_place(cx, self.window.hwnd(), rect));
                window::flush_deferred();
            }
            if self.placed.is_none() {
                shown = ShownPurchase::present(self.generation, foreground, |visible| {
                    self.set_visible(visible)
                });
                if shown.is_none() {
                    return Ok(None);
                }
            }
            self.placed = Some(rect);
        }
        Ok(Some(((rect, overflow), shown)))
    }
}

fn change_visibility(
    visible: bool,
    digits: u8,
    publish: impl FnOnce(u8),
    native: impl FnOnce(bool) -> bool,
) -> bool {
    if visible {
        if !native(true) {
            return false;
        }
        publish(digits);
        true
    } else {
        publish(0);
        native(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_visibility_edges_observe_new_digit_ownership() {
        let owned = std::cell::Cell::new(0);
        for (visible, success, expected) in [(true, false, 0), (true, true, 3), (false, true, 0)] {
            assert_eq!(
                change_visibility(
                    visible,
                    3,
                    |count| owned.set(count),
                    |show| {
                        assert_eq!(show, visible);
                        assert_eq!(owned.get(), 0);
                        success
                    },
                ),
                success
            );
            assert_eq!(owned.get(), expected);
        }
    }
    #[test]
    fn outside_drag_clamps_without_saving_until_release_then_restores() {
        let client = PhysicalRect {
            x: -800,
            y: 50,
            width: 800,
            height: 500,
        };
        use crate::save_queue::SaveQueue;
        use exile_core::state::{AppState, load_or_default};
        let dir = std::env::temp_dir().join(format!("exile-acquire-drop-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("app.json");
        let mut state = load_or_default::<AppState>(&file);
        let (tx, rx) = async_channel::unbounded();
        let queue = RefCell::new(Some(SaveQueue::start(tx)));
        let mut latest = None;
        let mut drag = None;
        let mut position = PopupPosition {
            saved: &mut state,
            file: &file,
            queue: &queue,
            active_slot: 2,
            latest: &mut latest,
        };
        let (rect, _) = position.layout(client, (160, 80), &mut drag, None);
        drag = Some(Drag {
            rect,
            start: PhysicalPoint { x: -390, y: 140 },
            released: None,
        });
        let (moved, _) = position.layout(
            client,
            (160, 80),
            &mut drag,
            Some((PhysicalPoint { x: 500, y: 950 }, true)),
        );
        assert_eq!((moved.x, moved.y), (-160, 470));
        assert!(position.latest.is_none() && position.saved.value.window_rects.is_empty());
        let (dropped, _) = position.layout(
            client,
            (160, 80),
            &mut drag,
            Some((PhysicalPoint { x: -890, y: 40 }, false)),
        );
        assert_eq!((dropped.x, dropped.y), (-800, 50));
        assert!(drag.is_none());
        assert_eq!(latest, Some(1), "the release is the first save request");
        queue.borrow_mut().take().unwrap().shutdown();
        let done = rx.try_recv().unwrap();
        assert_eq!(
            (done.path, done.generation, done.result),
            (file.clone(), 1, Ok(()))
        );
        assert!(rx.try_recv().is_err());
        let mut reloaded = load_or_default::<AppState>(&file);
        assert_eq!(reloaded.value.active_slot, 2);
        assert_eq!(
            PhysicalRect::from(reloaded.value.window_rects["acquire_popup"].clone()),
            PhysicalRect {
                x: -800,
                y: 50,
                width: 160,
                height: 80
            }
        );
        let mut next = PopupPosition {
            saved: &mut reloaded,
            file: &file,
            queue: &queue,
            active_slot: 2,
            latest: &mut latest,
        };
        assert_eq!(
            next.layout(client, (160, 100), &mut None, None).0,
            PhysicalRect {
                x: -800,
                y: 50,
                width: 160,
                height: 100
            }
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
