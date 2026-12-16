use crate::copy::{action, notice};
use crate::omni::CalibrationNeed;
use crate::ui::settings_window::CalibrationTestResult;
use exile_core::search_strings::{
    MAX_STRING_CHARS, NumberRange, UNIVERSAL_ID, string_page_indices,
};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, ScrollHandle, SharedString, Stateful, div, prelude::*,
};

use super::super::{
    SettingHint,
    reorder::{self, DraggedRow},
};
use super::{
    Action, CopyFeedback, Field, LoadState, ReadyState, RowAction, RowGroup, SearchStatus,
    SettingsWindow,
};
use crate::ui::{
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    text_input::COPY_ERROR,
    theme::{self, ButtonKind, Theme},
};

mod conditions;
mod tree;

/// The entry editor's direct scroll children before its first condition group:
/// caption, name, actions, body and the conditions header.
pub(super) const FIRST_CONDITION_CHILD: usize = 5;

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
            // When the window is too short for the font, the page scrolls instead.
            .min_h(ui.px(260.))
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
                    action::RELOAD,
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
                                ui.editor(self, ready),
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
            names: &self.session.read(cx).session.pack().names,
            scale,
            cx,
            lists_scroll: &self.search.lists_scroll,
            editor_scroll: &self.search.editor_scroll,
            issues_scroll: &self.search.issues_scroll,
            saving: self.search_saving(cx),
            pending_action: self.search.pending_button_action.is_some(),
            composing: self.any_composing(cx),
            invalid_number: self.search.has_number_parse_error(),
        }
    }
}

struct SearchSection<'a, 'a_app> {
    theme: &'a Theme,
    names: &'a exile_core::datapack::Names,
    scale: f32,
    cx: &'a Context<'a_app, SettingsWindow>,
    lists_scroll: &'a ScrollHandle,
    editor_scroll: &'a ScrollHandle,
    issues_scroll: &'a ScrollHandle,
    saving: bool,
    pending_action: bool,
    composing: bool,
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
        valid
            && !self.saving
            && !self.pending_action
            && (self.composing || !self.invalid_number || !action.needs_valid_number())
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
                let composing = this.any_composing(cx);
                let blocked = this.search_saving(cx)
                    || this.search.pending_button_action.is_some()
                    || (!composing
                        && action.needs_valid_number()
                        && this.search.has_number_parse_error());
                // The settings root would otherwise take focus on mouse down.
                if blocked || keep_focus || composing {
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
                        this.search_button_action(action, window, cx);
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
                            .text_size(self.px(theme::TEXT_SM))
                            .text_color(theme::MUTED_TEXT)
                            .child("제어 문자 포함: 파일에서 직접 편집하세요"),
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
                        .child("줄바꿈, 탭 등 제어 문자가 들어 있어 파일에서 직접 편집해야 합니다"),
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
            .when(title, |field| field.text_size(self.px(theme::TEXT_LG)))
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
            // The rail takes the first 2px, so the text keeps 4px clear of it.
            .pl(self.theme.px(6., self.scale))
            .pr(self.theme.px(4., self.scale))
            .flex_1()
            .min_w_0()
            .child(content.w_full());
        self.bind_button(row, id.into(), enabled, action)
    }

