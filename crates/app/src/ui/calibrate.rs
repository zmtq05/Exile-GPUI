use crate::ui::widgets::Pressable as _;
use std::sync::Arc;

use exile_core::{
    detect::{CaptureContext, Image, suggested_region},
    geometry::{LogicalRect, PhysicalPoint, PhysicalRect, clamp_into, to_physical},
    search_strings::{PASSIVE_TREE_ID, RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID},
};
use gpui::{
    ClickEvent, Context, DispatchPhase, EventEmitter, ImageSource, MouseButton, MouseMoveEvent,
    ObjectFit, RenderImage, Rgba, StyledImage, Window, canvas, div, img, prelude::*,
};

use super::theme::{self, Theme};
use super::widgets::{self, ButtonKind, HintInput};
use crate::copy::action;
use crate::omni::CalibrationTarget;

const MASK_ALPHA: f32 = 0.55;
const MIN_SELECTION_PX: u32 = 8;
const REFERENCE_HEIGHT: f32 = 64.;

pub fn mask_color() -> Rgba {
    Rgba {
        r: 0.,
        g: 0.,
        b: 0.,
        a: MASK_ALPHA,
    }
}

fn selection_large_enough(rect: PhysicalRect) -> bool {
    rect.width >= MIN_SELECTION_PX && rect.height >= MIN_SELECTION_PX
}

#[derive(Debug, PartialEq)]
enum SelectionHint {
    Next(&'static str),
    /// 고른 영역을 키로 다듬고 저장할 수 있다.
    Keys,
}

fn selection_hint(dragging: bool, selection: Option<PhysicalRect>) -> SelectionHint {
    match selection {
        _ if dragging => SelectionHint::Next("마우스를 놓아 영역을 확정하세요"),
        None => SelectionHint::Next("보정할 영역을 마우스로 드래그하세요"),
        Some(rect) if !selection_large_enough(rect) => {
            SelectionHint::Next("가로, 세로 모두 8픽셀 이상으로 늘리세요")
        }
        Some(_) => SelectionHint::Keys,
    }
}

fn reference_picture(id: &str) -> Option<Arc<gpui::Image>> {
    let bytes: &[u8] = match id {
        PASSIVE_TREE_ID => include_bytes!("../../assets/screen-checks/passive-tree.jpg"),
        RUNESHAPING_ID | RUNESHAPING_CONTROLLER_ID => {
            include_bytes!("../../assets/screen-checks/runeshaping.jpg")
        }
        _ => return None,
    };
    Some(Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::JPEG,
        bytes.to_vec(),
    )))
}

pub struct CalibrateState {
    pub image: Arc<Image>,
    pub drag: Option<(PhysicalPoint, PhysicalPoint)>,
    pub rect: Option<PhysicalRect>,
    pub target: Option<String>,
}
impl CalibrateState {
    pub fn begin_drag(&mut self, p: PhysicalPoint) {
        self.rect = None;
        self.drag = Some((p, p));
    }
    pub fn drag_to(&mut self, p: PhysicalPoint) {
        if let Some((_, end)) = &mut self.drag {
            *end = p;
        }
    }
    fn drag_rect(&self) -> Option<PhysicalRect> {
        let (start, end) = self.drag?;
        let width = self.image.width.min(i32::MAX as u32) as i32;
        let height = self.image.height.min(i32::MAX as u32) as i32;
        let left = start.x.min(end.x).clamp(0, width);
        let top = start.y.min(end.y).clamp(0, height);
        let right = start.x.max(end.x).clamp(0, width);
        let bottom = start.y.max(end.y).clamp(0, height);
        Some(clamp_into(
            PhysicalRect {
                x: left,
                y: top,
                width: (right - left) as u32,
                height: (bottom - top) as u32,
            },
            PhysicalRect {
                x: 0,
                y: 0,
                width: self.image.width,
                height: self.image.height,
            },
        ))
    }
    pub fn end_drag(&mut self) -> Option<PhysicalRect> {
        if self.drag.is_some() {
            self.rect = self.drag_rect();
            self.drag = None;
        }
        self.rect
    }
    pub fn adjust(&mut self, x: i32, y: i32, resize: bool) {
        if self.drag.is_some() {
            return;
        }
        let Some(rect) = &mut self.rect else {
            return;
        };
        if resize {
            rect.width = rect
                .width
                .saturating_add_signed(x)
                .clamp(1, self.image.width.saturating_sub(rect.x as u32).max(1));
            rect.height = rect
                .height
                .saturating_add_signed(y)
                .clamp(1, self.image.height.saturating_sub(rect.y as u32).max(1));
        } else {
            rect.x = rect
                .x
                .saturating_add(x)
                .clamp(0, self.image.width.saturating_sub(rect.width) as i32);
            rect.y = rect
                .y
                .saturating_add(y)
                .clamp(0, self.image.height.saturating_sub(rect.height) as i32);
        }
    }

