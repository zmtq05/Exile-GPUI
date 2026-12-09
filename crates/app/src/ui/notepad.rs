use std::{path::PathBuf, time::Instant};

use exile_core::{
    geometry::{PhysicalRect, clamp_into},
    notepad::{AlarmClock, MAX_ACTIVE_ALARMS, NotepadStore},
    state::store::StoreError,
};
use exile_platform::{window, window::WindowMode};
use gpui::{prelude::*, *};

use super::theme::{self, ButtonKind, Theme};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Default)]
pub struct QolModel {
    pub notes: NotepadStore,
    pub clock: AlarmClock,
    path: Option<PathBuf>,
    read_only: bool,
    pub(crate) load_warning: Option<String>,
}

impl QolModel {
    pub(crate) fn load(path: PathBuf) -> Self {
        let loaded = NotepadStore::load(&path);
        Self {
            notes: loaded.value,
            path: Some(path),
            read_only: !loaded.writable,
            load_warning: loaded
                .notices
                .into_iter()
                .next()
                .map(|notice| notice.message),
            ..Self::default()
        }
    }

    pub(crate) fn save(&mut self, notes: NotepadStore) -> Result<bool, StoreError> {
        if self.notes == notes {
            return Ok(false);
        }
        if let Some(path) = &self.path {
            if self.read_only {
                return Err(StoreError::NotWritable(path.clone()));
            }
            notes.save(path)?;
        }
        self.notes = notes;
        Ok(true)
    }
}

pub struct PinnedNotepadView {
    model: Entity<QolModel>,
}

impl PinnedNotepadView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self { model }
    }
}

impl Render for PinnedNotepadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let notes = &self.model.read(cx).notes;
        div()
            .size_full()
            .overflow_hidden()
            .bg(theme.background())
            .font_family(theme.font_family.clone())
            .text_color(theme::TEXT)
            .text_size(theme.px(14., scale))
            .line_height(theme.px(20., scale))
            .p(theme.px(8., scale))
            .children(notes.pinned_tabs().map(|tab| {
                div()
                    .child(
                        div()
                            .truncate()
                            .text_color(theme::ACCENT_TEXT)
                            .debug_selector(|| format!("pinned-note:{}", tab.title))
                            .child(tab.title.clone()),
                    )
                    .children(tab.lines.iter().map(|line| {
                        div()
                            .truncate()
                            .debug_selector(|| format!("pinned-line:{line}"))
                            .child(if line.is_empty() {
                                " ".to_owned()
                            } else {
                                line.clone()
                            })
                    }))
            }))
    }
}

pub struct AlarmView {
    model: Entity<QolModel>,
}

impl AlarmView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self { model }
    }
}

impl Render for AlarmView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let data = self.model.read(cx);
        let now = Instant::now();
        let full = data.clock.active().len() >= MAX_ACTIVE_ALARMS;
        let presets = data.notes.alarm_presets_mins.iter().map(|&mins| {
            theme::button(format!("{mins}분"), ButtonKind::Normal, theme, scale)
                .id(("alarm-start", usize::from(mins)))
                .debug_selector(move || format!("alarm-start-{mins}"))
                .when_else(
                    full,
                    |button| button.opacity(0.5),
                    |button| {
                        button.on_click(cx.listener(move |this, click, _, cx| {
                            if super::map_info::is_left_click(click) {
                                this.model.update(cx, |data, cx| {
                                    if data.clock.start(Instant::now(), mins, None).is_some() {
                                        cx.notify();
                                    }
                                });
                            }
                        }))
                    },
                )
        });
        let running = data.clock.active().iter().map(|alarm| {
            let id = alarm.id;
            let secs = alarm.remaining_secs(now);
            div()
                .flex()
                .items_center()
                .gap(theme.px(8., scale))
                .child(div().flex_1().truncate().child(alarm.label.clone()))
                .child(format!("{:02}:{:02}", secs / 60, secs % 60))
                .child(
                    theme::button("취소", ButtonKind::Normal, theme, scale)
                        .id(("alarm-cancel", id as usize))
                        .debug_selector(move || format!("alarm-cancel-{id}"))
                        .on_click(cx.listener(move |this, click, _, cx| {
                            if super::map_info::is_left_click(click) {
                                this.model.update(cx, |data, cx| {
                                    if data.clock.cancel(id) {
                                        cx.notify();
                                    }
                                });
                            }
                        })),
                )
        });
        div()
            .size_full()
            .id("alarm-body")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(theme.px(8., scale))
            .p(theme.px(12., scale))
            .bg(theme.background())
            .font_family(theme.font_family.clone())
            .text_size(theme.px(14., scale))
            .text_color(theme::TEXT)
            .child(div().text_color(theme::ACCENT_TEXT).child("알람"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.px(6., scale))
                    .children(presets),
            )
            .when(data.notes.alarm_presets_mins.is_empty(), |body| {
                body.child("편의 도구에서 알람 프리셋을 추가할 수 있습니다.")
            })
            .when(full, |body| body.child("진행 중인 알람은 최대 4개입니다."))
            .children(running)
    }
}

pub(crate) struct AlarmWindow {
    window: OverlayWindow<AlarmView>,
    placed: Option<PhysicalRect>,
}

fn alarm_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            x: client
                .x
                .saturating_add_unsigned(client.width.saturating_sub(380) / 2),
            y: client.y.saturating_add(48),
            width: (380 * u32::from(font_size)).div_ceil(14),
            height: (260 * u32::from(font_size)).div_ceil(14),
        },
        client,
    )
}

impl AlarmWindow {
    pub(crate) fn open(
        cx: &mut AsyncApp,
        model: Entity<QolModel>,
        client: PhysicalRect,
        scale: f32,
    ) -> anyhow::Result<Self> {
        let window = cx.update(|cx| {
            let rect = alarm_rect(client, cx.global::<Theme>().font_size);
            open_hidden_overlay(cx, rect, scale, |_, cx| AlarmView::new(model, cx))
        })?;
        if let Err(error) = adopt_overlay(window.hwnd(), WindowMode::Interactive) {
            window.close(cx);
            return Err(error);
        }
        Ok(Self {
            window,
            placed: None,
        })
    }

    pub(crate) fn refresh(&self, cx: &mut AsyncApp) {
        let _ = self.window.handle().update(cx, |_, _, cx| cx.notify());
    }

    pub(crate) fn place(
        &mut self,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = alarm_rect(client, font_size);
        let hwnd = self.window.hwnd();
        if self.placed == Some(rect)
            || rect.width == 0
            || rect.height == 0
            || !foreground()
            || place_overlay_and_measure(hwnd, rect) != Some(rect)
        {
            return false;
        }
        let first = self.placed.is_none();
        if first && (!foreground() || window::try_show(hwnd).is_err()) {
            return false;
        }
        self.placed = Some(rect);
        first
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        self.window.close(cx);
    }
}
