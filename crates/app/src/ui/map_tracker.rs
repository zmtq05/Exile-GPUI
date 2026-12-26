use crate::ui::widgets::Pressable as _;
use exile_core::input::scene::{Surface, SurfaceKind};
use std::{cell::Cell, rc::Rc, time::SystemTime};

use exile_core::{
    game::Game,
    geometry::{PhysicalRect, physical_height_ceil},
    map_tracker::{
        LeagueMechanic, MapAreaStat, MapNote, MapRunRecord, MapSessionStats, MapTrackerSnapshot,
        RunDay, estimated_waystone_tier, mechanic_stats, run_time_label,
    },
    settings::OverlayKind,
    timer::format_time,
};
use exile_platform::window::WindowMode;
use gpui::{
    App, AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, MouseButton, Render,
    ScrollHandle, SharedString, Stateful, Subscription, Window, WindowId, div, prelude::*,
};

use super::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, HoldButton, HoldConfirm, HoldOwner, OverlayMessage, single_line},
};
use crate::copy::{action, feature};
use crate::overlay::{
    OverlayWindow, TransientPlacement, WindowTheme, adopt_overlay, open_hidden_overlay,
};
use crate::session::NoticeLevel;

/// 바닥줄의 단추 사이에 잘리지 않고 들어가야 하는 글.
pub const LOG_PAUSED: &str = "트레이에서 로그 멈춤을 끄세요";
pub const LOG_STALE: &str = "게임 로그 갱신이 멈췄습니다";
pub const LOG_UNREADABLE: &str = "게임 로그를 읽지 못했습니다";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapTrackerEvent {
    ResetSession,
    FinishCurrent(u64),
    /// 누를 때 화면에 있던 맵(맵 밖이면 None)과 클립보드 번호.
    AttachClipboardNote {
        run: Option<u64>,
        seq: u32,
    },
    ClearNotes,
    /// `ClearNotes`로 지운 메모를 되돌린다.
    RestoreNotes(Vec<MapNote>),
    /// 글자 입력은 포커스를 받는 설정 창에서 한다.
    EditNotes,
    CopySession(u32),
    Close,
}

/// 설정 창의 맵 메모 편집.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapNoteAction {
    Add(String),
    Remove(String),
    /// 방금 지운 메모를 있던 자리에 되돌린다.
    Restore {
        index: usize,
        note: MapNote,
    },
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

#[derive(Default)]
pub struct MapDisplay {
    pub enabled: bool,
    pub notes_writable: bool,
    pub snapshot: Rc<MapTrackerSnapshot>,
}

impl gpui::Global for MapDisplay {}

#[derive(Default)]
struct TrackerSize {
    limits: Cell<Option<(u32, u32)>>,
    height: Cell<u32>,
}

impl TrackerSize {
    fn resize(&self, rect: PhysicalRect) -> bool {
        let limits = Some((rect.width, rect.height));
        self.limits.replace(limits) != limits
    }
}

pub struct MapTrackerView {
    game: Game,
    tab: HistoryTab,
    sort: MapSort,
    snapshot: Rc<MapTrackerSnapshot>,
    status: Option<&'static str>,
    scroll: ScrollHandle,
    row_cut: widgets::RowCut,
    hold: HoldConfirm<()>,
    pointer_inside: bool,
    game_in_front: Box<dyn Fn(&App) -> bool>,
    /// 방금 한꺼번에 지운 메모. 메모를 더하거나 맵이 바뀔 때까지 되돌릴 수 있다.
    cleared_notes: Vec<MapNote>,
    filters: HistoryFilters,
    size: Rc<TrackerSize>,
    now: fn() -> SystemTime,
}

impl MapTrackerView {
    const HOLD: HoldOwner<Self, ()> = HoldOwner {
        hold: |view| &mut view.hold,
        generation: |_, _| 0,
        button: MouseButton::Left,
        valid: |view, _, cx| (view.game_in_front)(cx),
        confirmed: |_, (), _, cx| cx.emit(MapTrackerEvent::ResetSession),
    };

