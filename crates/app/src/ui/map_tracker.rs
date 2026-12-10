use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_core::{
    game::Game,
    geometry::{PhysicalRect, physical_height_ceil},
    map_tracker::{
        LeagueMechanic, MapRunRecord, MapSessionStats, MapTrackerSnapshot, estimated_waystone_tier,
        mechanic_stats,
    },
    timer::format_time,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, Render, ScrollHandle,
    SharedString, Subscription, Window, WindowId, div, prelude::*,
};

use super::{
    map_info::is_left_click,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, ButtonKind, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapTrackerEvent {
    ResetSession,
    FinishCurrent(u64),
    AttachClipboardNote(u64),
    ClearNote(u64),
    CopySession,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Armed {
    Reset(Instant),
    Finish,
}

const RESET_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(3);

pub struct MapTrackerView {
    game: Game,
    snapshot: MapTrackerSnapshot,
    status: Option<&'static str>,
    scroll: ScrollHandle,
    armed: Option<Armed>,
    deaths_only: bool,
    limits: Option<(u32, u32)>,
    measured: Rc<Cell<u32>>,
}

impl MapTrackerView {
    pub fn new(snapshot: MapTrackerSnapshot) -> Self {
        Self::with_status(Game::Poe1, snapshot, None)
    }

    fn with_status(game: Game, snapshot: MapTrackerSnapshot, status: Option<&'static str>) -> Self {
        Self {
            game,
            snapshot,
            status,
            scroll: ScrollHandle::new(),
            armed: None,
            deaths_only: false,
            limits: None,
            measured: Rc::default(),
        }
    }

    pub fn snapshot(&self) -> &MapTrackerSnapshot {
        &self.snapshot
    }

    pub fn set_status(&mut self, status: Option<&'static str>, cx: &mut Context<Self>) {
        if self.status != status {
            self.status = status;
            cx.notify();
        }
    }

    pub fn set_snapshot(&mut self, snapshot: MapTrackerSnapshot, cx: &mut Context<Self>) -> bool {
        if self.snapshot == snapshot {
            return false;
        }
        let mut previous = std::mem::replace(&mut self.snapshot, snapshot);
        if self.armed.is_some() {
            // Only the active map's elapsed seconds tick between tracker events.
            if let (Some(previous), Some(current)) = (&mut previous.current, &self.snapshot.current)
            {
                previous.elapsed_secs = current.elapsed_secs;
            }
            if previous != self.snapshot {
                self.armed = None;
            }
        }
        cx.notify();
        true
    }

    fn disarm(&mut self, cx: &mut Context<Self>) {
        if self.armed.take().is_some() {
            cx.notify();
        }
    }

    fn visible_runs(&self) -> impl Iterator<Item = &MapRunRecord> + Clone {
        self.snapshot
            .recent_runs
            .iter()
            .filter(|run| !self.deaths_only || run.deaths > 0)
    }

    fn current_card(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        let Some(current) = &self.snapshot.current else {
            return div()
                .flex_shrink_0()
                .debug_selector(|| "map-tracker-empty-current".into())
                .child(theme::empty_state("진행 중인 맵 없음", theme, scale));
        };
        let generation = current.generation;
        let best = self
            .snapshot
            .recent_runs
            .iter()
            .filter(|run| run.area_id == current.area_id && run.elapsed_secs > 0)
            .map(|run| run.elapsed_secs)
            .min();
        let (finish_label, finish_kind) = if self.armed == Some(Armed::Finish) {
            ("완료 확인", ButtonKind::Primary)
        } else {
            ("현재 맵 완료", ButtonKind::Normal)
        };
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(10., scale))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(theme.px(15., scale))
                                    .text_color(theme::BONE)
                                    .debug_selector(|| "map-tracker-current-name".into())
                                    .child(current.name.replace(['\r', '\n'], " ")),
                            )
                            .child(
                                metrics_row(theme, scale)
                                    .gap_x(theme.px(4., scale))
                                    .text_size(theme.px(11., scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(label(area_level(self.game, current.level)))
                                    .child(label(format!("· 입장 {}회", current.portals)))
                                    .when(current.deaths > 0, |row| {
                                        row.child(label(format!("· 사망 {}", current.deaths)))
                                    })
                                    .children(best.map(|best| {
                                        label(format!("· 최고 {}", clock_time(best)))
                                            .debug_selector(move || {
                                                format!("map-tracker-current-best:{best}")
                                            })
                                    })),
                            ),
                    )
                    .child(
                        theme::mono_numeric(div())
                            .debug_selector(|| "map-tracker-current-time".into())
                            .flex_shrink_0()
                            .font_weight(FontWeight::BOLD)
                            .text_size(theme.px(44., scale))
                            .line_height(theme.px(46., scale))
                            .text_color(theme::BONE)
                            .child(label(clock_time(current.elapsed_secs))),
                    ),
            )
            .when(!current.mechanics.is_empty(), |card| {
                card.child(
                    metrics_row(theme, scale)
                        .gap(theme.px(4., scale))
                        .debug_selector(|| "map-tracker-current-mechanics".into())
                        .children(current.mechanics.iter().map(|mechanic| {
                            label(mechanic.label())
                                .px(theme.px(6., scale))
                                .rounded(theme.px(3., scale))
                                .border_1()
                                .border_color(theme::LINE)
                                .text_size(theme.px(11., scale))
                                .text_color(theme::BODY_TEXT)
                        })),
                )
            })
            .when(!current.note.is_empty(), |card| {
                card.child(
                    label(current.note.clone())
                        .min_w_0()
                        .truncate()
                        .text_size(theme.px(11., scale))
                        .text_color(theme::DIM_TEXT)
                        .debug_selector(|| "map-tracker-current-note".into()),
                )
            })
            .child(
                metrics_row(theme, scale)
                    .gap(theme.px(4., scale))
                    .child(
                        theme::button(finish_label, finish_kind, theme, scale)
                            .px(theme.px(8., scale))
                            .text_size(theme.px(11., scale))
                            .id("map-tracker-finish-current")
                            .debug_selector(|| "map-tracker-finish-current".into())
                            .on_click(cx.listener(move |view, click: &ClickEvent, _, cx| {
                                if is_left_click(click) {
                                    cx.stop_propagation();
                                    if view.armed == Some(Armed::Finish) {
                                        view.armed = None;
                                        cx.emit(MapTrackerEvent::FinishCurrent(generation));
                                    } else {
                                        view.armed = Some(Armed::Finish);
                                    }
                                    cx.notify();
                                }
                            })),
                    )
                    .child(note_button(
                        "클립보드 메모",
                        "map-tracker-attach-note",
                        MapTrackerEvent::AttachClipboardNote(generation),
                        theme,
                        scale,
                        cx,
                    ))
                    .when(!current.note.is_empty(), |row| {
                        row.child(note_button(
                            "지우기",
                            "map-tracker-clear-note",
                            MapTrackerEvent::ClearNote(generation),
                            theme,
                            scale,
                            cx,
                        ))
                    }),
            )
    }
}

