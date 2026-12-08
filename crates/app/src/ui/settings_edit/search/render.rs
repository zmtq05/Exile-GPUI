use crate::omni::CalibrationNeed;
use exile_core::search_strings::{
    EntryBody, MAX_STRING_CHARS, NumberRange, UNIVERSAL_ID, new_list_id_error,
};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, FontWeight, ScrollHandle, SharedString, Stateful,
    div, prelude::*,
};

use super::super::{
    SettingHint,
    reorder::{self, DraggedRow},
};
use super::{
    Action, Field, LoadState, ReadyState, RowAction, RowGroup, SearchStatus, SettingsWindow,
};
use crate::ui::{
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    text_input::COPY_ERROR,
    theme::{self, ButtonKind, Theme},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn search_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let ui = self.search_ui(scale, cx);
        let content = ui
            .column()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .debug_selector(|| "search-editor".into());
        match &self.search.state {
            LoadState::Loading if ui.saving => content.child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .debug_selector(|| "search-saving".into())
                    .child("저장 중…"),
            ),
            LoadState::Idle | LoadState::Loading => content.child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child("검색 목록 읽는 중…"),
            ),
            LoadState::Broken { message } => content
                .child(
                    ui.error(message.clone())
                        .debug_selector(|| "search-broken".into()),
                )
                .child(ui.row().child(ui.button(
                    "search-reload",
                    "다시 읽기",
                    ButtonKind::Normal,
                    true,
                    Action::Reload,
                ))),
            LoadState::Ready(ready) => content
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(ui.px(12.))
                        .child(ui.tree(self, ready))
                        .child(
                            ui.scroll(
                                "search-entry-editor",
                                None,
                                ui.editor_scroll,
                                ui.column().child(ui.editor(self, ready)),
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .child(ui.notices(ready)),
        }
    }
    pub(in crate::ui::settings_window) fn search_footer(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let LoadState::Ready(ready) = &self.search.state else {
            return None;
        };
        Some(
            self.search_ui(scale, cx)
                .footer(ready, self.edits.is_saving()),
        )
    }

    fn search_ui<'a, 'app>(
        &'a self,
        scale: f32,
        cx: &'a Context<'app, Self>,
    ) -> SearchSection<'a, 'app> {
        SearchSection {
            theme: cx.global::<Theme>(),
            scale,
            cx,
            lists_scroll: &self.search.lists_scroll,
            editor_scroll: &self.search.editor_scroll,
            issues_scroll: &self.search.issues_scroll,
            saving: self.search_saving(cx),
            blocked: self.search_blocked(cx),
            invalid_number: self.search.has_number_parse_error(),
        }
    }
}

struct SearchSection<'a, 'a_app> {
    theme: &'a Theme,
    scale: f32,
    cx: &'a Context<'a_app, SettingsWindow>,
    lists_scroll: &'a ScrollHandle,
    editor_scroll: &'a ScrollHandle,
    issues_scroll: &'a ScrollHandle,
    saving: bool,
    blocked: bool,
    invalid_number: bool,
}

impl SearchSection<'_, '_> {
    fn px(&self, size: f32) -> gpui::Pixels {
        self.theme.px(size, self.scale)
    }