    pub fn new(snapshot: impl Into<Rc<MapTrackerSnapshot>>) -> Self {
        Self {
            game: Game::Poe1,
            tab: HistoryTab::default(),
            sort: MapSort::default(),
            snapshot: snapshot.into(),
            status: None,
            scroll: ScrollHandle::new(),
            row_cut: widgets::RowCut::default(),
            hold: HoldConfirm::default(),
            pointer_inside: false,
            game_in_front: Box::new(|_| false),
            cleared_notes: Vec::new(),
            filters: HistoryFilters::default(),
            size: Rc::default(),
            now: SystemTime::now,
        }
    }

    pub fn of_game(mut self, game: Game, status: Option<&'static str>) -> Self {
        self.game = game;
        self.status = status;
        self
    }

    pub fn with_game_in_front(mut self, check: impl Fn(&App) -> bool + 'static) -> Self {
        self.game_in_front = Box::new(check);
        self
    }

    fn observe_display(cx: &mut Context<Self>) {
        cx.observe_global::<MapDisplay>(|view, cx| {
            view.set_snapshot(cx.global::<MapDisplay>().snapshot.clone(), cx);
        })
        .detach();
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

    pub fn set_snapshot(
        &mut self,
        snapshot: impl Into<Rc<MapTrackerSnapshot>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let snapshot = snapshot.into();
        if self.snapshot == snapshot {
            return false;
        }
        let mut previous = std::mem::replace(&mut self.snapshot, snapshot);
        if self.filters.same_map && current_area(&previous) != current_area(&self.snapshot) {
            self.filters.same_map = self.snapshot.current.is_some();
            self.scroll.set_offset(gpui::Point::default());
        }
        if current_run(&previous) != current_run(&self.snapshot)
            || (!self.snapshot.notes.is_empty()
                && (previous.notes.is_empty() || self.snapshot.notes != self.cleared_notes))
        {
            self.cleared_notes.clear();
        }
        if self.hold.target().is_some() {
            if let (Some(previous), Some(current)) = (
                &mut Rc::make_mut(&mut previous).current,
                &self.snapshot.current,
            ) {
                previous.elapsed_secs = current.elapsed_secs;
            }
            if previous != self.snapshot {
                self.hold.clear();
            }
        }
        cx.notify();
        true
    }

    fn reset_button(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        self.hold.button(
            widgets::button("", ButtonKind::Danger, theme, scale)
                .text_size(theme.px(theme::TEXT_SUB, scale)),
            HoldButton {
                target: (),
                label: action::RESET.into(),
                id: "map-tracker-reset".into(),
                selector: "map-tracker-reset".into(),
                fill_selector: "map-tracker-reset-fill".into(),
                generation: 0,
                enabled: true,
            },
            Self::HOLD,
            theme,
            scale,
            cx,
        )
    }

    fn finish_button(
        generation: u64,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = "map-tracker-finish-current";
        widgets::button("현재 맵 완료", ButtonKind::Normal, theme, scale)
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .debug_selector(move || id.into())
            .pressable(
                // 누른 사이에 맵이 바뀌면 다른 단추가 되어 클릭이 이어지지 않는다.
                (id, generation),
                true,
                cx.listener(move |_, event: &ClickEvent, _, cx| {
                    // 연달아 누른 두 번째 클릭이 그사이 시작한 맵을 끝내지 않게 한다.
                    if event.click_count() == 1 {
                        cx.emit(MapTrackerEvent::FinishCurrent(generation));
                    }
                }),
            )
    }

    fn visible_runs(&self) -> impl Iterator<Item = &MapRunRecord> + Clone {
        let area = current_area(&self.snapshot);
        self.snapshot
            .recent_runs
            .iter()
            .filter(move |run| self.filters.matches(run, area))
    }

    fn current_card(&self, theme: &Theme, scale: f32) -> Div {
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
        let best = self
            .snapshot
            .recent_runs
            .iter()
            .filter(|run| run.area_id == current.area_id && run.elapsed_secs > 0)
            .map(|run| run.elapsed_secs)
            .min();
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
                                    .text_color(theme.colors.text)
                                    .debug_selector(|| "map-tracker-current-name".into())
                                    .child(single_line(&current.name)),
                            )
                            .child(
                                metrics_row(theme, scale)
                                    .gap_x(theme.px(4., scale))
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .text_color(theme.colors.muted_text)
                                    .child(label(area_level(self.game, current.level)))
                                    .child(label(format!("| 입장 {}회", current.portals)))
                                    .when(current.deaths > 0, |row| {
                                        row.child(label(format!("| 사망 {}", current.deaths)))
                                    })
                                    .children(best.map(|best| {
                                        let behind = current.elapsed_secs > best;
                                        label(format!("| 최고 {}", clock_time(best)))
                                            .when(behind, |best| best.text_color(theme.colors.text))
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
                            .text_size(theme.px(theme::TIMER_TEXT_SIZE, scale))
                            .line_height(theme.px(38., scale))
                            .text_color(theme.colors.text)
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
                                .rounded(theme.radius(theme::Radius::Key, scale))
                                .border(theme::border_width(scale))
                                .border_color(theme.colors.line)
                                .text_size(theme.px(theme::TEXT_SUB, scale))
                                .text_color(theme.colors.muted_text)
                        })),
                )
            })
    }

    fn notes_row(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        let notes = &self.snapshot.notes;
        let run = current_run(&self.snapshot);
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
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .text_color(if notes.is_empty() {
                        theme.colors.muted_text
                    } else {
                        theme.colors.text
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
                None,
                || MapTrackerEvent::EditNotes,
                theme,
                scale,
                cx,
            ))
            .child(note_button(
                "클립보드 메모",
                "map-tracker-attach-note",
                run,
                move || MapTrackerEvent::AttachClipboardNote {
                    run,
                    seq: exile_platform::clipboard::sequence(),
                },
                theme,
                scale,
                cx,
            ))
            .children(self.clear_notes_button(theme, scale, cx))
    }

    /// 지우고 나면 같은 자리에서 되돌린다.
    fn clear_notes_button(
        &self,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let clears = !self.snapshot.notes.is_empty();
        if !clears && self.cleared_notes.is_empty() {
            return None;
        }
        let (text, id) = if clears {
            (action::DELETE, "map-tracker-clear-notes")
        } else {
            (action::REVERT, "map-tracker-restore-notes")
        };
        Some(note_button_look(text, id, theme, scale).pressable(
            id,
            true,
            cx.listener(|view, _, _, cx| {
                cx.emit(if view.snapshot.notes.is_empty() {
                    MapTrackerEvent::RestoreNotes(view.cleared_notes.clone())
                } else {
                    view.cleared_notes.clone_from(&view.snapshot.notes);
                    MapTrackerEvent::ClearNotes
                });
            }),
        ))
    }
}