fn note_button(
    text: &'static str,
    id: &'static str,
    event: MapTrackerEvent,
    theme: &Theme,
    scale: f32,
    cx: &Context<MapTrackerView>,
) -> impl IntoElement {
    theme::button(text, ButtonKind::Normal, theme, scale)
        .px(theme.px(8., scale))
        .text_size(theme.px(11., scale))
        .id(id)
        .debug_selector(move || id.into())
        .on_click(cx.listener(move |view, click: &ClickEvent, _, cx| {
            if is_left_click(click) {
                cx.stop_propagation();
                view.disarm(cx);
                cx.emit(event);
            }
        }))
}

impl EventEmitter<MapTrackerEvent> for MapTrackerView {}

fn clock_time(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

pub fn format_delta(diff_secs: i64) -> String {
    let magnitude = diff_secs.unsigned_abs();
    let sign = if diff_secs < 0 { "−" } else { "+" };
    format!("{sign}{}:{:02}", magnitude / 60, magnitude % 60)
}

fn maps_per_hour(completed_runs: u32, total_secs: u64) -> String {
    if completed_runs == 0 || total_secs == 0 {
        return "—/시간".into();
    }
    let mph = f64::from(completed_runs) * 3600.0 / total_secs as f64;
    format!("{mph:.1}맵/시간")
}

pub(crate) fn session_summary(stats: &MapSessionStats) -> String {
    format!(
        "완료 맵 {}\n추적 시간 {}\n속도 {}\n사망 {}",
        stats.completed_runs,
        format_time(stats.total_secs),
        maps_per_hour(stats.completed_runs, stats.total_secs),
        stats.total_deaths,
    )
}

fn label(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div()
        .debug_selector(|| text.to_string())
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(text)
}

fn metrics_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(theme.px(8., scale))
}

fn area_level(game: Game, level: u32) -> String {
    if game == Game::Poe2
        && let Some(tier) = estimated_waystone_tier(level)
    {
        format!("경로석 T{tier} 추정 · Lv.{level}")
    } else {
        format!("Lv.{level}")
    }
}

