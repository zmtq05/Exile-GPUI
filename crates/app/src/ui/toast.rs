//! 알림을 닫아 비면 이벤트만 보낸다. 창 숨김은 통합 계층의 책임이다.
use gpui::{Context, Entity, EventEmitter, Subscription, Window, div, prelude::*};

use super::{SessionModel, theme};
use crate::session::UiNotice;

pub struct ToastsEmpty;

pub struct ToastView {
    model: Entity<SessionModel>,
    items: Vec<UiNotice>,
    _subscription: Subscription,
}

impl EventEmitter<ToastsEmpty> for ToastView {}

impl ToastView {
    /// 생성 시 이미 쌓인 알림도 가져온다. 최초 빈 상태는 `is_empty`로 확인한다.
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        let items = model.update(cx, |model, _| model.session.take_notices());
        let subscription = cx.observe(&model, |view, _, cx| {
            let items = view
                .model
                .update(cx, |model, _| model.session.take_notices());
            if !items.is_empty() {
                view.items.extend(items);
                cx.notify();
            }
        });
        Self {
            model,
            items,
            _subscription: subscription,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn push_notice(&mut self, notice: UiNotice, cx: &mut Context<Self>) {
        if !self.items.iter().any(|item| item.key == notice.key) {
            self.items.push(notice);
            cx.notify();
        }
    }

    fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.items.len() {
            self.items.remove(index);
            if self.items.is_empty() {
                cx.emit(ToastsEmpty);
            }
            cx.notify();
        }
    }
}

impl Render for ToastView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        super::panel(scale).child(
            div()
                .id("toast-items")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap(theme::px(theme::GAP, scale))
                .children(self.items.iter().enumerate().map(|(index, item)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::px(theme::GAP, scale))
                        .child(div().flex_1().child(item.text.clone()))
                        .child(
                            div()
                                .id(("toast-close", index))
                                .flex_shrink_0()
                                .h(theme::px(theme::BUTTON_HEIGHT, scale))
                                .px(theme::px(theme::PADDING, scale))
                                .border(theme::px(theme::BORDER_WIDTH, scale))
                                .border_color(theme::BORDER)
                                .child("닫기")
                                .on_click(cx.listener(move |view, _, _, cx| view.close(index, cx))),
                        )
                })),
        )
    }
}
