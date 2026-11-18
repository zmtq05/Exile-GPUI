//! 버튼마다 독립적인 판정기와 취소 가능한 마감 작업을 둔다. 본문이 창보다 길면 버튼 줄에
//! "더 있음"을 보이고 휠로 넘긴다. 페이지가 바뀌면 맨 위로 돌아간다.
use std::time::Duration;

use exile_core::input::{Action, ActionKey, KeyMachine, RawKey};
use exile_platform::hook::tick_ms;
use gpui::{
    Context, Entity, MouseButton, Pixels, Point, ScrollHandle, Subscription, Task, Window, div,
    prelude::*,
};

use super::{SessionModel, icons, theme};
use crate::session::PatchState;

pub struct GuidePanel {
    session: Entity<SessionModel>,
    prev: KeyMachine,
    next: KeyMachine,
    help_down: bool,
    scroll: ScrollHandle,
    shown_step: String,
    // 직전 그리기에서 잰 넘침 크기. 레이아웃은 그리기 뒤에 정해지므로 다음 프레임에 비교한다.
    seen_max: Pixels,
    // 두 슬롯만 재사용한다. 누름을 반복해도 완료 작업이 쌓이지 않는다.
    _timers: Vec<Task<()>>,
    _subscription: Subscription,
}

impl GuidePanel {
    pub fn new(session: Entity<SessionModel>, long_press_ms: u32, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&session, |_, _, cx| cx.notify());
        Self {
            session,
            prev: KeyMachine::new(ActionKey::GuidePrev, long_press_ms),
            next: KeyMachine::new(ActionKey::GuideNext, long_press_ms),
            help_down: false,
            scroll: ScrollHandle::new(),
            shown_step: String::new(),
            seen_max: Pixels::ZERO,
            _timers: vec![Task::ready(()), Task::ready(())],
            _subscription: subscription,
        }
    }

    fn machine(&mut self, next: bool) -> &mut KeyMachine {
        if next { &mut self.next } else { &mut self.prev }
    }

    fn apply(&mut self, action: Option<Action>, now: u32, cx: &mut Context<Self>) {
        if let Some(action) = action {
            self.session.update(cx, |model, cx| {
                model.session.apply_action(action, now);
                cx.notify();
            });
        }
    }

    fn down(&mut self, next: bool, cx: &mut Context<Self>) {
        let now = tick_ms();
        let machine = self.machine(next);
        // 중복 down으로 이미 진행 중인 타이머를 다시 시작하지 않는다.
        if machine.deadline().is_some() {
            return;
        }
        machine.on_event(RawKey::Down, now);
        let Some(deadline) = machine.deadline() else {
            return;
        };
        self._timers[usize::from(next)] = cx.spawn(async move |view, cx| {
            loop {
                let remaining = deadline.wrapping_sub(tick_ms()) as i32;
                if remaining > 0 {
                    cx.background_executor()
                        .timer(Duration::from_millis(remaining as u64))
                        .await;
                }
                let again = view.update(cx, |view, cx| {
                    let now = tick_ms();
                    let action = view.machine(next).on_deadline(now);
                    view.apply(action, now, cx);
                    view.machine(next).deadline() == Some(deadline)
                });
                // 타이머가 일찍 깨어나면 남은 시간만 기다린다.
                if !matches!(again, Ok(true)) {
                    break;
                }
            }
        });
    }

    fn up(&mut self, next: bool, cx: &mut Context<Self>) {
        let now = tick_ms();
        let action = self.machine(next).on_event(RawKey::Up, now);
        self._timers[usize::from(next)] = Task::ready(());
        self.apply(action, now, cx);
    }

    fn navigation(&self, next: bool, scale: f32, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id(if next { "guide-next" } else { "guide-prev" })
            .h(theme::px(theme::BUTTON_HEIGHT, scale))
            .px(theme::px(theme::PADDING, scale))
            .border(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::BORDER)
            .child(if next { ">" } else { "<" })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| view.down(next, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| view.up(next, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| view.up(next, cx)),
            )
    }
}

