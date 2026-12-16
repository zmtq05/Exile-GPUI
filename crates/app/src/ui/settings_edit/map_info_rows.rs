use exile_core::{
    map_info::{ModDanger, all_rules, effective_danger},
    settings::SettingKey::*,
};
use gpui::{Context, Div, Focusable as _, SharedString, TextRun, container_query, div, prelude::*};

use super::{super::SettingsWindow, button_kind, rows::field_issue};
use crate::copy::{action, status};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, TRACK_WIDTH, is_left_click, vertical_scrollbar},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn map_info_controls(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        const THRESHOLD_HELP: &str =
            "기준치 단위는 %입니다. 0(끔)을 입력하면 이 조건을 검사하지 않습니다.";
        let theme = cx.global::<Theme>();
        let settings = &self.edits.pending.pending().map_info;
        let ready = !self.edits.is_saving();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(MapInfoEnabled, settings.enabled, scale, cx))
            .child(
                widgets::settings_card_rows(
                    [widgets::settings_card_row(theme, scale).child(
                        div().flex().flex_wrap().gap(theme.px(8., scale)).children(
                            super::MAP_THRESHOLDS.iter().map(|field| {
                                let issues = self
                                    .edits
                                    .pending
                                    .errors()
                                    .iter()
                                    .filter(|error| error.key == Some(field.key));
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .items_center()
                                    .gap(theme.px(4., scale))
                                    .child(widgets::settings_secondary(theme, scale).child(
                                        self.setting_label(
                                            field.label,
                                            Some(THRESHOLD_HELP),
                                            theme,
                                            scale,
                                        ),
                                    ))
                                    .child(self.number_control(field, settings.enabled, scale, cx))
                                    .children(issues.map(field_issue))
                            }),
                        ),
                    )],
                    theme,
                    scale,
                )
                .flex_shrink_0()
                .when(!settings.enabled, |group| group.opacity(0.55)),
            )
            .child(
                widgets::settings_card_rows(
                    [
                        self.key_row(
                            MapInfoRecall,
                            self.edits.pending.pending().hotkeys.map_info_recall,
                            scale,
                            cx,
                        ),
                        self.toggle_row_enabled(
                            MapInfoRecallHold,
                            MapInfoRecallHold.label(),
                            settings.recall_hold,
                            settings.enabled,
                            scale,
                            cx,
                        ),
                    ],
                    theme,
                    scale,
                )
                .flex_shrink_0()
                .when(!settings.enabled, |group| group.opacity(0.55)),
            )
            .child({
                let customized = all_rules()
                    .iter()
                    .filter(|rule| effective_danger(rule, settings) != rule.default_danger)
                    .count();
                let count: SharedString = format!("변경한 위험도 {customized}개").into();
                let count_label = count.clone();
                let can_reset = ready
                    && (!settings.critical.is_empty()
                        || !settings.warn.is_empty()
                        || !settings.ignored.is_empty());
                let reset = widgets::settings_control(
                    action::RESTORE_DEFAULTS,
                    button_kind(can_reset, false),
                    theme,
                    scale,
                )
                .id("settings-map_info-reset")
                .debug_selector(move || {
                    if can_reset {
                        "settings-map_info-reset"
                    } else {
                        "settings-map_info-reset-disabled"
                    }
                    .into()
                })
                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                    if this.any_composing(cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .when(can_reset, |button| {
                    button.on_click(cx.listener(|this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.edits.reset_map_mod_overrides();
                            cx.notify();
                        }
                    }))
                });
                let toolbar = widgets::settings_card_row(theme, scale)
                    .border_b(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::SETTINGS_DIVIDER)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.px(10., scale))
                            .debug_selector(move || {
                                format!("settings-map_info-override-count:{count_label}")
                            })
                            .child(self.map_mod_search_field(scale, cx).flex_1())
                            .child(
                                widgets::settings_secondary(theme, scale)
                                    .flex_shrink_0()
                                    .debug_selector(|| "settings-map_info-override-count".into())
                                    .child(count),
                            )
                            .child(reset),
                    )
                    .child(
                        widgets::settings_secondary(theme, scale)
                            .mt(theme.px(5., scale))
                            .child("모드를 클릭해 치명 / 주의 / 무해로 바꿀 수 있습니다"),
                    );

                let query = self.map_mod_query.as_str();
                static SEARCH_FIELDS: std::sync::LazyLock<Vec<Vec<String>>> =
                    std::sync::LazyLock::new(|| {
                        all_rules()
                            .iter()
                            .map(|rule| {
                                [rule.label, rule.id]
                                    .into_iter()
                                    .chain(rule.patterns.iter().copied())
                                    .map(str::to_lowercase)
                                    .collect()
                            })
                            .collect()
                    });
                let rules = all_rules()
                    .iter()
                    .zip(SEARCH_FIELDS.iter())
                    .filter(|(_, fields)| {
                        query.is_empty() || fields.iter().any(|text| text.contains(query))
                    })
                    .map(|(rule, _)| rule);
                let chip = |rule: &exile_core::map_info::MapModRule| {
                    let id = rule.id;
                    let label = rule.label;
                    let danger = effective_danger(rule, settings);
                    let (badge, text) = match danger {
                        ModDanger::Critical => (status::RISK_CRITICAL, theme::SETTINGS_CRITICAL),
                        ModDanger::Warn => (status::RISK_WARN, theme::SETTINGS_CAUTION),
                        ModDanger::Info => (status::RISK_INFO, theme::SETTINGS_INFO),
                        ModDanger::Safe => (status::RISK_SAFE, theme::SETTINGS_SAFE),
                    };
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap(theme.px(8., scale))
                        .h(theme.px(34., scale))
                        .px(theme.px(10., scale))
                        .bg(theme::SETTINGS_CARD)
                        .rounded(theme.px(theme::RADIUS, scale))
                        .overflow_hidden()
                        .border(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(if danger == rule.default_danger {
                            theme::SETTINGS_CARD_BORDER
                        } else {
                            theme::MUTED_TEXT
                        })
                        .when(ready, |chip| widgets::settings_control_hover(chip, false))
                        .id(id)
                        .debug_selector(move || format!("map-mod-chip-{id}"))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(theme.px(3., scale))
                                .bg(text),
                        )
                        .child(
                            container_query(move |bounds, window, cx| {
                                let theme = cx.global::<Theme>();
                                let text = window.text_style();
                                let run = TextRun {
                                    len: label.len(),
                                    font: text.font(),
                                    color: text.color,
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                };
                                let normal = theme.px(theme::FONT_SIZE, scale);
                                let width = window
                                    .text_system()
                                    .layout_line(label, normal, &[run], None)
                                    .width;
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(if width > bounds.width {
                                        theme.px(13., scale)
                                    } else {
                                        normal
                                    })
                                    .child(label)
                            })
                            .flex_1()
                            .min_w_0()
                            .h(theme.px(19., scale)),
                        )
                        .child(
                            widgets::settings_secondary(theme, scale)
                                .flex_shrink_0()
                                .px(theme.px(7., scale))
                                .py(theme.px(3., scale))
                                .rounded(theme.px(theme::RADIUS, scale))
                                .bg(gpui::Rgba { a: 0.12, ..text })
                                .text_color(text)
                                .debug_selector(move || format!("map-mod-chip-{id}-badge:{badge}"))
                                .child(badge),
                        )
                        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                            if this.any_composing(cx) {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }))
                        .when(ready, |chip| {
                            chip.on_click(cx.listener(move |this, click, _, cx| {
                                if is_left_click(click) && !this.any_composing(cx) {
                                    this.edits.cycle_map_mod_danger(id);
                                    cx.notify();
                                }
                            }))
                        })
                };
                let mut chips = rules.map(chip).peekable();
                let empty = chips.peek().is_none();
                let gap = theme.px(8., scale);
                let list = div()
                    .id("settings-map-mod-list")
                    .debug_selector(|| "settings-map-mod-list".into())
                    // Out of the flow, so the page never grows to fit every rule.
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(gap)
                    .pl(theme.px(14., scale))
                    .pr(theme.px(4., scale) + theme::px(TRACK_WIDTH, scale))
                    .pt(theme.px(9., scale))
                    .pb(theme.px(18., scale))
                    .overflow_y_scroll()
                    .track_scroll(&self.map_mod_scroll)
                    .when(empty, |list| {
                        list.child(
                            widgets::settings_secondary(theme, scale)
                                .debug_selector(|| "settings-map_info-search-empty".into())
                                .child("검색 결과 없음"),
                        )
                    })
                    .children(std::iter::from_fn(|| {
                        let first = chips.next()?;
                        Some(
                            div().flex().flex_shrink_0().gap(gap).child(first).child(
                                chips
                                    .next()
                                    .map(IntoElement::into_any_element)
                                    .unwrap_or_else(|| div().flex_1().min_w_0().into_any_element()),
                            ),
                        )
                    }));
                widgets::settings_card(theme, scale)
                    .debug_selector(|| "settings-map-mod-card".into())
                    .flex_1()
                    // Scroll the page when the window is too short for the font.
                    .min_h(theme.px(260., scale))
                    .child(toolbar)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .child(vertical_scrollbar(
                                &self.map_mod_scroll,
                                "settings-map-mods",
                                scale,
                            )),
                    )
                    .when(!empty, |card| {
                        card.child(
                            widgets::settings_secondary(theme, scale)
                                .flex_shrink_0()
                                .px(theme.px(14., scale))
                                .py(theme.px(4., scale))
                                .border_t(theme::px(theme::BORDER_WIDTH, scale))
                                .border_color(theme::SETTINGS_DIVIDER)
                                .child("스크롤하여 모드 더 보기"),
                        )
                    })
                    .when(!settings.enabled, |group| group.opacity(0.55))
            })
            .children(
                self.edits
                    .pending
                    .errors()
                    .iter()
                    .filter(|error| {
                        matches!(
                            error.key,
                            Some(MapInfoCritical | MapInfoWarn | MapInfoIgnored)
                        )
                    })
                    .map(field_issue),
            )
    }

    fn map_mod_search_field(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        div()
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .debug_selector(|| "settings-map_info-search".into())
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                let target = this.map_mod_search.read(cx).focus_handle(cx);
                if this.defer_input_focus(&target, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .child(self.map_mod_search.clone()),
            )
            .when(self.map_mod_search.read(cx).text().is_empty(), |field| {
                field.child(
                    div()
                        .absolute()
                        .left(widgets::settings_field_inset(theme, scale))
                        .right(widgets::settings_field_inset(theme, scale))
                        .truncate()
                        .text_color(theme::SETTINGS_PLACEHOLDER)
                        .child("모드 검색"),
                )
            })
    }
}