fn trio_cell(caption: &'static str, value: Div, first: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .py(theme.px(7., scale))
        .when(!first, |cell| {
            cell.pl(theme.px(10., scale))
                .border_l(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
        })
        .child(
            value
                .font_weight(FontWeight::BOLD)
                .text_size(theme.px(18., scale))
                .line_height(theme.px(20., scale))
                .text_color(theme::BONE),
        )
        .child(
            div()
                .text_size(theme.px(11., scale))
                .line_height(theme.px(14., scale))
                .text_color(theme::DIM_TEXT)
                .child(caption),
        )
}

fn run_row(
    idx: usize,
    run: &MapRunRecord,
    stats: &MapSessionStats,
    last: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let summary = run
        .mechanics
        .iter()
        .map(|mechanic: &LeagueMechanic| mechanic.label())
        .chain((!run.note.is_empty()).then_some(run.note.as_str()))
        .collect::<Vec<_>>()
        .join(" · ");
    let diff = run.elapsed_secs as i128 - stats.avg_secs as i128;
    let diff = diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    div()
        .debug_selector(move || format!("map-tracker-run-{idx}"))
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .h(theme.px(34., scale))
        .flex_shrink_0()
        .when(!last, |row| {
            row.border_b(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
        })
        .child(
            theme::mono_numeric(label(format!("{:02}", idx + 1)))
                .w(theme.px(20., scale))
                .text_size(theme.px(11., scale))
                .text_color(theme::DIM_TEXT),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(theme.px(4., scale))
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_color(theme::BODY_TEXT)
                                .child(run.name.replace(['\r', '\n'], " ")),
                        )
                        .when(run.deaths > 0, |name| {
                            name.child(
                                label(format!("†{}", run.deaths))
                                    .text_size(theme.px(10., scale))
                                    .text_color(theme::DANGER),
                            )
                        }),
                )
                .when(!summary.is_empty(), |details| {
                    details.child(
                        label(summary)
                            .truncate()
                            .text_size(theme.px(10., scale))
                            .text_color(theme::DIM_TEXT),
                    )
                }),
        )
        .child(
            label(format!("Lv.{}", run.level))
                .w(theme.px(44., scale))
                .text_size(theme.px(11., scale))
                .text_color(theme::DIM_TEXT),
        )
        .child(
            theme::mono_numeric(label(clock_time(run.elapsed_secs)))
                .w(theme.px(48., scale))
                .text_right()
                .font_weight(FontWeight::BOLD)
                .text_color(theme::BONE),
        )
        .child(
            theme::mono_numeric(div())
                .w(theme.px(44., scale))
                .flex_shrink_0()
                .text_right()
                .text_size(theme.px(11., scale))
                .text_color(if diff < 0 {
                    theme::BONE
                } else {
                    theme::DIM_TEXT
                })
                .when(stats.completed_runs >= 2, |delta| {
                    delta.child(label(format_delta(diff)))
                }),
        )
}