    pub fn selection(&self) -> Option<PhysicalRect> {
        self.drag_rect().or(self.rect)
    }
    pub fn can_save(&self) -> bool {
        self.drag.is_none()
            && self.target.is_some()
            && self.rect.is_some_and(selection_large_enough)
    }
    pub fn template(&self) -> Option<Image> {
        self.image.crop(self.rect?).ok()
    }
}

pub fn outside_mask(bounds: PhysicalRect, selected: Option<PhysicalRect>) -> Vec<PhysicalRect> {
    let edge = |rect: &PhysicalRect| {
        (
            i64::from(rect.x),
            i64::from(rect.y),
            i64::from(rect.x) + i64::from(rect.width),
            i64::from(rect.y) + i64::from(rect.height),
        )
    };
    let rect = |left: i64, top: i64, right: i64, bottom: i64| PhysicalRect {
        x: left as i32,
        y: top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    };
    let (bl, bt, br, bb) = edge(&bounds);
    if br <= bl || bb <= bt {
        return Vec::new();
    }
    let selected = selected.map(|selected| {
        let (sl, st, sr, sb) = edge(&selected);
        (sl.max(bl), st.max(bt), sr.min(br), sb.min(bb))
    });
    let Some((sl, st, sr, sb)) = selected.filter(|&(sl, st, sr, sb)| sr > sl && sb > st) else {
        return vec![bounds];
    };
    [
        rect(bl, bt, br, st),
        rect(bl, sb, br, bb),
        rect(bl, st, sl, sb),
        rect(sr, st, br, sb),
    ]
    .into_iter()
    .filter(|rect| rect.width > 0 && rect.height > 0)
    .collect()
}

pub fn validate_context(
    captured: Option<CaptureContext>,
    current: Option<&CaptureContext>,
    image_size: (u32, u32),
) -> Result<CaptureContext, String> {
    let (Some(captured), Some(current)) = (captured, current) else {
        return Err("HDR 확인 실패".into());
    };
    if &captured != current || captured.client_size != image_size {
        return Err("화면이 바뀌었습니다. 다시 보정하세요".into());
    }
    Ok(captured)
}

#[derive(Clone, Copy)]
pub enum CalibrateEvent {
    Save,
    Cancel,
}
#[derive(Default)]
pub struct CalibrateView {
    pub state: Option<CalibrateState>,
    render_image: Option<Arc<RenderImage>>,
    target_name: String,
    reference: Option<Arc<gpui::Image>>,
    panel_left: bool,
}
impl EventEmitter<CalibrateEvent> for CalibrateView {}
impl CalibrateView {
    pub fn set_image(
        &mut self,
        image: Image,
        target: &CalibrationTarget,
        cx: &mut Context<Self>,
    ) -> bool {
        // RenderImage도 BGRA다. Frame의 RgbaImage라는 타입 이름과 달리 채널 교환을 하지 않는다.
        let Some(buffer) =
            image::RgbaImage::from_raw(image.width, image.height, image.bgra.clone())
        else {
            log::error!("보정 이미지 크기가 잘못됐습니다");
            self.clear(cx);
            return false;
        };
        self.replace_render_image(
            Some(Arc::new(RenderImage::new([image::Frame::new(buffer)]))),
            cx,
        );
        self.state = Some(CalibrateState {
            drag: None,
            rect: suggested_region(&target.id, (image.width, image.height)),
            image: Arc::new(image),
            target: Some(target.id.clone()),
        });
        self.target_name = target.name.clone();
        self.reference = reference_picture(&target.id);
        cx.notify();
        true
    }
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.state = None;
        self.target_name.clear();
        self.reference = None;
        self.replace_render_image(None, cx);
        cx.notify();
    }
    pub fn adjust(&mut self, x: i32, y: i32, resize: bool, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.state {
            state.adjust(x, y, resize);
            cx.notify();
        }
    }

    pub fn target_name(&self) -> &str {
        &self.target_name
    }
    fn replace_render_image(&mut self, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(previous) = self.render_image.take() {
            cx.drop_image(previous, None);
        }
        self.render_image = image;
    }
    fn released(
        &mut self,
        event: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = &mut self.state {
            state.drag_to(physical_point(event.position, window.scale_factor()));
            state.end_drag();
            cx.notify();
        }
    }
    pub fn end_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.state {
            state.end_drag();
            cx.notify();
        }
    }
}

