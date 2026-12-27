use crate::ui::widgets::Pressable as _;
use exile_core::input::scene::{Surface, SurfaceKind};
use std::{cell::Cell, rc::Rc, sync::Arc, time::SystemTime};

use exile_core::{
    game::Game,
    geometry::{PhysicalRect, physical_height_ceil},
    map_tracker::{
        LeagueMechanic, MAX_MAP_NOTES, MAX_RECENT_RUNS, MapAreaStat, MapNote, MapRunRecord,
        MapSessionStats, MapTrackerSnapshot, RunDay, estimated_waystone_tier, mechanic_stats,
        run_time_label,
    },
    settings::OverlayKind,
    timer::format_time,
};
use exile_platform::window::WindowMode;
use gpui::{
    App, AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, MouseButton, Render,
    ScrollHandle, ScrollStrategy, SharedString, Stateful, Subscription, UniformListScrollHandle,
    Window, WindowId, div, prelude::*,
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
    /// 누른 시점의 메모 전체. 처리할 때에도 순서와 남은 판 수까지 같아야 한다.
    ClearNotes {
        revision: u64,
        notes: Vec<MapNote>,
    },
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
    fn sort(self, order: &mut [usize], areas: &[MapAreaStat]) {
        use std::cmp::Reverse;

        // 동률이면 직전 정렬과 관계없이 파일에서 처음 나온 순서로 돌린다.
        match self {
            Self::Runs => order.sort_unstable_by_key(|&i| (Reverse(areas[i].runs), i)),
            Self::Fastest => order.sort_unstable_by_key(|&i| (areas[i].avg_secs(), i)),
            Self::DeathRate => order.sort_unstable_by_key(|&i| {
                (
                    Reverse(areas[i].death_rate_percent()),
                    Reverse(areas[i].runs),
                    i,
                )
            }),
        }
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
    fn fitted_rect(&self, mut rect: PhysicalRect) -> PhysicalRect {
        // 내용이 줄어도 탭을 누른 화면 좌표는 유지하고 아래쪽만 줄인다.
        let measured = self.height.get();
        if measured > 0 {
            rect.height = measured.min(rect.height);
        }
        rect
    }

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
    top_scroll: ScrollHandle,
    scroll: ScrollHandle,
    map_scroll: UniformListScrollHandle,
    map_order: Vec<usize>,
    map_total: MapAreaStat,
    hold: HoldConfirm<()>,
    pointer_inside: bool,
    game_in_front: Box<dyn Fn(&App) -> bool>,
    notes_button_generation: u64,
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
            top_scroll: ScrollHandle::new(),
            scroll: ScrollHandle::new(),
            map_scroll: UniformListScrollHandle::new(),
            map_order: Vec::new(),
            map_total: MapAreaStat::default(),
            hold: HoldConfirm::default(),
            pointer_inside: false,
            game_in_front: Box::new(|_| false),
            notes_button_generation: 0,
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

    /// 삭제가 확정된 뒤에만 되돌릴 메모를 바꾼다.
    pub fn notes_cleared(&mut self, notes: Vec<MapNote>, cx: &mut Context<Self>) {
        self.cleared_notes = notes;
        cx.notify();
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
        if !Arc::ptr_eq(&previous.history.areas, &self.snapshot.history.areas) {
            self.map_order.clear();
        }
        if self.filters.same_map && current_area(&previous) != current_area(&self.snapshot) {
            self.filters.same_map = self.snapshot.current.is_some();
            self.scroll.set_offset(gpui::Point::default());
        }
        let notes_changed = previous.notes_revision != self.snapshot.notes_revision
            || previous.notes != self.snapshot.notes;
        if notes_changed {
            self.notes_button_generation = self.notes_button_generation.wrapping_add(1);
        }
        if current_run(&previous) != current_run(&self.snapshot)
            || (notes_changed && !self.snapshot.notes.is_empty())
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

    fn map_list(&mut self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        let history = &self.snapshot.history;
        let count = history.areas.len();
        if self.map_order.is_empty() {
            self.map_order.extend(0..count);
            self.sort.sort(&mut self.map_order, &history.areas);
            self.map_total = history.total();
        }
        let row_height = theme::px(theme::whole_px(RUN_HEIGHT, theme.font_size) as f32, scale);
        let theme = theme.clone();
        widgets::uniform_scroll_area(
            "map-tracker",
            count + 1,
            cx.processor(move |view, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|row| {
                        let (selector, name, stat) = if row == 0 {
                            (
                                "map-tracker-maps-total".into(),
                                format!("누적 {count}종").into(),
                                &view.map_total,
                            )
                        } else {
                            let idx = row - 1;
                            let area = &view.snapshot.history.areas[view.map_order[idx]];
                            (
                                format!("map-tracker-map-{idx}:{}", area.area_id),
                                area.name.clone().into(),
                                area,
                            )
                        };
                        map_stat_row(selector, name, stat, row == 0, row == count, &theme, scale)
                            .h(row_height)
                    })
                    .collect()
            }),
            &self.map_scroll,
            scale,
        )
        .h(row_height * (count + 1) as f32)
        .debug_selector(|| "map-tracker-runs".into())
    }

    fn reset_button(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Div {
        self.hold.button(
            widgets::button("", ButtonKind::Danger, theme, scale),
            HoldButton {
                target: (),
                label: "길게 눌러 초기화".into(),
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
        widgets::button(FINISH, ButtonKind::Normal, theme, scale)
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
            .gap(theme.px(6., scale))
            .pb(theme.px(6., scale))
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
            .child(self.clear_notes_button(theme, scale, cx))
    }

    /// 지우고 나면 같은 자리에서 되돌린다.
    fn clear_notes_button(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> Stateful<Div> {
        let snapshot = self.snapshot.clone();
        let count = snapshot.notes.len();
        let clears = count > 0;
        let suffix: SharedString = format!("개 모두 {}", action::DELETE).into();
        let generation = self.notes_button_generation;
        let visible = clears || !self.cleared_notes.is_empty();
        let id = if clears {
            "map-tracker-clear-notes"
        } else {
            "map-tracker-restore-notes"
        };
        widgets::button("", ButtonKind::Normal, theme, scale)
            .child(widgets::stable_label(
                clears,
                widgets::stable_count(count, MAX_MAP_NOTES)
                    .child(suffix.clone())
                    .debug_selector(move || format!("{count}{suffix}")),
                action::REVERT,
            ))
            .when(visible, |button| button.debug_selector(move || id.into()))
            .when(!visible, |button| button.invisible())
            .pressable(
                // 메모가 바뀌면 누르던 단추의 클릭을 이어받지 않는다.
                (id, generation),
                visible,
                cx.listener(move |view, _, _, cx| {
                    if generation != view.notes_button_generation {
                        return;
                    }
                    if clears {
                        cx.emit(MapTrackerEvent::ClearNotes {
                            revision: snapshot.notes_revision,
                            notes: snapshot.notes.clone(),
                        });
                    } else if !view.cleared_notes.is_empty() {
                        cx.emit(MapTrackerEvent::RestoreNotes(view.cleared_notes.clone()));
                    }
                }),
            )
    }
}

const CLOCK_HEIGHT: f32 = 41.4;

pub(in crate::ui) fn clock_label(seconds: u64, theme: &Theme, scale: f32) -> Div {
    div()
        .debug_selector(|| "map-tracker-current-time".into())
        .flex_shrink_0()
        .font_weight(FontWeight::BOLD)
        .text_size(theme.px(theme::TIMER_TEXT_SIZE, scale))
        .line_height(theme.px(CLOCK_HEIGHT, scale))
        .text_color(theme.colors.text)
        .child(label(clock_time(seconds)))
}

fn clock_block(game: Game, snapshot: &MapTrackerSnapshot, theme: &Theme, scale: f32) -> Div {
    let Some(current) = &snapshot.current else {
        return div()
            .flex_1()
            .min_w_0()
            .min_h(theme.px(CLOCK_HEIGHT + 2. * theme::LINE_HEIGHT, scale))
            .debug_selector(|| "map-tracker-empty-current".into())
            .child(widgets::empty_state_with_hint(
                "진행 중인 맵 없음",
                "맵에 들어가면 시간 측정을 시작합니다",
                theme,
                scale,
            ));
    };
    let best = snapshot
        .recent_runs
        .iter()
        .filter(|run| run.area_id == current.area_id && run.elapsed_secs > 0)
        .map(|run| run.elapsed_secs)
        .min();

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(clock_label(current.elapsed_secs, theme, scale))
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
                .items_center()
                .gap_x(theme.px(4., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .child(label(area_level(game, current.level)))
                .child(label(format!("| 입장 {}회", current.portals)))
                .when(current.deaths > 0, |row| {
                    row.child(death_count(current.deaths, theme, scale))
                })
                .children(best.map(|best| {
                    let behind = current.elapsed_secs > best;
                    label(format!("| 최고 {}", clock_time(best)))
                        .when(behind, |best| best.text_color(theme.colors.text))
                        .debug_selector(move || format!("map-tracker-current-best:{best}:{behind}"))
                })),
        )
}

fn death_count(deaths: u32, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .debug_selector(move || format!("map-deaths:{deaths}"))
        .items_center()
        .gap(theme.px(2., scale))
        .child(widgets::icon(widgets::Icon::Skull, theme.px(12., scale)))
        .child(deaths.to_string())
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .text_color(theme.colors.danger_text)
}

const FINISH: &str = "현재 맵 완료";
const TRACKER_GROUP: &str = "map-tracker-panel";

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
    widgets::button(text, ButtonKind::Normal, theme, scale).debug_selector(move || id.into())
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
    Some(exile_core::number::decimal(mph, 1))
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

fn session_rates(stats: &MapSessionStats, compact: bool, theme: &Theme, scale: f32) -> Div {
    let per_hour =
        maps_per_hour(stats.completed_runs, stats.total_secs).unwrap_or_else(|| "—".into());
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_w(theme.px(if compact { 90. } else { 133. }, scale))
        .pl(theme.px(if compact { 6. } else { 14. }, scale))
        .justify_evenly()
        .border_l(theme::border_width(scale))
        .border_color(theme.colors.line)
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .text_color(theme.colors.muted_text)
        .children(
            [
                ("완료", stats.completed_runs.to_string()),
                ("평균", clock_time(stats.avg_secs)),
                ("시간당", per_hour),
            ]
            .map(|(caption, value)| {
                let selector = format!("{caption} {value}");
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(theme.px(3., scale))
                    .debug_selector(move || selector)
                    .child(label(caption))
                    .child(
                        label(value)
                            .font_weight(FontWeight::BOLD)
                            .text_size(theme.px(theme::TEXT_HEAD, scale))
                            .line_height(theme.px(22., scale))
                            .text_color(theme.colors.text),
                    )
            }),
        )
}

fn session_totals(
    stats: &MapSessionStats,
    mechanics: &[LeagueMechanic],
    theme: &Theme,
    scale: f32,
) -> Div {
    metrics_row(theme, scale)
        .flex_shrink_0()
        .py(theme.px(5., scale))
        .gap_x(theme.px(12., scale))
        .border_t(theme::border_width(scale))
        .border_b(theme::border_width(scale))
        .border_color(theme.colors.line)
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .text_color(theme.colors.muted_text)
        .debug_selector(|| "map-tracker-summary".into())
        .children(
            [
                ("총", format_time(stats.total_secs).to_string()),
                ("사망", stats.total_deaths.to_string()),
                ("포털", stats.total_portals.to_string()),
            ]
            .map(|(caption, value)| session_stat(caption, value, theme, scale)),
        )
        .when(!mechanics.is_empty(), |row| {
            row.child(
                metrics_row(theme, scale)
                    .debug_selector(|| "map-tracker-current-mechanics".into())
                    .max_w_full()
                    .min_w_0()
                    .gap_x(theme.px(5., scale))
                    .ml_auto()
                    .children(mechanics.iter().enumerate().map(|(i, mechanic)| {
                        let name = mechanic.label();
                        if i + 1 == mechanics.len() {
                            label(name)
                        } else {
                            label(format!("{name},")).debug_selector(move || name.into())
                        }
                    })),
            )
        })
}

const DAY_PADDING: f32 = 6.;
const RUN_HEIGHT: f32 = 30.;

enum RecentRow<'a> {
    Day(RunDay),
    Run(usize, &'a MapRunRecord),
}

impl RecentRow<'_> {
    fn height(&self, theme: &Theme, scale: f32) -> gpui::Pixels {
        match self {
            Self::Day(_) => theme.px(theme::LINE_HEIGHT, scale) + theme.px(DAY_PADDING, scale),
            Self::Run(..) => theme.px(RUN_HEIGHT, scale),
        }
    }

    fn render(self, stats: &MapSessionStats, theme: &Theme, scale: f32) -> gpui::AnyElement {
        let height = self.height(theme, scale);
        match self {
            Self::Day(day) => label(day.label())
                .h(height)
                .flex()
                .flex_col()
                .justify_end()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.muted_text)
                .into_any_element(),
            Self::Run(idx, run) => run_row(idx, run, stats, theme, scale)
                .h(height)
                .into_any_element(),
        }
    }
}

/// 한 날짜뿐이면 머리글을 생략한다. 입력 순서대로 날짜가 바뀔 때마다 새 묶음을 연다.
fn recent_rows<'a>(
    runs: impl Iterator<Item = (RunDay, &'a MapRunRecord)> + Clone,
) -> impl Iterator<Item = RecentRow<'a>> {
    let mut days = runs.clone().map(|(day, _)| day);
    let multiple_days = days
        .next()
        .is_some_and(|first| days.any(|day| day != first));
    let mut previous = None;
    runs.enumerate().flat_map(move |(idx, (day, run))| {
        let header =
            (multiple_days && previous.replace(day) != Some(day)).then_some(RecentRow::Day(day));
        header.into_iter().chain([RecentRow::Run(idx, run)])
    })
}

fn delta_color(diff: i64, theme: &Theme) -> gpui::Rgba {
    match diff.cmp(&0) {
        std::cmp::Ordering::Less => theme.colors.faster_text,
        std::cmp::Ordering::Equal => theme.colors.muted_text,
        std::cmp::Ordering::Greater => theme.colors.slower_text,
    }
}

const FOOTER_TOP: f32 = 8.;
const FOOTER_BOTTOM: f32 = 12.;

struct RunTooltip {
    name: SharedString,
    time: Option<String>,
    summary: SharedString,
}

impl Render for RunTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::MapTracker);
        let viewport = window.viewport_size();
        let width = viewport.width.min(theme.px(360., scale));
        let clearance = theme.px(RUN_HEIGHT, scale);
        // 커서 위아래 중 넓은 쪽에 행 하나를 비우고도 들어가는 줄 수만 보여 준다.
        let inset =
            clearance + theme.px(theme::PANEL_PADDING_Y, scale) + theme::border_width(scale);
        let room = viewport.height * 0.5 - inset * 2. - gpui::px(2.);
        let lines = (room / theme.px(theme::LINE_HEIGHT, scale)) as usize;
        let note_lines = lines
            .saturating_sub(1 + usize::from(self.time.is_some()))
            .max(1);
        div().py(clearance).child(
            widgets::panel(theme, scale)
                .debug_selector(|| "map-run-tooltip".into())
                .font(theme.font())
                .bg(theme.colors.background)
                .gap_0()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .w(width)
                .child(
                    div()
                        .debug_selector(|| self.name.to_string())
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(self.name.clone()),
                )
                .children(self.time.clone().map(label))
                .when(!self.summary.is_empty(), |panel| {
                    panel.child(
                        div()
                            .debug_selector(|| self.summary.to_string())
                            .line_clamp(note_lines)
                            .text_ellipsis()
                            .child(self.summary.clone()),
                    )
                }),
        )
    }
}

