use std::collections::HashSet;

use exile_core::{datapack::AreaEntry, search_strings::Condition};
use gpui::{Div, FontWeight, MouseButton, MouseDownEvent, Stateful, div, prelude::*};

use super::super::super::SettingHint;
use super::super::{
    Action, AreaField, MAX_LEVEL, ReadyState, SearchInput, SettingsWindow, actions::picker_acts,
    ordered_areas,
};
use super::SearchSection;
use crate::copy::action;
use crate::ui::theme::{self};
use crate::ui::widgets::{self, ButtonKind};

const LABEL_WIDTH: f32 = 56.;
const CHIP_HEIGHT: f32 = 24.;

type Areas<'a> = [(usize, &'a AreaEntry)];

impl SearchSection<'_, '_> {
    pub(super) fn conditions(
        &self,
        panel: Div,
        view: &SettingsWindow,
        ready: &ReadyState,
        when: &[Condition],
    ) -> Div {
        let areas = ordered_areas(self.names);
        let summary = if when.is_empty() {
            "조건이 없으면 늘 나옵니다 | 묶음을 추가하면 맞을 때만 나옵니다"
        } else {
            "묶음 하나라도 맞으면 나옵니다 | 묶음 안의 조건은 모두 맞아야 합니다"
        };
        panel
            .child(
                self.column()
                    .gap(self.px(2.))
                    .mt(self.px(6.))
                    .pt(self.px(10.))
                    .border_t(theme::border_width(self.scale))
                    .border_color(theme::LINE)
                    .child(
                        self.row()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(self.px(theme::FONT_SIZE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::TEXT)
                                    .child("표시 조건"),
                            )
                            .when(!when.is_empty(), |row| {
                                row.child(
                                    self.caption(format!("묶음 {}개", when.len()), theme::DIM_TEXT),
                                )
                            }),
                    )
                    .child(
                        widgets::settings_secondary(summary, self.theme, self.scale)
                            .whitespace_normal(),
                    ),
            )
            .children(
                when.iter()
                    .enumerate()
                    .map(|(group, condition)| self.group(view, ready, &areas, group, condition)),
            )
            .child(self.row().child(self.button(
                "search-add-condition",
                format!("{} 조건 묶음 추가", theme::glyph::PLUS),
                ButtonKind::Normal,
                true,
                Action::AddCondition,
            )))
    }