    fn movable(&self, group: RowGroup, index: usize) -> bool {
        !self.composing && self.button_enabled(true, &group.wrap(RowAction::Move(index, index)))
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
                    Some((width, height)) => format!("보정됨: {width}×{height}"),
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
            (_, false, _) => Some(notice::INPUT_HOOK_UNAVAILABLE),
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

    /// Only for a list calibrated for the current screen; checks the screen once.
    fn calibration_test_button(&self, view: &SettingsWindow, index: usize) -> Stateful<Div> {
        let enabled = view.search.game_connected && view.search.calibration_hook_ready;
        self.button(
            "search-calibration-test",
            "테스트",
            ButtonKind::Quiet,
            enabled,
            Action::TestCalibration(index),
        )
    }

    fn calibration_test_caption(&self, view: &SettingsWindow, id: &str) -> Option<Div> {
        let (_, result) = view
            .search
            .calibration_test
            .as_ref()
            .filter(|(test_id, _)| test_id == id)?;
        let (text, color) = match result {
            CalibrationTestResult::Found => ("테스트: 화면에서 찾음", theme::SETTINGS_SAFE),
            CalibrationTestResult::NotFound => (
                "테스트: 찾지 못함. 게임에서 이 목록의 창을 연 채 다시 누르세요",
                theme::SETTINGS_ERROR,
            ),
            CalibrationTestResult::Failed => ("테스트: 화면 캡처 실패", theme::SETTINGS_ERROR),
        };
        let selector = format!("search-calibration-test-{result:?}");
        Some(
            self.caption(text, color)
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .debug_selector(move || selector.clone()),
        )
    }

    fn confirm_delete(&self, label: &'static str, cancel: Action, confirm: Action) -> Div {
        self.row()
            .child(self.caption(label, theme::SETTINGS_ERROR))
            .child(div().flex_1())
            .child(self.button(
                "search-cancel-list-delete",
                action::CANCEL,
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
            .text_size(self.theme.px(theme::TEXT_SM, self.scale))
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
                                    .child(self.input(
                                        field,
                                        format!("search-string-input-{index}"),
                                        Some("게임 검색창에 붙여넣을 문자열"),
                                        false,
                                    )),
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
                                    theme::glyph::CLOSE,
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
        let order = string_page_indices(strings)
            .map(|index| format!("#{}", index + 1))
            .collect::<Vec<_>>();
        let preview = match order.as_slice() {
            [] => "끔: 문자열을 입력하면 빠른 검색에 나옵니다".to_owned(),
            [only] => format!("붙여넣기 {only}"),
            _ => format!(
                "붙여넣기 순서 {} | 휠로 이동, 양끝에서 멈춤",
                order.join(" → ")
            ),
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
                            .child("템플릿: {n}이 정확히 한 번"),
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
                    let preview = single_line(&template.replace("{n}", &n.start.to_string()));
                    let hint = if n.min == n.max {
                        format!("‘{preview}’ | 고정값")
                    } else {
                        format!("‘{preview}’ | 휠로 {}~{}, 양끝에서 멈춤", n.min, n.max)
                    };
                    section.child(
                        theme::settings_field(self.theme, self.scale)
                            .text_color(if range_too_long {
                                theme::SETTINGS_CAUTION
                            } else {
                                theme::MUTED_TEXT
                            })
                            .child(div().truncate().child(hint)),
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
        let issues = ready.draft.issues(Some(self.names));
        let copy_failed = ready.copy_feedback == Some(CopyFeedback::Failed);
        if issues.is_empty()
            && !copy_failed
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
                            "{} | {}",
                            single_line(&list.name),
                            single_line(&list.entries[entry].name)
                        )
                    },
                );
                self.button(
                    format!("search-issue-{index}"),
                    "",
                    ButtonKind::Quiet,
                    true,
                    Action::Select(issue.list, issue.entry),
                )
                .justify_start()
                .gap(self.px(8.))
                .child(div().min_w_0().truncate().child(format!(
                    "{} {position}: {}",
                    theme::glyph::DOT,
                    issue.message
                )))
                .child(div().flex_shrink_0().child("이동 →"))
                .text_color(if issue.warning {
                    theme::SETTINGS_CAUTION
                } else {
                    theme::SETTINGS_ERROR
                })
            }))
            .when(copy_failed, |content| {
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
                        .child("다시 읽으면 변경이 사라집니다 | 다시 누르면 진행"),
                )
            })
            .when(ready.confirm_overwrite, |footer| {
                footer.child(
                    theme::settings_notice(true, self.theme, self.scale)
                        .debug_selector(|| "search-overwrite-warning".into())
                        .child("외부 변경을 덮어씁니다 | 다시 누르면 저장"),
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
            .issues(None)
            .iter()
            .filter(|issue| !issue.warning)
            .count()
            + ready.invalid_levels()
            + ready
                .n_text
                .iter()
                .enumerate()
                .filter(|(index, _)| ready.invalid_number(*index))
                .count();
        let can_save =
            !applying && ((dirty && errors == 0) || (self.composing && !ready.adding_list));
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
                    .text_size(self.theme.px(theme::TEXT_MD, self.scale))
                    .text_color(theme::DIM_TEXT)
                    .when(dirty, |status| {
                        status.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .debug_selector(|| "search-dirty".into())
                                .child("변경됨 | "),
                        )
                    })
                    .child(
                        div()
                            .truncate()
                            .when(ready.drops_comments, |text| {
                                text.debug_selector(|| "search-drops-comments".into())
                            })
                            .child("저장하면 주석, 서식이 정리됩니다"),
                    ),
            )
            .when(errors > 0, |row| {
                row.child(self.caption(
                    format!("오류 {errors}개 | 저장 불가"),
                    theme::SETTINGS_ERROR,
                ))
            })
            .child(self.button(
                "search-reload",
                action::RELOAD,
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
                "검색 목록 되돌리기",
                ButtonKind::Quiet,
                dirty || ready.has_invalid_numbers() || self.composing,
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
                            "검색 목록 저장"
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
