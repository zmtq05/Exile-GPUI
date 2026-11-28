//! 멈춘 클라이언트 화면에서 물리 픽셀 영역을 고른다. 대상은 검색 목록에서 먼저 정하며 키 입력은 받지 않는다.
use std::sync::Arc;

use exile_core::{
    detect::{CaptureContext, Image},
    geometry::{LogicalRect, PhysicalPoint, PhysicalRect, clamp_into, to_physical},
};
use gpui::{
    Context, DispatchPhase, EventEmitter, FontWeight, ImageSource, MouseButton, MouseMoveEvent,
    ObjectFit, RenderImage, Rgba, StyledImage, Window, canvas, div, img, prelude::*,
};

use super::theme::{self, ButtonKind, Theme};
use crate::omni::CalibrationTarget;
use exile_core::guide::SpanKind;

/// 영역 바깥에 덮는 검정 막의 불투명도(설계 §5.10).
const MASK_ALPHA: f32 = 0.55;
const MIN_SELECTION_PX: u32 = 8;

/// 영역 밖에 덮는 막의 색: 검정 55%.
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
        // clamp_into는 영역을 옮기므로 먼저 두 끝점을 잘라 교집합을 만든다.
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
    /// 확정된 영역 또는 드래그 중인 영역의 캡처 원본 좌표.
    pub fn selection(&self) -> Option<PhysicalRect> {
        self.drag_rect().or(self.rect)
    }
    pub fn can_save(&self) -> bool {
        self.drag.is_none()
            && self.target.is_some()
            && self.rect.is_some_and(selection_large_enough)
    }
    /// 저장 픽셀은 멈춘 원본에서만 자른다. 어두운 막은 표시 전용이라 여기에 들어오지 않는다.
    pub fn template(&self) -> Option<Image> {
        self.image.crop(self.rect?).ok()
    }
}

/// 영역 바깥에 막을 덮을 사각형. 선택이 없거나 비어 있으면 화면 전체, 있으면 선택 밖의
/// 위·아래·왼쪽·오른쪽 최대 네 칸이며 서로 겹치지 않고 선택 영역을 가리지 않는다.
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