impl Render for GuidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let model = self.session.read(cx);
        let step = model.session.displayed();
        let warning = matches!(
            model.session.patch_state(),
            PatchState::DifferentMinor { .. }
        );
        if step.step_id != self.shown_step {
            self.scroll.set_offset(Point::default());
            self.shown_step.clone_from(&step.step_id);
        }
        let max = self.scroll.max_offset().y;
        let more_below = max > Pixels::ZERO && -self.scroll.offset().y < max - gpui::px(1.0);
        cx.on_next_frame(window, |view, _, cx| {
            let max = view.scroll.max_offset().y;
            if max != view.seen_max {
                view.seen_max = max;
                cx.notify();
            }
        });
        let mut body = div()
            .id("guide-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .gap(theme::px(theme::GAP, scale));
        for line in step.lines {
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::px(theme::GAP, scale))
                        .when(line.skipped, |row| row.text_color(theme::MUTED_TEXT))
                        .children(
                            line.icons.into_iter().map(|kind| {
                                icons::icon(kind, theme::px(20.0, scale), theme::ACCENT)
                            }),
                        )
                        .child(div().flex_1().min_w_0().child(line.text)),
                )
                .children(
                    line.sub
                        .into_iter()
                        .map(|text| div().text_color(theme::MUTED_TEXT).child(text)),
                );
        }
        if let Some(level) = step.recommended_level {
            body = body.child(format!("권장 레벨: {level}"));
        }
        if self.help_down {
            use exile_core::guide::Icon;
            let legend = [
                (Icon::Waypoint, "거점"),
                (Icon::Portal, "포탈"),
                (Icon::Town, "마을"),
                (Icon::Quest, "퀘스트"),
                (Icon::Logout, "로그아웃"),
                (Icon::Trial, "전직 시험"),
                (Icon::Crafting, "제작법"),
                (Icon::Dir0, "위"),
                (Icon::Dir1, "오른쪽 위"),
                (Icon::Dir2, "오른쪽"),
                (Icon::Dir3, "오른쪽 아래"),
                (Icon::Dir4, "아래"),
                (Icon::Dir5, "왼쪽 아래"),
                (Icon::Dir6, "왼쪽"),
                (Icon::Dir7, "왼쪽 위"),
            ];
            body = body.child(div().flex().flex_wrap().gap(theme::px(theme::GAP, scale))
                .children(legend.into_iter().map(|(kind, label)| {
                    div().flex().items_center()
                        .child(icons::icon(kind, theme::px(20.0, scale), theme::ACCENT))
                        .child(label)
                })))
                .child(div().text_color(theme::MUTED_TEXT).child(
                    "F3 / <: 짧게 이전 페이지, 길게 가이드 처음. F4 / >: 짧게 다음 페이지, 길게 표시 위치 뒤의 현재 지역 첫 페이지로 빨리 넘기기. 마우스 휠: 긴 페이지 넘기기."
                ));
        }
        let mut panel = super::panel(scale);
        if warning {
            panel = panel.child(
                div()
                    .flex_shrink_0()
                    .text_color(theme::ACCENT)
                    .child("다른 리그의 데이터 팩입니다. 이름과 가이드가 틀릴 수 있습니다."),
            );
        }
        panel.child(body).child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(theme::px(theme::GAP, scale))
                .child(self.navigation(false, scale, cx))
                .child(
                    div()
                        .id("guide-help")
                        .h(theme::px(theme::BUTTON_HEIGHT, scale))
                        .px(theme::px(theme::PADDING, scale))
                        .border(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(theme::BORDER)
                        .child("?")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|view, _, _, cx| {
                                view.help_down = true;
                                cx.notify();
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|view, _, _, cx| {
                                view.help_down = false;
                                cx.notify();
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|view, _, _, cx| {
                                view.help_down = false;
                                cx.notify();
                            }),
                        ),
                )
                .child(self.navigation(true, scale, cx))
                .child(div().flex_1())
                .when(more_below, |row| {
                    row.child(div().text_color(theme::ACCENT).child("▼ 더 있음"))
                })
                .child(format!("{}막", step.act)),
        )
    }
}
