use super::{
    SessionModel,
    drag_handle::{HitAreas, drag_handle},
    theme::{self, Theme},
    widgets::{self},
};
use crate::ui::widgets::Pressable as _;
use crate::{
    omni::{Purchase, ShownPurchase, UnpublishedPurchase},
    overlay::{
        OverlayWindow, WindowTheme, open_hidden_overlay, place_overlay_and_measure, request_place,
    },
    save_queue::{SaveQueue, SaveTarget},
};
use exile_core::input::{
    ActionKey,
    scene::{DigitRow, DigitTarget, Digits, Surface, SurfaceKind},
};
use exile_core::{
    datapack::GemColor,
    geometry::{PhysicalPoint, PhysicalRect, clamp_into, drag_into, physical_height_ceil},
    guide::SpanKind,
    settings::{KeyName, Modifiers, OverlayKind, Settings},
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
) -> PhysicalRect {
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
    clamp_into(
        PhysicalRect {
            x,
            y,
            width,
            height,
        },
        client,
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
    fn sample(
        drag: &mut Option<Self>,
        client: PhysicalRect,
        cursor: PhysicalPoint,
        down: bool,
    ) -> Option<(PhysicalRect, bool)> {
        let initial = (*drag)?;
        let rect = drag_into(initial.rect, initial.start, cursor, client);
        if !down {
            *drag = None;
        }
        Some((rect, !down && rect != initial.rect))
    }
}

struct Label {
    text: SharedString,
    color: GemColor,
    carry_start: Option<usize>,
    checked: bool,
}

impl Label {
    fn name(&self, theme: &Theme) -> gpui::Div {
        let mut text = gpui::StyledText::new(self.text.clone());
        if let Some(start) = self.carry_start {
            text = text.with_highlights([(
                start..self.text.len(),
                gpui::HighlightStyle {
                    color: Some(theme.colors.muted_text.into()),
                    ..Default::default()
                },
            )]);
        }
        div()
            .min_w_0()
            .flex_1()
            .text_color(theme.span_color(SpanKind::Gem(self.color)))
            .child(text)
    }
}

pub struct AcquireView {
    purchase: Rc<Purchase>,
    labels: Vec<Label>,
    attribute_summary: Option<SharedString>,
    scroll: ScrollHandle,
    background_pressed: bool,
    cursor: fn() -> Option<PhysicalPoint>,
    grip: Rc<HitAreas>,
    client_width: u32,
    hold_digits: [Option<usize>; 2],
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
                let carry_start =
                    (!purchase.lilly && row.original_act < purchase.act).then_some(name.len());
                let text = if carry_start.is_some() {
                    format!("{name} | {}막", row.original_act).into()
                } else {
                    SharedString::new(name.as_str())
                };
                Label {
                    text,
                    color: pack.gems[&row.gem].color,
                    carry_start,
                    checked: purchase.auto_acquire(),
                }
            })
            .collect();
        Self {
            purchase,
            labels,
            attribute_summary,
            scroll: ScrollHandle::new(),
            background_pressed: false,
            cursor: cursor_physical,
            grip: Rc::default(),
            client_width,
            hold_digits: [None; 2],
            measured,
            input,
            _theme: cx.observe_global::<Theme>(|_, cx| cx.notify()),
        }
    }

    pub fn with_cursor(mut self, cursor: fn() -> Option<PhysicalPoint>) -> Self {
        self.cursor = cursor;
        self
    }

    fn hold_digits(settings: &Settings) -> [Option<usize>; 2] {
        // 띄울 창이 없어도 길게 누르는 키는 젬 체크에 쓰이지 않는다.
        [
            (ActionKey::GuideHint, settings.hotkeys.guide_hint),
            (ActionKey::ZoneLayout, settings.hotkeys.zone_layout),
        ]
        .map(|(action, key)| {
            let key = key?;
            let KeyName::Digit(digit) = key.key else {
                return None;
            };
            (key.modifiers == Modifiers(0) && action.enabled(settings))
                .then_some(usize::from(digit))
        })
    }

    pub fn set_hold_keys(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        let digits = Self::hold_digits(settings);
        if self.hold_digits != digits {
            self.hold_digits = digits;
            cx.notify();
        }
    }

    pub fn toggle_row(&mut self, index: usize, cx: &mut Context<Self>) {
        self.labels[index].checked = !self.labels[index].checked;
        cx.notify();
    }

    fn released(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if std::mem::take(&mut self.background_pressed)
            && let Some(p) = (self.cursor)()
        {
            (self.input)(self.purchase.generation, Input::Release(p));
        }
    }
}
impl Render for AcquireView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Acquire);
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
                let divider = widgets::divider(theme, scale);
                body = body.child(
                    if label.carry_start.is_some() && self.labels[i - 1].carry_start.is_none() {
                        divider.my(theme.px(3., scale))
                    } else {
                        divider
                    },
                );
            }
            let input = Rc::clone(&self.input);
            let show_key = i < 9 && !self.hold_digits.contains(&Some(i + 1));
            body = body.child(
                div()
                    .debug_selector(move || format!("purchase-row-{i}"))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(theme.px(6., scale))
                    .px(theme.px(4., scale))
                    .py(theme.px(2., scale))
                    .rounded(theme.radius(theme::Radius::Key, scale))
                    .when(show_key, |row| {
                        let key = ["1", "2", "3", "4", "5", "6", "7", "8", "9"][i];
                        row.child(
                            widgets::keycap(key, theme, scale)
                                .debug_selector(move || format!("purchase-key-{key}")),
                        )
                    })
                    .child(widgets::checkbox(label.checked, theme, scale))
                    .child(label.name(theme))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .hover(|style| style.bg(widgets::Surface::Overlay.fills(theme).rest))
                    .pressable(("purchase-row", i), true, move |_, _, _| {
                        input(id, Input::Toggle(i));
                    }),
            );
        }
        let measured = Rc::clone(&self.measured);
        let scroll = self.scroll.clone();
        let top_padding = theme.px(6., scale);
        let bottom_padding = theme.px(8., scale);
        let border = theme::px(2. * theme::BORDER_WIDTH, scale);
        let list = div()
            .id("purchase-scroll")
            .debug_selector(|| "purchase-scroll".into())
            .flex()
            .flex_col()
            .flex_1()
            .child(body);
        let close = Rc::clone(&self.input);
        let count_badge = div()
            .debug_selector(move || format!("acquire-header-count:{checked}/{total}"))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(if checked == total && total > 0 {
                theme.colors.text
            } else {
                theme.colors.muted_text
            })
            .child(format!("{checked}/{total}"));
        let close = widgets::OverlayTitleBar::new(
            crate::copy::feature::ACQUIRE,
            widgets::CloseAction::new("purchase-close", move |_, _, _| close(id, Input::Close))
                .stop_mouse_down(),
        )
        .middle(
            // 누름은 배경으로 번져 창을 끌기 시작한다.
            div().flex().flex_1().justify_center().child(
                drag_handle(&self.grip, theme.colors.muted_text, theme, scale, |_, _| {})
                    // ID가 없으면 커서가 드나들어도 다시 그리지 않는다.
                    .id("purchase-grip")
                    .hover(|grip| grip.bg(theme.colors.fill_strong))
                    .debug_selector(|| "purchase-grip".into()),
            ),
        )
        .trailing(count_badge);
        let mut scroll_body = widgets::OverlayScroll::new(
            list,
            &self.scroll,
            "acquire",
            widgets::OverlayScrollbar::InGutter,
        )
        .padding(theme::PADDING, 6., 8.)
        .gap(6.);
        if let Some(summary) = self.attribute_summary.clone() {
            scroll_body = scroll_body.top(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.colors.muted_text)
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .debug_selector(|| format!("gem-attributes-{summary}"))
                    .child(summary),
            );
        }
        widgets::overlay_panel(
            close,
            widgets::OverlayBody::Scroll(scroll_body),
            None,
            theme,
            scale,
        )
        .w(theme::px(width as f32, scale))
        .h_full()
        .on_children_prepainted(move |bounds, _, _| {
            if let Some(body) = scroll.bounds_for_item(0) {
                let above = (scroll.bounds().origin.y - bounds[0].origin.y)
                    .max(bounds[0].size.height + top_padding);
                let height = above + body.size.height + bottom_padding + border;
                measured.set((width, physical_height_ceil(height.into(), scale)));
            }
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _, _, _| {
                if let Some(point) = (view.cursor)() {
                    view.background_pressed = true;
                    (view.input)(id, Input::Drag(point));
                }
            }),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(Self::released))
        .on_mouse_up_out(MouseButton::Left, cx.listener(Self::released))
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
    ) -> PhysicalRect {
        let saved = self
            .saved
            .value
            .window_rects
            .get("acquire_popup")
            .cloned()
            .map(Into::into);
        let mut rect = popup_rect(client, size.0, size.1, saved);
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
                    *self.latest = Some(queue.write(
                        SaveTarget::AppState,
                        self.file.to_owned(),
                        to_json_bytes(&self.saved.value),
                    ));
                }
            }
        }
        rect
    }
}

