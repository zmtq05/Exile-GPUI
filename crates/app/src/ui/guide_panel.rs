use std::{borrow::Cow, time::Duration};

use exile_core::timer::{TimerStatus, format_time};
use gpui::{Context, Entity, EventEmitter, Subscription, Task, Window, div, prelude::*};

use crate::session::VendorBadgeUpdate;

use super::{
    SessionModel,
    icon_set::IconSet,
    theme::{self, Theme},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidePanelEvent {
    ContentHeight(u32),
}

pub struct GuidePanel {
    session: Entity<SessionModel>,
    content_height: u32,
    vendor_wake: Option<(u32, Task<()>)>,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<GuidePanelEvent> for GuidePanel {}

impl GuidePanel {
    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _session_subscription: cx.observe(&session, |_, _, cx| cx.notify()),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            content_height: 0,
            vendor_wake: None,
        }
    }
}

impl Render for GuidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let now = exile_platform::hook::tick_ms();
        let badge = self.session.read(cx).session.vendor_badge(now);
        match badge.map(|(_, _, update)| update) {
            Some(VendorBadgeUpdate::WakeAt(deadline)) => {
                if self
                    .vendor_wake
                    .as_ref()
                    .is_none_or(|(pending, _)| *pending != deadline)
                {
                    let delay = Duration::from_millis(u64::from(deadline.wrapping_sub(now)));
                    let timer = cx.background_executor().timer(delay);
                    let task = cx.spawn(async move |panel, cx| {
                        timer.await;
                        let _ = panel.update(cx, |panel, cx| {
                            panel.vendor_wake = None;
                            cx.notify();
                        });
                    });
                    self.vendor_wake = Some((deadline, task));
                }
            }
            update => {
                self.vendor_wake = None;
                if update == Some(VendorBadgeUpdate::Animate) {
                    window.request_animation_frame();
                }
            }
        }
        let model = self.session.read(cx);
        let step = model.session.displayed();
        let xp = model.session.xp_status();
        let theme = cx.global::<Theme>();
        let icons = cx.global::<IconSet>();
        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_shrink_0()
            .px(theme.px(10., scale))
            .py(theme.px(8., scale))
            .gap(theme.px(6., scale));
        let subtitle = step.guide_label.as_ref().map_or_else(
            || format!("{}막", step.act),
            |label| format!("{label} · {}막", step.act),
        );
        let (prev, next) = model.session.guide_key_labels();
        let header = theme::overlay_header("가이드", Some(subtitle.into()), theme, scale)
            .child(div().flex_1())
            .when(!prev.is_empty(), |header| {
                header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(4., scale))
                        .text_color(theme::DIM_TEXT)
                        .child("‹")
                        .child(theme::key_combo(&prev, true, theme, scale)),
                )
            })
            .when(!next.is_empty(), |header| {
                header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(4., scale))
                        .text_color(theme::DIM_TEXT)
                        .child(theme::key_combo(&next, true, theme, scale))
                        .child("›"),
                )
            });
        if let Some(warning) = model.session.guide_warning() {
            let banner = div()
                .px(theme.px(8., scale))
                .py(theme.px(2., scale))
                .rounded(theme.px(theme::RADIUS, scale))
                .bg(theme::WARNING_BG)
                .border(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::WARNING_BORDER)
                .text_color(theme::WARNING_TEXT);
            body = body.child(match warning {
                Cow::Borrowed(text) => banner.child(text),
                Cow::Owned(text) => banner.child(text),
            });
        }
        if model.session.guide_missing() {
            body = body.child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child("PoE2 가이드는 아직 없습니다"),
            );
        }
        if step.area.is_some() || step.recommended_level.is_some() || xp.is_some() {
            body = body.child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(theme.px(8., scale))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(theme.px(10.5, scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(format!("제{}막", step.act)),
                            )
                            .when_some(step.area, |zone, area| {
                                zone.child(
                                    div()
                                        .text_size(theme.px(18., scale))
                                        .line_height(theme.px(22., scale))
                                        .font_family(theme::TITLE_FONT)
                                        .text_color(theme::BONE)
                                        .child(area),
                                )
                            }),
                    )
                    .when(step.recommended_level.is_some() || xp.is_some(), |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .items_end()
                                .when_some(step.recommended_level, |column, level| {
                                    column
                                        .child(
                                            div()
                                                .text_size(theme.px(10., scale))
                                                .text_color(theme::DIM_TEXT)
                                                .child("권장 레벨"),
                                        )
                                        .child(
                                            div()
                                                .text_size(theme.px(16., scale))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(theme::BONE)
                                                .child(format!("Lv.{level}")),
                                        )
                                })
                                .when_some(xp, |column, status| {
                                    use exile_core::xp::XpStatus;
                                    let (color, selector) = match status {
                                        XpStatus::Safe { .. } => {
                                            (theme::ACCENT_TEXT, "guide-xp-badge")
                                        }
                                        XpStatus::Penalty { .. } => {
                                            (theme::WARNING_TEXT, "guide-xp-badge")
                                        }
                                        XpStatus::UnderleveledNextHigher { .. } => (
                                            theme::XP_NEXT_HIGHER_TEXT,
                                            "guide-xp-badge-next-higher",
                                        ),
                                    };
                                    column.child(
                                        div()
                                            .debug_selector(|| selector.into())
                                            .whitespace_nowrap()
                                            .flex_shrink_0()
                                            .text_color(color)
                                            .child(status.to_string()),
                                    )
                                }),
                        )
                    }),
            );
        }
        let gap = theme.px(6., scale);
        let marker_width = theme.px(12., scale);
        let mut visible = 0;
        for line in step.lines {
            let label = if line.skipped {
                None
            } else {
                visible += 1;
                match visible {
                    1 => Some("현재 목표"),
                    2 => Some("다음"),
                    _ => None,
                }
            };
            let current = !line.skipped && visible == 1;
            let marker = if line.optional {
                div()
                    .text_color(if current {
                        theme::ACCENT
                    } else {
                        theme::DIM_TEXT
                    })
                    .child("+")
            } else {
                theme::diamond(current, theme, scale)
            };
            let rich_line = |spans, sub| theme::rich_line(spans, false, sub, icons, theme, scale);
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .min_h(theme.px(30., scale))
                    .px(theme.px(10., scale))
                    .py(theme.px(4., scale))
                    .border_b(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::LINE)
                    .when(current, |card| card.bg(theme::ACCENT_BG))
                    .when(line.skipped, |card| card.opacity(0.55))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(gap)
                            .child(marker.w(marker_width).flex_shrink_0())
                            .child(rich_line(line.text, false).flex_1())
                            .when_some(label, |row, label| {
                                row.child(
                                    div()
                                        .debug_selector(move || format!("guide-step:{label}"))
                                        .flex_shrink_0()
                                        .whitespace_nowrap()
                                        .text_size(theme.px(10.5, scale))
                                        .text_color(theme::DIM_TEXT)
                                        .child(label),
                                )
                            }),
                    )
                    .children(
                        line.sub
                            .into_iter()
                            .map(|spans| rich_line(spans, true).ml(marker_width + gap)),
                    ),
            );
        }
        let ready_gear = model.session.guide_ready_gear_count();
        if ready_gear > 0 {
            let label = format!("장비 준비됨 ({ready_gear})");
            body = body.child(
                div().flex().child(
                    theme::ledger_tag(label.clone(), theme::ACCENT_TEXT, theme, scale)
                        .debug_selector(move || label.clone()),
                ),
            );
        }
        let timer = model.session.campaign_timer_display();
        if step.page_count > 0 || timer.is_some() || badge.is_some() {
            let mut footer_left = div()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .gap(theme.px(6., scale))
                .when(step.page_count > 0, |row| {
                    let current = step.page_index + 1;
                    let total = step.page_count;
                    row.child(theme::segment_cells(
                        step.page_index,
                        Some(step.page_index),
                        total,
                        theme,
                        scale,
                    ))
                    .child(
                        div()
                            .debug_selector(move || format!("guide-progress:{current} / {total}"))
                            .flex()
                            .flex_shrink_0()
                            .gap(theme.px(3., scale))
                            .text_size(theme.px(11., scale))
                            .text_color(theme::DIM_TEXT)
                            .child(
                                div()
                                    .text_color(theme::BONE)
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(current.to_string()),
                            )
                            .child(format!("/ {total}")),
                    )
                });
            if let Some(timer) = timer {
                let color = match timer.status {
                    TimerStatus::Running => theme::BONE,
                    TimerStatus::Stopped => theme::MUTED_TEXT,
                    TimerStatus::Completed => theme::BONE,
                };
                footer_left = footer_left.child(
                    div()
                        .whitespace_nowrap()
                        .text_size(theme.px(11.5, scale))
                        .line_height(theme.px(15., scale))
                        .text_color(color)
                        .child(format!(
                            "{} · {} · {}",
                            format_time(timer.total),
                            timer.act,
                            format_time(timer.current),
                        )),
                );
            }
            let mut footer = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.px(8., scale))
                .mt(theme.px(2., scale))
                .pt(theme.px(4., scale))
                .border_t(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
                .child(footer_left);
            if let Some((level, opacity, _)) = badge {
                footer = footer.child(
                    theme::ledger_tag(
                        format!("상점 갱신 · Lv.{level}"),
                        theme::WARNING_TEXT,
                        theme,
                        scale,
                    )
                    .opacity(opacity),
                );
            }
            body = body.child(footer);
        }
        let view = cx.weak_entity();
        let viewport = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .flex_shrink_0()
                    .child(header)
                    .child(body),
            )
            .on_children_prepainted(move |bounds, window, cx| {
                let scale = window.scale_factor();
                if f32::from(window.viewport_size().width) * scale <= 1. {
                    return;
                }
                let height = (f32::from(bounds[0].size.height) * scale + 2. * theme::BORDER_WIDTH)
                    .ceil() as u32;
                let _ = view.update(cx, |panel, cx| {
                    if height != panel.content_height {
                        panel.content_height = height;
                        cx.emit(GuidePanelEvent::ContentHeight(height));
                    }
                });
            });
        theme::panel_frame(theme, scale).size_full().child(viewport)
    }
}
