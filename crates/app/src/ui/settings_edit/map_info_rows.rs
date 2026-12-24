use crate::ui::settings_window::ButtonPress;
use exile_core::{
    map_info::{ModDanger, build_dependent_rules, cycle_danger, effective_danger, rules},
    settings::{Feature, SettingKey::*},
};
use gpui::{Context, Div, MouseButton, SharedString, TextRun, container_query, div, prelude::*};

use super::{super::SettingsWindow, PresetKind, rows::field_issue};
use crate::copy::status;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, TRACK_WIDTH},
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
        let enabled = self.feature_on(Feature::MapInfo);
        let game = self.edits.pending.game();
        let game_rules = rules(game);
        let presets = self.presets.read(cx);
        let overrides = presets.active_map_mod_overrides();
        let ready = enabled && !self.is_applying(cx) && presets.map_mod_writable();
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(
                widgets::settings_card_rows(
                    [widgets::settings_card_row(theme, scale).child(
                        div().flex().flex_wrap().gap(theme.px(8., scale)).children(
                            super::MAP_THRESHOLDS
                                .iter()
                                .filter(|field| {
                                    game == exile_core::game::Game::Poe1
                                        || field.key != MapInfoMinQuantity
                                })
                                .map(|field| {
                                    let issue = self
                                        .edits
                                        .visible_errors()
                                        .find(|error| error.key == Some(field.key))
                                        .map(|error| field_issue(error, theme, scale));
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap(theme.px(4., scale))
                                        .child(
                                            div()
                                                .flex()
                                                .w_full()
                                                .min_w_0()
                                                .items_center()
                                                .justify_center()
                                                .gap(theme.px(6., scale))
                                                .child(
                                                    widgets::settings_secondary_box(
                                                        self.setting_label(
                                                            field.label,
                                                            Some(THRESHOLD_HELP),
                                                            theme,
                                                            scale,
                                                        ),
                                                        theme,
                                                        scale,
                                                    )
                                                    .flex_shrink_0(),
                                                )
                                                .children(issue),
                                        )
                                        .child(self.number_control(field, enabled, scale, cx))
                                }),
                        ),
                    )],
                    theme,
                    scale,
                )
                .flex_shrink_0(),
            )
            .child(
                widgets::settings_card_rows(
                    [
                        self.key_row(MapInfoRecall, scale, cx),
                        self.toggle_row_enabled(
                            MapInfoRecallHold,
                            MapInfoRecallHold.label(),
                            enabled,
                            scale,
                            cx,
                        ),
                    ],
                    theme,
                    scale,
                )
                .flex_shrink_0(),
            )
            .child(self.preset_card(PresetKind::MapMods, scale, cx))
            .child({
                let customized = game_rules
                    .iter()
                    .filter(|rule| effective_danger(rule, overrides) != rule.default_danger)
                    .count();
                let count: SharedString = format!("변경한 위험도 {customized}개").into();
                let count_label = count.clone();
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
                                widgets::settings_secondary(count, theme, scale)
                                    .flex_shrink_0()
                                    .debug_selector(|| "settings-map_info-override-count".into()),
                            ),
                    )
                    .child(
                        widgets::settings_secondary(
                            "클릭: 위험도 변경 / 우클릭: 기본값",
                            theme,
                            scale,
                        )
                        .mt(theme.px(5., scale)),
                    );

                let query = self.map_mod_query.as_str();
                static SEARCH_FIELDS: std::sync::LazyLock<[Vec<Vec<String>>; 2]> =
                    std::sync::LazyLock::new(|| {
                        exile_core::game::Game::ALL.map(|game| {
                            rules(game)
                                .iter()
                                .map(|rule| {
                                    [rule.label, rule.id]
                                        .into_iter()
                                        .chain(rule.patterns.iter().copied())
                                        .map(str::to_lowercase)
                                        .collect()
                                })
                                .collect()
                        })
                    });
                let search_fields = &SEARCH_FIELDS[exile_core::game::Game::ALL
                    .iter()
                    .position(|&g| g == game)
                    .unwrap_or(0)];
                let pinned: Vec<_> = build_dependent_rules(game).map(|rule| rule.id).collect();
                let matching = game_rules
                    .iter()
                    .zip(search_fields.iter())
                    .filter(|(_, fields)| {
                        query.is_empty()
                            || fields
                                .iter()
                                .any(|text| exile_core::typed_text::contains_composed(text, query))
                    })
                    .map(|(rule, _)| rule);
                // 검색하지 않을 때는 빌드마다 다른 모드를 맨 위에 따로 모은다.
                let sections: Vec<(Option<&'static str>, Vec<_>)> = if query.is_empty() {
                    let (top, rest) = matching.partition(|rule| pinned.contains(&rule.id));
                    vec![(Some("빌드마다 다른 모드"), top), (Some("모든 모드"), rest)]
                } else {
                    vec![(None, matching.collect())]
                };
                let chip = |rule: &exile_core::map_info::MapModRule| {
                    let id = rule.id;
                    let label = rule.label;
                    let danger = effective_danger(rule, overrides);
                    let (badge, text) = match danger {
                        ModDanger::Critical => (status::RISK_CRITICAL, theme::SETTINGS_CRITICAL),
                        ModDanger::Warn => (status::RISK_WARN, theme::SETTINGS_CAUTION),
                        ModDanger::Info => (status::RISK_INFO, theme::SETTINGS_INFO),
                        ModDanger::Safe => (status::RISK_SAFE, theme::SETTINGS_SAFE),
                    };
                    Self::bind_button(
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
                                widgets::settings_secondary(badge, theme, scale)
                                    .flex_shrink_0()
                                    .px(theme.px(7., scale))
                                    .py(theme.px(3., scale))
                                    .rounded(theme.px(theme::RADIUS, scale))
                                    .bg(gpui::Rgba { a: 0.12, ..text })
                                    .text_color(text)
                                    .debug_selector(move || {
                                        format!("map-mod-chip-{id}-badge:{badge}")
                                    }),
                            )
                            .when(ready, |chip| {
                                chip.on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, _, _, cx| {
                                        if this.feature_on(Feature::MapInfo) {
                                            this.edit_preset(PresetKind::MapMods, cx, |model| {
                                                model.set_active_map_mod_danger(id, None)
                                            });
                                        }
                                    }),
                                )
                            }),
                        ready,
                        ButtonPress::Left,
                        cx,
                        move |this, cx| {
                            if !this.feature_on(Feature::MapInfo) {
                                return;
                            }
                            this.edit_preset(PresetKind::MapMods, cx, |model| {
                                model.set_active_map_mod_danger(id, Some(cycle_danger(danger)))
                            });
                        },
                    )
                };
                let empty = sections.iter().all(|(_, rules)| rules.is_empty());
                let gap = theme.px(8., scale);
                let list = div()
                    .id("settings-map-mod-list")
                    .debug_selector(|| "settings-map-mod-list".into())
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(gap)
                    .pl(theme.px(14., scale))
                    .pr(theme.px(4., scale) + theme::px(TRACK_WIDTH, scale))
                    .pt(theme.px(9., scale))
                    .pb(theme.px(18., scale))
                    .when(empty, |list| {
                        list.child(
                            widgets::empty_state("검색 결과 없음", theme, scale)
                                .py_0()
                                .text_left()
                                .text_color(theme::SETTINGS_LABEL)
                                .text_size(theme.px(theme::TEXT_MD, scale))
                                .line_height(theme.px(16., scale))
                                .debug_selector(|| "settings-map_info-search-empty".into()),
                        )
                    })
                    .children(sections.into_iter().flat_map(|(heading, rules)| {
                        let heading = heading.filter(|_| !rules.is_empty()).map(|heading| {
                            widgets::settings_secondary(heading, theme, scale)
                                .flex_shrink_0()
                                .debug_selector(move || {
                                    format!("settings-map-mod-heading:{heading}")
                                })
                                .into_any_element()
                        });
                        let mut chips = rules.into_iter().map(&chip);
                        let rows = std::iter::from_fn(move || {
                            let first = chips.next()?;
                            Some(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .gap(gap)
                                    .child(first)
                                    .child(
                                        chips
                                            .next()
                                            .map(IntoElement::into_any_element)
                                            .unwrap_or_else(|| {
                                                div().flex_1().min_w_0().into_any_element()
                                            }),
                                    )
                                    .into_any_element(),
                            )
                        });
                        heading.into_iter().chain(rows).collect::<Vec<_>>()
                    }));
                widgets::settings_card(theme, scale)
                    .debug_selector(|| "settings-map-mod-card".into())
                    .flex_1()
                    .min_h(theme.px(260., scale))
                    .child(toolbar)
                    .child(
                        widgets::scroll_area(
                            list,
                            &self.map_mod_scroll,
                            "settings-map-mods",
                            scale,
                        )
                        .flex_1(),
                    )
                    .when(!empty, |card| {
                        card.child(
                            widgets::settings_secondary("스크롤하여 모드 더 보기", theme, scale)
                                .flex_shrink_0()
                                .px(theme.px(14., scale))
                                .py(theme.px(4., scale))
                                .border_t(theme::px(theme::BORDER_WIDTH, scale))
                                .border_color(theme::SETTINGS_DIVIDER),
                        )
                    })
            });
        self.feature_page(MapInfoEnabled, body, scale, cx).flex_1()
    }

    fn map_mod_search_field(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        widgets::input_with_placeholder(
            self.map_mod_search.clone(),
            self.map_mod_search
                .read(cx)
                .text()
                .is_empty()
                .then_some("모드 검색"),
            theme,
            scale,
        )
        .flex_initial()
        .debug_selector(|| "settings-map_info-search".into())
    }
}
