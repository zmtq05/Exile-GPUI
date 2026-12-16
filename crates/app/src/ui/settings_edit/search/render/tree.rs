//! The strings tree of the search-strings settings and its row editor.

use crate::copy::{action, status};
use crate::omni::CalibrationNeed;
use exile_core::search_strings::{EntryBody, UNIVERSAL_ID, new_list_id_error};
use gpui::{Div, FontWeight, div, prelude::*};

use super::super::super::reorder::{self, DraggedRow};
use super::super::{Action, Field, ReadyState, RowAction, RowGroup, SettingsWindow};
use super::SearchSection;
use crate::ui::theme::{self};
use crate::ui::widgets::{self, ButtonKind, single_line};

impl SearchSection<'_, '_> {
    pub(super) fn tree(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let issues = ready.draft.issues(Some(self.names));
        let dot = |list: usize, entry: Option<usize>| {
            let matches = |issue: &&exile_core::search_strings::Issue| {
                issue.list == list && entry.is_none_or(|index| issue.entry == Some(index))
            };
            let color = issues
                .iter()
                .filter(matches)
                .map(|issue| issue.warning)
                .min()
                .map(|warning| {
                    if warning {
                        theme::SETTINGS_CAUTION
                    } else {
                        theme::SETTINGS_ERROR
                    }
                });
            color.map(|color| {
                div()
                    .flex_shrink_0()
                    .w(self.px(4.))
                    .h(self.px(4.))
                    .rounded_full()
                    .bg(color)
            })
        };
        let mut rows = self.column().gap_0();
        for (index, list) in ready.draft.lists.iter().enumerate() {
            let selected_list = ready.selected_list == Some(index);
            let collapsed = ready.collapsed.contains(&list.id);
            let selected = selected_list && ready.selected_entry.is_none();
            let calibratable = list.enabled && list.id != UNIVERSAL_ID;
            let calibration_needed =
                calibratable && self.calibration_need(view, &list.id) != CalibrationNeed::Ready;
            let row_group = format!("search-list-{index}-row");
            let dragged = DraggedRow::new(RowGroup::List.token(), index, single_line(&list.name));
            let choice = dragged.measure(
                self.row_choice(
                    format!("search-list-{index}"),
                    self.row()
                        .gap(self.px(3.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .when(!list.enabled, |label| label.text_color(theme::DIM_TEXT))
                                .child(single_line(&list.name)),
                        )
                        .children(dot(index, None))
                        .when(!list.enabled, |row| {
                            row.child(self.caption(status::OFF, theme::DIM_TEXT))
                        })
                        .child(self.caption(list.entries.len().to_string(), theme::DIM_TEXT)),
                    selected,
                    Action::Select(index, None),
                )
                .min_h(self.px(24.))
                .h(self.px(24.)),
            );
            let row = self
                .row()
                .gap_0()
                .h(self.px(28.))
                .child(
                    reorder::grip(
                        dragged,
                        self.movable(RowGroup::List, index),
                        selected,
                        self.theme,
                        self.scale,
                    )
                    .capture_any_mouse_down(
                        self.cx.listener(SettingsWindow::block_composing_press),
                    ),
                )
                .child(
                    self.button(
                        format!("search-list-{index}-collapse"),
                        if collapsed {
                            theme::glyph::COLLAPSED
                        } else {
                            theme::glyph::EXPANDED
                        },
                        ButtonKind::Quiet,
                        true,
                        Action::ToggleCollapsed(index),
                    )
                    .w(self.px(16.))
                    .h(self.px(24.))
                    .px_0(),
                )
                .child(choice)
                .when(calibratable, |row| {
                    row.child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .w(self.px(30.))
                            .h(self.px(22.))
                            .when(calibration_needed && !selected_list, |slot| {
                                slot.child(
                                    div()
                                        .w(self.px(4.))
                                        .h(self.px(4.))
                                        .rounded_full()
                                        .bg(theme::SETTINGS_CAUTION)
                                        .group_hover(row_group.clone(), |style| style.opacity(0.)),
                                )
                            })
                            .child(
                                self.calibration_button(view, list, index, true)
                                    .absolute()
                                    .right_0()
                                    .h(self.px(22.))
                                    .px(self.px(3.))
                                    .text_size(self.px(theme::TEXT_XS))
                                    .when(!selected_list, |button| {
                                        button
                                            .opacity(0.)
                                            .group_hover(row_group, |style| style.opacity(1.))
                                    }),
                            ),
                    )
                });
            rows = rows.child(self.drop_target(row, RowGroup::List, index, true));
            if collapsed {
                continue;
            }
            let group = format!("search-entry-{index}");
            for (entry_index, entry) in list.entries.iter().enumerate() {
                let selected = selected_list && ready.selected_entry == Some(entry_index);
                let badge = match &entry.body {
                    _ if !entry.enabled() => status::OFF.into(),
                    EntryBody::Strings(strings) => strings.len().to_string(),
                    EntryBody::Template { .. } => "숫자".into(),
                };
                let dragged = DraggedRow::new(group.clone(), entry_index, single_line(&entry.name))
                    .suffix(badge.clone());
                let choice = dragged.measure(
                    self.row_choice(
                        if selected_list {
                            format!("search-entry-{entry_index}")
                        } else {
                            format!("search-list-{index}-entry-{entry_index}")
                        },
                        self.row()
                            .gap(self.px(4.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when(!entry.enabled(), |label| {
                                        label.text_color(theme::DIM_TEXT)
                                    })
                                    .child(single_line(&entry.name)),
                            )
                            .children(dot(index, Some(entry_index)))
                            .child(self.caption(badge, theme::DIM_TEXT)),
                        selected,
                        Action::Select(index, Some(entry_index)),
                    )
                    .min_h(self.px(22.))
                    .h(self.px(22.)),
                );
                let row = self
                    .row()
                    .gap_0()
                    .h(self.px(26.))
                    .pl(self.px(14.))
                    .child(
                        reorder::grip(
                            dragged,
                            self.movable(RowGroup::Entry, entry_index),
                            selected,
                            self.theme,
                            self.scale,
                        )
                        .when(selected_list, |grip| {
                            grip.debug_selector(move || {
                                format!("search-entry-{entry_index}-handle")
                            })
                        })
                        .capture_any_mouse_down(
                            self.cx.listener(SettingsWindow::block_composing_press),
                        ),
                    )
                    .child(choice);
                rows = rows.child(reorder::drop_target(
                    row,
                    group.clone(),
                    entry_index,
                    true,
                    self.scale,
                    self.cx,
                    move |this, from, to, window, cx| {
                        this.search_action(Action::MoveEntry(index, from, to), window, cx);
                    },
                ));
            }
        }
        let group = match ready.reorder {
            RowGroup::List => "목록",
            RowGroup::Entry => "항목",
            RowGroup::String => "문자열",
        };
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h_0()
            .w(self.px(184.))
            .max_w(gpui::relative(0.4))
            .min_w_0()
            .rounded(self.px(2.))
            .border(self.px(1.))
            .border_color(theme::LINE)
            .child(
                self.row()
                    .h(self.px(28.))
                    .justify_between()
                    .px(self.px(6.))
                    .border_b(self.px(1.))
                    .border_color(theme::LINE)
                    .child(self.caption("목록 / 항목", theme::MUTED_TEXT))
                    .child(
                        self.button(
                            "search-add-list",
                            format!("{} 목록", theme::glyph::PLUS),
                            ButtonKind::Quiet,
                            true,
                            Action::AddForm(true),
                        )
                        .h(self.px(24.)),
                    ),
            )
            .child(
                self.row().px(self.px(6.)).child(
                    self.button(
                        "search-add-universal-string",
                        format!("{} 범용 문자열", theme::glyph::PLUS),
                        ButtonKind::Primary,
                        !ready.adding_list,
                        Action::AddUniversalString,
                    )
                    .flex_1(),
                ),
            )
            .child(
                self.scroll("search-entries", None, self.lists_scroll, rows)
                    .flex_1(),
            )
            .child(
                self.caption(format!("Alt+↑↓: {group} 순서"), theme::DIM_TEXT)
                    .px(self.px(6.)),
            )
            .child(
                self.row()
                    .flex_wrap()
                    .min_h(self.px(30.))
                    .px(self.px(6.))
                    .gap(self.px(4.))
                    .border_t(self.px(1.))
                    .border_color(theme::LINE)
                    .child(self.button(
                        "search-add-strings",
                        format!("{} 문자열", theme::glyph::PLUS),
                        ButtonKind::Normal,
                        ready.list().is_some(),
                        Action::AddEntry(false),
                    ))
                    .child(self.button(
                        "search-add-template",
                        format!("{} 숫자", theme::glyph::PLUS),
                        ButtonKind::Normal,
                        ready.list().is_some(),
                        Action::AddEntry(true),
                    )),
            )
    }

    pub(super) fn editor(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let panel = self.column().flex_shrink_0();
        if ready.adding_list {
            let error = new_list_id_error(&ready.new_id_text, &ready.draft);
            return panel
                .child(self.caption(
                    if ready.duplicate_list.is_some() {
                        "목록 복제"
                    } else {
                        "새 목록"
                    },
                    theme::MUTED_TEXT,
                ))
                .child(self.labeled_field(view, Field::NewId, "목록 ID", None))
                .when_some(error, |panel, message| {
                    panel.child(
                        self.error(message)
                            .debug_selector(|| "search-new-id-error".into()),
                    )
                })
                .child(self.labeled_field(view, Field::NewName, "목록 이름", None))
                .child(
                    self.row()
                        .justify_end()
                        .child(self.button(
                            "search-add-list-cancel",
                            action::CANCEL,
                            ButtonKind::Quiet,
                            true,
                            Action::AddForm(false),
                        ))
                        .child(self.button(
                            "search-add-list-submit",
                            action::ADD,
                            ButtonKind::Primary,
                            error.is_none() || self.composing,
                            Action::AddList,
                        )),
                );
        }
        let Some((list_index, list)) = ready.selected_list.zip(ready.list()) else {
            return panel;
        };
        if let Some((index, entry)) = ready.selected_entry.zip(ready.entry()) {
            let (kind, copy) = match &entry.body {
                EntryBody::Strings(strings) if strings.len() > 1 => (
                    "문자열 항목",
                    format!("#{} 복사", ready.selected_string.unwrap_or(0) + 1),
                ),
                EntryBody::Strings(_) => ("문자열 항목", "식 복사".into()),
                EntryBody::Template { .. } => ("숫자 항목", "식 복사".into()),
            };
            let copy_enabled = self.button_enabled(
                ready.copy_expression().is_some() || self.composing,
                &Action::CopyExpression,
            );
            let copied = !self.composing && ready.copy_feedback.copied();
            let copy_button = widgets::settings_control(
                "",
                ButtonKind::Normal.enabled(copy_enabled),
                self.theme,
                self.scale,
            )
            .relative()
            // Preserve the original label’s width so acknowledgement does not move nearby controls.
            .child(div().when(copied, |label| label.opacity(0.)).child(copy))
            .when(copied, |button| {
                button.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(theme::POSITIVE_TEXT)
                        .debug_selector(|| "search-copy-expression-copied".into())
                        .child(status::COPIED),
                )
            });
            return panel
                .child(self.caption(
                    format!("{} | {kind}", single_line(&list.name)),
                    theme::MUTED_TEXT,
                ))
                .child(self.field(view, Field::EntryName, None).flex_initial())
                .child(if ready.confirm_delete_entry {
                    self.confirm_delete(
                        "이 항목을 삭제할까요?",
                        Action::ConfirmEntryDelete(false),
                        Action::Entry(RowAction::Delete(index)),
                    )
                } else {
                    self.row()
                        .flex_wrap()
                        .child(self.bind_button(
                            copy_button,
                            "search-copy-expression".into(),
                            copy_enabled,
                            Action::CopyExpression,
                        ))
                        .child(self.button(
                            "search-duplicate-entry",
                            "복제",
                            ButtonKind::Quiet,
                            true,
                            Action::DuplicateEntry,
                        ))
                        .child(div().flex_1())
                        .child(self.button(
                            format!("search-entry-{index}-delete"),
                            "항목 삭제",
                            ButtonKind::Danger,
                            true,
                            Action::ConfirmEntryDelete(true),
                        ))
                })
                .child(match &entry.body {
                    EntryBody::Strings(strings) => self.strings(view, ready, strings),
                    EntryBody::Template { template, n } => self.template(view, ready, template, n),
                })
                .when(list.id != UNIVERSAL_ID, |panel| {
                    self.conditions(panel, view, ready, &entry.when)
                });
        }
        let need = self.calibration_need(view, &list.id);
        let enabled = list.entries.iter().filter(|entry| entry.enabled()).count();
        panel
            .child(
                self.row()
                    .child(
                        self.caption(
                            format!(
                                "목록 | ID {} | 항목 {}개 | {}",
                                list.id,
                                list.entries.len(),
                                self.calibration_label(view, &list.id, need)
                            ),
                            theme::MUTED_TEXT,
                        )
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .debug_selector(move || format!("search-calibration-{need:?}")),
                    )
                    .child(
                        self.bind_button(
                            self.row()
                                .gap(self.px(4.))
                                .cursor_pointer()
                                .child(self.caption(
                                    if list.enabled {
                                        status::ON
                                    } else {
                                        status::OFF
                                    },
                                    theme::MUTED_TEXT,
                                ))
                                .child(widgets::settings_toggle(
                                    list.enabled,
                                    self.theme,
                                    self.scale,
                                )),
                            "search-list-enabled".into(),
                            self.button_enabled(true, &Action::ToggleEnabled),
                            Action::ToggleEnabled,
                        ),
                    ),
            )
            .child(self.field(view, Field::ListName, None).flex_initial())
            .child(if ready.confirm_delete_list {
                self.confirm_delete(
                    "이 목록을 삭제할까요?",
                    Action::ConfirmListDelete(false),
                    Action::List(RowAction::Delete(list_index)),
                )
            } else {
                self.row()
                    .flex_wrap()
                    .child(self.button(
                        "search-add-entry-string",
                        format!("{} 문자열 항목", theme::glyph::PLUS),
                        ButtonKind::Normal,
                        true,
                        Action::AddEntry(false),
                    ))
                    .child(self.button(
                        "search-add-entry-template",
                        format!("{} 숫자 항목", theme::glyph::PLUS),
                        ButtonKind::Normal,
                        true,
                        Action::AddEntry(true),
                    ))
                    .child(self.button(
                        "search-duplicate-list",
                        "목록 복제",
                        ButtonKind::Quiet,
                        true,
                        Action::DuplicateList,
                    ))
                    .child(div().flex_1())
                    .child(self.button(
                        "search-list-delete",
                        "목록 삭제",
                        ButtonKind::Danger,
                        true,
                        Action::ConfirmListDelete(true),
                    ))
            })
            .when(
                list.id != UNIVERSAL_ID && !ready.confirm_delete_list,
                |panel| {
                    panel.child(
                        self.row()
                            .child(self.calibration_button(view, list, list_index, false))
                            .when(list.enabled && need == CalibrationNeed::Ready, |row| {
                                row.child(self.calibration_test_button(view, list_index))
                                    .children(self.calibration_test_caption(view, &list.id))
                            })
                            .when(list.enabled && need != CalibrationNeed::Ready, |row| {
                                row.child(
                                    self.caption(
                                        "게임에서 이 목록의 창을 연 채 [보정]을 누르세요",
                                        theme::MUTED_TEXT,
                                    )
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal(),
                                )
                            }),
                    )
                },
            )
            .child(self.preview(if list.enabled {
                format!(
                    "빠른 검색에서는 ‘{}’ 아래에 켜진 항목 {enabled}개가 이 순서로 나옵니다.",
                    single_line(&list.name)
                )
            } else {
                "끔: 빠른 검색에서 이 목록을 숨깁니다".into()
            }))
    }
}
