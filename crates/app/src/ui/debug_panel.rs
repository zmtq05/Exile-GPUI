//! 개인정보 없이 훅과 진행 위치를 보여 준다.
use gpui::{Context, Entity, Subscription, Window, div, prelude::*};

use super::{SessionModel, theme};

pub struct DebugPanel {
    model: Entity<SessionModel>,
    _subscription: Subscription,
}

impl DebugPanel {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&model, |_, _, cx| cx.notify());
        Self {
            model,
            _subscription: subscription,
        }
    }
}

impl Render for DebugPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let model = self.model.read(cx);
        let (max, display) = model.session.max_and_display();
        let step = model.session.displayed();
        let mut body = div()
            .id("debug-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(theme::px(theme::GAP, scale))
            .child("디버그");
        if let Some(stats) = model.debug.stats {
            body = body.child(format!(
                "마지막 훅 이벤트: {} ms · 다시 건 횟수: {} · 넘침: {}",
                stats.last_event_ms, stats.reinstalls, stats.overflow
            ));
            if let Some(error) = stats.last_install_error {
                body = body.child(format!("마지막 훅 설치 오류: {error}"));
            }
        } else {
            body = body.child("훅 통계: 아직 없음");
        }
        body = body
            .child(format!(
                "마지막 지역 Id: {}",
                model
                    .session
                    .last_area()
                    .map_or("없음", |area| area.0.as_str())
            ))
            .child(format!("최대 단계 Id: {max} · 표시 단계 Id: {display}"))
            .child(format!("게임 전경: {}", model.debug.game_foreground))
            .child(format!(
                "표시 단계 목표 지역: {}",
                step.target_area.as_deref().unwrap_or("없음")
            ))
            .child(format!(
                "경로 밖 지역 Id: {}",
                model
                    .session
                    .off_route()
                    .map_or("없음", |area| area.0.as_str())
            ))
            .child(format!(
                "로그 읽기: {} · 강제 다시 그리기: {}",
                if model.debug.log_paused {
                    "멈춤"
                } else {
                    "계속"
                },
                if model.force_redraw { "켬" } else { "끔" }
            ))
            .child("최근 입력 (최신 순, 최대 20줄 / 500개 보관)");
        for record in model.debug.latest_records() {
            body = body.child(div().text_color(theme::MUTED_TEXT).child(format!(
                "{} ms · 색인 {} · {} · 막음 {} · 동작 {:?}",
                record.time,
                record.index,
                if record.pressed { "누름" } else { "뗌" },
                if record.consumed { "예" } else { "아니요" },
                record.action
            )));
        }
        theme::panel(cx.global::<theme::Theme>(), scale)
            .size_full()
            .child(body)
    }
}