/// 캡처 당시 맥락을 확인하지 못했거나 멈춘 화면과 현재 게임이 다르면 저장하지 않는다.
/// 결과 수신 때도 같은 판정을 사용해 바뀐 크기의 화면을 표시하지 않는다.
pub fn validate_context(
    captured: &Result<CaptureContext, String>,
    current: &Result<CaptureContext, String>,
    image_size: (u32, u32),
) -> Result<(), String> {
    let captured = captured
        .as_ref()
        .map_err(|_| "HDR 상태를 확인하지 못해 보정을 저장할 수 없습니다")?;
    let current = current
        .as_ref()
        .map_err(|_| "HDR 상태를 확인하지 못해 보정을 저장할 수 없습니다")?;
    if captured != current || captured.client_size != image_size {
        return Err("게임 화면의 맥락이 바뀌었습니다. ✕로 닫고 다시 보정해 주세요".into());
    }
    Ok(())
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
    panel_left: bool,
}
impl EventEmitter<CalibrateEvent> for CalibrateView {}
impl CalibrateView {
    /// 대상은 검색 목록에서 이미 골랐으므로 화면을 열 때 함께 받는다.
    pub fn set_image(&mut self, image: Image, target: &CalibrationTarget, cx: &mut Context<Self>) {
        // RenderImage도 BGRA다. Frame의 RgbaImage라는 타입 이름과 달리 채널 교환을 하지 않는다.
        // 순수 상태와 GPUI Frame이 각각 버퍼를 소유하므로 여기서 한 번만 복사한다.
        let buffer = image::RgbaImage::from_raw(image.width, image.height, image.bgra.clone())
            .expect("캡처 이미지의 유효한 BGRA 크기");
        self.replace_render_image(
            Some(Arc::new(RenderImage::new([image::Frame::new(buffer)]))),
            cx,
        );
        self.state = Some(CalibrateState {
            image: Arc::new(image),
            drag: None,
            rect: None,
            target: Some(target.id.clone()),
        });
        self.target_name = target.name.clone();
        cx.notify();
    }
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.state = None;
        self.target_name.clear();
        self.replace_render_image(None, cx);
        cx.notify();
    }
    pub fn target_name(&self) -> &str {
        &self.target_name
    }
    // 이 뷰의 갱신은 모두 조정 작업(Entity::update)에서 오고 창 갱신 안에서는 호출되지 않으므로
    // 창을 넘기지 않는다. 창 갱신 안에서 비운다면 `Some(window)`를 넘겨야 한다(gpui-guide §4.10).
    fn replace_render_image(&mut self, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(previous) = self.render_image.take() {
            cx.drop_image(previous, None);
        }
        self.render_image = image;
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
        let mut root = div()
            .id("calibrate")
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    if let Some(state) = &mut view.state {
                        state.begin_drag(physical_point(event.position, window.scale_factor()));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseUpEvent, window, cx| {
                    if let Some(state) = &mut view.state {
                        state.drag_to(physical_point(event.position, window.scale_factor()));
                        state.end_drag();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseUpEvent, window, cx| {
                    if let Some(state) = &mut view.state {
                        state.drag_to(physical_point(event.position, window.scale_factor()));
                        state.end_drag();
                        cx.notify();
                    }
                }),
            );
        let (Some(state), Some(image)) = (&self.state, &self.render_image) else {
            return root;
        };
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
        // 명시 크기(물리/DPI)와 Fill로 원본 픽셀을 정확히 클라이언트 물리 픽셀에 대응시킨다.
        root = root.child(
            img(ImageSource::Render(image.clone()))
                .absolute()
                .left_0()
                .top_0()
                .w(theme::px(state.image.width as f32, scale))
                .h(theme::px(state.image.height as f32, scale))
                .object_fit(ObjectFit::Fill),
        );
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
                    .border_color(theme::ACCENT)
                    .debug_selector(|| "calibrate-selection".into()),
            );
        }
        let can_save = state.can_save();
        let theme = cx.global::<Theme>();
        let inset = theme::px(12., scale);
        let width = theme
            .px(240., scale)
            .min((window.viewport_size().width - inset * 2.).max(gpui::px(0.)));
        let save = cx.listener(|view, _, _, cx| {
            if view.state.as_ref().is_some_and(CalibrateState::can_save) {
                cx.emit(CalibrateEvent::Save);
            }
        });
        // 조작 창은 전체 화면의 십자 커서 대신 일반 화살표를 쓴다.
        root.child(
            theme::panel(theme, scale)
                .id("calibrate-controls")
                .absolute()
                .when(self.panel_left, |panel| panel.left(inset))
                .when(!self.panel_left, |panel| panel.right(inset))
                .top(inset)
                .w(width)
                .cursor_default()
                // 버튼이나 빈 패널 여백 위에서 시작한 누름은 영역 선택으로 전파하지 않는다.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .gap(theme.px(6., scale))
                        .pr(theme.px(18., scale))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::span_color(SpanKind::Npc))
                                .child(self.target_name.clone()),
                        )
                        .child(
                            theme::button(
                                if self.panel_left { "→" } else { "←" },
                                ButtonKind::Normal,
                                theme,
                                scale,
                            )
                            .id("calibrate-move")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.panel_left = !view.panel_left;
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme::MUTED_TEXT)
                        .child("영역을 끌어 고르세요"),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .truncate()
                        .text_color(
                            if selection.is_some_and(|rect| !selection_large_enough(rect)) {
                                gpui::rgb(0xF2C2B8)
                            } else {
                                theme::MUTED_TEXT
                            },
                        )
                        .child(match selection {
                            Some(rect) => format!(
                                "{} × {} px (최소 {MIN_SELECTION_PX}×{MIN_SELECTION_PX})",
                                rect.width, rect.height
                            ),
                            None => format!("최소 {MIN_SELECTION_PX}×{MIN_SELECTION_PX} px"),
                        }),
                )
                .child(
                    theme::button(
                        "저장",
                        if can_save {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Disabled
                        },
                        theme,
                        scale,
                    )
                    .id("calibrate-save")
                    .debug_selector(|| "calibrate-save".into())
                    .when(can_save, move |button| button.on_click(save)),
                )
                .child(
                    theme::close_button(theme, scale)
                        .id("calibrate-close")
                        .debug_selector(|| "calibrate-close".into())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CalibrateEvent::Cancel))),
                ),
        )
    }
}