fn note_button(
    text: &'static str,
    id: &'static str,
    // 누르고 있는 사이 맵이 바뀌면 다른 단추로 본다.
    run: Option<u64>,
    event: impl Fn() -> MapTrackerEvent + 'static,
    theme: &Theme,
    scale: f32,
    cx: &Context<MapTrackerView>,
) -> impl IntoElement {
    note_button_look(text, id, theme, scale).pressable(
        (id, run.unwrap_or(0)),
        true,
        cx.listener(move |_, _, _, cx| cx.emit(event())),
    )
}

fn note_button_look(text: &'static str, id: &'static str, theme: &Theme, scale: f32) -> Div {
    widgets::button(text, ButtonKind::Normal, theme, scale)
        .px(theme.px(8., scale))
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .debug_selector(move || id.into())
}

impl EventEmitter<MapTrackerEvent> for MapTrackerView {}

fn current_run(snapshot: &MapTrackerSnapshot) -> Option<u64> {
    snapshot.current.as_ref().map(|current| current.generation)
}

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

fn session_stat(caption: &'static str, value: String, theme: &Theme, scale: f32) -> Div {
    let selector = format!("{caption} {value}");
    div()
        .debug_selector(move || selector)
        .flex()
        .flex_shrink_0()
        .items_baseline()
        .gap(theme.px(3., scale))
        .child(label(caption))
        .child(
            label(value)
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.text),
        )
}