pub(crate) struct AcquireWindow {
    window: OverlayWindow<AcquireView>,
    digits: u8,
    pub generation: u64,
    measured: Rc<Cell<(u32, u32)>>,
    client_width: u32,
    needs_initial_placement: bool,
    placed: Option<PhysicalRect>,
    drag: Option<Drag>,
}
fn purchase_surface(
    hwnd: exile_platform::Hwnd,
    generation: u64,
    count: u8,
    height: u32,
) -> Option<Surface> {
    let mut surface = window::surface(hwnd)?;
    surface.digits = Some(Digits {
        keys: DigitRow::first(count),
        target: DigitTarget::Purchase(generation),
        needs_cursor: false,
    });
    if height > surface.rect.height {
        surface.wheel = exile_core::input::scene::Wheel::Takes;
    }
    Some(surface)
}

impl AcquireWindow {
    #[cfg(all(test, windows))]
    pub(crate) fn test_open(
        app: &mut gpui::TestAppContext,
        model: Entity<SessionModel>,
        purchase: Rc<Purchase>,
    ) -> Self {
        let measured = Rc::default();
        let digits = purchase.rows.len() as u8;
        let generation = purchase.generation;
        let window = OverlayWindow::open_test_window(app, WindowTheme::Global, |_, cx| {
            AcquireView::new(
                model,
                purchase,
                640,
                Rc::clone(&measured),
                Rc::new(|_, _| {}),
                cx,
            )
        })
        .unwrap();
        Self {
            window,
            digits,
            generation,
            measured,
            client_width: 640,
            needs_initial_placement: true,
            placed: None,
            drag: None,
        }
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        purchase_surface(
            self.window.hwnd(),
            self.generation,
            self.digits,
            self.measured.get().1,
        )
    }