fn physical_point(position: gpui::Point<gpui::Pixels>, scale: f32) -> PhysicalPoint {
    let rect = to_physical(
        LogicalRect {
            x: position.x.into(),
            y: position.y.into(),
            width: 0.0,
            height: 0.0,
        },
        scale,
    );
    PhysicalPoint {
        x: rect.x,
        y: rect.y,
    }
}
impl Render for CalibrateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let view = cx.weak_entity();
        let root_id: gpui::ElementId = match &self.render_image {
            Some(image) => ("calibrate", image.id.0).into(),
            None => "calibrate".into(),
        };
        let root = div()
            .id(root_id)
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor_crosshair();
        let (Some(state), Some(image)) = (&self.state, &self.render_image) else {
            return root;
        };
        let image_id = image.id;
        let is_current = move |view: &Self| {
            view.render_image
                .as_ref()
                .is_some_and(|image| image.id == image_id)
        };
        let mut root = root
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                    if is_current(view)
                        && let Some(state) = &mut view.state
                    {
                        state.begin_drag(physical_point(event.position, window.scale_factor()));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::released))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::released));
        root = root.child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let _ = view.update(cx, |view, cx| {
                            if let Some(state) = &mut view.state
                                && state.drag.is_some()
                            {
                                if event.pressed_button == Some(MouseButton::Left) {
                                    state.drag_to(physical_point(
                                        event.position,
                                        window.scale_factor(),
                                    ));
                                } else {
                                    state.end_drag();
                                }
                                cx.notify();
                            }
                        });
                    });
                },
            )
            .absolute()
            .size_0(),
        );
        root = root.child(
            img(ImageSource::Render(image.clone()))
                .absolute()
                .left_0()
                .top_0()
                .w(theme::px(state.image.width as f32, scale))
                .h(theme::px(state.image.height as f32, scale))
                .object_fit(ObjectFit::Fill),
        );
        let theme = cx.global::<Theme>();
        let selection = state.selection();
        let bounds = PhysicalRect {
            x: 0,
            y: 0,
            width: state.image.width,
            height: state.image.height,
        };
        for (index, rect) in outside_mask(bounds, selection).into_iter().enumerate() {
            root = root.child(
                div()
                    .absolute()
                    .left(theme::px(rect.x as f32, scale))
                    .top(theme::px(rect.y as f32, scale))
                    .w(theme::px(rect.width as f32, scale))
                    .h(theme::px(rect.height as f32, scale))
                    .bg(mask_color())
                    .debug_selector(move || format!("calibrate-mask-{index}")),
            );
        }
        if let Some(rect) = selection {
            root = root.child(
                div()
                    .absolute()
                    .left(theme::px(rect.x as f32, scale))
                    .top(theme::px(rect.y as f32, scale))
                    .w(theme::px(rect.width as f32, scale))
                    .h(theme::px(rect.height as f32, scale))
                    .border(theme::px(2.0, scale))
                    .border_color(theme.colors.accent)
                    .debug_selector(|| "calibrate-selection".into()),
            );
        }
        let can_save = state.can_save();
        let hint = selection_hint(state.drag.is_some(), selection);
        let inset = theme::px(12., scale);
        let viewport = window.viewport_size();
        let width = theme
            .px(206., scale)
            .min((viewport.width - inset * 2.).max(gpui::px(0.)));
        let gap = theme.px(6., scale);
        let button_height = theme.px(theme::BUTTON_HEIGHT, scale);
        let size_height = theme.px(20., scale);
        let hint_height = theme.px(15., scale);
        let keys_height = theme.px(40., scale);
        let reference = self.reference.clone();
        let reference_height = theme.px(REFERENCE_HEIGHT, scale);
        let height = theme::px(2. * theme::BORDER_WIDTH, scale)
            + theme.px(2. * theme::PANEL_PADDING_Y, scale)
            + theme.px(theme::OVERLAY_HEADER_HEIGHT, scale)
            + button_height
            + keys_height
            + gap
            + if selection.is_some() {
                size_height + gap
            } else {
                gpui::px(0.)
            }
            + if reference.is_some() {
                reference_height + hint_height + gap * 2.
            } else {
                gpui::px(0.)
            };
        let right = (viewport.width - width - inset).max(inset);
        let bottom = (viewport.height - height - inset).max(inset);
        let corners = [self.panel_left, !self.panel_left]
            .into_iter()
            .flat_map(|left| [(left, false, inset), (left, true, bottom)])
            .map(|(left, at_bottom, top)| (left, at_bottom, if left { inset } else { right }, top));
        let (panel_left, at_bottom, x, y) = if let Some(rect) = selection {
            let selection_x = theme::px(rect.x as f32, scale);
            let selection_y = theme::px(rect.y as f32, scale);
            let selection_right = selection_x + theme::px(rect.width as f32, scale);
            let selection_bottom = selection_y + theme::px(rect.height as f32, scale);
            let overlap = |(_, _, x, y): (bool, bool, gpui::Pixels, gpui::Pixels),
                           margin: gpui::Pixels| {
                let w = (x + width).min(selection_right + margin) - x.max(selection_x - margin);
                let h = (y + height).min(selection_bottom + margin) - y.max(selection_y - margin);
                w.as_f32().max(0.) * h.as_f32().max(0.)
            };
            corners
                .min_by(|&a, &b| {
                    overlap(a, gpui::px(0.))
                        .total_cmp(&overlap(b, gpui::px(0.)))
                        .then_with(|| overlap(a, gap).total_cmp(&overlap(b, gap)))
                })
                .unwrap_or((true, false, inset, inset))
        } else {
            (
                self.panel_left,
                false,
                if self.panel_left { inset } else { right },
                inset,
            )
        };
        let save = cx.listener(move |view, _: &ClickEvent, _, cx| {
            if is_current(view) && view.state.as_ref().is_some_and(CalibrateState::can_save) {
                cx.emit(CalibrateEvent::Save);
            }
        });
        let move_button = widgets::button(
            if panel_left {
                "오른쪽으로"
            } else {
                "왼쪽으로"
            },
            ButtonKind::Quiet,
            theme,
            scale,
        )
        .px(theme.px(4., scale))
        .debug_selector(|| "calibrate-move".into())
        .pressable(
            "calibrate-move",
            true,
            cx.listener(move |view, _, _, cx| {
                if is_current(view) {
                    view.panel_left = !panel_left;
                    cx.notify();
                }
            }),
        );
        let close = widgets::OverlayTitleBar::new(
            self.target_name.clone(),
            widgets::CloseAction::new(
                "calibrate-close",
                cx.listener(move |view, _, _, cx| {
                    if is_current(view) {
                        cx.emit(CalibrateEvent::Cancel);
                    }
                }),
            ),
        )
        .gap(4.)
        .trailing(move_button);
        let body = div()
            .flex()
            .flex_col()
            .gap(gap)
            .px(widgets::title_inset(0., theme, scale))
            .py(theme.px(theme::PANEL_PADDING_Y, scale))
            .when_some(reference, |panel, image| {
                panel
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(reference_height)
                            .overflow_hidden()
                            .debug_selector(|| "calibrate-reference".into())
                            .child(
                                img(ImageSource::Image(image))
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(hint_height)
                            .line_height(hint_height)
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .child("그림처럼 글자만 감싸세요"),
                    )
            })
            .when_some(selection, |panel, rect| {
                let too_small = !selection_large_enough(rect);
                panel.child(
                    div()
                        .flex_shrink_0()
                        .h(size_height)
                        .truncate()
                        .text_color(if too_small {
                            theme.colors.warning_text
                        } else {
                            theme.colors.muted_text
                        })
                        .child(if too_small {
                            format!("{}×{} (<{MIN_SELECTION_PX})", rect.width, rect.height)
                        } else {
                            format!("{}×{}", rect.width, rect.height)
                        }),
                )
            })
            .child(
                widgets::button(
                    action::SAVE,
                    ButtonKind::Primary.enabled(can_save),
                    theme,
                    scale,
                )
                .debug_selector(|| "calibrate-save".into())
                .pressable("calibrate-save", can_save, save),
            )
            .child(match hint {
                SelectionHint::Next(text) => div()
                    .h(keys_height)
                    .line_height(hint_height)
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text)
                    .child(text),
                SelectionHint::Keys => div()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .h(keys_height)
                    .child(widgets::input_hint(
                        None,
                        &[
                            (&[HintInput::Key(theme::glyph::ARROW_KEYS)], "이동"),
                            (&[HintInput::Key("Enter")], action::SAVE),
                        ],
                        theme,
                        scale,
                    ))
                    .child(widgets::input_hint(
                        None,
                        &[(&[HintInput::Key(theme::glyph::SHIFT_ARROW_KEYS)], "크기")],
                        theme,
                        scale,
                    )),
            });
        root.child(
            widgets::overlay_panel(close, widgets::OverlayBody::Fixed(body), None, theme, scale)
                .bg(theme.colors.background)
                .id("calibrate-controls")
                .absolute()
                .debug_selector(|| "calibrate-controls".into())
                .left(x)
                .when(at_bottom, |panel| panel.bottom(inset))
                .when(!at_bottom, |panel| panel.top(y))
                .w(width)
                .cursor_default()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use gpui::{Modifiers, TestAppContext};

    use super::*;

    #[test]
    fn keyboard_adjusts_selection_by_a_physical_pixel_and_clamps_at_edges() {
        let mut state = CalibrateState {
            image: Arc::new(Image {
                width: 20,
                height: 20,
                bgra: vec![0; 20 * 20 * 4],
            }),
            drag: None,
            rect: Some(PhysicalRect {
                x: 10,
                y: 3,
                width: 8,
                height: 9,
            }),
            target: Some("vendor".into()),
        };
        state.adjust(1, -1, false);
        state.adjust(1, 1, true);
        state.adjust(1, 0, false);
        state.adjust(1, 0, true);
        assert_eq!(
            state.rect,
            Some(PhysicalRect {
                x: 11,
                y: 2,
                width: 9,
                height: 10
            })
        );
        assert!(state.can_save());
    }

    #[test]
    fn hint_names_the_next_step_for_the_selection() {
        let rect = |width, height| {
            Some(PhysicalRect {
                x: 0,
                y: 0,
                width,
                height,
            })
        };
        assert_eq!(
            selection_hint(false, None),
            SelectionHint::Next("보정할 영역을 마우스로 드래그하세요")
        );
        assert_eq!(
            selection_hint(false, rect(7, 8)),
            SelectionHint::Next("가로, 세로 모두 8픽셀 이상으로 늘리세요")
        );
        assert_eq!(selection_hint(false, rect(8, 8)), SelectionHint::Keys);
    }

    #[test]
    fn keyboard_hints_wait_until_the_drag_is_released() {
        let mut state = CalibrateState {
            image: Arc::new(Image {
                width: 20,
                height: 20,
                bgra: vec![0; 20 * 20 * 4],
            }),
            drag: None,
            rect: None,
            target: Some("vendor".into()),
        };
        let hint = |state: &CalibrateState| selection_hint(state.drag.is_some(), state.selection());
        state.begin_drag(PhysicalPoint { x: 2, y: 2 });
        state.drag_to(PhysicalPoint { x: 10, y: 10 });
        assert_eq!(
            hint(&state),
            SelectionHint::Next("마우스를 놓아 영역을 확정하세요")
        );
        state.end_drag();
        assert_eq!(hint(&state), SelectionHint::Keys);
    }

    #[test]
    fn key_hints_fit_the_panel_at_every_font_size() {
        for font_size in [
            exile_core::settings::FONT_SIZE_RANGE.start(),
            exile_core::settings::FONT_SIZE_RANGE.end(),
        ] {
            let (app, view) = shown(PASSIVE_TREE_ID, (2560, 1440));
            app.update(|cx| {
                cx.global_mut::<Theme>().font_size = *font_size;
                cx.refresh_windows();
            });
            let window = app.windows()[0];
            let mut cx = gpui::VisualTestContext::from_window(window, &app);
            cx.run_until_parked_with_frame();
            let panel = cx.debug_bounds("calibrate-controls").unwrap();
            for selector in ["hint:이동", "hint:크기", "hint:저장"] {
                let pair = cx.debug_bounds(selector).expect(selector);
                assert!(
                    pair.left() > panel.left()
                        && pair.right() < panel.right()
                        && pair.bottom() < panel.bottom(),
                    "{font_size} {selector} {pair:?} {panel:?}"
                );
            }
            drop(view);
        }
    }

    #[test]
    fn geometry_controls_keep_the_hint_clear_of_the_selection() {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let (view, ref mut cx) = app.add_window_view(|_, _| CalibrateView::default());
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(640.), gpui::px(480.)));
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(640, 480, vec![0; 640 * 480 * 4]).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            );
            view.state.as_mut().unwrap().rect = Some(PhysicalRect {
                x: 0,
                y: 135,
                width: 640,
                height: 40,
            });
        });
        cx.run_until_parked_with_frame();
        let panel = cx.debug_bounds("calibrate-controls").unwrap();
        let selection = cx.debug_bounds("calibrate-selection").unwrap();
        assert!(!panel.intersects(&selection), "{panel:?} {selection:?}");
    }

    fn shown(id: &str, size: (u32, u32)) -> (TestAppContext, gpui::Entity<CalibrateView>) {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let (view, ref mut cx) = app.add_window_view(|_, _| CalibrateView::default());
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(size.0 as f32), gpui::px(size.1 as f32)));
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(size.0, size.1, vec![0; (size.0 * size.1 * 4) as usize]).unwrap(),
                &CalibrationTarget {
                    id: id.into(),
                    name: id.into(),
                },
                cx,
            );
        });
        cx.run_until_parked_with_frame();
        for selector in ["calibrate-reference", "calibrate-selection"] {
            assert_eq!(
                cx.debug_bounds(selector).is_some(),
                id != "vendor",
                "{id} {selector}"
            );
        }
        if id != "vendor" {
            let controls = cx.debug_bounds("calibrate-controls").unwrap();
            let save = cx.debug_bounds("calibrate-save").unwrap();
            let selection = cx.debug_bounds("calibrate-selection").unwrap();
            assert!(!controls.intersects(&selection), "{id}");
            assert!(controls.contains(&save.center()), "{id}");
        }
        (app, view)
    }

    #[test]
    fn calibration_panel_stays_opaque_at_low_global_overlay_opacity() {
        let (app, _view) = shown("vendor", (1280, 720));
        app.update(|cx| {
            cx.global_mut::<Theme>().overlay_opacity = 60;
            cx.refresh_windows();
        });
        let mut cx = gpui::VisualTestContext::from_window(app.windows()[0], &app);
        cx.run_until_parked_with_frame();
        let panel = cx.debug_bounds("calibrate-controls").unwrap();
        cx.update(|window, cx| {
            let bounds = panel.scale(window.scale_factor());
            let background = cx.global::<Theme>().colors.background;
            assert_eq!(background.a, 1.);
            assert!(
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| quad.bounds == bounds && quad.background == background.into())
            );
        });
    }

    #[test]
    fn a_known_screen_opens_ready_to_save_with_its_reference_picture() {
        for id in [PASSIVE_TREE_ID, RUNESHAPING_ID, RUNESHAPING_CONTROLLER_ID] {
            let (app, view) = shown(id, (1280, 720));
            view.read_with(&app, |view, _| {
                assert!(view.state.as_ref().unwrap().can_save(), "{id}");
            });
        }
    }

    #[test]
    fn a_list_without_a_known_place_opens_empty() {
        let (app, view) = shown("vendor", (1280, 720));
        view.read_with(&app, |view, _| {
            assert!(view.state.as_ref().unwrap().rect.is_none());
        });
    }

    #[test]
    fn calibrate_controls_require_left_down_and_left_up() {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let (view, ref mut cx) = app.add_window_view(|_, _| CalibrateView::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, event: &CalibrateEvent, _| {
                received.borrow_mut().push(match event {
                    CalibrateEvent::Save => "save",
                    CalibrateEvent::Cancel => "cancel",
                });
            })
        });
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(16, 16, vec![0; 16 * 16 * 4]).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            );
            view.state.as_mut().unwrap().rect = Some(PhysicalRect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            });
        });
        cx.run_until_parked_with_frame();

        let modifiers = Modifiers::default();
        for selector in ["calibrate-move", "calibrate-save", "calibrate-close"] {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
            cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
            assert!(events.borrow().is_empty(), "{selector}");
            assert!(!view.read_with(cx, |view, _| view.panel_left), "{selector}");
        }

        for selector in ["calibrate-move", "calibrate-save", "calibrate-close"] {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(center, modifiers);
            cx.run_frame();
        }
        assert!(view.read_with(cx, |view, _| view.panel_left));
        assert_eq!(*events.borrow(), ["save", "cancel"]);
    }
}
