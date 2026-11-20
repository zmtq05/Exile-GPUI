//! 알림 상태만 갱신한다. 창 표시·숨김은 통합 계층의 책임이다.
use gpui::{Context, Entity, EventEmitter, SharedString, Subscription, Window, div, prelude::*};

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

fn reconcile_stale_notices(items: &mut Vec<UiNotice>, current: Vec<UiNotice>) {
    items.retain(|item| {
        !item.key.starts_with("stale-copy-") || current.iter().any(|notice| notice.key == item.key)
    });
    for notice in current {
        if !items.iter().any(|item| item.key == notice.key) {
            items.push(notice);
        }
    }
}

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

    /// 백그라운드에서 다시 판정한 원본 변경 알림 전체를 반영한다.
    pub fn sync_copy_notices(&mut self, current: Vec<UiNotice>, cx: &mut Context<Self>) {
        reconcile_stale_notices(&mut self.items, current);
        cx.notify();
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
}

impl Render for ToastView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        theme::panel(cx.global::<theme::Theme>(), scale)
            .size_full()
            .child(
                div()
                    .id("toast-items")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(theme::px(theme::GAP, scale))
                    .children(self.items.iter().map(|item| {
                        let close_key = item.key.clone();
                        div()
                            .id(SharedString::from(format!("toast-item-{}", item.key)))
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
                                            let key = item.key.clone();
                                            div()
                                                .id(("toast-action", action_index))
                                                .flex_shrink_0()
                                                .h(theme::px(theme::BUTTON_HEIGHT, scale))
                                                .px(theme::px(theme::PADDING, scale))
                                                .border(theme::px(theme::BORDER_WIDTH, scale))
                                                .border_color(theme::BORDER)
                                                .child(action.label())
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    cx.emit(ToastEvent::Action(action));
                                                    view.remove_notice(&key, cx);
                                                }))
                                        },
                                    ))
                                    .child(
                                        div()
                                            .id("toast-close")
                                            .flex_shrink_0()
                                            .h(theme::px(theme::BUTTON_HEIGHT, scale))
                                            .px(theme::px(theme::PADDING, scale))
                                            .border(theme::px(theme::BORDER_WIDTH, scale))
                                            .border_color(theme::BORDER)
                                            .child("닫기")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.remove_notice(&close_key, cx);
                                            })),
                                    ),
                            )
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_recheck_removes_resolved_keeps_existing_and_adds_new() {
        let unchanged = UiNotice {
            key: "stale-copy-3".into(),
            text: "기존 알림".into(),
            actions: vec![NoticeAction::KeepCopy { act: 3 }],
        };
        let unrelated = UiNotice::new("copy-action-1", "다른 알림");
        let mut items = vec![
            UiNotice::new("stale-copy-1", "해소됨"),
            unchanged.clone(),
            unrelated.clone(),
        ];
        let added = UiNotice {
            key: "stale-copy-4".into(),
            text: "새 원본 변경".into(),
            actions: vec![
                NoticeAction::ResetCopy { act: 4 },
                NoticeAction::KeepCopy { act: 4 },
            ],
        };
        reconcile_stale_notices(
            &mut items,
            vec![
                UiNotice::new("stale-copy-3", "다시 판정함"),
                added.clone(),
                UiNotice::new("copy-action-1", "기존 일반 알림을 바꾸면 안 됨"),
            ],
        );
        assert_eq!(items, vec![unchanged, unrelated, added]);
    }

    #[test]
    fn empty_stale_recheck_keeps_only_unrelated_notices() {
        let unrelated = UiNotice::new("guide-reload", "다시 읽음");
        let mut items = vec![UiNotice::new("stale-copy-10", "해소됨"), unrelated.clone()];
        reconcile_stale_notices(&mut items, Vec::new());
        assert_eq!(items, vec![unrelated]);
    }
}