fn day_header(day: RunDay, theme: &Theme, scale: f32) -> Div {
    label(day.label())
        .pt(theme.px(6., scale))
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.colors.muted_text)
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
    let time = run_time_label(&run.started_at);
    let diff = run.elapsed_secs as i128 - stats.avg_secs as i128;
    let diff = diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    div()
        .debug_selector(move || format!("map-tracker-run-{idx}"))
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .min_h(theme.px(30., scale))
        .py(theme.px(3., scale))
        .flex_shrink_0()
        .when(!last, |row| {
            row.border_b(theme::border_width(scale))
                .border_color(theme.colors.line)
        })
        .child(
            label(format!("{:02}", idx + 1))
                .w(theme.px(20., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text),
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
                                .text_color(theme.colors.muted_text)
                                .child(single_line(&run.name)),
                        )
                        .when(run.deaths > 0, |name| {
                            name.child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .debug_selector(|| format!("map-deaths:{}", run.deaths))
                                    .items_center()
                                    .gap(theme.px(2., scale))
                                    .child(widgets::icon(
                                        widgets::Icon::Skull,
                                        theme.px(12., scale),
                                    ))
                                    .child(run.deaths.to_string())
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .text_color(theme.colors.danger_text),
                            )
                        }),
                )
                .when(time.is_some() || !summary.is_empty(), |details| {
                    details.child(
                        div()
                            .flex()
                            .gap(theme.px(6., scale))
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .line_height(theme.px(14., scale))
                            .children(
                                time.map(|time| label(time).text_color(theme.colors.muted_text)),
                            )
                            .when(!summary.is_empty(), |line| {
                                line.child(
                                    label(summary)
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(theme.colors.muted_text),
                                )
                            }),
                    )
                }),
        )
        .child(
            label(format!("Lv.{}", run.level))
                .w(theme.px(44., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text),
        )
        .child(
            label(clock_time(run.elapsed_secs))
                .w(theme.px(48., scale))
                .text_right()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.text),
        )
        .child(
            div()
                .w(theme.px(44., scale))
                .flex_shrink_0()
                .text_right()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(if diff < 0 {
                    theme.colors.text
                } else {
                    theme.colors.muted_text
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
        caption("맵"),
        caption("횟수"),
        caption("평균"),
        caption("최고"),
        caption("사망률"),
        theme,
        scale,
    )
    .debug_selector(|| "map-tracker-maps-header".into())
    .pb(theme.px(3., scale))
    .border_b(theme::border_width(scale))
    .border_color(theme.colors.line)
    .text_size(theme.px(theme::TEXT_SUB, scale))
    .text_color(theme.colors.muted_text)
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
                theme.colors.text
            } else {
                theme.colors.muted_text
            })
            .child(single_line(&name)),
        label(format!("{}판", stat.runs))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.muted_text),
        label(clock_time(stat.avg_secs()))
            .font_weight(FontWeight::BOLD)
            .text_color(theme.colors.text),
        label(stat.best_secs.map_or_else(|| "—".into(), clock_time))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.muted_text),
        label(format!("{rate}%"))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(if rate > 0 {
                theme.colors.danger_text
            } else {
                theme.colors.muted_text
            }),
        theme,
        scale,
    )
    .debug_selector(move || selector)
    .min_h(theme.px(30., scale))
    .py(theme.px(4., scale))
    .when(total, |row| row.font_weight(FontWeight::BOLD))
    .when(!last, |row| {
        row.border_b(theme::border_width(scale))
            .border_color(theme.colors.line)
    })
}

