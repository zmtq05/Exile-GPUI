use exile_core::search_strings::{EntryBody, MAX_STRING_CHARS, NumberRange, new_list_id_error};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, FontWeight, ScrollHandle, SharedString, Stateful,
    div, prelude::*,
};

use super::super::reorder::{self, DraggedRow};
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
            .gap(ui.theme.px(theme::SETTINGS_GROUP_GAP, ui.scale))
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
                .child(ui.lists(self, ready))
                .when(ready.list().is_some(), |content| {
                    content.child(ui.entries(self, ready))
                })
                .child(ui.notices(ready))
                .pb(ui.theme.px(theme::SETTINGS_GAP, ui.scale)),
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
            entries_scroll: &self.search.entries_scroll,
            strings_scroll: &self.search.strings_scroll,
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
    entries_scroll: &'a ScrollHandle,
    strings_scroll: &'a ScrollHandle,
    issues_scroll: &'a ScrollHandle,
    saving: bool,
    blocked: bool,
    invalid_number: bool,
}

impl SearchSection<'_, '_> {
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

    fn scroll(&self, id: &'static str, height: f32, handle: &ScrollHandle, content: Div) -> Div {
        let viewport = content
            .max_h(self.theme.px(height, self.scale))
            .p(self.theme.px(4., self.scale))
            .pr(self.theme.px(4., self.scale) + theme::px(TRACK_WIDTH, self.scale))
            .border(theme::px(theme::BORDER_WIDTH, self.scale))
            .border_color(theme::LINE)
            .rounded(self.theme.px(theme::SETTINGS_RADIUS, self.scale))
            .bg(theme::SETTINGS_INSET)
            .id(id)
            .debug_selector(move || id.into())
            .overflow_y_scroll()
            .track_scroll(handle)
            .drag_over::<DraggedRow>(reorder::auto_scroll(handle, self.theme.px(24., self.scale)));
        self.column()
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
        if let Some(value) = &field.read_only {
            return self
                .column()
                .flex_1()
                .min_w_0()
                .debug_selector(move || format!("{id}-read-only"))
                .child(
                    theme::settings_field(self.theme, self.scale)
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
        div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .debug_selector(move || id.into())
            .capture_any_mouse_down(self.cx.listener(move |this, _, window, cx| {
                let target = this.search.inputs[key as usize]
                    .entity
                    .read(cx)
                    .focus_handle(cx);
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
            .child(content);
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

    fn selected_entry(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        self.column()
            .flex_1()
            .min_w_0()
            .child(
                self.row()
                    .when(ready.selected_entry.is_some(), |row| {
                        row.child(self.caption("항목 이름", theme::DIM_TEXT))
                            .child(self.field(view, Field::EntryName, None))
                    })
                    .child(self.button(
                        "search-copy-expression",
                        "복사",
                        ButtonKind::Quiet,
                        ready.copy_expression().is_some(),
                        Action::CopyExpression,
                    ))
                    .when_some(ready.selected_entry, |row, index| {
                        row.child(self.button(
                            format!("search-entry-{index}-delete"),
                            "항목 삭제",
                            ButtonKind::Danger,
                            true,
                            Action::Entry(RowAction::Delete(index)),
                        ))
                    }),
            )
            .when(ready.copy_error, |content| {
                content.child(
                    self.error(COPY_ERROR)
                        .debug_selector(|| "search-copy-expression-error".into()),
                )
            })
            .when_some(ready.entry(), |content, entry| {
                content.child(match &entry.body {
                    EntryBody::Strings(strings) => self.strings(view, ready, strings),
                    EntryBody::Template { template, n } => self.template(view, ready, template, n),
                })
            })
    }

    fn lists(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let lists = &ready.draft.lists;
        let heading = self.button(
            "search-add-list",
            "+ 목록",
            ButtonKind::Normal,
            true,
            Action::AddForm(!ready.adding_list),
        );
        let content = self
            .column()
            .child(
                self.scroll(
                    "search-lists",
                    64.,
                    self.lists_scroll,
                    self.row()
                        .flex_wrap()
                        .children(lists.iter().enumerate().map(|(index, list)| {
                            let selected = ready.selected_list == Some(index);
                            let action = Action::List(RowAction::Select(index));
                            let enabled = self.button_enabled(true, &action);
                            let pill = div()
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .max_w_full()
                                .h(self.theme.px(24., self.scale))
                                .px(self.theme.px(9., self.scale))
                                .rounded(self.theme.px(theme::RADIUS, self.scale))
                                .border(theme::px(theme::BORDER_WIDTH, self.scale))
                                .bg(if selected {
                                    theme::ACCENT_BG
                                } else {
                                    theme::FILL
                                })
                                .border_color(if selected {
                                    theme::ACCENT_BORDER
                                } else {
                                    theme::LINE
                                })
                                .text_color(if selected {
                                    theme::BONE
                                } else {
                                    theme::BODY_TEXT
                                })
                                .when(selected, |pill| pill.font_weight(FontWeight::BOLD))
                                .when(enabled, |pill| {
                                    theme::settings_control_hover(pill, selected)
                                })
                                .child(div().truncate().child(single_line(&list.name)));
                            let dragged = DraggedRow::new(
                                RowGroup::List.token(),
                                index,
                                single_line(&list.name),
                            )
                            .pill();
                            let pill = dragged.measure(pill);
                            let pill = reorder::drag_whole(
                                self.bind_button(
                                    pill,
                                    format!("search-list-{index}").into(),
                                    enabled,
                                    action,
                                ),
                                dragged,
                                self.movable(RowGroup::List, index),
                            );
                            self.drop_target(div().child(pill), RowGroup::List, index, false)
                        })),
                ),
            )
            .when(ready.adding_list, |section| {
                let error = new_list_id_error(&ready.new_id_text, &ready.draft);
                section
                    .child(
                        self.row()
                            .items_end()
                            .child(self.labeled_field(view, Field::NewId, "목록 ID", None))
                            .child(self.labeled_field(view, Field::NewName, "목록 이름", None))
                            .child(self.button(
                                "search-add-list-submit",
                                "추가",
                                ButtonKind::Primary,
                                error.is_none(),
                                Action::AddList,
                            ))
                            .child(self.button(
                                "search-add-list-cancel",
                                "취소",
                                ButtonKind::Quiet,
                                true,
                                Action::AddForm(false),
                            )),
                    )
                    .when_some(error, |section, message| {
                        section.child(
                            self.error(message)
                                .debug_selector(|| "search-new-id-error".into()),
                        )
                    })
            })
            .when_some(
                ready.selected_list.zip(ready.list()),
                |section, (index, list)| {
                    section.child(
                        self.row()
                            .child(self.caption("목록 이름", theme::DIM_TEXT))
                            .child(self.field(view, Field::ListName, None))
                            .child(
                                div()
                                    .truncate()
                                    .max_w(self.theme.px(105., self.scale))
                                    .text_color(theme::DIM_TEXT)
                                    .text_size(self.theme.px(11., self.scale))
                                    .child(format!("id: {}", list.id)),
                            )
                            .when_else(
                                ready.confirm_delete_list,
                                |row| {
                                    row.child(self.button(
                                        "search-confirm-list-delete",
                                        "삭제 확인",
                                        ButtonKind::DangerConfirm,
                                        true,
                                        Action::List(RowAction::Delete(index)),
                                    ))
                                    .child(self.button(
                                        "search-cancel-list-delete",
                                        "취소",
                                        ButtonKind::Quiet,
                                        true,
                                        Action::ConfirmListDelete(false),
                                    ))
                                },
                                |row| {
                                    row.child(
                                        div().debug_selector(|| "search-delete-list".into()).child(
                                            self.button(
                                                format!("search-list-{index}-delete"),
                                                "목록 삭제",
                                                ButtonKind::Danger,
                                                true,
                                                Action::ConfirmListDelete(true),
                                            ),
                                        ),
                                    )
                                },
                            ),
                    )
                },
            );
        self.column()
            .child(theme::section_rule("목록", self.theme, self.scale).child(heading))
            .child(content)
    }

    fn entries(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let entries = &ready.list().expect("선택된 검색 목록").entries;
        let heading = self
            .row()
            .child(
                div()
                    .debug_selector(|| "search-add-entry-string".into())
                    .child(self.button(
                        "search-add-strings",
                        "+ 문자열 항목",
                        ButtonKind::Normal,
                        true,
                        Action::AddEntry(false),
                    )),
            )
            .child(
                div()
                    .debug_selector(|| "search-add-entry-template".into())
                    .child(self.button(
                        "search-add-template",
                        "+ 숫자 항목",
                        ButtonKind::Normal,
                        true,
                        Action::AddEntry(true),
                    )),
            )
            .child(self.button(
                "search-duplicate-entry",
                "복제",
                ButtonKind::Quiet,
                ready.entry().is_some(),
                Action::DuplicateEntry,
            ));
        let master = self
            .scroll(
                "search-entries",
                246.,
                self.entries_scroll,
                self.column()
                    .gap_0()
                    .children(entries.iter().enumerate().map(|(index, entry)| {
                        let len = match &entry.body {
                            EntryBody::Strings(strings) => {
                                strings.first().map_or(0, |value| value.chars().count())
                            }
                            EntryBody::Template { template, n } => template
                                .replace("{n}", &n.start.to_string())
                                .chars()
                                .count(),
                        };
                        let label = self
                            .row()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(single_line(&entry.name)),
                            )
                            .child(self.caption(format!("{len}자"), theme::DIM_TEXT))
                            .when(!entry.enabled(), |row| {
                                row.child(self.caption("끔", theme::DIM_TEXT))
                            });
                        let selected = ready.selected_entry == Some(index);
                        let dragged = DraggedRow::new(
                            RowGroup::Entry.token(),
                            index,
                            single_line(&entry.name),
                        )
                        .suffix(format!("{len}자"));
                        let choice = dragged.measure(self.row_choice(
                            format!("search-entry-{index}"),
                            label,
                            selected,
                            Action::Entry(RowAction::Select(index)),
                        ));
                        let grip = reorder::grip(
                            dragged,
                            self.movable(RowGroup::Entry, index),
                            selected,
                            self.theme,
                            self.scale,
                        );
                        let row = self
                            .row()
                            .gap(self.theme.px(2., self.scale))
                            .child(grip)
                            .child(choice);
                        self.drop_target(row, RowGroup::Entry, index, true)
                    })),
            )
            .w(self.theme.px(215., self.scale));
        self.column()
            .child(theme::section_rule("항목", self.theme, self.scale).child(heading))
            .child(
                self.row()
                    .items_start()
                    .gap(self.theme.px(12., self.scale))
                    .child(master)
                    .child(self.selected_entry(view, ready)),
            )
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
        let size = self.theme.px(24., self.scale);
        self.column()
            .child(
                self.scroll(
                    "search-strings",
                    120.,
                    self.strings_scroll,
                    self.column()
                        .gap_0()
                        .children(strings.iter().enumerate().map(|(index, value)| {
                            let len = value.chars().count();
                            let selected = ready.selected_string == Some(index);
                            let label = self
                                .row()
                                .min_w_0()
                                .child(self.caption(
                                    format!("#{}", index + 1),
                                    if selected {
                                        theme::MUTED_TEXT
                                    } else {
                                        theme::DIM_TEXT
                                    },
                                ))
                                .child(div().min_w_0().truncate().child(single_line(value)));
                            let dragged = DraggedRow::new(
                                RowGroup::String.token(),
                                index,
                                single_line(value),
                            )
                            .prefix(format!("#{}", index + 1));
                            let choice = dragged.measure(self.row_choice(
                                format!("search-string-{index}"),
                                label,
                                selected,
                                Action::String(RowAction::Select(index)),
                            ));
                            let grip = reorder::grip(
                                dragged,
                                self.movable(RowGroup::String, index),
                                selected,
                                self.theme,
                                self.scale,
                            );
                            let row = self
                                .row()
                                .gap(self.theme.px(4., self.scale))
                                .child(grip)
                                .child(choice)
                                .child(self.caption(
                                    format!("{len}/{MAX_STRING_CHARS}"),
                                    if len > MAX_STRING_CHARS {
                                        theme::DANGER
                                    } else {
                                        theme::DIM_TEXT
                                    },
                                ))
                                .child(
                                    self.button(
                                        format!("search-string-{index}-delete"),
                                        "✕",
                                        ButtonKind::Danger,
                                        strings.len() > 1,
                                        Action::String(RowAction::Delete(index)),
                                    )
                                    .size(size)
                                    .min_w(size)
                                    .px_0(),
                                );
                            self.drop_target(row, RowGroup::String, index, true)
                        })),
                ),
            )
            .child(
                self.row()
                    .child(
                        self.column()
                            .flex_1()
                            .min_w_0()
                            .gap(self.theme.px(3., self.scale))
                            .child(
                                self.row()
                                    .gap(self.theme.px(4., self.scale))
                                    .child(self.caption(
                                        format!("#{}", ready.selected_string.unwrap_or(0) + 1),
                                        theme::MUTED_TEXT,
                                    ))
                                    .child(self.caption("편집", theme::DIM_TEXT)),
                            )
                            .child(self.field(view, Field::Value, None)),
                    )
                    .items_end()
                    .child(self.button(
                        "search-add-string",
                        "+ 문자열",
                        ButtonKind::Normal,
                        true,
                        Action::AddString,
                    )),
            )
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
                    .child(theme::settings_secondary(self.theme, self.scale).child("템플릿"))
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
                            .child(
                                div()
                                    .truncate()
                                    .child(format!("미리 보기 · {}", single_line(&preview))),
                            ),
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
        self.column()
            .when(!issues.is_empty(), |footer| {
                footer.child(self.scroll(
                    "search-issues",
                    72.,
                    self.issues_scroll,
                    self.column().gap(self.theme.px(4., self.scale)).children(
                        issues.into_iter().map(|issue| {
                            let position = issue.entry.map_or_else(
                                || format!("목록 {}", issue.list + 1),
                                |entry| format!("목록 {} · 항목 {}", issue.list + 1, entry + 1),
                            );
                            div()
                                .flex_shrink_0()
                                .text_color(if issue.warning {
                                    theme::SETTINGS_CAUTION
                                } else {
                                    theme::SETTINGS_ERROR
                                })
                                .child(format!("{position} · {}", issue.message))
                        }),
                    ),
                ))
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
            })
    }

    fn footer(&self, ready: &ReadyState, applying: bool) -> Div {
        let dirty = ready.dirty();
        let stale = matches!(ready.status, Some(SearchStatus::Stale));
        let can_save = dirty && !applying && ready.draft.issues().iter().all(|issue| issue.warning);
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
