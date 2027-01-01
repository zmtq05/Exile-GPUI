use crate::ui::settings_window::ButtonPress;
use exile_core::{
    map_info::{ModDanger, build_dependent_rules, cycle_danger, effective_danger, rules},
    settings::Feature,
};
use gpui::{Context, Div, MouseButton, TextRun, container_query, div, prelude::*};

use super::{
    super::{
        SettingsWindow,
        context_menu::MenuTarget,
        page_hold::{PageHold, below_list},
    },
    PresetKind, SettingsSection,
};
use crate::copy::{action, status};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Disable as _, HintInput, MousePart},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn map_info_controls(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.feature_on(Feature::MapInfo);
        let game = self.game();
        let thresholds = super::MAP_THRESHOLDS
            .iter()
            .filter(|field| super::super::finder_routes::shown_in_game(game, field.key))
            .map(|field| {
                let control = self.number_control(field, enabled, scale, cx);
                self.field_row(field.key, Some(field.label), control, scale, cx)
            });
        let restore = below_list(
            self.page_hold_button(
                PageHold::MapMods,
                action::RESTORE_DEFAULTS,
                "settings-map-mods-defaults",
                enabled
                    && self
                        .active_preset_to_reset(PresetKind::MapMods, cx)
                        .is_some(),
                scale,
                cx,
            ),
        );
        let sections = [
            widgets::settings_key_section("단축키", [self.map_recall_row(scale, cx)], theme, scale),
            widgets::settings_card_section("기준", thresholds, theme, scale),
            self.preset_card(PresetKind::MapMods, self.map_mod_rows(scale, cx), scale, cx),
            restore,
        ];
        self.feature_page(SettingsSection::MapInfo, sections, scale, cx)
    }

    /// 모드 검색과 두 줄로 놓은 모드 목록.
    fn map_mod_rows(&self, scale: f32, cx: &Context<Self>) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let game = self.game();
        let game_rules = rules(game);
        let presets = self.presets.read(cx);
        let overrides = presets.active_map_mod_overrides();
        let ready = self.feature_on(Feature::MapInfo)
            && !self.is_applying(cx)
            && presets.map_mod_writable();
        let changed_dot = || {
            div()
                .flex_shrink_0()
                .size(theme.px(6., scale))
                .rounded_full()
                .bg(theme.colors.muted_text)
        };
        let customized = game_rules
            .iter()
            .filter(|rule| effective_danger(rule, overrides) != rule.default_danger)
            .count();
        let selector = format!("settings-map_info-override-count:변경한 위험도 {customized}개");
        let search = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.px(10., scale))
            .mt(theme.px(8., scale))
            .debug_selector(move || selector)
            .child(self.map_mod_search_field(scale, cx).flex_1())
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .debug_selector(|| "settings-map_info-override-count".into())
                    .child(changed_dot())
                    .child(widgets::settings_secondary_box(
                        div()
                            .flex()
                            .child("변경한 위험도 ")
                            .child(widgets::stable_count(customized, game_rules.len()))
                            .child("개"),
                        theme,
                        scale,
                    )),
            );
        let hint = widgets::input_hint(
            None,
            &[
                (&[HintInput::Mouse(MousePart::Left)], "위험도 바꾸기"),
                (&[HintInput::Mouse(MousePart::Right)], "메뉴에서 고르기"),
            ],
            theme,
            scale,
        )
        .flex_shrink_0()
        .py(theme.px(6., scale));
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
                ModDanger::Critical => (status::RISK_CRITICAL, theme.colors.danger_text),
                ModDanger::Warn => (status::RISK_WARN, theme.colors.warning_text),
                ModDanger::Info => (status::RISK_INFO, theme.colors.info_text),
                ModDanger::Safe => (status::RISK_SAFE, theme.colors.muted_text),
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
                    .h(theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale))
                    .px(theme.px(10., scale))
                    .bg(theme.colors.settings_control)
                    .rounded(theme.radius(theme::Radius::Control, scale))
                    .overflow_hidden()
                    .when(ready, |chip| {
                        widgets::settings_control_hover(chip, false, theme)
                    })
                    .debug_selector(move || format!("map-mod-chip-{id}"))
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
                                    theme.px(theme::TEXT_SUB, scale)
                                } else {
                                    normal
                                })
                                .child(label)
                        })
                        .flex_1()
                        .min_w_0()
                        .h(theme.px(19., scale)),
                    )
                    .children((danger != rule.default_danger).then(changed_dot))
                    .child(
                        widgets::settings_secondary(badge, theme, scale)
                            .flex_shrink_0()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(text)
                            .debug_selector(move || format!("map-mod-chip-{id}-badge:{badge}")),
                    )
                    .when(ready, |chip| {
                        chip.on_mouse_down(
                            MouseButton::Right,
                            Self::menu_on_right_click(MenuTarget::MapMod(id), cx),
                        )
                    }),
                id,
                ready,
                ButtonPress::Action,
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
        let gap = theme.px(4., scale);
        let list = div()
            .debug_selector(|| "settings-map-mod-list".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(gap)
            .when(empty, |list| {
                list.child(
                    widgets::empty_state(widgets::empty_label!(status::NO_RESULTS), theme, scale)
                        .py_0()
                        .text_left()
                        .text_color(theme.colors.muted_text)
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(theme.px(16., scale))
                        .debug_selector(|| "settings-map_info-search-empty".into()),
                )
            })
            .children(sections.into_iter().flat_map(|(heading, rules)| {
                let heading = heading.filter(|_| !rules.is_empty()).map(|heading| {
                    widgets::settings_secondary(heading, theme, scale)
                        .flex_shrink_0()
                        .debug_selector(move || format!("settings-map-mod-heading:{heading}"))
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
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .px(theme.px(10., scale))
                                            .into_any_element()
                                    }),
                            )
                            .into_any_element(),
                    )
                });
                heading.into_iter().chain(rows)
            }));
        let grid = div().flex().flex_col().child(hint).child(list);
        [search, div().flex_shrink_0().child(grid.disabled(!ready))]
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
