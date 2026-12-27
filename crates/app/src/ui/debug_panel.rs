use exile_platform::hook::tick_ms;
use exile_platform::keys::{input_key_name, local_ms_of_day};
use gpui::{Context, Div, Entity, EventEmitter, Rgba, Subscription, Window, div, prelude::*};

use super::debug_sections::{
    DebugClock, DebugInputs, DebugRow, DebugTone, InputTable, debug_sections, recent_inputs,
};
use super::theme::{self, Theme};
use super::widgets;
use super::{LastLogLineChanged, SessionModel};

const NAME_WIDTH: f32 = 112.;
const COLUMN_GAP: f32 = 12.;
/// 입력 표의 열 너비. 마지막 열은 남은 폭을 쓴다. 첫 열은 위 이름 열과 같아야 값 열과 맞는다.
const COLUMN_WIDTHS: [Option<f32>; 5] = [Some(NAME_WIDTH), Some(72.), Some(32.), Some(40.), None];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugPanelEvent {
    ContentHeight(u32),
}

pub struct DebugPanel {
    model: Entity<SessionModel>,
    content_height: u32,
    _subscription: Subscription,
    _last_log_line: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<DebugPanelEvent> for DebugPanel {}

impl DebugPanel {
    pub fn new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _subscription: cx.observe(&model, |_, _, cx| cx.notify()),
            _last_log_line: cx.subscribe(&model, |_, _, _: &LastLogLineChanged, cx| cx.notify()),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            model,
            content_height: 0,
        }
    }
}

fn tone_color(tone: DebugTone, theme: &Theme) -> Option<Rgba> {
    match tone {
        DebugTone::Normal => None,
        DebugTone::Good => Some(theme.colors.positive_text),
        DebugTone::Error => Some(theme.colors.danger_text),
    }
}

fn rows_block(rows: &[DebugRow], theme: &Theme, scale: f32) -> Div {
    let mut names = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(theme.px(NAME_WIDTH, scale))
        .text_color(theme.colors.muted_text);
    let mut values = div().flex().flex_col().min_w_0();
    for row in rows {
        names = names.child(div().whitespace_nowrap().child(row.label));
        let label = row.label;
        let value = div()
            .debug_selector(move || format!("debug-value-{label}"))
            .whitespace_nowrap()
            .when(row.status_dot, |value| {
                value
                    .flex()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(widgets::icon(widgets::Icon::Dot, theme.px(12., scale)))
            })
            .child(row.value.clone());
        let value = match tone_color(row.tone, theme) {
            Some(color) => value.text_color(color),
            None => value,
        };
        values = values.child(value);
    }
    div()
        .flex()
        .gap_x(theme.px(COLUMN_GAP, scale))
        .child(names)
        .child(values)
}

fn table_block(table: &InputTable, theme: &Theme, scale: f32) -> Div {
    let mut columns: Vec<Div> = table
        .columns
        .iter()
        .zip(COLUMN_WIDTHS)
        .enumerate()
        .map(|(index, (title, width))| {
            div()
                .debug_selector(move || format!("debug-column-{index}"))
                .flex()
                .flex_col()
                .flex_shrink_0()
                .when_some(width, |column, width| column.w(theme.px(width, scale)))
                .child(
                    div()
                        .pb(theme.px(4., scale))
                        .text_color(theme.colors.muted_text)
                        .child(*title),
                )
        })
        .collect();
    for row in &table.rows {
        for (column, cell) in columns.iter_mut().zip(row) {
            *column = std::mem::replace(column, div()).child(
                div()
                    .whitespace_nowrap()
                    .text_color(theme.colors.muted_text)
                    .child(cell.clone()),
            );
        }
    }
    let grid = div()
        .flex()
        .gap_x(theme.px(COLUMN_GAP, scale))
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .line_height(theme.px(12. * 1.35, scale))
        .children(columns);
    if table.rows.is_empty() {
        div().flex().flex_col().child(grid).child(
            widgets::empty_state("기록 없음", theme, scale)
                .py_0()
                .text_left()
                .text_size(theme.px(theme::TEXT_SUB, scale)),
        )
    } else {
        grid
    }
}