    fn row(&self) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(self.theme.px(theme::SETTINGS_GAP, self.scale))
    }

    fn column(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(self.theme.px(theme::SETTINGS_GAP, self.scale))
    }

    fn scroll(
        &self,
        id: &'static str,
        height: Option<f32>,
        handle: &ScrollHandle,
        content: Div,
    ) -> Div {
        let viewport = content
            .min_h_0()
            .when_some(height, |view, height| view.max_h(self.px(height)))
            .when(height.is_none(), |view| view.flex_1())
            .p(self.theme.px(4., self.scale))
            .pr(self.theme.px(4., self.scale) + theme::px(TRACK_WIDTH, self.scale))
            .id(id)
            .debug_selector(move || id.into())
            .overflow_y_scroll()
            .track_scroll(handle)
            .drag_over::<DraggedRow>(reorder::auto_scroll(handle, self.theme.px(24., self.scale)));
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .when(height.is_some(), |view| view.flex_shrink_0())
            .relative()
            .child(viewport)
            .child(vertical_scrollbar(handle, id, self.scale))
    }

    fn error(&self, text: impl Into<SharedString>) -> Div {
        theme::settings_notice(false, self.theme, self.scale).child(text.into())
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        kind: ButtonKind,
        valid: bool,
        action: Action,
    ) -> Stateful<Div> {
        let enabled = self.button_enabled(valid, &action);
        self.bind_button(
            theme::settings_control(label, kind.enabled(enabled), self.theme, self.scale),
            id.into(),
            enabled,
            action,
        )
    }

    fn button_enabled(&self, valid: bool, action: &Action) -> bool {
        valid && !self.blocked && !(self.invalid_number && action.needs_valid_number())
    }

    fn bind_button(
        &self,
        button: Div,
        id: SharedString,
        enabled: bool,
        action: Action,
    ) -> Stateful<Div> {
        let copy_expression = matches!(action, Action::CopyExpression);
        let keep_focus = matches!(
            action,
            Action::CopyExpression
                | Action::ToggleCollapsed(_)
                | Action::AddString
                | Action::String(RowAction::Select(_))
                | Action::AddEntry(_)
                | Action::DuplicateEntry
                | Action::Entry(RowAction::Move(..))
        );
        button
            .id(id.clone())
            .debug_selector(move || {
                if copy_expression && !enabled {
                    "search-copy-expression-disabled".into()
                } else {
                    id.to_string()
                }
            })
            .capture_any_mouse_down(self.cx.listener(move |this, _, window, cx| {
                // The native composition can start before GPUI redraws this button.
                let blocked = this.search_blocked(cx)
                    || (action.needs_valid_number() && this.search.has_number_parse_error());
                // The settings root would otherwise take focus on mouse down.
                if blocked || keep_focus {
                    window.prevent_default();
                }
                if blocked {
                    cx.stop_propagation();
                }
            }))
            .when(enabled, |button| {
                button.on_click(self.cx.listener(move |this, event, window, cx| {
                    let activate = match event {
                        ClickEvent::Mouse(_) => is_left_click(event),
                        ClickEvent::Keyboard(_) => true,
                        ClickEvent::Touch(_) => !copy_expression,
                    };
                    if activate {
                        this.search_action(action, window, cx);
                    }
                }))
            })
    }

    fn field(&self, view: &SettingsWindow, key: Field, placeholder: Option<&'static str>) -> Div {
        let id = key.id();
        let field = &view.search.inputs[key as usize];
        self.input(
            field,
            id.into(),
            placeholder,
            matches!(key, Field::ListName | Field::EntryName),
        )
    }

    fn input(
        &self,
        field: &super::SearchInput,
        id: String,
        placeholder: Option<&'static str>,
        title: bool,
    ) -> Div {
        if let Some(value) = &field.read_only {
            if id.starts_with("search-string-input-") {
                return theme::settings_field(self.theme, self.scale)
                    .flex_1()
                    .min_w_0()
                    .border_dashed()
                    .debug_selector(move || format!("{id}-read-only"))
                    .child(
                        div()
                            .truncate()
                            .text_size(self.px(11.))
                            .text_color(theme::MUTED_TEXT)
                            .child("제어 문자 포함 · 파일에서 직접 편집하세요"),
                    );
            }
            return self
                .column()
                .flex_1()
                .min_w_0()
                .debug_selector(move || format!("{id}-read-only"))
                .child(
                    theme::settings_field(self.theme, self.scale)
                        .border_dashed()
                        .text_color(theme::MUTED_TEXT)
                        .child(div().truncate().child(value.escape_debug().to_string())),
                )
                .child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child("줄바꿈·탭 등 제어 문자가 들어 있어 파일에서 직접 편집해야 합니다"),
                );
        }
        let input = &field.entity;
        let text = input.read(self.cx).text();
        let target = input.read(self.cx).focus_handle(self.cx);
        div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .debug_selector(move || id.clone())
            .when(title, |field| {
                field.font_family(theme::TITLE_FONT).text_size(self.px(18.))
            })
            .capture_any_mouse_down(self.cx.listener(move |this, _, window, cx| {
                if this.search_saving(cx) || this.defer_input_focus(&target, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(div().flex().flex_1().min_w_0().child(input.clone()))
            .when_some(placeholder.filter(|_| text.is_empty()), |field, hint| {
                field.child(
                    div()
                        .absolute()
                        .left(theme::settings_field_inset(self.theme, self.scale))
                        .right(theme::settings_field_inset(self.theme, self.scale))
                        .truncate()
                        .text_color(theme::SETTINGS_PLACEHOLDER)
                        .child(hint),
                )
            })
    }

    fn labeled_field(
        &self,
        view: &SettingsWindow,
        key: Field,
        label: &'static str,
        placeholder: Option<&'static str>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .w_full()
            .gap(self.theme.px(3., self.scale))
            .child(theme::settings_secondary(self.theme, self.scale).child(label))
            .child(self.field(view, key, placeholder))
    }

    fn row_choice(
        &self,
        id: String,
        content: Div,
        selected: bool,
        action: Action,
    ) -> Stateful<Div> {
        let enabled = self.button_enabled(true, &action);
        let row = theme::settings_choice(selected, self.theme, self.scale)
            .when(enabled, |row| theme::settings_control_hover(row, selected))
            .text_color(if !enabled {
                theme::SETTINGS_DISABLED_TEXT
            } else if selected {
                theme::BONE
            } else {
                theme::BODY_TEXT
            })
            .border_color(if selected {
                theme::ACCENT
            } else {
                gpui::transparent_black().into()
            })
            .px(self.theme.px(4., self.scale))
            .flex_1()
            .min_w_0()
            .child(content.w_full());
        self.bind_button(row, id.into(), enabled, action)
    }

    fn movable(&self, group: RowGroup, index: usize) -> bool {
        self.button_enabled(true, &group.wrap(RowAction::Move(index, index)))
    }

    fn drop_target(&self, row: Div, group: RowGroup, index: usize, vertical: bool) -> Div {
        reorder::drop_target(
            row,
            group.token(),
            index,
            vertical,
            self.scale,
            self.cx,
            move |this, from, to, window, cx| {
                this.search_action(group.wrap(RowAction::Move(from, to)), window, cx);
            },
        )
    }

    fn tree(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let issues = ready.draft.issues();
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
                            row.child(self.caption("끔", theme::DIM_TEXT))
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
                        if collapsed { "▸" } else { "▾" },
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
                                    .text_size(self.px(10.))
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
                    _ if !entry.enabled() => "끔".into(),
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
                    .child(self.caption("목록 · 항목", theme::MUTED_TEXT))
                    .child(
                        self.button(
                            "search-add-list",
                            "+ 목록",
                            ButtonKind::Quiet,
                            true,
                            Action::AddForm(true),
                        )
                        .h(self.px(24.)),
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
                    .h(self.px(30.))
                    .px(self.px(6.))
                    .gap(self.px(4.))
                    .border_t(self.px(1.))
                    .border_color(theme::LINE)
                    .child(self.button(
                        "search-add-strings",
                        "+ 문자열",
                        ButtonKind::Normal,
                        ready.list().is_some(),
                        Action::AddEntry(false),
                    ))
                    .child(self.button(
                        "search-add-template",
                        "+ 숫자",
                        ButtonKind::Normal,
                        ready.list().is_some(),
                        Action::AddEntry(true),
                    )),
            )
    }

    fn editor(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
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
                            "취소",
                            ButtonKind::Quiet,
                            true,
                            Action::AddForm(false),
                        ))
                        .child(self.button(
                            "search-add-list-submit",
                            "추가",
                            ButtonKind::Primary,
                            error.is_none(),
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
            return panel
                .child(self.caption(
                    format!("{} · {kind}", single_line(&list.name)),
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
                        .child(self.button(
                            "search-copy-expression",
                            copy,
                            ButtonKind::Normal,
                            ready.copy_expression().is_some(),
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
                                "목록 · ID {} · 항목 {}개 · {}",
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
                                    if list.enabled { "켜짐" } else { "꺼짐" },
                                    theme::MUTED_TEXT,
                                ))
                                .child(theme::settings_toggle(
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
                        "+ 문자열 항목",
                        ButtonKind::Normal,
                        true,
                        Action::AddEntry(false),
                    ))
                    .child(self.button(
                        "search-add-entry-template",
                        "+ 숫자 항목",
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
                "꺼짐 · 빠른 검색에서 이 목록을 숨깁니다".into()
            }))
    }

    fn calibration_need(&self, view: &SettingsWindow, id: &str) -> CalibrationNeed {
        view.search
            .calibration
            .get(id)
            .map_or(CalibrationNeed::NotCalibrated, |(need, _)| *need)
    }

    fn calibration_label(&self, view: &SettingsWindow, id: &str, need: CalibrationNeed) -> String {
        if id == UNIVERSAL_ID {
            return "자동 감지 안 함".into();
        }
        match need {
            CalibrationNeed::Ready => {
                match view.search.calibration.get(id).and_then(|(_, size)| *size) {
                    Some((width, height)) => format!("보정됨 · {width}×{height}"),
                    None => "보정됨".into(),
                }
            }
            CalibrationNeed::NotCalibrated => "보정 필요".into(),
            CalibrationNeed::ContextMismatch => "해상도가 바뀌어 다시 보정 필요".into(),
            CalibrationNeed::FileMissing => "보정 파일 없음".into(),
        }
    }

    fn calibration_button(
        &self,
        view: &SettingsWindow,
        list: &exile_core::search_strings::List,
        index: usize,
        compact: bool,
    ) -> Stateful<Div> {
        let ready = self.calibration_need(view, &list.id) == CalibrationNeed::Ready;
        let saved = list.enabled && view.search.calibration.contains_key(&list.id);
        let connected = view.search.game_connected;
        let keyboard_ready = view.search.calibration_hook_ready;
        let unavailable = match (connected, keyboard_ready, saved) {
            (false, _, _) => Some("게임 연결 필요"),
            (_, false, _) => Some("키 입력 감시를 쓸 수 없음"),
            (_, _, false) => Some("저장 후 보정"),
            _ => None,
        };
        let label = if compact {
            "보정"
        } else {
            unavailable.unwrap_or(if ready { "다시 보정" } else { "보정" })
        };
        self.button(
            if compact {
                format!("search-calibrate-{index}")
            } else {
                "search-calibrate-editor".into()
            },
            label,
            if ready {
                ButtonKind::Quiet
            } else {
                ButtonKind::Normal
            },
            unavailable.is_none(),
            Action::Calibrate(index),
        )
        .when_some(unavailable.filter(|_| compact), |button, reason| {
            button.tooltip(move |_, cx| cx.new(|_| SettingHint(reason)).into())
        })
    }

    fn confirm_delete(&self, label: &'static str, cancel: Action, confirm: Action) -> Div {
        self.row()
            .child(self.caption(label, theme::SETTINGS_ERROR))
            .child(div().flex_1())
            .child(self.button(
                "search-cancel-list-delete",
                "취소",
                ButtonKind::Quiet,
                true,
                cancel,
            ))
            .child(self.button(
                "search-confirm-list-delete",
                "삭제 확인",
                ButtonKind::DangerConfirm,
                true,
                confirm,
            ))
    }

    fn preview(&self, text: String) -> Div {
        self.caption(text, theme::MUTED_TEXT)
            .whitespace_normal()
            .border_l(self.px(2.))
            .border_color(theme::LINE)
            .pl(self.px(8.))
    }

    fn caption(&self, text: impl Into<SharedString>, color: gpui::Rgba) -> Div {
        div()
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_size(self.theme.px(11., self.scale))
            .text_color(color)
            .child(text.into())
    }

    fn strings(&self, view: &SettingsWindow, ready: &ReadyState, strings: &[String]) -> Div {
        let rows = self
            .column()
            .gap_0()
            .border(self.px(1.))
            .border_color(theme::LINE)
            .rounded(self.px(2.))
            .debug_selector(|| "search-strings".into())
            .children(
                strings
                    .iter()
                    .zip(&view.search.string_inputs)
                    .enumerate()
                    .map(|(index, (value, field))| {
                        let number = format!("#{}", index + 1);
                        let len = value.chars().count();
                        let active = view.rendered_text_input.as_ref() == Some(&field.entity);
                        let dragged =
                            DraggedRow::new(RowGroup::String.token(), index, single_line(value))
                                .prefix(number.clone())
                                .suffix(format!("{len}/{MAX_STRING_CHARS}"));
                        let row = self
                            .row()
                            .h(self.px(30.))
                            .gap(self.px(4.))
                            .border_l(self.px(2.))
                            .border_color(if active {
                                theme::ACCENT.into()
                            } else {
                                gpui::transparent_black()
                            })
                            .child(
                                reorder::grip(
                                    dragged.clone(),
                                    self.movable(RowGroup::String, index),
                                    active,
                                    self.theme,
                                    self.scale,
                                )
                                .capture_any_mouse_down(
                                    self.cx.listener(SettingsWindow::block_composing_press),
                                ),
                            )
                            .child(
                                self.button(
                                    format!("search-string-{index}"),
                                    number,
                                    ButtonKind::Quiet,
                                    true,
                                    Action::String(RowAction::Select(index)),
                                )
                                .px_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .when(
                                        ready.selected_string == Some(index)
                                            && field.read_only.is_none(),
                                        |input| input.debug_selector(|| "search-value".into()),
                                    )
                                    .child(
                                        self.input(
                                            field,
                                            format!("search-string-input-{index}"),
                                            (strings.len() == 1)
                                                .then_some("비워 두면 이 항목은 꺼집니다"),
                                            false,
                                        ),
                                    ),
                            )
                            .child(self.caption(
                                format!("{len}/{MAX_STRING_CHARS}"),
                                if len > MAX_STRING_CHARS {
                                    theme::SETTINGS_ERROR
                                } else {
                                    theme::DIM_TEXT
                                },
                            ))
                            .child(
                                self.button(
                                    format!("search-string-{index}-delete"),
                                    "✕",
                                    ButtonKind::Quiet,
                                    strings.len() > 1,
                                    Action::String(RowAction::Delete(index)),
                                )
                                .w(self.px(22.))
                                .px_0(),
                            );
                        let row = dragged.measure(row);
                        self.drop_target(div().child(row), RowGroup::String, index, true)
                    }),
            )
            .child(self.button(
                "search-add-string",
                "+ 문자열 추가",
                ButtonKind::Quiet,
                true,
                Action::AddString,
            ));
        let preview = if matches!(strings, [value] if value.is_empty()) {
            "꺼짐 · 문자열을 입력하면 빠른 검색에 나옵니다".to_owned()
        } else {
            let order = (1..=strings.len())
                .map(|index| format!("#{index}"))
                .collect::<Vec<_>>()
                .join(" → ");
            format!("붙여넣기 순서 {order} · 휠로 이동, 양끝에서 멈춤")
        };
        self.column()
            .child(
                self.row()
                    .justify_between()
                    .child(self.caption(format!("문자열 {}", strings.len()), theme::MUTED_TEXT))
                    .child(self.caption("한 줄 최대 250자", theme::DIM_TEXT)),
            )
            .child(rows)
            .child(self.preview(preview))
    }

    fn template(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        template: &str,
        n: &NumberRange,
    ) -> Div {
        let valid_placeholder = template.matches("{n}").count() == 1;
        self.column()
            .child(
                self.column()
                    .gap(self.theme.px(3., self.scale))
                    .child(
                        theme::settings_secondary(self.theme, self.scale)
                            .child("템플릿 · {n}이 정확히 한 번"),
                    )
                    .child(
                        div()
                            .debug_selector(|| "search-template".into())
                            .child(self.field(
                                view,
                                Field::Value,
                                Some("{n}을 포함한 검색 문자열"),
                            )),
                    ),
            )
            .child(
                self.row().items_start().children(
                    [
                        (Field::Start, "시작"),
                        (Field::Min, "최소"),
                        (Field::Max, "최대"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (field, label))| {
                        self.column()
                            .flex_1()
                            .min_w_0()
                            .child(label)
                            .child(self.field(view, field, None).flex_initial())
                            .when(ready.invalid_number(index), |column| {
                                column.child(
                                    self.error("32비트 정수를 입력하세요")
                                        .debug_selector(move || format!("{}-error", field.id())),
                                )
                            })
                    }),
                ),
            )
            .when_else(
                valid_placeholder,
                |section| {
                    let chars = template.chars().count() - "{n}".len();
                    let range_too_long = [n.min, n.max]
                        .into_iter()
                        .any(|value| chars + value.to_string().len() > MAX_STRING_CHARS);
                    let preview = template.replace("{n}", &n.start.to_string());
                    section.child(
                        theme::settings_field(self.theme, self.scale)
                            .text_color(if range_too_long {
                                theme::SETTINGS_CAUTION
                            } else {
                                theme::MUTED_TEXT
                            })
                            .child(div().truncate().child(format!(
                                "‘{}’ · 휠로 {}~{}, 양끝에서 멈춤",
                                single_line(&preview),
                                n.min,
                                n.max
                            ))),
                    )
                },
                |section| {
                    section.child(
                        self.error("template에는 {n}이 정확히 한 번 있어야 합니다")
                            .debug_selector(|| "search-template-error".into()),
                    )
                },
            )
    }

    fn notices(&self, ready: &ReadyState) -> Div {
        let issues = ready.draft.issues();
        if issues.is_empty()
            && !ready.copy_error
            && ready.status.is_none()
            && !ready.confirm_reload
            && !ready.confirm_overwrite
        {
            return div();
        }
        let notices = self
            .column()
            .gap(self.px(4.))
            .children(issues.into_iter().enumerate().map(|(index, issue)| {
                let list = &ready.draft.lists[issue.list];
                let position = issue.entry.map_or_else(
                    || single_line(&list.name),
                    |entry| {
                        format!(
                            "{} · {}",
                            single_line(&list.name),
                            single_line(&list.entries[entry].name)
                        )
                    },
                );
                self.button(
                    format!("search-issue-{index}"),
                    format!("● {position} · {}  이동 →", issue.message),
                    ButtonKind::Quiet,
                    true,
                    Action::Select(issue.list, issue.entry),
                )
                .text_color(if issue.warning {
                    theme::SETTINGS_CAUTION
                } else {
                    theme::SETTINGS_ERROR
                })
            }))
            .when(ready.copy_error, |content| {
                content.child(
                    self.error(COPY_ERROR)
                        .debug_selector(|| "search-copy-expression-error".into()),
                )
            })
            .when_some(ready.status.as_ref(), |footer, status| {
                footer.child(match status {
                    SearchStatus::Stale => self
                        .error("파일이 바깥에서 바뀌었습니다")
                        .debug_selector(|| "search-stale".into()),
                    SearchStatus::Error(message) => self
                        .error(message.clone())
                        .debug_selector(|| "search-save-error".into()),
                    SearchStatus::Saved => div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| "search-saved".into())
                        .child("저장됨"),
                })
            })
            .when(ready.confirm_reload, |footer| {
                footer.child(
                    theme::settings_notice(true, self.theme, self.scale)
                        .debug_selector(|| "search-reload-warning".into())
                        .child("다시 읽으면 변경이 사라집니다 · 다시 누르면 진행"),
                )
            })
            .when(ready.confirm_overwrite, |footer| {
                footer.child(
                    theme::settings_notice(true, self.theme, self.scale)
                        .debug_selector(|| "search-overwrite-warning".into())
                        .child("외부 변경을 덮어씁니다 · 다시 누르면 저장"),
                )
            });
        self.scroll("search-issues", Some(72.), self.issues_scroll, notices)
            .mt(self.px(8.))
            .border_t(self.px(1.))
            .border_color(theme::LINE)
    }

    fn footer(&self, ready: &ReadyState, applying: bool) -> Div {
        let dirty = ready.dirty();
        let stale = matches!(ready.status, Some(SearchStatus::Stale));
        let errors = ready
            .draft
            .issues()
            .iter()
            .filter(|issue| !issue.warning)
            .count()
            + ready
                .n_text
                .iter()
                .enumerate()
                .filter(|(index, _)| ready.invalid_number(*index))
                .count();
        let can_save = dirty && !applying && errors == 0;
        self.row()
            .min_h(self.theme.px(44., self.scale))
            .px(self.theme.px(20., self.scale))
            .py(self.theme.px(8., self.scale))
            .border_t(theme::px(theme::BORDER_WIDTH, self.scale))
            .border_color(theme::LINE)
            .bg(theme::SETTINGS_CHROME)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .text_size(self.theme.px(11.5, self.scale))
                    .text_color(theme::DIM_TEXT)
                    .when(dirty, |status| {
                        status.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .debug_selector(|| "search-dirty".into())
                                .child("변경됨 · "),
                        )
                    })
                    .child(
                        div()
                            .truncate()
                            .when(ready.drops_comments, |text| {
                                text.debug_selector(|| "search-drops-comments".into())
                            })
                            .child("저장하면 주석·서식이 정리됩니다"),
                    ),
            )
            .when(errors > 0, |row| {
                row.child(self.caption(
                    format!("오류 {errors}개 · 저장 불가"),
                    theme::SETTINGS_ERROR,
                ))
            })
            .child(self.button(
                "search-reload",
                "다시 읽기",
                if stale {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Quiet
                },
                true,
                Action::Reload,
            ))
            .child(self.button(
                "search-revert",
                "되돌리기",
                ButtonKind::Quiet,
                dirty || ready.has_invalid_numbers(),
                Action::Revert,
            ))
            .when_else(
                stale,
                |row| {
                    row.child(self.button(
                        "search-overwrite",
                        "덮어쓰기",
                        ButtonKind::DangerConfirm,
                        can_save,
                        Action::Overwrite,
                    ))
                },
                |row| {
                    row.child(self.button(
                        "search-save",
                        if self.saving {
                            "저장 중…"
                        } else {
                            "저장"
                        },
                        ButtonKind::Primary,
                        can_save,
                        Action::Save,
                    ))
                },
            )
    }
}

fn single_line(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}
