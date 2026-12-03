use exile_core::search_strings::{EntryBody, MAX_STRING_CHARS, NumberRange, new_list_id_error};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, ScrollHandle, SharedString, Stateful, div,
    prelude::*, rgb,
};

use super::{Action, Field, LoadState, ReadyState, RowAction, SearchStatus, SettingsWindow};
use crate::ui::{
    map_info::is_left_click,
    settings_window::ERROR_TEXT,
    text_input::COPY_ERROR,
    theme::{self, ButtonKind, Theme},
};

const WARNING_TEXT: u32 = 0xFFAD5C;

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn search_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let ui = SearchSection {
            theme: cx.global::<Theme>(),
            scale,
            cx,
            entries_scroll: &self.search.entries_scroll,
            saving: self.search_saving(cx),
            blocked: self.search_blocked(cx),
            invalid_number: self.search.has_number_parse_error(),
        };
        let content = ui.column().debug_selector(|| "search-editor".into());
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
                    content.child(ui.entries(ready))
                })
                .child(
                    ui.row()
                        .when(ready.entry().is_some(), |row| {
                            row.child(ui.field(self, Field::EntryName, Some("이름")))
                        })
                        .child(ui.button(
                            "search-copy-expression",
                            "검색 문자열 복사",
                            ButtonKind::Normal,
                            ready.copy_expression().is_some(),
                            Action::CopyExpression,
                        )),
                )
                .when(ready.copy_error, |content| {
                    content.child(
                        ui.error(COPY_ERROR)
                            .debug_selector(|| "search-copy-expression-error".into()),
                    )
                })
                .when_some(ready.entry(), |content, entry| {
                    content.child(match &entry.body {
                        EntryBody::Strings(strings) => ui.strings(self, ready, strings),
                        EntryBody::Template { template, n } => {
                            ui.template(self, ready, template, n)
                        }
                    })
                })
                .child(ui.footer(ready, self.edits.is_saving())),
        }
    }
}