    fn group(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        areas: &Areas<'_>,
        group: usize,
        condition: &Condition,
    ) -> Div {
        let empty = !self.composing && condition == &Condition::default();
        let header = self
            .row()
            .h(self.px(30.))
            .pl(self.px(10.))
            .pr(self.px(4.))
            .border_b(theme::border_width(self.scale))
            .border_color(theme::LINE)
            .child(
                div()
                    .text_size(self.px(theme::TEXT_MD))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::BODY_TEXT)
                    .child(format!("조건 묶음 {}", group + 1)),
            )
            .when(empty, |row| {
                row.child(
                    self.caption("조건 없음", theme::SETTINGS_ERROR)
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
            .child(
                self.button(
                    format!("search-condition-{group}-delete"),
                    "묶음 삭제",
                    ButtonKind::Quiet,
                    true,
                    Action::DeleteCondition(group),
                )
                .h(self.px(22.))
                .text_size(self.px(theme::TEXT_MD)),
            );
        let picker = ready
            .picker
            .filter(|picker| {
                view.search
                    .level_inputs
                    .get(group)
                    .is_some_and(|fields| fields[0].entity.entity_id() == picker.row)
            })
            .map(|picker| picker.act);
        let previous = self
            .row_with_label(
                "직전 지역",
                !AreaField::Previous.names(condition).is_empty(),
                self.previous_chips(areas, group, condition, picker.is_some()),
            )
            .when_some(picker, |row, act| {
                row.child(self.picker(areas, group, condition, act))
                    .on_mouse_down_out(self.cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.button != MouseButton::Left {
                            this.close_search_picker(cx);
                        }
                    }))
                    // 누를 때 닫으면 아래 레벨 버튼이 포인터에서 벗어나 클릭이 취소된다.
                    .on_mouse_up_out(
                        MouseButton::Left,
                        self.cx.listener(|this, _, _, cx| {
                            this.close_search_picker(cx);
                        }),
                    )
            });
        let body = div()
            .flex()
            .flex_col()
            .px(self.px(10.))
            .py(self.px(8.))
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
            .rounded(self.px(theme::RADIUS))
            .border(theme::border_width(self.scale))
            .border_color(if empty {
                theme::DANGER_BORDER
            } else {
                theme::LINE
            })
            .bg(theme::SETTINGS_CHROME)
            .debug_selector(move || format!("search-condition-{group}"))
            .child(header)
            .child(body);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .when(group > 0, |column| column.child(self.or_divider()))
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
                        .text_size(self.px(theme::TEXT_MD))
                        .text_color(if active {
                            theme::TEXT
                        } else {
                            theme::MUTED_TEXT
                        })
                        .child(label),
                )
                .child(content.flex_1().min_w_0().min_h(self.px(28.))),
        )
    }

    fn connector(&self) -> Div {
        self.row()
            .h(self.px(16.))
            .gap(self.px(8.))
            .child(
                div()
                    .w(self.px(LABEL_WIDTH))
                    .text_size(self.px(theme::TEXT_XS))
                    .text_color(theme::DIM_TEXT)
                    .child("그리고"),
            )
            .child(widgets::divider(self.scale).flex_1().opacity(0.5))
    }

    fn or_divider(&self) -> Div {
        let rule = || widgets::divider(self.scale).flex_1();
        self.row()
            .h(self.px(26.))
            .gap(self.px(8.))
            .px(self.px(24.))
            .child(rule())
            .child(
                self.caption("또는", theme::MUTED_TEXT)
                    .font_weight(FontWeight::BOLD),
            )
            .child(rule())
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
                    Action::ToggleArea(group, AreaField::Town, index),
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
        open: bool,
    ) -> Div {
        let chosen = AreaField::Previous.names(condition);
        let add = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(self.px(CHIP_HEIGHT))
            .px(self.px(8.))
            .rounded(self.px(theme::RADIUS))
            .border(theme::border_width(self.scale))
            .text_size(self.px(theme::TEXT_MD))
            .when_else(
                open,
                |chip| {
                    chip.border_color(theme::ACCENT)
                        .text_color(theme::ACCENT_TEXT)
                        .bg(theme::ACCENT_BG)
                },
                |chip| {
                    chip.border_dashed()
                        .border_color(theme::LINE_STRONG)
                        .text_color(theme::MUTED_TEXT)
                },
            )
            .child(format!("{} 추가", theme::glyph::PLUS));
        let action = Action::Picker(Some(group));
        let enabled = self.button_enabled(true, &action);
        self.chips()
            .children(chosen.iter().enumerate().map(|(index, name)| {
                let known = areas.iter().any(|(_, area)| &area.ko == name);
                self.removable_chip(group, AreaField::Previous, index, name, known)
            }))
            .child(self.bind_button(
                add.when(enabled, |chip| {
                    widgets::settings_control_hover(chip, open).text_color(if open {
                        theme::ACCENT_TEXT
                    } else {
                        theme::BODY_TEXT
                    })
                }),
                format!("search-condition-{group}-previous-add").into(),
                enabled,
                action,
            ))
    }

    fn area_chip(
        &self,
        id: String,
        area: &AreaEntry,
        level: Option<u32>,
        selected: bool,
        action: Action,
    ) -> Stateful<Div> {
        let enabled = self.button_enabled(true, &action);
        let chip = widgets::settings_gem_choice(
            area.ko.clone(),
            selected,
            enabled,
            self.theme,
            self.scale,
        )
        .h(self.px(CHIP_HEIGHT))
        .gap(self.px(5.))
        .text_size(self.px(theme::TEXT_MD))
        .when_some(level, |chip, level| {
            chip.child(
                widgets::level_label(level, self.theme, self.scale)
                    .text_size(self.px(theme::TEXT_XS))
                    .text_color(if selected {
                        theme::BODY_TEXT
                    } else {
                        theme::DIM_TEXT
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
        let (border, background, text) = if known {
            (theme::LINE_STRONG, theme::FILL_STRONG, theme::TEXT)
        } else {
            (
                theme::WARNING_BORDER,
                theme::WARNING_BG,
                theme::WARNING_TEXT,
            )
        };
        let action = Action::RemoveArea(group, field, index);
        let remove = div()
            .flex()
            .items_center()
            .justify_center()
            .w(self.px(20.))
            .h_full()
            .text_color(text)
            .child(theme::glyph::CLOSE);
        let enabled = self.button_enabled(true, &action);
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(self.px(CHIP_HEIGHT))
            .pl(self.px(8.))
            .rounded(self.px(theme::RADIUS))
            .border(theme::border_width(self.scale))
            .border_color(border)
            .bg(background)
            .text_size(self.px(theme::TEXT_MD))
            .text_color(text)
            .child(name.to_owned())
            .child(self.bind_button(
                remove.when(enabled, |remove| {
                    remove
                        .cursor_pointer()
                        .hover(|style| style.text_color(theme::BONE))
                }),
                format!("{id}-remove").into(),
                enabled,
                action,
            ))
            .id(id.clone())
            .debug_selector(move || id.clone())
            .when(!known, |chip| {
                chip.tooltip(|_, cx| {
                    cx.new(|_| SettingHint("데이터 팩에 없는 지역: 이 이름으로는 맞지 않습니다"))
                        .into()
                })
            })
    }

    fn picker(&self, areas: &Areas<'_>, group: usize, condition: &Condition, act: u8) -> Div {
        let chosen = AreaField::Previous.names(condition);
        let mut seen = HashSet::new();
        let tabs = picker_acts(self.names).into_iter().map(|tab| {
            let selected = tab == act;
            let action = Action::PickerAct(tab);
            let enabled = self.button_enabled(true, &action);
            let label = div()
                .flex()
                .items_center()
                .h(self.px(30.))
                .px(self.px(8.))
                .border_b(theme::px(2., self.scale))
                .border_color(if selected {
                    theme::ACCENT
                } else {
                    gpui::transparent_black().into()
                })
                .text_size(self.px(theme::TEXT_MD))
                .text_color(theme::MUTED_TEXT)
                .when(selected, widgets::selected_label)
                .when(enabled && !selected, |tab| {
                    tab.cursor_pointer()
                        .hover(|style| style.text_color(theme::BONE))
                })
                .child(format!("{tab}막"));
            self.bind_button(
                label,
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
                    Action::ToggleArea(group, AreaField::Previous, index),
                )
                .px(self.px(6.))
            });
        div()
            .flex()
            .flex_col()
            .mt(self.px(6.))
            .rounded(self.px(theme::RADIUS))
            .border(theme::border_width(self.scale))
            .border_color(theme::LINE_STRONG)
            .bg(theme::SETTINGS_INSET)
            .debug_selector(|| "search-area-picker".into())
            .child(
                div()
                    .flex()
                    .items_end()
                    .pl(self.px(4.))
                    .pr(self.px(4.))
                    .border_b(theme::border_width(self.scale))
                    .border_color(theme::LINE)
                    .child(div().flex().flex_wrap().flex_1().min_w_0().children(tabs))
                    .child(
                        self.button(
                            "search-area-picker-close",
                            action::CLOSE,
                            ButtonKind::Quiet,
                            true,
                            Action::Picker(None),
                        )
                        .h(self.px(22.))
                        .mb(self.px(4.))
                        .text_size(self.px(theme::TEXT_MD)),
                    ),
            )
            .child(self.chips().gap(self.px(3.)).p(self.px(8.)).children(chips))
            .child(
                self.caption(
                    format!(
                        "{}곳 고름 | 같은 이름은 어느 막에서나 함께 켜짐 | Esc로 닫기",
                        chosen.len()
                    ),
                    theme::DIM_TEXT,
                )
                .whitespace_normal()
                .px(self.px(8.))
                .pb(self.px(6.)),
            )
    }

    fn level_bounds(&self, view: &SettingsWindow, group: usize, condition: &Condition) -> Div {
        let range = condition.level;
        let Some(fields) = view.search.level_inputs.get(group) else {
            return div();
        };
        let bound = |bound: usize| {
            let value = range.and_then(|range| [range.min, range.max][bound]);
            let name = ["min", "max"][bound];
            let step = |delta: i8, valid: bool| {
                let action = Action::StepLevel(group, bound, delta);
                let enabled = self.button_enabled(valid, &action);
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
                    )),
                step(1, value.is_none_or(|value| value < MAX_LEVEL)),
                self.theme,
                self.scale,
            )
        };
        let inverted =
            range.is_some_and(|range| range.min.zip(range.max).is_some_and(|(min, max)| min > max));
        let invalid = fields.iter().any(SearchInput::invalid_level);
        let level_error = if !self.composing && invalid {
            Some(("레벨은 숫자로 입력하세요", true))
        } else if !self.composing && inverted {
            Some(("최소가 최대보다 큽니다", false))
        } else {
            None
        };
        self.row()
            .min_w_0()
            .child(bound(0))
            .child(self.caption("~", theme::MUTED_TEXT))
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
                    .when(is_invalid, |msg| {
                        msg.debug_selector(move || error_id.clone())
                    }),
                )
            })
    }

    fn level_input(&self, field: &SearchInput, id: String, placeholder: &'static str) -> Div {
        let input = &field.entity;
        let empty = input.read(self.cx).text().is_empty();
        widgets::input_with_placeholder(
            input.clone(),
            empty.then_some(placeholder),
            self.theme,
            self.scale,
        )
        .debug_selector(move || id.clone())
        .when(empty, |field| {
            field.text_size(self.px(theme::TEXT_MD)).text_center()
        })
        .capture_any_mouse_down(self.cx.listener(SettingsWindow::guard_search_input))
    }
}
