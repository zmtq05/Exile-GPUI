//! 알림 상태만 갱신한다. 창 표시·숨김은 통합 계층의 책임이다.
use gpui::{Context, Entity, EventEmitter, Subscription, Window, div, prelude::*};

use super::{SessionModel, theme};
use crate::session::{NoticeAction, UiNotice};

#[derive(Clone, Copy)]
pub enum ToastEvent {
    Action(NoticeAction),
}

pub struct ToastView {
    model: Entity<SessionModel>,
    items: Vec<UiNotice>,
    _subscription: Subscription,
}

impl EventEmitter<ToastEvent> for ToastView {}

impl ToastView {
    /// 생성 시 이미 쌓인 알림도 가져온다. 최초 빈 상태는 `is_empty`로 확인한다.
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        let items = model.update(cx, |model, _| model.session.take_notices());
        let subscription = cx.observe(&model, |view, _, cx| {
            let items = view
                .model
                .update(cx, |model, _| model.session.take_notices());
            if !items.is_empty() {
                for item in items {
                    view.push_notice(item, cx);
                }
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

    pub fn replace_notice(&mut self, notice: UiNotice, cx: &mut Context<Self>) {
        if let Some(item) = self.items.iter_mut().find(|item| item.key == notice.key) {
            *item = notice;
        } else {
            self.items.push(notice);
        }
        cx.notify();
    }

    pub fn remove_notice(&mut self, key: &str, cx: &mut Context<Self>) {
        self.items.retain(|item| item.key != key);
        cx.notify();
    }

    fn close(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.items.len() {
            self.items.remove(index);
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
                        .flex_col()
                        .gap(theme::px(theme::GAP, scale))
                        .child(item.text.clone())
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(theme::px(theme::GAP, scale))
                                .children(item.actions.iter().enumerate().map(
                                    |(action_index, &action)| {
                                        div()
                                            .id(("toast-action", index * 2 + action_index))
                                            .flex_shrink_0()
                                            .h(theme::px(theme::BUTTON_HEIGHT, scale))
                                            .px(theme::px(theme::PADDING, scale))
                                            .border(theme::px(theme::BORDER_WIDTH, scale))
                                            .border_color(theme::BORDER)
                                            .child(action.label())
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                cx.emit(ToastEvent::Action(action));
                                                view.close(index, cx);
                                            }))
                                    },
                                ))
                                .child(
                                    div()
                                        .id(("toast-close", index))
                                        .flex_shrink_0()
                                        .h(theme::px(theme::BUTTON_HEIGHT, scale))
                                        .px(theme::px(theme::PADDING, scale))
                                        .border(theme::px(theme::BORDER_WIDTH, scale))
                                        .border_color(theme::BORDER)
                                        .child("닫기")
                                        .on_click(
                                            cx.listener(move |view, _, _, cx| {
                                                view.close(index, cx)
                                            }),
                                        ),
                                ),
                        )
                })),
        )
    }
}
