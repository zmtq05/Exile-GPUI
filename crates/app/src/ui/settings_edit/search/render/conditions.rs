use std::collections::HashSet;

use exile_core::{datapack::AreaEntry, search_strings::Condition};
use gpui::{Div, FontWeight, Stateful, div, prelude::*};

use super::super::super::{super::page_hold::PageHold, SettingHint};
use super::super::{
    AreaField, Edit, MAX_LEVEL, ReadyState, SearchInput, SettingsWindow, actions::picker_acts,
    ordered_areas,
};
use super::SearchSection;
use crate::copy::action;
use crate::ui::theme::{self};
use crate::ui::widgets::{self, ButtonKind};

const LABEL_WIDTH: f32 = 56.;

type Areas<'a> = [(usize, &'a AreaEntry)];

impl SearchSection<'_, '_> {
    pub(super) fn conditions(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        when: &[Condition],
        window: &gpui::Window,
    ) -> Div {
        let areas = if when.is_empty() {
            Vec::new()
        } else {
            ordered_areas(self.names)
        };
        self.column()
            .child(
                self.row()
                    .child(widgets::settings_title("조건", self.theme, self.scale).flex_1())
                    .when(when.is_empty(), |row| {
                        row.child(
                            self.caption("항상", self.theme.colors.muted_text)
                                .debug_selector(|| "search-always".into()),
                        )
                    })
                    .child(self.button(
                        "search-add-condition",
                        self.add_label(action::ADD),
                        ButtonKind::Normal,
                        true,
                        Edit::AddCondition,
                    )),
            )
            .children(when.iter().enumerate().map(|(group, condition)| {
                self.group(view, ready, &areas, group, condition, window)
            }))
    }

    fn group(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        areas: &Areas<'_>,
        group: usize,
        condition: &Condition,
        window: &gpui::Window,
    ) -> Div {
        let empty = !self.composing && condition == &Condition::default();
        let header = self
            .row()
            .mb(self.px(4.))
            .child(
                div()
                    .text_size(self.px(theme::TEXT_SUB))
                    .font_weight(FontWeight::BOLD)
                    .text_color(self.theme.colors.muted_text)
                    .child(format!("조건 묶음 {}", group + 1)),
            )
            .when(empty, |row| {
                row.child(
                    self.caption("조건 없음", self.theme.colors.danger_text)
                        .flex_shrink_0(),
                )
            })
            .child(div().flex().flex_1().min_w_0().when(empty, |slot| {
                slot.child(
                    widgets::settings_field_message(
                        gpui::SharedString::from(format!("search-condition-{group}-empty")),
                        crate::session::NoticeLevel::Error,
                        "마을, 직전 지역, 레벨 중 하나 이상을 정해야 저장할 수 있습니다",
                        self.theme,
                        self.scale,
                    )
                    .justify_start(),
                )
            }))
            .child(view.page_hold_button(
                PageHold::DeleteCondition(group),
                "묶음 삭제",
                format!("search-condition-{group}-delete"),
                self.button_enabled(true, Edit::DeleteCondition(group)),
                self.scale,
                self.cx,
            ));
        let picker = ready
            .picker
            .filter(|picker| {
                view.search
                    .level_inputs
                    .get(group)
                    .is_some_and(|fields| fields[0].entity.entity_id() == picker.row)
            })
            .map(|picker| picker.act);
        let picker = picker.map(|act| {
            self.picker(
                areas,
                group,
                condition,
                act,
                &view.search.picker_scroll,
                window,
            )
        });
        let previous = self.row_with_label(
            "직전 지역",
            !AreaField::Previous.names(condition).is_empty(),
            self.previous_chips(areas, group, condition, picker),
        );
        let body = div()
            .flex()
            .flex_col()
            .child(self.row_with_label(
                "마을",
                !AreaField::Town.names(condition).is_empty(),
                self.town_chips(areas, group, condition),
            ))
            .child(self.connector())
            .child(previous)
            .child(self.connector())
            .child(self.row_with_label(
                "레벨",
                condition.level.is_some(),
                self.level_bounds(view, group, condition),
            ));
        let card = div()
            .flex()
            .flex_col()
            .px(self.px(10.))
            .py(self.px(8.))
            .rounded(self.theme.radius(theme::Radius::Control, self.scale))
            .bg(self.theme.colors.settings_box)
            .debug_selector(move || format!("search-condition-{group}"))
            .child(header)
            .child(body);
        let card = widgets::invalid_frame(card, empty, self.theme, self.scale);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .when(group > 0, |column| column.child(self.or_label()))
            .child(card)
    }