    pub async fn open(
        cx: &mut AsyncApp,
        model: &Entity<SessionModel>,
        purchase: Rc<Purchase>,
        settings: &Settings,
        client: PhysicalRect,
        scale: f32,
        input: &Rc<dyn Fn(u64, Input)>,
    ) -> anyhow::Result<Self> {
        let generation = purchase.generation;
        let digits = purchase.rows.len().min(9) as u8;
        let measured = Rc::new(Cell::new((0, 0)));
        let model = model.clone();
        let input = Rc::clone(input);
        let view_measured = Rc::clone(&measured);
        let hold_digits = AcquireView::hold_digits(settings);
        let opened = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::Acquire),
            PhysicalRect {
                width: 240.min(client.width),
                height: 1,
                ..client
            },
            scale,
            move |_, cx| {
                let mut view =
                    AcquireView::new(model, purchase, client.width, view_measured, input, cx);
                view.hold_digits = hold_digits;
                view
            },
        )
        .await?;
        let opened = opened.adopt(cx, WindowMode::Interactive, Some(SurfaceKind::Acquire))?;
        if measured.get().1 == 0 {
            opened.close(cx);
            anyhow::bail!("젬 획득 목록 크기를 측정하지 못했습니다");
        }
        Ok(Self {
            window: opened,
            digits,
            generation,
            measured,
            client_width: client.width,
            needs_initial_placement: true,
            placed: None,
            drag: None,
        })
    }
    pub fn set_hold_keys(&self, settings: &Settings, cx: &mut AsyncApp) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.set_hold_keys(settings, cx);
        });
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
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    fn set_visible(&self, visible: bool) -> bool {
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
    ) -> anyhow::Result<Option<UnpublishedPurchase>> {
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
        let rect = position.layout(client, self.measured.get(), &mut self.drag, sample);
        let mut shown = None;
        if self.placed != Some(rect) {
            if self.needs_initial_placement {
                anyhow::ensure!(
                    place_overlay_and_measure(self.window.hwnd(), rect) == Some(rect),
                    "젬 획득 팝업을 요청한 위치에 배치하지 못했습니다"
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
        Ok(shown.map(UnpublishedPurchase::from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purchase_gem_keeps_attribute_color_when_checked() {
        let theme = Theme::new(theme::FONT_FAMILY.into(), &Default::default())
            .for_overlay(OverlayKind::Acquire);
        for color in [GemColor::Str, GemColor::Dex, GemColor::Int, GemColor::White] {
            for checked in [false, true] {
                let label = Label {
                    text: "화염구 | 1막".into(),
                    color,
                    carry_start: Some("화염구".len()),
                    checked,
                };
                assert_eq!(
                    label.name(&theme).style().text.color,
                    Some(theme.span_color(SpanKind::Gem(color)).into()),
                    "{color:?}, checked={checked}"
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn native_visibility_edges_observe_new_digit_ownership() {
        use exile_core::input::scene::Scene;
        let native = crate::overlay::TestHwnd::hidden();
        let hwnd = native.hwnd();
        window::adopt(hwnd, WindowMode::Interactive, Some(SurfaceKind::Acquire)).unwrap();
        let owner = || {
            Scene::new(purchase_surface(hwnd, 73, 3, 1).into_iter().collect()).digit(
                3,
                false,
                || None,
            )
        };
        assert_eq!(owner(), None);
        assert!(ShownPurchase::present(73, || true, |_| false).is_none());
        assert_eq!(owner(), None);
        let shown = ShownPurchase::present(
            73,
            || true,
            |show| {
                assert!(show);
                assert_eq!(owner(), None);
                window::try_show(hwnd).is_ok()
            },
        );
        // 획득을 처리할 증표는 숫자의 주인을 알린 뒤에만 얻는다.
        let published = Cell::new(None);
        let _shown: ShownPurchase =
            UnpublishedPurchase::from(shown.unwrap()).publish(|| published.set(owner()));
        assert_eq!(published.get(), Some(DigitTarget::Purchase(73)));
        window::hide(hwnd);
        assert_eq!(owner(), None);
        let foreground = Cell::new(true);
        assert!(
            ShownPurchase::present(
                73,
                || foreground.replace(false),
                |show| {
                    if show {
                        window::try_show(hwnd).is_ok()
                    } else {
                        window::hide(hwnd);
                        true
                    }
                }
            )
            .is_none()
        );
        assert_eq!(owner(), None);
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
        let rect = position.layout(client, (160, 80), &mut drag, None);
        drag = Some(Drag {
            rect,
            start: PhysicalPoint { x: -390, y: 140 },
            released: None,
        });
        let moved = position.layout(
            client,
            (160, 80),
            &mut drag,
            Some((PhysicalPoint { x: 500, y: 950 }, true)),
        );
        assert_eq!((moved.x, moved.y), (-160, 470));
        assert!(position.latest.is_none() && position.saved.value.window_rects.is_empty());
        let dropped = position.layout(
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
            next.layout(client, (160, 100), &mut None, None),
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