fn run_row(
    idx: usize,
    run: &MapRunRecord,
    stats: &MapSessionStats,
    theme: &Theme,
    scale: f32,
) -> Stateful<Div> {
    let summary = run
        .mechanics
        .iter()
        .map(|mechanic: &LeagueMechanic| mechanic.label())
        .chain((!run.note.is_empty()).then_some(run.note.as_str()))
        .collect::<Vec<_>>()
        .join(" | ");
    let started_at = run.started_at.clone();
    let name: SharedString = single_line(&run.name).into();
    let diff = run.elapsed_secs as i128 - stats.avg_secs as i128;
    let diff = diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    let summary: SharedString = single_line(&summary).into();
    div()
        .debug_selector(move || format!("map-tracker-run-{idx}"))
        .id(format!("map-run-{idx}-{}-{}", run.started_at, run.area_id))
        .tooltip({
            let name = name.clone();
            let summary = summary.clone();
            move |_, cx| {
                cx.new(|_| RunTooltip {
                    name: name.clone(),
                    time: run_time_label(&started_at),
                    summary: summary.clone(),
                })
                .into()
            }
        })
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .flex_shrink_0()
        .child(
            label(format!("{:02}", idx + 1))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap(theme.px(5., scale))
                .child(
                    div()
                        .truncate()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .when(run.deaths > 0, |details| {
                    details.child(death_count(run.deaths, theme, scale))
                })
                .when(!summary.is_empty(), |details| {
                    details.child(
                        div()
                            .truncate()
                            .min_w_0()
                            .flex_1()
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .child(summary),
                    )
                }),
        )
        .child(
            label(format!("Lv.{}", run.level))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text),
        )
        .child(
            label(clock_time(run.elapsed_secs))
                .w(theme.px(44., scale))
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
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(delta_color(diff, theme))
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
    .pr(theme.px(6., scale))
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
        let runs = &self.snapshot.recent_runs;
        let area = current_area(&self.snapshot);
        let run_count = if self.filters == HistoryFilters::default() {
            runs.len()
        } else {
            runs.iter()
                .filter(|run| self.filters.matches(run, area))
                .count()
        };
        let mechanics = if self.tab == HistoryTab::Maps {
            mechanic_stats(runs)
        } else {
            Vec::new()
        };
        if self.hold.is_animating(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let close_action = widgets::CloseAction::new(
            "map-tracker-close",
            cx.listener(|_, _, _, cx| cx.emit(MapTrackerEvent::Close)),
        );
        let chip = |text: &'static str,
                    id: &'static str,
                    active: Option<bool>,
                    change: fn(&mut HistoryFilters)| {
            let visible = active.is_some();
            widgets::filter_chip(
                text,
                widgets::ChipState::on(active.unwrap_or_default()),
                visible,
                widgets::Surface::Overlay,
                theme,
                scale,
            )
            .map(|chip| {
                if visible {
                    chip.debug_selector(move || id.into())
                } else {
                    chip.invisible()
                }
            })
            .pressable(
                id,
                visible,
                cx.listener(move |view, _, _, cx| {
                    change(&mut view.filters);
                    view.scroll.set_offset(gpui::Point::default());
                    cx.notify();
                }),
            )
        };
        let tab = |id: &'static str, choice: HistoryTab| {
            let (selector, content) = match choice {
                HistoryTab::Recent => {
                    let total = self.snapshot.recent_runs.len();
                    (
                        format!("최근 {run_count}/{total}"),
                        div().flex().child("최근 ").child(widgets::stable_fraction(
                            run_count,
                            total,
                            MAX_RECENT_RUNS,
                        )),
                    )
                }
                HistoryTab::Maps => ("맵별".to_owned(), div().child("맵별")),
            };
            div()
                .flex_shrink_0()
                .debug_selector(move || selector)
                .child(
                    widgets::filter_chip_content(
                        content,
                        widgets::ChipState::on(self.tab == choice),
                        true,
                        widgets::Surface::Overlay,
                        theme,
                        scale,
                    )
                    .map(|tab| match choice {
                        HistoryTab::Recent => tab
                            .rounded_none()
                            .rounded_l(theme.radius(theme::Radius::Control, scale)),
                        HistoryTab::Maps => tab
                            .rounded_none()
                            .rounded_r(theme.radius(theme::Radius::Control, scale)),
                    })
                    .debug_selector(move || id.into())
                    .pressable(
                        id,
                        true,
                        cx.listener(move |view, _, _, cx| {
                            if view.tab != choice {
                                view.tab = choice;
                                match choice {
                                    HistoryTab::Recent => {
                                        view.scroll.set_offset(gpui::Point::default());
                                    }
                                    HistoryTab::Maps => {
                                        view.map_scroll.scroll_to_item(0, ScrollStrategy::Top);
                                    }
                                }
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
            .debug_selector(move || id.into())
            .pressable(
                id,
                true,
                cx.listener(move |view, _, _, cx| {
                    if view.sort != choice {
                        view.sort = choice;
                        choice.sort(&mut view.map_order, &view.snapshot.history.areas);
                        view.map_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                }),
            )
        };
        let history = &self.snapshot.history;
        let active = self
            .snapshot
            .current
            .as_ref()
            .is_some_and(|current| current.active);
        let mut close = widgets::OverlayTitleBar::new(
            feature::MAP_TRACKER,
            close_action.subdued_until_hover(TRACKER_GROUP),
        );
        if !active {
            close = close.trailing(
                label("대기")
                    .px(theme.px(6., scale))
                    .rounded(theme.radius(theme::Radius::Key, scale))
                    .border(theme::border_width(scale))
                    .border_color(theme.colors.line_strong)
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text),
            );
        }
        let recent = self.tab == HistoryTab::Recent;
        let compact = window.viewport_size().width < theme.px(300., scale);
        let current_mechanics = self
            .snapshot
            .current
            .as_ref()
            .map(|current| current.mechanics.as_slice())
            .unwrap_or_default();
        let top = div()
            .flex()
            .flex_col()
            .gap(theme.px(6., scale))
            .child(
                div()
                    .flex()
                    .items_stretch()
                    .flex_shrink_0()
                    .gap(theme.px(if compact { 6. } else { 14. }, scale))
                    .child(clock_block(self.game, &self.snapshot, theme, scale))
                    .child(session_rates(stats, compact, theme, scale)),
            )
            .child(session_totals(stats, current_mechanics, theme, scale))
            .child(self.notes_row(theme, scale, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(5., scale))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .child(tab("map-tracker-tab-recent", HistoryTab::Recent))
                            .child(tab("map-tracker-tab-maps", HistoryTab::Maps)),
                    )
                    .child(div().flex_1())
                    .when(recent, |row| {
                        row.child(chip(
                            "전체",
                            "map-tracker-all",
                            (self.filters != HistoryFilters::default()).then_some(false),
                            |f| *f = HistoryFilters::default(),
                        ))
                        .child(chip(
                            "사망만",
                            "map-tracker-deaths-only",
                            Some(self.filters.deaths_only),
                            |f| f.deaths_only = !f.deaths_only,
                        ))
                        .child(chip(
                            "메모만",
                            "map-tracker-notes-only",
                            Some(self.filters.notes_only),
                            |f| f.notes_only = !f.notes_only,
                        ))
                        .child(chip(
                            "같은 맵",
                            "map-tracker-same-map",
                            self.snapshot
                                .current
                                .as_ref()
                                .map(|_| self.filters.same_map),
                            |f| f.same_map = !f.same_map,
                        ))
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
            )
            .pb(theme.px(6., scale))
            .px(theme.px(14., scale))
            .border_b(theme::border_width(scale))
            .border_color(theme.colors.line_strong);
        let top = widgets::scroll_area(
            top.id("map-tracker-top"),
            &self.top_scroll,
            "map-tracker-top",
            scale,
        );
        let overlay_theme = theme;
        let (history_theme, layer) = overlay_theme.history_surface();
        let theme = &history_theme;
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

        let padding = theme.px(14., scale);
        let scroll = div().flex().flex_col().flex_1().min_h_0().pl(padding);
        let scroll = if !recent && !history.is_empty() {
            scroll
                .pr(padding - theme::px(widgets::TRACK_WIDTH, scale))
                .child(self.map_list(theme, scale, cx))
        } else {
            let list = div()
                .id("map-tracker-runs")
                .debug_selector(|| "map-tracker-runs".into())
                .pr(theme.px(6., scale))
                .flex()
                .flex_col()
                .flex_1();
            let list = if recent && !runs.is_empty() {
                let today = (self.now)();
                let dated_runs: Vec<_> = runs
                    .iter()
                    .map(|run| (RunDay::of(&run.started_at, today), run))
                    .collect();
                let visible_runs = dated_runs
                    .iter()
                    .copied()
                    .filter(|(_, run)| self.filters.matches(run, area));
                // 필터가 기록을 줄여도 창 높이와 바닥줄 위치는 필터 전 목록을 기준으로 한다.
                list.when(run_count < runs.len(), |list| {
                    let height: gpui::Pixels = recent_rows(dated_runs.iter().copied())
                        .map(|row| row.height(theme, scale))
                        .sum();
                    list.flex_initial().h(height)
                })
                .when(run_count == 0, |list| {
                    list.child(
                        widgets::empty_state(self.filters.empty_message(), theme, scale)
                            .py((theme.px(RUN_HEIGHT, scale)
                                - theme.px(theme::LINE_HEIGHT, scale))
                                * 0.5),
                    )
                })
                .children(recent_rows(visible_runs).map(|row| row.render(stats, theme, scale)))
            } else {
                list.child(no_runs_yet())
            };
            scroll.pr(padding).child(
                widgets::scroll_area_in_gutter(list, &self.scroll, "map-tracker", scale).flex_1(),
            )
        };
        let copy = widgets::button(action::COPY, ButtonKind::Normal, theme, scale)
            .debug_selector(|| "map-tracker-copy".into())
            .pressable(
                "map-tracker-copy",
                true,
                cx.listener(|_, event: &ClickEvent, _, cx| {
                    // 연속 클릭에서 두 번째 복사를 보내지 않는다.
                    if event.click_count() == 1 {
                        cx.emit(MapTrackerEvent::CopySession(
                            exile_platform::clipboard::sequence(),
                        ));
                    }
                }),
            );
        let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .flex_wrap()
                .gap(theme.px(6., scale))
                .px(theme.px(14., scale))
                .pt(theme.px(FOOTER_TOP, scale))
                .pb(theme.px(FOOTER_BOTTOM, scale))
                .debug_selector(|| "map-tracker-actions".into())
                .border_color(gpui::transparent_black())
                .when(self.status.is_some(), |row| {
                    row.border_color(theme.colors.warning)
                })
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
                .child(copy)
                .map(|row| match &self.snapshot.current {
                    Some(current) => {
                        row.child(Self::finish_button(current.generation, theme, scale, cx))
                    }
                    None => row.child(
                        widgets::button(FINISH, ButtonKind::Normal, theme, scale).invisible(),
                    ),
                })
        });
        // 기록 한 줄과 바닥줄 자리를 남기고, 상단이 남은 높이를 넘으면 따로 스크롤한다.
        let minimum = theme.px(RUN_HEIGHT, scale)
            + theme.px(FOOTER_TOP, scale)
            + theme.px(theme::BUTTON_HEIGHT, scale)
            + theme.px(FOOTER_BOTTOM, scale)
            + theme::border_width(scale);
        let history = footer
            .with_body(scroll)
            .min_h(minimum)
            .bg(layer)
            .text_color(theme.colors.text)
            .rounded_b(theme.radius(theme::Radius::Card, scale) - theme::border_width(scale));
        let body = widgets::OverlayBody::Fixed(
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .flex_1()
                .child(top)
                .child(history),
        );
        let panel = widgets::overlay_panel(close, body, None, overlay_theme, scale)
            .group(TRACKER_GROUP)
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
    let height = scaled(440).min(client.height.saturating_sub(padding));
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
        let rect = panel_rect(client, font_size);
        if self.size.resize(rect) {
            let _ = self.window.handle().update(cx, |_, _, cx| cx.notify());
        }
        let rect = self.size.fitted_rect(rect);
        if rect.width == 0 || rect.height == 0 {
            self.placement.hide(self.window.hwnd());
            return false;
        }
        self.placement
            .place_in_foreground(self.window.hwnd(), rect, foreground)
    }

    pub(crate) fn notes_cleared(&self, cx: &mut AsyncApp, notes: Vec<MapNote>) {
        let _ = self
            .window
            .handle()
            .update(cx, |view, _, cx| view.notes_cleared(notes, cx));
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
