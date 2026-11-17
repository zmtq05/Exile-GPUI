//! 멈춘 클라이언트 화면에서 물리 픽셀 영역과 보정 대상을 고른다. 키 입력은 받지 않는다.
use std::sync::Arc;

use exile_core::{
    detect::{CaptureContext, Image},
    geometry::{LogicalRect, PhysicalPoint, PhysicalRect, clamp_into, to_physical},
    search_strings::SearchStrings,
};
use gpui::{
    Context, EventEmitter, ImageSource, MouseButton, ObjectFit, RenderImage, StyledImage, Window,
    div, img, prelude::*,
};

use super::theme;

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
    pub fn can_save(&self) -> bool {
        self.drag.is_none()
            && self.target.is_some()
            && self
                .rect
                .is_some_and(|rect| rect.width >= 8 && rect.height >= 8)
    }
    pub fn template(&self) -> Option<Image> {
        self.image.crop(self.rect?).ok()
    }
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
        return Err("게임 화면의 맥락이 바뀌었습니다. 취소한 뒤 다시 보정해 주세요".into());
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
    targets: Vec<(String, String)>,
}
impl EventEmitter<CalibrateEvent> for CalibrateView {}
impl CalibrateView {
    pub fn set_image(&mut self, image: Image, search: &SearchStrings, cx: &mut Context<Self>) {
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
            target: None,
        });
        self.targets = search
            .detect_lists()
            .map(|list| (list.id.clone(), list.name.clone()))
            .collect();
        self.targets
            .push(("passive_tree".into(), "패시브 트리".into()));
        cx.notify();
    }
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.state = None;
        self.replace_render_image(None, cx);
        cx.notify();
    }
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
        let mut root = div()
            .id("calibrate")
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    if let Some(state) = &mut view.state {
                        state.begin_drag(physical_point(event.position, window.scale_factor()));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(
                cx.listener(|view, event: &gpui::MouseMoveEvent, window, cx| {
                    if let Some(state) = &mut view.state
                        && state.drag.is_some()
                    {
                        state.drag_to(physical_point(event.position, window.scale_factor()));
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
        if let Some(rect) = state.drag_rect().or(state.rect) {
            root = root.child(
                div()
                    .absolute()
                    .left(theme::px(rect.x as f32, scale))
                    .top(theme::px(rect.y as f32, scale))
                    .w(theme::px(rect.width as f32, scale))
                    .h(theme::px(rect.height as f32, scale))
                    .border(theme::px(2.0, scale))
                    .border_color(theme::ACCENT),
            );
        }
        let can_save = state.can_save();
        let mut controls = div()
            .id("calibrate-controls")
            .absolute()
            .right(theme::px(12.0, scale))
            .top(theme::px(12.0, scale))
            .w(theme::px(240.0, scale))
            .max_h(theme::px(
                (state.image.height as f32 - 24.0).max(0.0),
                scale,
            ))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(theme::px(theme::PADDING, scale))
            .gap(theme::px(theme::GAP, scale))
            .bg(theme::BACKGROUND)
            .font_family(theme::FONT_FAMILY)
            .text_size(theme::px(theme::FONT_SIZE, scale))
            .text_color(theme::TEXT)
            // 버튼이나 빈 패널 여백 위에서 시작한 누름은 영역 선택으로 전파하지 않는다.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child("영역을 끌고 목록을 골라 저장하세요");
        for (index, (id, name)) in self.targets.iter().enumerate() {
            let id = id.clone();
            let selected = state.target.as_ref() == Some(&id);
            controls = controls.child(
                div()
                    .id(("calibrate-target", index))
                    .flex_shrink_0()
                    .py(theme::px(theme::GAP, scale))
                    .text_color(if selected { theme::ACCENT } else { theme::TEXT })
                    .child(name.clone())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(state) = &mut view.state {
                            state.target = Some(id.clone());
                            cx.notify();
                        }
                    })),
            );
        }
        controls = controls
            .child(
                div()
                    .id("calibrate-save")
                    .flex_shrink_0()
                    .py(theme::px(theme::GAP, scale))
                    .text_color(if can_save {
                        theme::ACCENT
                    } else {
                        theme::MUTED_TEXT
                    })
                    .child("저장")
                    .on_click(cx.listener(|view, _, _, cx| {
                        if view.state.as_ref().is_some_and(CalibrateState::can_save) {
                            cx.emit(CalibrateEvent::Save);
                        }
                    })),
            )
            .child(
                div()
                    .id("calibrate-cancel")
                    .flex_shrink_0()
                    .py(theme::px(theme::GAP, scale))
                    .child("취소")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CalibrateEvent::Cancel))),
            );
        root.child(controls)
    }
}
