use exile_platform::hook::tick_ms;
use exile_platform::keys::{input_key_name, local_ms_of_day};
use gpui::{
    Context, Div, Entity, EventEmitter, Rgba, SharedString, Subscription, Window, div, prelude::*,
};

use super::SessionModel;
use super::debug_sections::{
    DebugClock, DebugInputs, DebugRow, DebugTone, InputTable, debug_sections, mono_family,
    recent_inputs,
};
use super::theme::{self, Theme};
use crate::omni;

const GOOD_TEXT: Rgba = Rgba {
    r: 0x4F as f32 / 255.,
    g: 0xD0 as f32 / 255.,
    b: 0x4F as f32 / 255.,
    a: 1.,
};
const ERROR_TEXT: Rgba = Rgba {
    r: 0xF2 as f32 / 255.,
    g: 0xC2 as f32 / 255.,
    b: 0xB8 as f32 / 255.,
    a: 1.,
};
const HEADER_TEXT: Rgba = Rgba {
    r: 0x77 as f32 / 255.,
    g: 0x77 as f32 / 255.,
    b: 0x77 as f32 / 255.,
    a: 1.,
};
const SEPARATOR: Rgba = Rgba {
    r: 0x3A as f32 / 255.,
    g: 0x3A as f32 / 255.,
    b: 0x3A as f32 / 255.,
    a: 1.,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugPanelEvent {
    ContentHeight(u32),
}

pub struct DebugPanel {
    model: Entity<SessionModel>,
    mono: Option<SharedString>,
    content_height: u32,
    _subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<DebugPanelEvent> for DebugPanel {}

impl DebugPanel {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _subscription: cx.observe(&model, |_, _, cx| cx.notify()),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            model,
            mono: mono_family(exile_platform::fonts::family_installed).map(SharedString::from),
            content_height: 0,
        }
    }
}

fn tone_color(tone: DebugTone) -> Option<Rgba> {
    match tone {
        DebugTone::Normal => None,
        DebugTone::Good => Some(GOOD_TEXT),
        DebugTone::Error => Some(ERROR_TEXT),
    }
}

fn mono(cell: Div, family: Option<&SharedString>) -> Div {
    match family {
        Some(family) => cell.font_family(family.clone()),
        None => cell,
    }
}

fn rows_block(rows: &[DebugRow], family: Option<&SharedString>, theme: &Theme, scale: f32) -> Div {
    let mut names = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(theme.px(112., scale))
        .text_color(theme::MUTED_TEXT);
    let mut values = div().flex().flex_col().min_w_0();
    for row in rows {
        names = names.child(div().whitespace_nowrap().child(row.label));
        let label = row.label;
        let value = div()
            .debug_selector(move || format!("debug-value-{label}"))
            .whitespace_nowrap()
            .child(row.value.clone());
        let value = match tone_color(row.tone) {
            Some(color) => value.text_color(color),
            None => value,
        };
        values = values.child(mono(value, family));
    }
    div()
        .flex()
        .gap_x(theme.px(12., scale))
        .child(names)
        .child(values)
}

fn table_block(
    table: &InputTable,
    family: Option<&SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let mut columns: Vec<Div> = table
        .columns
        .iter()
        .map(|title| {
            div().flex().flex_col().flex_shrink_0().child(
                div()
                    .pb(theme.px(4., scale))
                    .text_color(HEADER_TEXT)
                    .child(*title),
            )
        })
        .collect();
    for row in &table.rows {
        for (column, cell) in columns.iter_mut().zip(row) {
            *column = std::mem::replace(column, div()).child(
                mono(div(), family)
                    .whitespace_nowrap()
                    .text_color(theme::MUTED_TEXT)
                    .child(cell.clone()),
            );
        }
    }
    let grid = div()
        .flex()
        .gap_x(theme.px(10., scale))
        .text_size(theme.px(12., scale))
        .line_height(theme.px(12. * 1.35, scale))
        .children(columns);
    if table.rows.is_empty() {
        div()
            .flex()
            .flex_col()
            .child(grid)
            .child(
                div()
                    .text_size(theme.px(12., scale))
                    .text_color(theme::MUTED_TEXT)
                    .child("기록 없음"),
            )
    } else {
        grid
    }
}

fn separator(theme: &Theme, scale: f32) -> Div {
    div()
        .w_full()
        .h(theme::px(theme::BORDER_WIDTH, scale))
        .my(theme.px(3., scale))
        .bg(SEPARATOR)
}

impl Render for DebugPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let model = self.model.read(cx);
        let session = &model.session;
        let (max_step, step) = session.max_and_display();
        let page_area = session.displayed().area;
        let inputs = DebugInputs {
            hook: model.debug.stats,
            key_start_error: model.debug.key_start_error.as_deref(),
            game_foreground: model.debug.game_foreground,
            log_paused: model.debug.log_paused,
            log_status: session.log_status_label(),
            force_redraw: model.force_redraw,
            omni_profile: omni::omni_profile(
                session.game(),
                session.last_area_for_omni(),
                &session.pack().names,
            ),
            screen: model.debug.capture_context.as_ref(),
            last_detect: model.debug.last_detect.as_ref(),
            area: session.last_area().map(|area| area.0.as_str()),
            step: &step,
            max_step: &max_step,
            page_area: page_area.as_deref(),
            last_log_line: model.debug.last_log_line,
            records: &model.debug.records,
            clock: DebugClock {
                ms_of_day: local_ms_of_day(),
                tick: tick_ms(),
            },
            key_name: input_key_name,
        };
        let family = self.mono.as_ref();
        let mut body = theme::padded(div().flex().flex_col(), theme, scale)
            .w_full()
            .flex_shrink_0()
            .gap(theme.px(3., scale));
        for section in debug_sections(&inputs) {
            body = body
                .child(rows_block(&section.rows, family, theme, scale))
                .child(separator(theme, scale));
        }
        body = body.child(table_block(&recent_inputs(&inputs), family, theme, scale));
        let view = cx.weak_entity();
        let viewport = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(body)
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
                        cx.emit(DebugPanelEvent::ContentHeight(height));
                    }
                });
            });
        theme::panel_frame(theme, scale).size_full().child(viewport)
    }
}