impl Render for MapTrackerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let stats = &self.snapshot.stats;
        let visible_runs = self.visible_runs();
        let run_count = visible_runs.clone().count();
        let mechanics = mechanic_stats(&self.snapshot.recent_runs);
        let now = cx.background_executor().now();
        let (reset_label, reset_kind) = if matches!(self.armed, Some(Armed::Reset(until)) if now < until)
        {
            ("정말 초기화", ButtonKind::DangerConfirm)
        } else {
            ("초기화", ButtonKind::Danger)
        };
        let reset = theme::button(reset_label, reset_kind, theme, scale)
            .text_size(theme.px(11., scale))
            .id("map-tracker-reset")
            .debug_selector(|| "map-tracker-reset".into())
            .on_click(cx.listener(|view, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    // Keep this click from dismissing the confirmation it just armed.
                    cx.stop_propagation();
                    let executor = cx.background_executor();
                    let now = executor.now();
                    if matches!(view.armed, Some(Armed::Reset(until)) if now < until) {
                        view.armed = None;
                        cx.emit(MapTrackerEvent::ResetSession);
                    } else {
                        let until = now + RESET_CONFIRMATION_TIMEOUT;
                        view.armed = Some(Armed::Reset(until));
                        let timer = executor.timer(RESET_CONFIRMATION_TIMEOUT);
                        cx.spawn(async move |view, cx| {
                            timer.await;
                            let _ = view.update(cx, |view, cx| {
                                if view.armed == Some(Armed::Reset(until)) {
                                    view.disarm(cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                }
            }));
        let close = theme::header_close(theme, scale)
            .id("map-tracker-close")
            .debug_selector(|| "map-tracker-close".into())
            .on_click(cx.listener(|_, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    cx.emit(MapTrackerEvent::Close);
                }
            }));
        let copy = theme::button("복사", ButtonKind::Normal, theme, scale)
            .id("map-tracker-copy")
            .debug_selector(|| "map-tracker-copy".into())
            .on_click(cx.listener(|_, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    cx.emit(MapTrackerEvent::CopySession);
                }
            }));
        let deaths_only = theme::filter_chip("사망만", self.deaths_only, theme, scale)
            .id("map-tracker-deaths-only")
            .debug_selector(|| "map-tracker-deaths-only".into())
            .on_click(cx.listener(|view, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    view.deaths_only = !view.deaths_only;
                    view.scroll.set_offset(gpui::Point::default());
                    cx.notify();
                }
            }));
        let active = self
            .snapshot
            .current
            .as_ref()
            .is_some_and(|current| current.active);
        let live_badge = {
            let (status, fg, dot) = if active {
                ("진행 중", theme::ACCENT, theme::ACCENT)
            } else {
                ("대기", theme::MUTED_TEXT, theme::DIM_TEXT)
            };
            div()
                .debug_selector(move || status.into())
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(theme.px(5., scale))
                .h(theme.px(20., scale))
                .text_size(theme.px(11., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .when(active, |tag| {
                    tag.child(div().size(theme.px(7., scale)).rounded_full().bg(dot))
                })
                .child(status)
        };
        let header = theme::overlay_header("매핑 트래커", None, theme, scale)
            .child(div().flex_1())
            .child(live_badge)
            .child(close);
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(theme.px(12., scale))
            .py(theme.px(10., scale))
            .gap(theme.px(8., scale))
            .when_some(self.status, |body, status| {
                body.child(
                    div()
                        .debug_selector(|| status.into())
                        .flex_shrink_0()
                        .px(theme.px(8., scale))
                        .py(theme.px(4., scale))
                        .rounded(theme.px(theme::RADIUS, scale))
                        .bg(theme::WARNING_BG)
                        .text_size(theme.px(11.5, scale))
                        .text_color(theme::WARNING_TEXT)
                        .truncate()
                        .child(status),
                )
            })
            .child(self.current_card(theme, scale, cx))
            .child(
                div()
                    .debug_selector(|| "map-tracker-summary".into())
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(theme.px(5., scale))
                    .child(
                        div()
                            .flex()
                            .border_t(theme::px(theme::BORDER_WIDTH, scale))
                            .border_b(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(theme::LINE)
                            .child(trio_cell(
                                "이번 세션 완료",
                                div()
                                    .debug_selector(|| format!("완료 {}", stats.completed_runs))
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .child(format!("{}", stats.completed_runs)),
                                true,
                                theme,
                                scale,
                            ))
                            .child(trio_cell(
                                "평균 소요",
                                div()
                                    .debug_selector(|| {
                                        format!("평균 {}", clock_time(stats.avg_secs))
                                    })
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .child(clock_time(stats.avg_secs)),
                                false,
                                theme,
                                scale,
                            ))
                            .child(trio_cell(
                                "시간당 지도",
                                {
                                    let mph_text =
                                        maps_per_hour(stats.completed_runs, stats.total_secs);
                                    let (num, unit) = mph_text
                                        .strip_suffix("맵/시간")
                                        .map_or((mph_text.as_str(), ""), |n| (n, "/h"));
                                    div()
                                        .debug_selector(|| "map-tracker-mph".into())
                                        .flex()
                                        .items_baseline()
                                        .gap(theme.px(1., scale))
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .debug_selector({
                                                    let s = mph_text.clone();
                                                    move || s.clone()
                                                })
                                                .whitespace_nowrap()
                                                .child(num.to_owned()),
                                        )
                                        .when(!unit.is_empty(), |r| {
                                            r.child(
                                                div()
                                                    .text_size(theme.px(12., scale))
                                                    .font_weight(FontWeight::NORMAL)
                                                    .text_color(theme::DIM_TEXT)
                                                    .child(unit),
                                            )
                                        })
                                },
                                false,
                                theme,
                                scale,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme.px(6., scale))
                            .child(
                                metrics_row(theme, scale)
                                    .text_size(theme.px(11.5, scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(label("이번 세션").text_color(theme::MUTED_TEXT))
                                    .child(label(format!("총 {}", format_time(stats.total_secs))))
                                    .child(label(format!("사망 {}", stats.total_deaths)))
                                    .child(label(format!("포털 {}", stats.total_portals))),
                            ),
                    )
                    .when(!mechanics.is_empty(), |summary| {
                        summary.child(
                            metrics_row(theme, scale)
                                .debug_selector(|| "map-tracker-mechanics".into())
                                .text_size(theme.px(11.5, scale))
                                .text_color(theme::DIM_TEXT)
                                .child(label("최근 기록 메카닉").text_color(theme::MUTED_TEXT))
                                .children(mechanics.iter().map(|stat| {
                                    label(format!(
                                        "{} {}회 · 평균 {}",
                                        stat.mechanic.label(),
                                        stat.runs,
                                        clock_time(stat.avg_secs)
                                    ))
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap(theme.px(6., scale))
                    .child(
                        label("최근 기록")
                            .text_size(theme.px(11., scale))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::DIM_TEXT),
                    )
                    .child(div().flex_1())
                    .child(deaths_only),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(
                        div()
                            .id("map-tracker-runs")
                            .debug_selector(|| "map-tracker-runs".into())
                            .track_scroll(&self.scroll)
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(visible_runs.clone().next().is_none(), |list| {
                                let message = if self.snapshot.recent_runs.is_empty() {
                                    "완료된 맵 기록이 없습니다"
                                } else {
                                    "사망 기록 없음"
                                };
                                list.child(theme::empty_state(message, theme, scale))
                            })
                            .children(visible_runs.enumerate().map(|(idx, run)| {
                                run_row(idx, run, stats, idx + 1 == run_count, theme, scale)
                            })),
                    )
                    .child(
                        vertical_scrollbar_in_gutter(&self.scroll, "map-tracker", scale)
                            .capture_any_mouse_down(cx.listener(|view, _, _, cx| view.disarm(cx))),
                    ),
            );
        let panel = theme::panel_frame(theme, scale)
            .gap_0()
            .id("map-tracker-panel")
            .debug_selector(|| "map-tracker-panel".into())
            .flex_shrink_0()
            .w_full()
            .max_h_full()
            .when_some(self.limits, |panel, (width, height)| {
                panel
                    .w(theme::px(width as f32, scale))
                    .max_h(theme::px(height as f32, scale))
            })
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.disarm(cx)))
            .on_aux_click(cx.listener(|view, _: &ClickEvent, _, cx| view.disarm(cx)))
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(
                div()
                    .debug_selector(|| "map-tracker-actions".into())
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .px(theme.px(12., scale))
                    .py(theme.px(6., scale))
                    .border_t(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::LINE)
                    .child(reset)
                    .child(div().flex_1())
                    .child(copy.text_size(theme.px(11., scale))),
            );
        let measured = Rc::clone(&self.measured);
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, _, _| {
                measured.set(physical_height_ceil(bounds[0].size.height.into(), scale));
            })
            .child(panel)
    }
}

pub struct MapTrackerWindow {
    window: OverlayWindow<MapTrackerView>,
    subscription: Option<Subscription>,
    placed: Option<PhysicalRect>,
    generation: u64,
    limits: (u32, u32),
    measured: Rc<Cell<u32>>,
}

pub fn panel_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let scaled = |base: u32| (base * u32::from(font_size)).div_ceil(14);
    let margin = scaled(12);
    let padding = margin.saturating_mul(2);
    let width = scaled(432).min(client.width.saturating_sub(padding));
    let height = scaled(460).min(client.height.saturating_sub(padding));
    PhysicalRect {
        x: client
            .x
            .saturating_add_unsigned(margin.min(client.width / 2)),
        y: client
            .y
            .saturating_add_unsigned((client.height - height) / 2),
        width,
        height,
    }
}

impl MapTrackerWindow {
    pub fn open(
        cx: &mut AsyncApp,
        (game, snapshot): (Game, MapTrackerSnapshot),
        status: Option<&'static str>,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        on_event: impl Fn(WindowId, MapTrackerEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let mut view = MapTrackerView::with_status(game, snapshot, status);
        let measured = Rc::clone(&view.measured);
        let mut subscription = None;
        let (opened, limits) = cx.update(|cx| -> anyhow::Result<_> {
            let font_size = cx.global::<Theme>().font_size;
            let rect = panel_rect(client, font_size);
            let limits = (rect.width, rect.height);
            view.limits = Some(limits);
            let opened = open_hidden_overlay(cx, rect, scale, |window, cx| {
                let id = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, &event, _| {
                    on_event(id, event);
                }));
                view
            })?;
            Ok((opened, limits))
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            window: opened,
            subscription,
            placed: None,
            generation,
            limits,
            measured,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Call while the game is foreground, outside the App borrow. Returns true on first show.
    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let mut rect = panel_rect(client, font_size);
        let limits = (rect.width, rect.height);
        if self.limits != limits {
            self.limits = limits;
            let _ = self.window.handle().update(cx, |view, _, cx| {
                view.limits = Some(limits);
                cx.notify();
            });
        }
        let measured = self.measured.get();
        if measured > 0 {
            let height = measured.min(rect.height);
            rect.y = rect.y.saturating_add_unsigned((rect.height - height) / 2);
            rect.height = height;
        }
        let hwnd = self.window.hwnd();
        if rect.width == 0 || rect.height == 0 {
            if self.placed.take().is_some() {
                window::hide(hwnd);
            }
            return false;
        }
        if self.placed == Some(rect)
            || !foreground()
            || place_overlay_and_measure(hwnd, rect) != Some(rect)
        {
            return false;
        }
        if self.placed.is_some() {
            self.placed = Some(rect);
            return false;
        }
        if !foreground() {
            return false;
        }
        window::show(hwnd);
        self.placed = Some(rect);
        true
    }

    pub fn sync_snapshot(&self, cx: &mut AsyncApp, snapshot: MapTrackerSnapshot) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.set_snapshot(snapshot, cx);
        });
    }

    pub fn sync_status(&self, cx: &mut AsyncApp, status: Option<&'static str>) {
        let _ = self
            .window
            .handle()
            .update(cx, |view, _, cx| view.set_status(status, cx));
    }

    pub fn close(self, cx: &mut AsyncApp) {
        drop(self.subscription);
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use exile_core::map_tracker::ActiveMapSnapshot;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

    use super::*;

    fn open(
        app: &mut TestAppContext,
        snapshot: MapTrackerSnapshot,
    ) -> (gpui::Entity<MapTrackerView>, &mut VisualTestContext) {
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: theme::FONT_FAMILY.into(),
                font_size: 14,
                overlay_opacity: 100,
            });
        });
        let (view, cx) = app.add_window_view(|_, _| MapTrackerView::new(snapshot));
        cx.simulate_resize(size(px(380.), px(460.)));
        cx.run_until_parked();
        (view, cx)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
    }

    fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
        mouse_click(cx, selector, MouseButton::Right, MouseButton::Right);
    }

    fn mouse_click(
        cx: &mut VisualTestContext,
        selector: &'static str,
        down: MouseButton,
        up: MouseButton,
    ) {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_mouse_down(center, down, Modifiers::default());
        cx.simulate_mouse_up(center, up, Modifiers::default());
        cx.run_until_parked();
    }

    #[test]
    fn maps_per_hour_uses_completed_runs_and_tracked_seconds() {
        assert_eq!(maps_per_hour(2, 0), "—/시간");
        assert_eq!(maps_per_hour(0, 1800), "—/시간");
        assert_eq!(maps_per_hour(2, 1800), "4.0맵/시간");
    }

    fn completed_run() -> MapRunRecord {
        MapRunRecord {
            started_at: "2026-01-01T00:00:00Z".into(),
            area_id: "MapSyntheticSurvived".into(),
            name: "MapSyntheticSurvived".into(),
            level: 80,
            elapsed_secs: 60,
            deaths: 0,
            portals: 1,
            mechanics: Vec::new(),
            note: String::new(),
        }
    }

    #[test]
    fn session_summary_contains_only_the_four_aggregate_metrics() {
        let mut snapshot = MapTrackerSnapshot {
            stats: MapSessionStats {
                completed_runs: 2,
                total_secs: 1800,
                avg_secs: 900,
                total_deaths: 3,
                total_portals: 4,
            },
            recent_runs: vec![completed_run()],
            ..Default::default()
        };
        assert_eq!(
            session_summary(&snapshot.stats),
            "완료 맵 2\n추적 시간 30:00\n속도 4.0맵/시간\n사망 3"
        );
        snapshot.stats.total_secs = 0;
        assert_eq!(
            session_summary(&snapshot.stats),
            "완료 맵 2\n추적 시간 0:00\n속도 —/시간\n사망 3"
        );
    }

    #[test]
    fn mechanic_row_appears_only_when_recent_runs_have_mechanics() {
        let mut app = TestAppContext::single();
        let (_, cx) = open(
            &mut app,
            MapTrackerSnapshot {
                recent_runs: vec![completed_run()],
                ..Default::default()
            },
        );
        assert!(cx.debug_bounds("map-tracker-mechanics").is_none());

        let mut app = TestAppContext::single();
        let with_mechanic = MapRunRecord {
            mechanics: vec![LeagueMechanic::Expedition],
            ..completed_run()
        };
        let (_, cx) = open(
            &mut app,
            MapTrackerSnapshot {
                recent_runs: vec![with_mechanic, completed_run()],
                ..Default::default()
            },
        );
        assert!(cx.debug_bounds("map-tracker-mechanics").is_some());
        assert!(cx.debug_bounds("탐험 1회 · 평균 01:00").is_some());
    }

    #[test]
    fn current_map_shows_the_best_recent_time_on_the_same_map() {
        let current = ActiveMapSnapshot {
            generation: 1,
            area_id: "MapSyntheticSurvived".into(),
            name: "MapSyntheticSurvived".into(),
            level: 80,
            elapsed_secs: 20,
            deaths: 0,
            portals: 1,
            mechanics: Vec::new(),
            note: String::new(),
            active: true,
        };
        let faster = MapRunRecord {
            elapsed_secs: 45,
            ..completed_run()
        };
        let other_map = MapRunRecord {
            area_id: "MapSyntheticOther".into(),
            elapsed_secs: 10,
            ..completed_run()
        };
        let mut app = TestAppContext::single();
        let (_, cx) = open(
            &mut app,
            MapTrackerSnapshot {
                current: Some(current.clone()),
                recent_runs: vec![completed_run(), faster, other_map],
                ..Default::default()
            },
        );
        assert!(cx.debug_bounds("map-tracker-current-best:45").is_some());

        let mut app = TestAppContext::single();
        let (_, cx) = open(
            &mut app,
            MapTrackerSnapshot {
                current: Some(ActiveMapSnapshot {
                    area_id: "MapSyntheticNew".into(),
                    ..current
                }),
                recent_runs: vec![completed_run()],
                ..Default::default()
            },
        );
        assert!(cx.debug_bounds("map-tracker-current-best:60").is_none());
    }

    #[test]
    fn copy_session_requires_a_left_click() {
        let mut app = TestAppContext::single();
        let (view, cx) = open(&mut app, MapTrackerSnapshot::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
        });
        let copy = "map-tracker-copy";
        right_click(cx, copy);
        mouse_click(cx, copy, MouseButton::Left, MouseButton::Right);
        mouse_click(cx, copy, MouseButton::Right, MouseButton::Left);
        assert!(events.borrow().is_empty());
        click(cx, copy);
        assert_eq!(*events.borrow(), [MapTrackerEvent::CopySession]);
    }

    #[test]
    fn deaths_only_filters_recent_runs_and_resets_scroll() {
        let mut app = TestAppContext::single();
        let run = completed_run();
        let mut snapshot = MapTrackerSnapshot {
            recent_runs: vec![run.clone(); 30],
            ..Default::default()
        };
        let (view, cx) = open(&mut app, snapshot.clone());
        let normal_top = cx.debug_bounds("map-tracker-run-0").unwrap().top();
        let track = cx.debug_bounds("map-tracker-scrollbar").unwrap();
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(cx.debug_bounds("map-tracker-run-0").unwrap().top() < normal_top);

        right_click(cx, "map-tracker-deaths-only");
        assert!(cx.debug_bounds("map-tracker-run-0").is_some());

        click(cx, "map-tracker-deaths-only");
        assert!(cx.debug_bounds("사망 기록 없음").is_some());
        assert!(cx.debug_bounds("map-tracker-run-0").is_none());
        assert_eq!(
            cx.update(|_, cx| view.read(cx).scroll.offset()),
            gpui::Point::default()
        );

        snapshot.recent_runs.push(MapRunRecord { deaths: 2, ..run });
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("사망 기록 없음").is_none());
        assert!(cx.debug_bounds("†2").is_some());
        assert!(cx.debug_bounds("map-tracker-run-1").is_none());

        click(cx, "map-tracker-deaths-only");
        assert_eq!(
            cx.debug_bounds("map-tracker-run-0").unwrap().top(),
            normal_top
        );
        assert!(cx.debug_bounds("map-tracker-run-30").is_some());
    }

    #[test]
    fn expired_reset_requires_two_new_clicks() {
        let mut app = TestAppContext::single();
        let (view, cx) = open(&mut app, MapTrackerSnapshot::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
        });
        let reset = "map-tracker-reset";
        click(cx, reset);
        assert!(events.borrow().is_empty());

        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| view.read(cx).armed.is_none()));
        click(cx, reset);
        assert!(
            events.borrow().is_empty(),
            "expired confirmation must re-arm"
        );
        click(cx, reset);
        assert_eq!(*events.borrow(), [MapTrackerEvent::ResetSession]);
    }

    #[test]
    fn reset_requires_two_clicks_and_disarms_on_other_clicks_or_snapshot_change() {
        let mut app = TestAppContext::single();
        let mut snapshot = MapTrackerSnapshot {
            current: Some(ActiveMapSnapshot {
                generation: 42,
                area_id: "MapSyntheticCurrent".into(),
                name: "MapSyntheticCurrent".into(),
                level: 80,
                elapsed_secs: 20,
                deaths: 0,
                portals: 1,
                mechanics: Vec::new(),
                note: String::new(),
                active: true,
            }),
            ..Default::default()
        };
        let (view, cx) = open(&mut app, snapshot.clone());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
        });
        let armed = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| matches!(view.read(cx).armed, Some(Armed::Reset(_))))
        };

        let reset = "map-tracker-reset";
        for (down, up) in [
            (MouseButton::Right, MouseButton::Right),
            (MouseButton::Left, MouseButton::Right),
            (MouseButton::Right, MouseButton::Left),
        ] {
            mouse_click(cx, reset, down, up);
            assert!(!armed(cx));
            click(cx, reset);
            assert!(armed(cx));
            mouse_click(cx, reset, down, up);
            assert!(events.borrow().is_empty());
            click(cx, "이번 세션");
            assert!(!armed(cx));
        }
        click(cx, reset);
        assert!(armed(cx));
        assert!(events.borrow().is_empty());
        assert!(!cx.update(|_, cx| {
            view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx))
        }));
        assert!(armed(cx));
        for elapsed_secs in [21, 22] {
            snapshot.current.as_mut().unwrap().elapsed_secs = elapsed_secs;
            assert!(cx.update(|_, cx| {
                view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx))
            }));
            cx.run_until_parked();
            assert!(armed(cx));
            assert!(events.borrow().is_empty());
        }
        click(cx, reset);
        assert!(!armed(cx));
        assert_eq!(*events.borrow(), [MapTrackerEvent::ResetSession]);

        click(cx, reset);
        right_click(cx, "map-tracker-finish-current");
        assert!(!armed(cx));
        assert_eq!(*events.borrow(), [MapTrackerEvent::ResetSession]);

        for selector in [
            "map-tracker-deaths-only",
            "이번 세션",
            "map-tracker-finish-current",
            "map-tracker-close",
        ] {
            click(cx, reset);
            assert!(armed(cx));
            click(cx, selector);
            assert!(!armed(cx), "{selector}");
        }
        assert_eq!(
            *events.borrow(),
            [MapTrackerEvent::ResetSession, MapTrackerEvent::Close]
        );

        let substantive_changes: [fn(&mut MapTrackerSnapshot); 4] = [
            |snapshot| snapshot.current.as_mut().unwrap().generation += 1,
            |snapshot| snapshot.current.as_mut().unwrap().deaths += 1,
            |snapshot| snapshot.stats.total_secs += 60,
            |snapshot| snapshot.current = None,
        ];
        for change in substantive_changes {
            click(cx, reset);
            assert!(armed(cx));
            change(&mut snapshot);
            assert!(cx.update(|_, cx| {
                view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx))
            }));
            cx.run_until_parked();
            assert!(!armed(cx));
        }
        assert!(cx.debug_bounds("map-tracker-finish-current").is_none());
    }

    #[test]
    fn armed_reset_copy_scrollbar_and_close_fit_the_240px_viewport() {
        let mut app = TestAppContext::single();
        let snapshot = MapTrackerSnapshot {
            recent_runs: vec![completed_run(); 30],
            ..Default::default()
        };
        let (view, cx) = open(&mut app, snapshot);
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&events);
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
        });
        let viewport = size(px(240.), px(460.));
        cx.simulate_resize(viewport);
        cx.run_until_parked();

        let controls = [
            "map-tracker-reset",
            "map-tracker-scrollbar",
            "map-tracker-close",
            "map-tracker-copy",
        ];
        click(cx, controls[0]);
        assert!(cx.update(|_, cx| matches!(view.read(cx).armed, Some(Armed::Reset(_)))));
        let bounds = controls.map(|selector| cx.debug_bounds(selector).unwrap());
        for (index, control) in bounds.iter().enumerate() {
            assert!(control.size.width > px(0.) && control.size.height > px(0.));
            assert!(control.left() >= px(0.) && control.right() <= viewport.width);
            assert!(control.top() >= px(0.) && control.bottom() <= viewport.height);
            assert!(
                bounds[..index]
                    .iter()
                    .all(|other| !control.intersects(other))
            );
        }

        let offset =
            |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).scroll.offset().y);
        let track = bounds[1];
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(offset(cx) < px(0.));
        assert!(cx.update(|_, cx| view.read(cx).armed.is_none()));
        cx.simulate_click(
            point(track.center().x, track.top() + px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert_eq!(offset(cx), px(0.));
        click(cx, controls[3]);
        click(cx, controls[0]);
        click(cx, controls[0]);
        click(cx, controls[2]);
        assert_eq!(
            *events.borrow(),
            [
                MapTrackerEvent::CopySession,
                MapTrackerEvent::ResetSession,
                MapTrackerEvent::Close,
            ]
        );
    }
}
