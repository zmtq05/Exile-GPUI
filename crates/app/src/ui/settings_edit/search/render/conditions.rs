use std::collections::HashSet;

use exile_core::{datapack::AreaEntry, search_strings::Condition};
use gpui::{Div, FontWeight, Stateful, div, prelude::*};

use super::super::super::{super::undo::Deleted, SettingHint};
use super::super::{
    AreaField, ConditionAreas, Edit, MAX_LEVEL, Picker, ReadyState, Reveal, SearchInput,
    SettingsWindow, ordered_areas,
};
use super::{SearchSection, issue_level};
use crate::copy::action;
use crate::session::NoticeLevel;
use crate::ui::theme;
use crate::ui::widgets::{self, ButtonKind, Hinted as _};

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
            ConditionAreas::default()
        } else {
            ordered_areas(self.pack)
        };
        let mut groups: Vec<Div> = when
            .iter()
            .enumerate()
            .take(view.search.level_inputs.len())
            .map(|(group, condition)| {
                let card = self.group(view, ready, &areas, group, condition, window);
                self.column()
                    .gap(self.px(4.))
                    .when(group > 0, |column| {
                        column.child(
                            self.caption("또는", self.theme.colors.muted_text)
                                .pl(self.px(10.))
                                .font_weight(FontWeight::BOLD),
                        )
                    })
                    .child(self.reveal(card, Reveal::Condition(group)))
            })
            .collect();
        let place = ready.selected_list.zip(ready.selected_entry);
        let own = |row: &Deleted| matches!(row, Deleted::SearchCondition { list, entry, .. } if Some((*list, *entry)) == place);
        if let Some((index, undo)) = view.undo_row(own, self.scale, self.cx) {
            groups.insert(
                index.min(groups.len()),
                div()
                    .flex_shrink_0()
                    .child(undo.h(self.px(34.)).pl(self.px(10.)).pr(self.px(2.))),
            );
        }
        let message = if self.composing {
            None
        } else if view
            .search
            .level_inputs
            .iter()
            .flatten()
            .any(SearchInput::invalid_level)
        {
            Some((NoticeLevel::Error, "레벨은 숫자로 입력하세요".to_owned()))
        } else {
            ready
                .open_issue(|issue| issue.condition.is_some())
                .map(|issue| (issue_level(issue), issue.message.clone()))
        };
        self.column()
            .child(
                self.row()
                    .child(widgets::settings_title("조건", self.theme, self.scale))
                    .when(when.iter().all(Condition::is_empty), |row| {
                        row.child(
                            self.caption("항상", self.theme.colors.muted_text)
                                .debug_selector(|| "search-always".into()),
                        )
                    })
                    .child(div().flex().flex_1().min_w_0().children(message.map(
                        |(level, message)| {
                            widgets::settings_field_message(
                                "search-condition-issue",
                                level,
                                message,
                                self.theme,
                                self.scale,
                            )
                            .justify_start()
                            .debug_selector(|| "search-condition-issue".into())
                        },
                    )))
                    .child(
                        self.button(
                            "search-add-condition",
                            self.add_label("조건"),
                            ButtonKind::Normal,
                            true,
                            Edit::AddCondition,
                        )
                        .h(self.px(24.))
                        .px(self.px(7.))
                        .text_size(self.px(theme::TEXT_SUB)),
                    ),
            )
            .children(groups)
    }

    /// 한 묶음. 모두 맞아야 하는 마을, 직전 지역, 레벨을 한 줄에 놓고 좁으면 접는다.
    fn group(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        areas: &ConditionAreas<'_>,
        group: usize,
        condition: &Condition,
        window: &gpui::Window,
    ) -> Div {
        let row = view.search.level_inputs[group][0].entity.entity_id();
        let open = ready.picker.filter(|picker| picker.row == row);
        let part = |field: AreaField, label: &'static str, known: &Areas<'_>| {
            let picker = open.filter(|picker| picker.field == field).map(|picker| {
                self.picker(
                    areas,
                    group,
                    condition,
                    picker,
                    &view.search.picker_scroll,
                    window,
                )
            });
            self.part(label, self.areas(known, group, field, condition, picker))
        };
        let delete = Edit::DeleteCondition(group, row);
        let can_delete = self.button_enabled(true, delete);
        let level = ready
            .open_issue(|issue| issue.condition == Some(group) && !issue.warning)
            .map(issue_level);
        let card = div()
            .flex()
            .items_start()
            .flex_shrink_0()
            .w_full()
            .pl(self.px(10.))
            .pr(self.px(2.))
            .py(self.px(3.))
            .rounded(self.theme.radius(theme::Radius::Control, self.scale))
            .bg(self.theme.colors.settings_chrome)
            .debug_selector(move || format!("search-condition-{group}"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .gap_x(self.px(16.))
                    .gap_y(self.px(2.))
                    .child(part(AreaField::Town, "마을", &areas.towns))
                    .child(part(AreaField::Previous, "직전 지역", &areas.previous))
                    .child(self.part("레벨", self.level_bounds(view, group, condition))),
            )
            .child(self.bind_button(
                widgets::trash_button(can_delete, self.theme, self.scale),
                format!("search-condition-{group}-delete").into(),
                can_delete,
                delete,
            ));
        widgets::level_frame(card, level, self.theme, self.scale)
    }

    fn part(&self, label: &'static str, content: Div) -> Div {
        div()
            .flex()
            .items_start()
            .max_w_full()
            .gap(self.px(6.))
            .child(
                self.caption(label, self.theme.colors.muted_text)
                    .flex()
                    .items_center()
                    .h(self.px(28.)),
            )
            .child(content.min_w_0().min_h(self.px(28.)))
    }

    fn chips(&self) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(self.px(4.))
            .py(self.px(2.))
    }

    fn areas(
        &self,
        areas: &Areas<'_>,
        group: usize,
        field: AreaField,
        condition: &Condition,
        picker: Option<Div>,
    ) -> Div {
        let chosen = field.names(condition);
        let action = Edit::Picker(Some((group, field)));
        let enabled = self.button_enabled(true, action);
        self.chips()
            .children(chosen.iter().enumerate().map(|(index, name)| {
                let known = areas.iter().any(|(_, area)| &area.ko == name);
                self.removable_chip(group, field, index, name, known)
            }))
            .child(widgets::dropdown(
                self.bind_button(
                    widgets::settings_control_content(
                        widgets::icon(widgets::Icon::Plus, self.px(12.)),
                        ButtonKind::Normal.enabled(enabled),
                        self.theme,
                        self.scale,
                    )
                    .h(self.px(24.))
                    .min_w(self.px(26.))
                    .px_0(),
                    format!("search-condition-{group}-{}-add", field.token()).into(),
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
                chip.hover_hint(|_| {
                    SettingHint::Text(widgets::help_text!(
                        "데이터 팩에 없는 지역이라 조건이 맞지 않습니다."
                    ))
                })
            })
    }

    fn picker(
        &self,
        areas: &ConditionAreas<'_>,
        group: usize,
        condition: &Condition,
        picker: Picker,
        scroll: &gpui::ScrollHandle,
        window: &gpui::Window,
    ) -> Div {
        let Picker { field, act, .. } = picker;
        let towns = field == AreaField::Town;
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
        let chosen = field.names(condition);
        let mut seen = HashSet::new();
        let tabs = areas.acts().into_iter().map(|tab| {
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
        let choices = if towns { &areas.towns } else { &areas.previous };
        let chips = choices
            .iter()
            .filter(|(_, area)| (towns || area.act == act) && seen.insert(&area.ko))
            .map(|&(index, area)| {
                self.area_chip(
                    format!("search-area-{}", area.ko),
                    area,
                    area.level.filter(|_| !towns),
                    chosen.contains(&area.ko),
                    Edit::ToggleArea(group, field, index),
                )
                .px(self.px(6.))
            });
        widgets::popup_panel(self.theme, self.scale)
            .p_0()
            .w(width)
            .max_h(max_height)
            .debug_selector(|| "search-area-picker".into())
            .when(!towns, |panel| {
                panel.child(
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
            })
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
                            if compact || towns {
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
        self.row()
            .min_w_0()
            .child(bound(0))
            .child(self.caption("~", self.theme.colors.muted_text))
            .child(bound(1))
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