    fn row_with_label(&self, label: &'static str, active: bool, content: Div) -> Div {
        div().flex().flex_col().child(
            div()
                .flex()
                .items_start()
                .gap(self.px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .w(self.px(LABEL_WIDTH))
                        .min_h(self.px(28.))
                        .text_size(self.px(theme::TEXT_SUB))
                        .text_color(if active {
                            self.theme.colors.text
                        } else {
                            self.theme.colors.muted_text
                        })
                        .child(label),
                )
                .child(content.flex_1().min_w_0().min_h(self.px(28.))),
        )
    }

    fn connector(&self) -> Div {
        self.row()
            .h(self.px(16.))
            .text_size(self.px(theme::TEXT_SUB))
            .text_color(self.theme.colors.muted_text)
            .child("그리고")
    }

    fn or_label(&self) -> Div {
        self.row().h(self.px(26.)).justify_center().child(
            self.caption("또는", self.theme.colors.muted_text)
                .font_weight(FontWeight::BOLD),
        )
    }

    fn chips(&self) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(self.px(4.))
            .py(self.px(2.))
    }

    fn town_chips(&self, areas: &Areas<'_>, group: usize, condition: &Condition) -> Div {
        let chosen = AreaField::Town.names(condition);
        let mut seen = HashSet::new();
        let towns: Vec<_> = areas
            .iter()
            .filter(|(_, area)| area.is_town && seen.insert(area.ko.as_str()))
            .collect();
        let unknown = chosen
            .iter()
            .enumerate()
            .filter(|(_, name)| !seen.contains(name.as_str()));
        self.chips()
            .children(towns.into_iter().map(|&(index, area)| {
                self.area_chip(
                    format!("search-condition-{group}-town-{}", area.ko),
                    area,
                    None,
                    chosen.contains(&area.ko),
                    Edit::ToggleArea(group, AreaField::Town, index),
                )
            }))
            .children(unknown.map(|(index, name)| {
                self.removable_chip(group, AreaField::Town, index, name, false)
            }))
    }

    fn previous_chips(
        &self,
        areas: &Areas<'_>,
        group: usize,
        condition: &Condition,
        picker: Option<Div>,
    ) -> Div {
        let chosen = AreaField::Previous.names(condition);
        let action = Edit::Picker(Some(group));
        let enabled = self.button_enabled(true, action);
        self.chips()
            .children(chosen.iter().enumerate().map(|(index, name)| {
                let known = areas.iter().any(|(_, area)| &area.ko == name);
                self.removable_chip(group, AreaField::Previous, index, name, known)
            }))
            .child(widgets::dropdown(
                self.bind_button(
                    widgets::settings_control_content(
                        self.add_label(action::ADD),
                        ButtonKind::Normal.enabled(enabled),
                        self.theme,
                        self.scale,
                    )
                    .h(self.px(theme::CHIP_HEIGHT))
                    .text_size(self.px(theme::TEXT_SUB)),
                    format!("search-condition-{group}-previous-add").into(),
                    enabled,
                    action,
                ),
                picker,
                self.theme,
                self.scale,
            ))
    }

    fn area_chip(
        &self,
        id: String,
        area: &AreaEntry,
        level: Option<u32>,
        selected: bool,
        action: Edit,
    ) -> Stateful<Div> {
        let enabled = self.button_enabled(true, action);
        let chip = widgets::filter_chip(
            area.ko.clone(),
            widgets::ChipState::on(selected),
            enabled,
            widgets::Surface::Settings,
            self.theme,
            self.scale,
        )
        .when_some(level, |chip, level| {
            chip.child(
                widgets::level_label(level, self.theme, self.scale)
                    .text_size(self.px(theme::TEXT_SUB))
                    .text_color(if selected {
                        self.theme.colors.text
                    } else {
                        self.theme.colors.muted_text
                    }),
            )
        });
        self.bind_button(chip, id.into(), enabled, action)
    }

    fn removable_chip(
        &self,
        group: usize,
        field: AreaField,
        index: usize,
        name: &str,
        known: bool,
    ) -> Stateful<Div> {
        let id = format!("search-condition-{group}-{}-{index}", field.token());
        let (background, text) = if known {
            (self.theme.colors.settings_control, self.theme.colors.text)
        } else {
            (self.theme.colors.warning_bg, self.theme.colors.warning_text)
        };
        let action = Edit::RemoveArea(group, field, index);
        let remove = div()
            .flex()
            .items_center()
            .justify_center()
            .w(self.px(20.))
            .h_full()
            .text_color(text)
            .child(widgets::icon(widgets::Icon::Close, self.px(12.)));
        let enabled = self.button_enabled(true, action);
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(self.px(theme::CHIP_HEIGHT))
            .pl(self.px(8.))
            .rounded(self.theme.radius(theme::Radius::Control, self.scale))
            .bg(background)
            .text_size(self.px(theme::TEXT_SUB))
            .text_color(text)
            .child(name.to_owned())
            .child(self.bind_button(
                remove.when(enabled, |remove| {
                    remove
                        .cursor_pointer()
                        .hover(|style| style.text_color(self.theme.colors.text))
                }),
                format!("{id}-remove").into(),
                enabled,
                action,
            ))
            .id(id.clone())
            .debug_selector(move || id)
            .when(!known, |chip| {
                chip.tooltip(|_, cx| {
                    cx.new(|_| {
                        SettingHint::Text("데이터 팩에 없는 지역: 이 이름으로는 맞지 않습니다")
                    })
                    .into()
                })
            })
    }

    fn picker(
        &self,
        areas: &Areas<'_>,
        group: usize,
        condition: &Condition,
        act: u8,
        scroll: &gpui::ScrollHandle,
        window: &gpui::Window,
    ) -> Div {
        let viewport = window.viewport_size();
        let margin = self.px(theme::MENU_EDGE_MARGIN) * 2.;
        let width = self.px(360.).min(viewport.width - margin);
        let max_height = viewport.height - margin;
        let narrow = width < self.px(320.);
        // 막 탭과 두 줄짜리 안내 사이에 지역 한 줄이 온전히 들어갈 자리를 남긴다.
        let tab_rows = if narrow { 2. } else { 1. };
        let compact = max_height
            < self.px((tab_rows + 1.) * theme::CHIP_HEIGHT + 2. * 16. + 6. * 4.)
                + theme::border_width(self.scale) * 4.;
        let wrap_tabs = narrow && !compact;
        let tab_width = if wrap_tabs { 0.2 } else { 0.1 };
        let padding_y = self.px(if compact { 1. } else { 4. });
        let chosen = AreaField::Previous.names(condition);
        let mut seen = HashSet::new();
        let tabs = picker_acts(self.names).into_iter().map(|tab| {
            let selected = tab == act;
            let action = Edit::PickerAct(tab);
            let enabled = self.button_enabled(true, action);
            let label = if compact && narrow {
                tab.to_string()
            } else {
                format!("{tab}막")
            };
            self.bind_button(
                widgets::settings_tab(label, selected, enabled, self.theme, self.scale)
                    .px_0()
                    .when(compact, |tab| tab.h(self.px(22.)))
                    .w(gpui::relative(tab_width)),
                format!("search-area-picker-act-{tab}").into(),
                enabled,
                action,
            )
        });
        let chips = areas
            .iter()
            .filter(|(_, area)| !area.is_town && area.act == act && seen.insert(&area.ko))
            .map(|&(index, area)| {
                self.area_chip(
                    format!("search-area-{}", area.ko),
                    area,
                    area.level,
                    chosen.contains(&area.ko),
                    Edit::ToggleArea(group, AreaField::Previous, index),
                )
                .px(self.px(6.))
            });
        widgets::popup_panel(self.theme, self.scale)
            .p_0()
            .w(width)
            .max_h(max_height)
            .debug_selector(|| "search-area-picker".into())
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .when(wrap_tabs, |tabs| tabs.flex_wrap())
                    .px(self.px(8.))
                    .py(padding_y)
                    .border_b(theme::border_width(self.scale))
                    .border_color(self.theme.colors.line)
                    .children(tabs),
            )
            .child(widgets::scroll_area(
                div()
                    .id("search-area-choices")
                    .debug_selector(|| "search-area-choices".into())
                    .flex()
                    .flex_col()
                    .pr(self.scroll_gutter())
                    .child(
                        self.chips()
                            .flex_shrink_0()
                            .gap(self.px(3.))
                            .px(self.px(8.))
                            .py(padding_y)
                            .children(chips),
                    ),
                scroll,
                "search-area-choices",
                self.scale,
            ))
            .child(
                self.row()
                    .justify_between()
                    .border_t(theme::border_width(self.scale))
                    .border_color(self.theme.colors.line)
                    .py(padding_y)
                    .pl(self.px(8.))
                    .pr(self.px(4.))
                    .child(
                        self.caption(
                            if compact {
                                format!("{}곳 고름", chosen.len())
                            } else {
                                format!("{}곳 고름 | 같은 이름은 함께 선택", chosen.len())
                            },
                            self.theme.colors.muted_text,
                        )
                        .flex_1()
                        .min_w_0()
                        .line_height(self.px(16.))
                        .whitespace_normal(),
                    )
                    .child(
                        self.button(
                            "search-area-picker-close",
                            action::CLOSE,
                            ButtonKind::Quiet,
                            true,
                            Edit::Picker(None),
                        )
                        .h(self.px(22.))
                        .text_size(self.px(theme::TEXT_SUB))
                        .gap(self.px(5.))
                        .child(widgets::key_combo("ESC", self.theme, self.scale)),
                    ),
            )
    }

    fn level_bounds(&self, view: &SettingsWindow, group: usize, condition: &Condition) -> Div {
        let range = condition.level;
        let Some(fields) = view.search.level_inputs.get(group) else {
            return div();
        };
        let inverted = !self.composing
            && range
                .is_some_and(|range| range.min.zip(range.max).is_some_and(|(min, max)| min > max));
        let bound = |bound: usize| {
            let value = range.and_then(|range| [range.min, range.max][bound]);
            let name = ["min", "max"][bound];
            let step = |delta: i8, valid: bool| {
                let action = Edit::StepLevel(group, bound, delta);
                let enabled = self.button_enabled(valid, action);
                self.bind_button(
                    widgets::settings_stepper_button(delta > 0, enabled, self.theme, self.scale),
                    format!(
                        "search-level-{group}-{name}-{}",
                        if delta > 0 { "plus" } else { "minus" }
                    )
                    .into(),
                    enabled,
                    action,
                )
            };
            widgets::number_stepper(
                step(-1, value.is_some_and(|value| value > 1)),
                widgets::settings_stepper_value(self.theme, self.scale)
                    .w(self.px(48.))
                    .child(self.level_input(
                        &fields[bound],
                        format!("search-level-{group}-{name}"),
                        ["최소", "최대"][bound],
                        inverted || !self.composing && fields[bound].invalid_level(),
                    )),
                step(1, value.is_none_or(|value| value < MAX_LEVEL)),
                self.theme,
                self.scale,
            )
        };
        let invalid = fields.iter().any(SearchInput::invalid_level);
        let level_error = if !self.composing && invalid {
            Some(("레벨은 숫자로 입력하세요", true))
        } else if inverted {
            Some(("최소가 최대보다 큽니다", false))
        } else {
            None
        };
        self.row()
            .min_w_0()
            .child(bound(0))
            .child(self.caption("~", self.theme.colors.muted_text))
            .child(bound(1))
            .when_some(level_error, |row, (text, is_invalid)| {
                let error_id = format!("search-level-{group}-error");
                row.child(
                    widgets::settings_field_message(
                        gpui::SharedString::from(error_id.clone()),
                        crate::session::NoticeLevel::Error,
                        text,
                        self.theme,
                        self.scale,
                    )
                    .justify_start()
                    .when(is_invalid, |msg| msg.debug_selector(move || error_id)),
                )
            })
    }

    fn level_input(
        &self,
        field: &SearchInput,
        id: String,
        placeholder: &'static str,
        invalid: bool,
    ) -> Div {
        let input = &field.entity;
        let empty = input.read(self.cx).text().is_empty();
        input
            .read(self.cx)
            .validated(
                widgets::input_with_placeholder(
                    input.clone(),
                    empty.then_some(placeholder),
                    self.theme,
                    self.scale,
                ),
                invalid,
                self.theme,
                self.scale,
            )
            .debug_selector(move || id)
            .when(empty, |field| {
                field.text_size(self.px(theme::TEXT_SUB)).text_center()
            })
            .capture_any_mouse_down(self.cx.listener(SettingsWindow::guard_search_input))
    }
}
