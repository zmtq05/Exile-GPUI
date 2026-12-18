use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_core::{
    game::Game,
    geometry::{PhysicalRect, physical_height_ceil},
    map_tracker::{
        LeagueMechanic, MapAreaStat, MapNote, MapRunRecord, MapSessionStats, MapTrackerSnapshot,
        estimated_waystone_tier, mechanic_stats,
    },
    timer::format_time,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, Render, ScrollHandle,
    SharedString, Subscription, Window, WindowId, div, prelude::*,
};

use super::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, is_left_click, single_line, vertical_scrollbar_in_gutter},
};
use crate::copy::{action, feature};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapTrackerEvent {
    ResetSession,
    FinishCurrent(u64),
    AttachClipboardNote,
    ClearNotes,
    /// 글자 입력은 포커스를 받는 설정 창에서 한다.
    EditNotes,
    CopySession,
    Close,
}

/// 설정 창의 맵 메모 편집.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapNoteAction {
    Add(String),
    Remove(String),
    EditRun {
        started_at: String,
        area_id: String,
        note: String,
    },
}

pub(crate) fn note_label(note: &MapNote) -> String {
    match note.runs_left {
        Some(runs) => format!("{} ({runs}판)", note.text),
        None => note.text.clone(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Armed {
    Reset(Instant),
    Finish,
}

const RESET_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(3);
const TIMER_TEXT_SIZE: f32 = 44.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct HistoryFilters {
    deaths_only: bool,
    notes_only: bool,
    same_map: bool,
}

impl HistoryFilters {
    fn matches(self, run: &MapRunRecord, area: Option<&str>) -> bool {
        (!self.deaths_only || run.deaths > 0)
            && (!self.notes_only || !run.note.trim().is_empty())
            && (!self.same_map || area == Some(run.area_id.as_str()))
    }

    fn empty_message(self) -> &'static str {
        match (self.deaths_only, self.notes_only, self.same_map) {
            (true, false, false) => "사망 기록 없음",
            (false, true, false) => "메모가 있는 기록 없음",
            (false, false, true) => "같은 맵 기록 없음",
            _ => "조건에 맞는 기록 없음",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum HistoryTab {
    #[default]
    Recent,
    Maps,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MapSort {
    #[default]
    Runs,
    Fastest,
    DeathRate,
}

impl MapSort {
    fn sorted(self, areas: &[MapAreaStat]) -> Vec<&MapAreaStat> {
        let mut sorted: Vec<_> = areas.iter().collect();
        match self {
            Self::Runs => sorted.sort_by_key(|area| std::cmp::Reverse(area.runs)),
            Self::Fastest => sorted.sort_by_key(|area| area.avg_secs()),
            Self::DeathRate => sorted.sort_by_key(|area| {
                (
                    std::cmp::Reverse(area.death_rate_percent()),
                    std::cmp::Reverse(area.runs),
                )
            }),
        }
        sorted
    }
}

const MAP_COUNT_WIDTH: f32 = 40.;
const MAP_TIME_WIDTH: f32 = 48.;
const MAP_RATE_WIDTH: f32 = 48.;

pub struct MapTrackerView {
    game: Game,
    tab: HistoryTab,
    sort: MapSort,
    snapshot: MapTrackerSnapshot,
    status: Option<&'static str>,
    scroll: ScrollHandle,
    armed: Option<Armed>,
    filters: HistoryFilters,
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
            tab: HistoryTab::default(),
            sort: MapSort::default(),
            snapshot,
            status,
            scroll: ScrollHandle::new(),
            armed: None,
            filters: HistoryFilters::default(),
            limits: None,
            measured: Rc::default(),
        }
    }

    pub fn show_map_stats(&mut self, cx: &mut Context<Self>) {
        if self.tab != HistoryTab::Maps {
            self.tab = HistoryTab::Maps;
            self.scroll.set_offset(gpui::Point::default());
            cx.notify();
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
        if self.filters.same_map && current_area(&previous) != current_area(&self.snapshot) {
            self.filters.same_map = self.snapshot.current.is_some();
            self.scroll.set_offset(gpui::Point::default());
        }
        if self.armed.is_some() {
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
        let area = current_area(&self.snapshot);
        self.snapshot
            .recent_runs
            .iter()
            .filter(move |run| self.filters.matches(run, area))
    }

    fn current_card(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        let Some(current) = &self.snapshot.current else {
            return div()
                .flex_shrink_0()
                .debug_selector(|| "map-tracker-empty-current".into())
                .child(widgets::empty_state_with_hint(
                    "진행 중인 맵 없음",
                    "맵에 들어가면 시간 측정을 시작합니다",
                    theme,
                    scale,
                ));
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
                                    .text_size(theme.px(theme::FONT_SIZE, scale))
                                    .text_color(theme::BONE)
                                    .debug_selector(|| "map-tracker-current-name".into())
                                    .child(single_line(&current.name)),
                            )
                            .child(
                                metrics_row(theme, scale)
                                    .gap_x(theme.px(4., scale))
                                    .text_size(theme.px(theme::TEXT_SM, scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(label(area_level(self.game, current.level)))
                                    .child(label(format!("| 입장 {}회", current.portals)))
                                    .when(current.deaths > 0, |row| {
                                        row.child(label(format!("| 사망 {}", current.deaths)))
                                    })
                                    .children(best.map(|best| {
                                        let behind = current.elapsed_secs > best;
                                        label(format!("| 최고 {}", clock_time(best)))
                                            .when(behind, |best| best.text_color(theme::TEXT))
                                            .debug_selector(move || {
                                                format!("map-tracker-current-best:{best}:{behind}")
                                            })
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "map-tracker-current-time".into())
                            .flex_shrink_0()
                            .font_weight(FontWeight::BOLD)
                            .text_size(theme.px(TIMER_TEXT_SIZE, scale))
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
                                .text_size(theme.px(theme::TEXT_SM, scale))
                                .text_color(theme::BODY_TEXT)
                        })),
                )
            })
            .child(
                metrics_row(theme, scale).gap(theme.px(4., scale)).child(
                    widgets::button(finish_label, finish_kind, theme, scale)
                        .px(theme.px(8., scale))
                        .text_size(theme.px(theme::TEXT_SM, scale))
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
                ),
            )
    }

    fn notes_row(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        let notes = &self.snapshot.notes;
        let text = if notes.is_empty() {
            "메모 없음".to_owned()
        } else {
            notes.iter().map(note_label).collect::<Vec<_>>().join(" | ")
        };
        metrics_row(theme, scale)
            .flex_shrink_0()
            .items_center()
            .gap(theme.px(4., scale))
            .child(
                div()
                    .flex_1()
                    .min_w(theme.px(80., scale))
                    .truncate()
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .text_color(if notes.is_empty() {
                        theme::MUTED_TEXT
                    } else {
                        theme::BODY_TEXT
                    })
                    .debug_selector({
                        let text = text.clone();
                        move || format!("map-tracker-notes:{text}")
                    })
                    .child(text),
            )
            .child(note_button(
                "메모 입력",
                "map-tracker-edit-notes",
                MapTrackerEvent::EditNotes,
                theme,
                scale,
                cx,
            ))
            .child(note_button(
                "클립보드 메모",
                "map-tracker-attach-note",
                MapTrackerEvent::AttachClipboardNote,
                theme,
                scale,
                cx,
            ))
            .when(!notes.is_empty(), |row| {
                row.child(note_button(
                    "지우기",
                    "map-tracker-clear-notes",
                    MapTrackerEvent::ClearNotes,
                    theme,
                    scale,
                    cx,
                ))
            })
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
    widgets::button(text, ButtonKind::Normal, theme, scale)
        .px(theme.px(8., scale))
        .text_size(theme.px(theme::TEXT_SM, scale))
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

fn current_area(snapshot: &MapTrackerSnapshot) -> Option<&str> {
    snapshot.current.as_ref().map(|map| map.area_id.as_str())
}

fn clock_time(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

pub fn format_delta(diff_secs: i64) -> String {
    let magnitude = diff_secs.unsigned_abs();
    let sign = if diff_secs < 0 {
        theme::glyph::MINUS
    } else {
        theme::glyph::PLUS
    };
    format!("{sign}{}:{:02}", magnitude / 60, magnitude % 60)
}

fn maps_per_hour(completed_runs: u32, total_secs: u64) -> Option<String> {
    if completed_runs == 0 || total_secs == 0 {
        return None;
    }
    let mph = f64::from(completed_runs) * 3600.0 / total_secs as f64;
    Some(format!("{mph:.1}"))
}

pub(crate) fn session_summary(stats: &MapSessionStats) -> String {
    format!(
        "완료 맵 {}\n추적 시간 {}\n속도 {}\n사망 {}",
        stats.completed_runs,
        format_time(stats.total_secs),
        maps_per_hour(stats.completed_runs, stats.total_secs)
            .map_or_else(|| "—/시간".into(), |mph| format!("{mph}맵/시간")),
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
        format!("경로석 T{tier} 추정 | Lv.{level}")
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
                .text_size(theme.px(theme::TEXT_LG, scale))
                .line_height(theme.px(20., scale))
                .text_color(theme::BONE),
        )
        .child(
            div()
                .text_size(theme.px(theme::TEXT_SM, scale))
                .line_height(theme.px(14., scale))
                .text_color(theme::DIM_TEXT)
                .debug_selector(move || format!("map-tracker-caption:{caption}"))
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
        .join(" | ");
    let diff = run.elapsed_secs as i128 - stats.avg_secs as i128;
    let diff = diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    div()
        .debug_selector(move || format!("map-tracker-run-{idx}"))
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .min_h(theme.px(34., scale))
        .py(theme.px(5., scale))
        .flex_shrink_0()
        .when(!last, |row| {
            row.border_b(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
        })
        .child(
            label(format!("{:02}", idx + 1))
                .w(theme.px(20., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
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
                                .child(single_line(&run.name)),
                        )
                        .when(run.deaths > 0, |name| {
                            name.child(
                                label(format!("†{}", run.deaths))
                                    .text_size(theme.px(theme::TEXT_XS, scale))
                                    .text_color(theme::DANGER),
                            )
                        }),
                )
                .when(!summary.is_empty(), |details| {
                    details.child(
                        label(summary)
                            .truncate()
                            .text_size(theme.px(theme::TEXT_XS, scale))
                            .text_color(theme::DIM_TEXT),
                    )
                }),
        )
        .child(
            label(format!("Lv.{}", run.level))
                .w(theme.px(44., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
                .text_color(theme::DIM_TEXT),
        )
        .child(
            label(clock_time(run.elapsed_secs))
                .w(theme.px(48., scale))
                .text_right()
                .font_weight(FontWeight::BOLD)
                .text_color(theme::BONE),
        )
        .child(
            div()
                .w(theme.px(44., scale))
                .flex_shrink_0()
                .text_right()
                .text_size(theme.px(theme::TEXT_SM, scale))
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

fn map_stat_cells(
    name: Div,
    runs: Div,
    avg: Div,
    best: Div,
    rate: Div,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .flex_shrink_0()
        .child(name.flex_1().min_w_0().truncate())
        .child(runs.w(theme.px(MAP_COUNT_WIDTH, scale)).text_right())
        .child(avg.w(theme.px(MAP_TIME_WIDTH, scale)).text_right())
        .child(best.w(theme.px(MAP_TIME_WIDTH, scale)).text_right())
        .child(rate.w(theme.px(MAP_RATE_WIDTH, scale)).text_right())
}

fn map_stat_header(theme: &Theme, scale: f32) -> Div {
    let caption = |text: &'static str| label(text);
    map_stat_cells(
        caption("지도"),
        caption("횟수"),
        caption("평균"),
        caption("최고"),
        caption("사망률"),
        theme,
        scale,
    )
    .debug_selector(|| "map-tracker-maps-header".into())
    .pb(theme.px(3., scale))
    .border_b(theme::px(theme::BORDER_WIDTH, scale))
    .border_color(theme::LINE)
    .text_size(theme.px(theme::TEXT_XS, scale))
    .text_color(theme::DIM_TEXT)
}

fn map_stat_row(
    selector: String,
    name: SharedString,
    stat: &MapAreaStat,
    total: bool,
    last: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let rate = stat.death_rate_percent();
    let name_selector = name.to_string();
    map_stat_cells(
        div()
            .debug_selector(move || name_selector)
            .text_color(if total {
                theme::MUTED_TEXT
            } else {
                theme::BODY_TEXT
            })
            .child(single_line(&name)),
        label(format!("{}판", stat.runs))
            .text_size(theme.px(theme::TEXT_SM, scale))
            .text_color(theme::DIM_TEXT),
        label(clock_time(stat.avg_secs()))
            .font_weight(FontWeight::BOLD)
            .text_color(theme::BONE),
        label(stat.best_secs.map_or_else(|| "—".into(), clock_time))
            .text_size(theme.px(theme::TEXT_SM, scale))
            .text_color(theme::DIM_TEXT),
        label(format!("{rate}%"))
            .text_size(theme.px(theme::TEXT_SM, scale))
            .text_color(if rate > 0 {
                theme::DANGER
            } else {
                theme::DIM_TEXT
            }),
        theme,
        scale,
    )
    .debug_selector(move || selector)
    .min_h(theme.px(30., scale))
    .py(theme.px(4., scale))
    .when(total, |row| row.font_weight(FontWeight::BOLD))
    .when(!last, |row| {
        row.border_b(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::LINE)
    })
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
            (action::RESET, ButtonKind::Danger)
        };
        let reset = widgets::button(reset_label, reset_kind, theme, scale)
            .text_size(theme.px(theme::TEXT_SM, scale))
            .id("map-tracker-reset")
            .debug_selector(|| "map-tracker-reset".into())
            .on_click(cx.listener(|view, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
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
        let close = widgets::close_button(
            "map-tracker-close",
            cx.listener(|_, _, _, cx| cx.emit(MapTrackerEvent::Close)),
            theme,
            scale,
        );
        let copy = widgets::button(action::COPY, ButtonKind::Normal, theme, scale)
            .id("map-tracker-copy")
            .debug_selector(|| "map-tracker-copy".into())
            .on_click(cx.listener(|_, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    cx.emit(MapTrackerEvent::CopySession);
                }
            }));
        let chip = |text: &'static str,
                    id: &'static str,
                    active: bool,
                    change: fn(&mut HistoryFilters)| {
            widgets::filter_chip(text, active, theme, scale)
                .px(theme.px(6., scale))
                .id(id)
                .debug_selector(move || id.into())
                .on_click(cx.listener(move |view, click: &ClickEvent, _, cx| {
                    if is_left_click(click) {
                        change(&mut view.filters);
                        view.scroll.set_offset(gpui::Point::default());
                        cx.notify();
                    }
                }))
        };
        let tab = |text: SharedString, id: &'static str, choice: HistoryTab| {
            let selector = text.to_string();
            div()
                .flex_shrink_0()
                .debug_selector(move || selector)
                .child(
                    widgets::ledger_tab(text, self.tab == choice, theme, scale)
                        .id(id)
                        .debug_selector(move || id.into())
                        .on_click(cx.listener(move |view, click: &ClickEvent, _, cx| {
                            if is_left_click(click) && view.tab != choice {
                                view.tab = choice;
                                view.scroll.set_offset(gpui::Point::default());
                                cx.notify();
                            }
                        })),
                )
        };
        let sort_chip = |text: &'static str, id: &'static str, choice: MapSort| {
            widgets::filter_chip(text, self.sort == choice, theme, scale)
                .px(theme.px(6., scale))
                .id(id)
                .debug_selector(move || id.into())
                .on_click(cx.listener(move |view, click: &ClickEvent, _, cx| {
                    if is_left_click(click) && view.sort != choice {
                        view.sort = choice;
                        view.scroll.set_offset(gpui::Point::default());
                        cx.notify();
                    }
                }))
        };
        let history = &self.snapshot.history;
        let no_runs_yet = || {
            widgets::empty_state_with_hint(
                "완료된 맵 기록이 없습니다",
                if self.snapshot.current.is_some() {
                    "다음 맵에 들어가거나 ‘현재 맵 완료’를 누르세요"
                } else {
                    "첫 맵을 완료하면 기록이 표시됩니다"
                },
                theme,
                scale,
            )
        };
        let active = self
            .snapshot
            .current
            .as_ref()
            .is_some_and(|current| current.active);
        let live_badge = {
            let (status, fg, dot) = if active {
                ("진행 중", theme::POSITIVE_TEXT, theme::POSITIVE)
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
                .text_size(theme.px(theme::TEXT_SM, scale))
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .when(active, |tag| {
                    tag.child(div().size(theme.px(7., scale)).rounded_full().bg(dot))
                })
                .child(status)
        };
        let header = widgets::overlay_header(feature::MAP_TRACKER, None, theme, scale)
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
                    widgets::warning_banner(theme, scale)
                        .debug_selector(|| status.into())
                        .truncate()
                        .child(status),
                )
            })
            .child(self.current_card(theme, scale, cx))
            .child(self.notes_row(theme, scale, cx))
            .when(self.tab == HistoryTab::Recent, |body| {
                body.child(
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
                                    "시간당 맵",
                                    {
                                        let mph =
                                            maps_per_hour(stats.completed_runs, stats.total_secs)
                                                .unwrap_or_else(|| "—".into());
                                        div()
                                            .debug_selector({
                                                let mph = mph.clone();
                                                move || format!("map-tracker-mph-value:{mph}")
                                            })
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .child(mph)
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
                                        .text_size(theme.px(theme::TEXT_MD, scale))
                                        .text_color(theme::DIM_TEXT)
                                        .child(label("이번 세션").text_color(theme::MUTED_TEXT))
                                        .child(label(format!(
                                            "총 {}",
                                            format_time(stats.total_secs)
                                        )))
                                        .child(label(format!("사망 {}", stats.total_deaths)))
                                        .child(label(format!("포털 {}", stats.total_portals))),
                                ),
                        )
                        .when(!mechanics.is_empty(), |summary| {
                            summary.child(
                                metrics_row(theme, scale)
                                    .debug_selector(|| "map-tracker-mechanics".into())
                                    .text_size(theme.px(theme::TEXT_MD, scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(label("최근 기록 메카닉").text_color(theme::MUTED_TEXT))
                                    .children(mechanics.iter().map(|stat| {
                                        label(format!(
                                            "{} {}회 | 평균 {}",
                                            stat.mechanic.label(),
                                            stat.runs,
                                            clock_time(stat.avg_secs)
                                        ))
                                    })),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(tab(
                        format!("최근 기록 {run_count}/{}", self.snapshot.recent_runs.len()).into(),
                        "map-tracker-tab-recent",
                        HistoryTab::Recent,
                    ))
                    .child(tab(
                        "지도별 통계".into(),
                        "map-tracker-tab-maps",
                        HistoryTab::Maps,
                    ))
                    .child(div().flex_1())
                    .when(self.tab == HistoryTab::Recent, |row| {
                        row.child(chip(
                            "전체",
                            "map-tracker-all",
                            self.filters == HistoryFilters::default(),
                            |f| *f = HistoryFilters::default(),
                        ))
                        .child(chip(
                            "사망만",
                            "map-tracker-deaths-only",
                            self.filters.deaths_only,
                            |f| f.deaths_only = !f.deaths_only,
                        ))
                        .child(chip(
                            "메모 있음",
                            "map-tracker-notes-only",
                            self.filters.notes_only,
                            |f| f.notes_only = !f.notes_only,
                        ))
                        .when(self.snapshot.current.is_some(), |row| {
                            row.child(chip(
                                "같은 맵",
                                "map-tracker-same-map",
                                self.filters.same_map,
                                |f| f.same_map = !f.same_map,
                            ))
                        })
                    })
                    .when(self.tab == HistoryTab::Maps, |row| {
                        row.child(sort_chip("횟수순", "map-tracker-sort-runs", MapSort::Runs))
                            .child(sort_chip(
                                "빠른순",
                                "map-tracker-sort-fastest",
                                MapSort::Fastest,
                            ))
                            .child(sort_chip(
                                "사망률순",
                                "map-tracker-sort-deaths",
                                MapSort::DeathRate,
                            ))
                    }),
            )
            .when(
                self.tab == HistoryTab::Maps && !history.is_empty(),
                |body| body.child(map_stat_header(theme, scale)),
            )
            .child(widgets::scroll_area_with(
                div()
                    .id("map-tracker-runs")
                    .debug_selector(|| "map-tracker-runs".into())
                    .when(self.tab == HistoryTab::Recent, |list| {
                        list.when(run_count == 0, |list| {
                            list.child(if self.snapshot.recent_runs.is_empty() {
                                no_runs_yet()
                            } else {
                                widgets::empty_state(self.filters.empty_message(), theme, scale)
                            })
                        })
                        .children(visible_runs.enumerate().map(|(idx, run)| {
                            run_row(idx, run, stats, idx + 1 == run_count, theme, scale)
                        }))
                    })
                    .when(self.tab == HistoryTab::Maps, |list| {
                        if history.is_empty() {
                            return list.child(no_runs_yet());
                        }
                        let areas = self.sort.sorted(&history.areas);
                        let total = history.total();
                        let count = areas.len();
                        list.child(map_stat_row(
                            "map-tracker-maps-total".into(),
                            format!("전체 {count}종").into(),
                            &total,
                            true,
                            false,
                            theme,
                            scale,
                        ))
                        .children(areas.into_iter().enumerate().map(|(idx, area)| {
                            map_stat_row(
                                format!("map-tracker-map-{idx}:{}", area.area_id),
                                area.name.clone().into(),
                                area,
                                false,
                                idx + 1 == count,
                                theme,
                                scale,
                            )
                        }))
                    }),
                &self.scroll,
                vertical_scrollbar_in_gutter(&self.scroll, "map-tracker", scale)
                    .capture_any_mouse_down(cx.listener(|view, _, _, cx| view.disarm(cx))),
            ));
        let footer = widgets::panel_footer(theme, scale)
            .debug_selector(|| "map-tracker-actions".into())
            .child(reset)
            .child(div().flex_1())
            .child(copy.text_size(theme.px(theme::TEXT_SM, scale)));
        let panel = widgets::overlay_panel(header, body, Some(footer), theme, scale)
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
            .on_aux_click(cx.listener(|view, _: &ClickEvent, _, cx| view.disarm(cx)));
        let measured = Rc::clone(&self.measured);
        widgets::measured_viewport(panel, move |panel, _, _| {
            measured.set(physical_height_ceil(panel.size.height.into(), scale));
        })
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
        if let Err(error) = window::try_show(hwnd) {
            log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
            return false;
        }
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
mod tests;