struct SearchSection<'a, 'a_app> {
    theme: &'a Theme,
    scale: f32,
    cx: &'a Context<'a_app, SettingsWindow>,
    entries_scroll: &'a ScrollHandle,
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
            .gap(self.theme.px(5., self.scale))
    }

    fn column(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(self.theme.px(4., self.scale))
    }

    fn scroll(&self, id: &'static str, height: f32) -> Stateful<Div> {
        self.column()
            .gap_0()
            .max_h(self.theme.px(height, self.scale))
            .id(id)
            .debug_selector(move || id.into())
            .overflow_y_scroll()
    }

    fn error(&self, text: impl Into<SharedString>) -> Div {
        div().text_color(rgb(ERROR_TEXT)).child(text.into())
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        kind: ButtonKind,
        valid: bool,
        action: Action,
    ) -> Stateful<Div> {
        let id = id.into();
        let copy_expression = matches!(action, Action::CopyExpression);
        let keep_focus = matches!(
            action,
            Action::CopyExpression
                | Action::AddEntry(_)
                | Action::DuplicateEntry
                | Action::Entry(RowAction::Move(..))
        );
        let enabled =
            valid && !self.blocked && !(self.invalid_number && action.needs_valid_number());
        theme::settings_button(
            label,
            if enabled { kind } else { ButtonKind::Disabled },
            self.theme,
            self.scale,
        )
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
                    div()
                        .px(self.theme.px(7., self.scale))
                        .border_1()
                        .border_color(theme::BUTTON_BORDER)
                        .truncate()
                        .child(value.escape_debug().to_string()),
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
                        .left(self.theme.px(7., self.scale))
                        .right(self.theme.px(7., self.scale))
                        .truncate()
                        .text_color(theme::MUTED_TEXT)
                        .child(hint),
                )
            })
    }

    fn row_choice(
        &self,
        id: String,
        label: String,
        selected: bool,
        action: Action,
    ) -> Stateful<Div> {
        self.button(
            id,
            label,
            if selected {
                ButtonKind::Primary
            } else {
                ButtonKind::Normal
            },
            true,
            action,
        )
        .flex_1()
        .min_w_0()
        .justify_start()
        .truncate()
    }

    fn move_buttons(
        &self,
        group: &str,
        index: usize,
        count: usize,
        wrap: fn(RowAction) -> Action,
    ) -> [Stateful<Div>; 2] {
        [
            self.button(
                format!("search-{group}-{index}-up"),
                "▲",
                ButtonKind::Normal,
                index > 0,
                wrap(RowAction::Move(index, index.saturating_sub(1))),
            ),
            self.button(
                format!("search-{group}-{index}-down"),
                "▼",
                ButtonKind::Normal,
                index + 1 < count,
                wrap(RowAction::Move(index, index + 1)),
            ),
        ]
    }

    fn lists(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let lists = &ready.draft.lists;
        self.column()
            .child(
                self.row()
                    .child(theme::settings_heading("목록", self.theme, self.scale))
                    .child(self.button(
                        "search-add-list",
                        "+ 목록",
                        ButtonKind::Normal,
                        true,
                        Action::AddForm(!ready.adding_list),
                    )),
            )
            .child(
                self.scroll("search-lists", 92.)
                    .children(lists.iter().enumerate().map(|(index, list)| {
                        self.row()
                            .child(self.row_choice(
                                format!("search-list-{index}"),
                                format!("{} ({})", single_line(&list.name), list.id),
                                ready.selected_list == Some(index),
                                Action::List(RowAction::Select(index)),
                            ))
                            .children(self.move_buttons("list", index, lists.len(), Action::List))
                    })),
            )
            .when(ready.adding_list, |section| {
                let error = new_list_id_error(&ready.new_id_text, &ready.draft);
                section
                    .child(
                        self.row()
                            .child(self.field(view, Field::NewId, Some("목록 id")))
                            .child(self.field(view, Field::NewName, Some("표시 이름")))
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
                                ButtonKind::Normal,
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
                            .child(self.field(view, Field::ListName, Some("표시 이름")))
                            .child(
                                div()
                                    .truncate()
                                    .max_w(self.theme.px(105., self.scale))
                                    .text_color(theme::MUTED_TEXT)
                                    .child(format!("id: {}", list.id)),
                            )
                            .when_else(
                                ready.confirm_delete_list,
                                |row| {
                                    row.child(self.button(
                                        "search-confirm-list-delete",
                                        "삭제 확인",
                                        ButtonKind::Primary,
                                        true,
                                        Action::List(RowAction::Delete(index)),
                                    ))
                                    .child(self.button(
                                        "search-cancel-list-delete",
                                        "취소",
                                        ButtonKind::Normal,
                                        true,
                                        Action::ConfirmListDelete(false),
                                    ))
                                },
                                |row| {
                                    row.child(self.button(
                                        "search-delete-list",
                                        "목록 삭제",
                                        ButtonKind::Normal,
                                        true,
                                        Action::ConfirmListDelete(true),
                                    ))
                                },
                            ),
                    )
                },
            )
    }

    fn entries(&self, ready: &ReadyState) -> Div {
        let entries = &ready.list().expect("선택된 검색 목록").entries;
        self.column()
            .child(
                self.row()
                    .child(theme::settings_heading("항목", self.theme, self.scale))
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
                        "search-duplicate-entry",
                        "항목 복제",
                        ButtonKind::Normal,
                        ready.entry().is_some(),
                        Action::DuplicateEntry,
                    )),
            )
            .child(
                self.scroll("search-entries", 110.)
                    .track_scroll(self.entries_scroll)
                    .children(entries.iter().enumerate().map(|(index, entry)| {
                        let preview = match &entry.body {
                            EntryBody::Strings(strings) => {
                                strings.first().cloned().unwrap_or_default()
                            }
                            EntryBody::Template { template, n } => {
                                template.replace("{n}", &n.start.to_string())
                            }
                        };
                        let label = format!(
                            "{} · {} · {}자",
                            single_line(&entry.name),
                            single_line(&preview),
                            preview.chars().count(),
                        );
                        self.row()
                            .child(self.row_choice(
                                format!("search-entry-{index}"),
                                label,
                                ready.selected_entry == Some(index),
                                Action::Entry(RowAction::Select(index)),
                            ))
                            .when(!entry.enabled(), |row| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(theme::MUTED_TEXT)
                                        .child("(비활성)"),
                                )
                            })
                            .children(self.move_buttons(
                                "entry",
                                index,
                                entries.len(),
                                Action::Entry,
                            ))
                            .child(self.button(
                                format!("search-entry-{index}-delete"),
                                "삭제",
                                ButtonKind::Normal,
                                true,
                                Action::Entry(RowAction::Delete(index)),
                            ))
                    })),
            )
    }

    fn strings(&self, view: &SettingsWindow, ready: &ReadyState, strings: &[String]) -> Div {
        self.column()
            .child(
                self.scroll("search-strings", 84.)
                    .children(strings.iter().enumerate().map(|(index, value)| {
                        let len = value.chars().count();
                        self.row()
                            .child(self.row_choice(
                                format!("search-string-{index}"),
                                format!("#{}  {}", index + 1, single_line(value)),
                                ready.selected_string == Some(index),
                                Action::String(RowAction::Select(index)),
                            ))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .text_color(if len > MAX_STRING_CHARS {
                                        rgb(WARNING_TEXT)
                                    } else {
                                        theme::MUTED_TEXT
                                    })
                                    .child(format!("{len} / {MAX_STRING_CHARS}")),
                            )
                            .children(self.move_buttons(
                                "string",
                                index,
                                strings.len(),
                                Action::String,
                            ))
                            .child(self.button(
                                format!("search-string-{index}-delete"),
                                "삭제",
                                ButtonKind::Normal,
                                strings.len() > 1,
                                Action::String(RowAction::Delete(index)),
                            ))
                    })),
            )
            .child(
                self.row()
                    .child(self.field(view, Field::Value, Some("검색 문자열")))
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
            .child(self.field(view, Field::Value, Some("{n}을 포함한 검색 문자열")))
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
                        div()
                            .truncate()
                            .text_color(if range_too_long {
                                rgb(WARNING_TEXT)
                            } else {
                                theme::MUTED_TEXT
                            })
                            .child(format!("미리 보기 · {}", single_line(&preview))),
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

    fn footer(&self, ready: &ReadyState, applying: bool) -> Div {
        let issues = ready.draft.issues();
        let can_save = ready.dirty() && !applying && issues.iter().all(|issue| issue.warning);
        self.column()
            .when(!issues.is_empty(), |footer| {
                footer.child(
                    self.scroll("search-issues", 72.)
                        .children(issues.into_iter().map(|issue| {
                            let position = issue.entry.map_or_else(
                                || format!("목록 {}", issue.list + 1),
                                |entry| format!("목록 {} · 항목 {}", issue.list + 1, entry + 1),
                            );
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(if issue.warning {
                                    WARNING_TEXT
                                } else {
                                    ERROR_TEXT
                                }))
                                .child(format!("{position} · {}", issue.message))
                        })),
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
                    div()
                        .text_color(rgb(WARNING_TEXT))
                        .debug_selector(|| "search-reload-warning".into())
                        .child("다시 읽으면 변경이 사라집니다 · 다시 누르면 진행"),
                )
            })
            .when(ready.confirm_overwrite, |footer| {
                footer.child(
                    div()
                        .text_color(rgb(WARNING_TEXT))
                        .debug_selector(|| "search-overwrite-warning".into())
                        .child("외부 변경을 덮어씁니다 · 다시 누르면 저장"),
                )
            })
            .child(
                self.row()
                    .flex_wrap()
                    .when(ready.dirty(), |row| {
                        row.child(
                            div()
                                .debug_selector(|| "search-dirty".into())
                                .child("변경됨"),
                        )
                    })
                    .when(ready.drops_comments, |row| {
                        row.child(
                            div()
                                .text_color(theme::MUTED_TEXT)
                                .debug_selector(|| "search-drops-comments".into())
                                .child("저장하면 주석·서식이 정리됩니다"),
                        )
                    })
                    .child(self.button(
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
                    .child(self.button(
                        "search-revert",
                        "되돌리기",
                        ButtonKind::Normal,
                        ready.dirty() || ready.has_invalid_numbers(),
                        Action::Revert,
                    ))
                    .child(self.button(
                        "search-reload",
                        "다시 읽기",
                        if matches!(ready.status, Some(SearchStatus::Stale)) {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Normal
                        },
                        true,
                        Action::Reload,
                    ))
                    .when(matches!(ready.status, Some(SearchStatus::Stale)), |row| {
                        row.child(self.button(
                            "search-overwrite",
                            "덮어쓰기",
                            ButtonKind::Normal,
                            can_save,
                            Action::Overwrite,
                        ))
                    }),
            )
    }
}

fn single_line(value: &str) -> String {
    value.replace(['\r', '\n'], " ")
}
