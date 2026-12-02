use exile_core::{
    geometry::PhysicalRect,
    map_tracker::{MapRunRecord, MapTrackerSnapshot},
    timer::format_time,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, Render, ScrollHandle,
    SharedString, Subscription, Window, WindowId, div, prelude::*,
};

use super::{
    map_info::{is_left_click, scroll_page_buttons},
    theme::{self, ButtonKind, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapTrackerEvent {
    ResetSession,
    Close,
}

pub struct MapTrackerView {
    snapshot: MapTrackerSnapshot,
    scroll: ScrollHandle,
}

impl MapTrackerView {
    pub fn new(snapshot: MapTrackerSnapshot) -> Self {
        Self {
            snapshot,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn snapshot(&self) -> &MapTrackerSnapshot {
        &self.snapshot
    }

    pub fn set_snapshot(&mut self, snapshot: MapTrackerSnapshot, cx: &mut Context<Self>) -> bool {
        if self.snapshot == snapshot {
            return false;
        }
        self.snapshot = snapshot;
        cx.notify();
        true
    }

    fn current_card(&self, theme: &Theme, scale: f32) -> Div {
        let card = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .p(theme.px(6., scale))
            .rounded(theme.px(3., scale))
            .border(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::BUTTON_BORDER);
        let Some(current) = &self.snapshot.current else {
            return card
                .debug_selector(|| "map-tracker-empty-current".into())
                .child(label("진행 중인 맵 없음").text_color(theme::MUTED_TEXT));
        };
        let (status, color) = if current.active {
            ("진행 중", theme::ACCENT_TEXT)
        } else {
            ("대기", theme::MUTED_TEXT)
        };
        card.child(
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::BOLD)
                        .debug_selector(|| "map-tracker-current-name".into())
                        .child(current.name.replace(['\r', '\n'], " ")),
                )
                .child(label(format!("Lv. {}", current.level)).text_color(theme::MUTED_TEXT))
                .child(
                    label(status)
                        .px(theme.px(5., scale))
                        .rounded(theme.px(3., scale))
                        .border(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(theme::BUTTON_BORDER)
                        .text_color(color),
                ),
        )
        .child(
            metrics_row(theme, scale)
                .child(
                    div()
                        .debug_selector(|| "map-tracker-current-time".into())
                        .font_weight(FontWeight::BOLD)
                        .child(label(format_time(current.elapsed_secs).to_string())),
                )
                .child(label(format!("사망 {}", current.deaths)))
                .child(label(format!("포털 {}", current.portals))),
        )
    }
}

impl EventEmitter<MapTrackerEvent> for MapTrackerView {}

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

fn run_row(idx: usize, run: &MapRunRecord, theme: &Theme, scale: f32) -> Div {
    let name = run.name.replace(['\r', '\n'], " ");
    div()
        .debug_selector(move || format!("map-tracker-run-{idx}"))
        .flex()
        .flex_col()
        .gap(theme.px(2., scale))
        .border_t(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(theme::BUTTON_BORDER)
        .py(theme.px(4., scale))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(theme.px(6., scale))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("{}. {name}", idx + 1)),
                )
                .child(label(format!("Lv. {}", run.level)).text_color(theme::MUTED_TEXT)),
        )
        .child(
            metrics_row(theme, scale)
                .text_color(theme::MUTED_TEXT)
                .child(label(format_time(run.elapsed_secs).to_string()))
                .child(label(format!("사망 {}", run.deaths)))
                .child(label(format!("포털 {}", run.portals))),
        )
}

impl Render for MapTrackerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let stats = &self.snapshot.stats;
        let recent_runs = &self.snapshot.recent_runs;
        let [reset, close] = [
            ("초기화", "map-tracker-reset", MapTrackerEvent::ResetSession),
            ("✕", "map-tracker-close", MapTrackerEvent::Close),
        ]
        .map(|(text, id, event)| {
            theme::settings_button(text, ButtonKind::Normal, theme, scale)
                .id(id)
                .debug_selector(move || id.into())
                .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                    if is_left_click(click) {
                        cx.emit(event);
                    }
                }))
        });

        theme::panel(theme, scale)
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child("맵핑 트래커"),
                    )
                    .child(reset)
                    .children(scroll_page_buttons(
                        &self.scroll,
                        "map-tracker",
                        theme,
                        scale,
                        cx,
                    ))
                    .child(close),
            )
            .child(self.current_card(theme, scale))
            .child(
                metrics_row(theme, scale)
                    .debug_selector(|| "map-tracker-summary".into())
                    .flex_shrink_0()
                    .child(label(format!("완료 {}", stats.completed_runs)))
                    .child(label(format!("총 {}", format_time(stats.total_secs))))
                    .child(label(format!("평균 {}", format_time(stats.avg_secs))))
                    .child(label(format!("사망 {}", stats.total_deaths)))
                    .child(label(format!("포털 {}", stats.total_portals))),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::BOLD)
                    .child("최근 기록"),
            )
            .child(
                div()
                    .id("map-tracker-runs")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(recent_runs.is_empty(), |list| {
                        list.child(label("완료된 맵 기록이 없습니다").text_color(theme::MUTED_TEXT))
                    })
                    .children(
                        recent_runs
                            .iter()
                            .enumerate()
                            .map(|(idx, run)| run_row(idx, run, theme, scale)),
                    ),
            )
    }
}

pub struct MapTrackerWindow {
    window: OverlayWindow<MapTrackerView>,
    subscription: Option<Subscription>,
    placed: Option<PhysicalRect>,
    generation: u64,
    scale: f32,
}

pub fn panel_rect(client: PhysicalRect, scale: f32) -> PhysicalRect {
    let margin = (12. * scale).round() as u32;
    let padding = margin.saturating_mul(2);
    let width = ((380. * scale).round() as u32).min(client.width.saturating_sub(padding));
    let height = ((460. * scale).round() as u32).min(client.height.saturating_sub(padding));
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
        snapshot: MapTrackerSnapshot,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        on_event: impl Fn(WindowId, MapTrackerEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let rect = panel_rect(client, scale);
        let mut subscription = None;
        let opened = cx.update(|cx| {
            open_hidden_overlay(cx, rect, scale, |window, cx| {
                let id = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, &event, _| {
                    on_event(id, event);
                }));
                MapTrackerView::new(snapshot)
            })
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
            scale,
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
        _cx: &mut AsyncApp,
        client: PhysicalRect,
        scale: f32,
        foreground: impl Fn() -> bool,
    ) -> bool {
        self.scale = scale;
        let rect = panel_rect(client, self.scale);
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

    pub fn close(self, cx: &mut AsyncApp) {
        drop(self.subscription);
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}