impl Render for DebugPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let global = cx.global::<Theme>();
        let theme = &global.for_game(global.overlay_opacity);
        let model = self.model.read(cx);
        let session = &model.session;
        let (max_step, step) = session.max_and_display();
        let page_area = session.displayed().area;
        let inputs = DebugInputs {
            hook: model.debug.stats,
            key_start_error: model.debug.key_start_error.as_deref(),
            game_foreground: model.debug.game_foreground,
            log_paused: model.session.log_paused(),
            log_status: session.log_status_label(),
            force_redraw: model.force_redraw,
            omni_profile: crate::omni::hook_profile(session),
            screen: model.debug.capture_context.as_ref(),
            last_detect: model.debug.last_detect.as_ref(),
            area: session.last_area().map(|area| area.0.as_str()),
            step: &step,
            max_step: &max_step,
            page_area: page_area.as_deref(),
            level: session.active_state().last_level,
            next_pob_level: session.next_pob_milestone(),
            last_log_line: model.debug.last_log_line,
            records: &model.debug.records,
            clock: DebugClock {
                ms_of_day: local_ms_of_day(),
                tick: tick_ms(),
            },
            key_name: input_key_name,
        };

        let mut body = widgets::padded(div().flex().flex_col(), theme, scale)
            .w_full()
            .flex_shrink_0()
            .gap(theme.px(3., scale));
        for section in debug_sections(&inputs) {
            body = body
                .child(rows_block(&section.rows, theme, scale))
                .child(widgets::divider(theme, scale).my(theme.px(3., scale)));
        }
        body = body.child(table_block(&recent_inputs(&inputs), theme, scale));
        let view = cx.weak_entity();
        let viewport = widgets::measured_viewport(body, move |bounds, window, cx| {
            let scale = window.scale_factor();
            if f32::from(window.viewport_size().width) * scale <= 1. {
                return;
            }
            let height =
                (f32::from(bounds.size.height) * scale + 2. * theme::BORDER_WIDTH).ceil() as u32;
            let _ = view.update(cx, |panel, cx| {
                if height != panel.content_height {
                    panel.content_height = height;
                    cx.emit(DebugPanelEvent::ContentHeight(height));
                }
            });
        });
        widgets::panel_frame(theme, scale)
            .size_full()
            .child(viewport)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;

    #[test]
    fn debug_labels_follow_global_overlay_opacity() {
        use std::{path::Path, sync::Arc};

        use crate::{session::Session, slots::SlotBank};
        use exile_core::{
            datapack::DataPack,
            game::Game,
            guide::{guide_files_in, read_guide_files},
            settings::OverlayKind,
        };

        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let model = app.new(|_| SessionModel {
            session: Session::new(pack, guide, bank, &Default::default()).unwrap(),
            debug: Default::default(),
            force_redraw: false,
        });
        let cx = app.add_empty_window();
        for opacity in [60, 88] {
            let expected = cx.update(|_, cx| {
                let theme = cx.global_mut::<Theme>();
                theme.overlay_opacity = opacity;
                gpui::Hsla::from(theme.for_overlay(OverlayKind::Guide).colors.muted_text)
            });
            // 색을 지정하지 않은 밑줄은 실제 글자색을 물려받는다.
            cx.draw(
                Default::default(),
                gpui::size(gpui::px(640.), gpui::px(720.)),
                |_, cx| {
                    div()
                        .size_full()
                        .underline()
                        .child(cx.new(|cx| DebugPanel::new(model.clone(), cx)))
                },
            );
            let (scale, lines) =
                cx.update(|window, _| (window.scale_factor(), window.painted_underlines()));
            let column = cx.debug_bounds("debug-column-0").unwrap().scale(scale);
            let label = lines
                .iter()
                .find(|line| column.contains(&line.bounds.center()))
                .expect("최근 입력 표의 첫 열 제목");
            assert_eq!(label.color, expected, "{opacity}%");
        }
    }

    struct Blocks(Vec<[String; 5]>);

    impl Render for Blocks {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scale = window.scale_factor();
            let theme = cx.global::<Theme>();
            let rows = [DebugRow {
                label: "지역",
                value: "1_1_1".into(),
                tone: DebugTone::Normal,
                status_dot: false,
            }];
            let table = InputTable {
                columns: ["시각", "키", "", "막음", "동작"],
                rows: self.0.clone(),
            };
            div()
                .flex()
                .flex_col()
                .child(rows_block(&rows, theme, scale))
                .child(table_block(&table, theme, scale))
        }
    }

    fn column_lefts(rows: Vec<[String; 5]>) -> Vec<gpui::Pixels> {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let (_, cx): (_, &mut VisualTestContext) = app.add_window_view(|_, _| Blocks(rows));
        cx.run_until_parked();
        let value = cx.debug_bounds("debug-value-지역").unwrap().left();
        let columns: Vec<_> = [
            "debug-column-0",
            "debug-column-1",
            "debug-column-2",
            "debug-column-3",
            "debug-column-4",
        ]
        .map(|selector| cx.debug_bounds(selector).unwrap().left())
        .into();
        assert_eq!(columns[1], value, "둘째 열은 위 값 열에 맞춘다");
        columns
    }

    #[test]
    fn input_columns_stay_put_and_line_up_with_the_values_above() {
        let long = [
            "12:34:56.789",
            "Numpad0",
            "누름",
            "아니요",
            "SearchCustom (Short)",
        ]
        .map(String::from);
        assert_eq!(column_lefts(Vec::new()), column_lefts(vec![long]));
    }
}