impl Render for MapTrackerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inside = window.is_window_hovered();
        if std::mem::replace(&mut self.pointer_inside, inside) && !inside {
            self.hold.clear();
        }
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::MapTracker);
        let stats = &self.snapshot.stats;
        let visible_runs = self.visible_runs();
        let run_count = visible_runs.clone().count();
        let today = (self.now)();
        let mut shown_day = None;
        let mechanics = mechanic_stats(&self.snapshot.recent_runs);
        if self.hold.is_animating(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let close_action = widgets::CloseAction::new(
            "map-tracker-close",
            cx.listener(|_, _, _, cx| cx.emit(MapTrackerEvent::Close)),
        );
        let copy = widgets::button(action::COPY, ButtonKind::Normal, theme, scale)
            .debug_selector(|| "map-tracker-copy".into())
            .pressable(
                "map-tracker-copy",
                true,
                cx.listener(|_, _, _, cx| {
                    cx.emit(MapTrackerEvent::CopySession(
                        exile_platform::clipboard::sequence(),
                    ));
                }),
            );
        let chip = |text: &'static str,
                    id: &'static str,
                    active: bool,
                    change: fn(&mut HistoryFilters)| {
            widgets::filter_chip(
                text,
                widgets::ChipState::on(active),
                true,
                widgets::Surface::Overlay,
                theme,
                scale,
            )
            .px(theme.px(6., scale))
            .debug_selector(move || id.into())
            .pressable(
                id,
                true,
                cx.listener(move |view, _, _, cx| {
                    change(&mut view.filters);
                    view.scroll.set_offset(gpui::Point::default());
                    cx.notify();
                }),
            )
        };
        let tab = |text: SharedString, id: &'static str, choice: HistoryTab| {
            let selector = text.to_string();
            div()
                .flex_shrink_0()
                .debug_selector(move || selector)
                .child(
                    widgets::ledger_tab(text, self.tab == choice, true, theme, scale)
                        .debug_selector(move || id.into())
                        .pressable(
                            id,
                            true,
                            cx.listener(move |view, _, _, cx| {
                                if view.tab != choice {
                                    view.tab = choice;
                                    view.scroll.set_offset(gpui::Point::default());
                                    cx.notify();
                                }
                            }),
                        ),
                )
        };
        let sort_cell = |text: &'static str, id: &'static str, choice: MapSort| {
            widgets::joined_cell(
                text,
                self.sort == choice,
                true,
                widgets::Surface::Overlay,
                theme,
                scale,
            )
            .px(theme.px(6., scale))
            .debug_selector(move || id.into())
            .pressable(
                id,
                true,
                cx.listener(move |view, _, _, cx| {
                    if view.sort != choice {
                        view.sort = choice;
                        view.scroll.set_offset(gpui::Point::default());
                        cx.notify();
                    }
                }),
            )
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
                ("진행 중", theme.colors.positive_text, theme.colors.positive)
            } else {
                ("대기", theme.colors.muted_text, theme.colors.muted_text)
            };
            div()
                .debug_selector(move || status.into())
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(theme.px(5., scale))
                .h(theme.px(20., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .when(active, |tag| {
                    tag.child(div().size(theme.px(7., scale)).rounded_full().bg(dot))
                })
                .child(status)
        };
        let close =
            widgets::OverlayTitleBar::new(feature::MAP_TRACKER, close_action).trailing(live_badge);
        let top = div()
            .flex()
            .flex_col()
            .gap(theme.px(8., scale))
            .child(self.current_card(theme, scale))
            .child(self.notes_row(theme, scale, cx))
            .when(self.tab == HistoryTab::Recent, |body| {
                let per_hour = maps_per_hour(stats.completed_runs, stats.total_secs)
                    .unwrap_or_else(|| "—".into());
                body.child(
                    metrics_row(theme, scale)
                        .debug_selector(|| "map-tracker-summary".into())
                        .flex_shrink_0()
                        .py(theme.px(5., scale))
                        .border_t(theme::border_width(scale))
                        .border_b(theme::border_width(scale))
                        .border_color(theme.colors.line)
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .child(label("이번 세션").text_color(theme.colors.muted_text))
                        .children(
                            [
                                ("완료", format!("{}판", stats.completed_runs)),
                                ("평균", clock_time(stats.avg_secs)),
                                ("시간당", per_hour),
                                ("총", format_time(stats.total_secs).to_string()),
                                ("사망", stats.total_deaths.to_string()),
                                ("포털", stats.total_portals.to_string()),
                            ]
                            .map(|(caption, value)| session_stat(caption, value, theme, scale)),
                        ),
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
                        "맵별 누적".into(),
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
                        row.child(
                            widgets::joined_group(widgets::Surface::Overlay, theme, scale)
                                .child(sort_cell("횟수순", "map-tracker-sort-runs", MapSort::Runs))
                                .child(sort_cell(
                                    "빠른순",
                                    "map-tracker-sort-fastest",
                                    MapSort::Fastest,
                                ))
                                .child(sort_cell(
                                    "사망률순",
                                    "map-tracker-sort-deaths",
                                    MapSort::DeathRate,
                                )),
                        )
                    }),
            )
            .when(
                self.tab == HistoryTab::Maps && !mechanics.is_empty(),
                |body| {
                    body.child(
                        metrics_row(theme, scale)
                            .debug_selector(|| "map-tracker-mechanics".into())
                            .flex_shrink_0()
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .child(label("최근 기록 메카닉").text_color(theme.colors.muted_text))
                            .children(mechanics.iter().map(|stat| {
                                label(format!(
                                    "{} {}회 | 평균 {}",
                                    stat.mechanic.label(),
                                    stat.runs,
                                    clock_time(stat.avg_secs)
                                ))
                            })),
                    )
                },
            )
            .when(
                self.tab == HistoryTab::Maps && !history.is_empty(),
                |body| body.child(map_stat_header(theme, scale)),
            );
        let list = self
            .row_cut
            .list(&self.scroll)
            .id("map-tracker-runs")
            .debug_selector(|| "map-tracker-runs".into())
            .flex()
            .flex_col()
            .flex_1()
            .when(self.tab == HistoryTab::Recent, |list| {
                list.when(run_count == 0, |list| {
                    list.child(if self.snapshot.recent_runs.is_empty() {
                        no_runs_yet()
                    } else {
                        widgets::empty_state(self.filters.empty_message(), theme, scale)
                    })
                })
                .children(visible_runs.enumerate().flat_map(|(idx, run)| {
                    let day = RunDay::of(&run.started_at, today);
                    let header = (shown_day.replace(day) != Some(day))
                        .then(|| day_header(day, theme, scale));
                    let last = idx + 1 == run_count;
                    header
                        .into_iter()
                        .chain([run_row(idx, run, stats, last, theme, scale)])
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
                    format!("누적 {count}종").into(),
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
            });
        let body = widgets::OverlayBody::Scroll(
            widgets::OverlayScroll::new(
                list,
                &self.scroll,
                "map-tracker",
                widgets::OverlayScrollbar::InGutter,
            )
            .top(top)
            .padding(12., 10., 10.)
            .gap(8.)
            .cut_rows(&self.row_cut),
        );
        let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .gap(theme.px(4., scale))
                .debug_selector(|| "map-tracker-actions".into())
                .child(self.reset_button(theme, scale, cx))
                .child(widgets::footer_line(
                    self.status.map(|status| OverlayMessage {
                        level: NoticeLevel::Warning,
                        text: status.into(),
                    }),
                    gpui::Empty,
                    theme,
                    scale,
                ))
                .children(
                    self.snapshot
                        .current
                        .as_ref()
                        .map(|current| Self::finish_button(current.generation, theme, scale, cx)),
                )
                .child(copy.text_size(theme.px(theme::TEXT_SUB, scale)))
        });
        let panel = widgets::overlay_panel(close, body, Some(footer), theme, scale)
            .debug_selector(|| "map-tracker-panel".into())
            .flex_shrink_0()
            .w_full()
            .max_h_full()
            .when_some(self.size.limits.get(), |panel, (width, height)| {
                panel
                    .w(theme::px(width as f32, scale))
                    .max_h(theme::px(height as f32, scale))
            })
            .child(widgets::hold_tracker(Self::HOLD, cx));
        let size = self.size.clone();
        widgets::measured_viewport(panel, move |panel, _, _| {
            size.height
                .set(physical_height_ceil(panel.size.height.into(), scale));
        })
    }
}

pub struct MapTrackerWindow {
    window: OverlayWindow<MapTrackerView>,
    subscription: Option<Subscription>,
    placement: TransientPlacement,
    generation: u64,
    size: Rc<TrackerSize>,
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
    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub fn open(
        cx: &mut AsyncApp,
        view: MapTrackerView,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        on_event: impl Fn(WindowId, MapTrackerEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let size = Rc::new(TrackerSize::default());
        let mut subscription = None;
        let opened = cx.update(|cx| {
            let rect = panel_rect(
                client,
                cx.global::<Theme>()
                    .font_sizes()
                    .of(OverlayKind::MapTracker),
            );
            size.resize(rect);
            open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::MapTracker),
                rect,
                scale,
                |window, cx| {
                    let id = window.window_handle().window_id();
                    subscription = Some(
                        cx.subscribe(&cx.entity(), move |_, _, event: &MapTrackerEvent, _| {
                            on_event(id, event.clone())
                        }),
                    );
                    MapTrackerView::observe_display(cx);
                    MapTrackerView {
                        size: size.clone(),
                        ..view
                    }
                },
            )
        })?;
        if let Err(error) = adopt_overlay(
            opened.hwnd(),
            WindowMode::Interactive,
            Some(SurfaceKind::MapTracker),
        ) {
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            window: opened,
            subscription,
            placement: TransientPlacement::Hidden,
            generation,
            size,
        })
    }

    #[cfg(test)]
    pub(crate) fn test_open(app: &mut gpui::TestAppContext) -> Self {
        Self {
            window: OverlayWindow::test_window(
                app,
                WindowTheme::Overlay(OverlayKind::MapTracker),
                MapTrackerView::new(MapTrackerSnapshot::default()),
            ),
            subscription: None,
            placement: TransientPlacement::Hidden,
            generation: 0,
            size: Rc::default(),
        }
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
        if self.size.resize(rect) {
            let _ = self.window.handle().update(cx, |_, _, cx| cx.notify());
        }
        let measured = self.size.height.get();
        if measured > 0 {
            let height = measured.min(rect.height);
            rect.y = rect.y.saturating_add_unsigned((rect.height - height) / 2);
            rect.height = height;
        }
        if rect.width == 0 || rect.height == 0 {
            self.placement.hide(self.window.hwnd());
            return false;
        }
        self.placement
            .place_in_foreground(self.window.hwnd(), rect, foreground)
    }

    pub fn sync_status(&self, cx: &mut AsyncApp, status: Option<&'static str>) {
        let _ = self
            .window
            .handle()
            .update(cx, |view, _, cx| view.set_status(status, cx));
    }

    pub fn close(mut self, cx: &mut AsyncApp) {
        drop(self.subscription);
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests;
