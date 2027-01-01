use exile_core::search_strings::{
    EntryBody, MAX_STRING_CHARS, NumberRange, NumberTemplate, UNIVERSAL_ID, string_page_indices,
};
use gpui::{Div, MouseButton, SharedString, div, prelude::*};

use super::super::super::{
    super::{context_menu::MenuTarget, undo::Deleted},
    SettingHint,
    reorder::{self, DraggedRow},
};
use super::super::{
    Edit, EntryKind, Field, ReadyState, Reveal, RowAction, RowGroup, SearchTarget, SettingsWindow,
};
use super::{SearchSection, issue_level};
use crate::session::NoticeLevel;
use crate::ui::theme;
use crate::ui::widgets::{self, ButtonKind, HintInput, Hinted as _, MousePart, single_line};

/// 접은 줄의 화살표와 이름 사이에 맞춘 들여쓰기.
const INDENT: f32 = 26.;

impl SearchSection<'_, '_> {
    pub(super) fn open_entry(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        list_index: usize,
        entry_index: usize,
        window: &gpui::Window,
    ) -> Div {
        let list = &ready.draft.lists[list_index];
        let entry = &list.entries[entry_index];
        let turns = list
            .wheel_position(
                entry_index,
                view.session.read(self.cx).session.search_context(),
            )
            .is_some();
        let target = SearchTarget::Entry {
            list: list_index,
            entry: entry_index,
        };
        let close = self.bind_button(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(self.px(22.))
                .cursor_pointer()
                .text_color(self.theme.colors.muted_text)
                .hover(|style| style.text_color(self.theme.colors.text))
                .child(widgets::icon(widgets::Icon::Expand, self.px(14.))),
            "search-entry-close".into(),
            self.button_enabled(true, Edit::Close),
            Edit::Close,
        );
        let head = self
            .row()
            .gap(self.px(4.))
            .debug_selector(move || format!("search-entry-{entry_index}"))
            .child(close)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.field(view, Field::EntryName, None)),
            )
            .child(self.kind_switch(&entry.body).ml(self.px(4.)))
            .child(self.more_button("search-entry-more".into(), target))
            .on_mouse_down(
                MouseButton::Right,
                SettingsWindow::menu_on_right_click(MenuTarget::Search(target), self.cx),
            );
        let body = self
            .column()
            .pl(self.px(INDENT))
            .child(match &entry.body {
                EntryBody::Strings(strings) => self.strings(view, ready, strings, turns),
                EntryBody::Template { template, n } => {
                    self.template(view, ready, template, n, turns)
                }
            })
            .when(list.id != UNIVERSAL_ID, |body| {
                body.child(self.conditions(view, ready, &entry.when, window))
            });
        let head = DraggedRow::new(
            format!("search-entry-{list_index}"),
            entry_index,
            single_line(&entry.name),
        )
        .row(head, self.movable(RowGroup::Entry, entry_index));
        self.column()
            .pt(self.px(4.))
            .pb(self.px(8.))
            .child(self.entry_drop_target(div().child(head), list_index, entry_index))
            .child(body)
    }

    fn kind_switch(&self, body: &EntryBody) -> Div {
        let (number, several) = match body {
            EntryBody::Strings(strings) => (
                false,
                strings.iter().filter(|text| !text.is_empty()).count() > 1,
            ),
            EntryBody::Template { .. } => (true, false),
        };
        let cell = |id: &'static str, label: &'static str, kind, selected: bool, valid: bool| {
            let action = Edit::SetKind(kind);
            let enabled = !selected && self.button_enabled(valid, action);
            self.bind_button(
                widgets::joined_cell(
                    label,
                    selected,
                    selected || enabled,
                    widgets::Surface::Settings,
                    self.theme,
                    self.scale,
                )
                .h(self.px(22.))
                .text_size(self.px(theme::TEXT_SUB)),
                id.into(),
                enabled,
                action,
            )
        };
        widgets::joined_group(widgets::Surface::Settings, self.theme, self.scale)
            .child(cell(
                "search-kind-strings",
                "문자열",
                EntryKind::Strings,
                !number,
                true,
            ))
            .child(
                cell(
                    "search-kind-number",
                    "숫자",
                    EntryKind::Number,
                    number,
                    !several,
                )
                .when(several, |cell| {
                    cell.hover_hint(|_| {
                        SettingHint::Text(widgets::help_text!(
                            "문자열이 하나일 때 바꿀 수 있습니다."
                        ))
                    })
                }),
            )
    }

    /// 정규식 아래 한 줄. 문제가 생겨도 줄이 늘지 않게 `hint` 자리에 보인다.
    fn tools(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        error: Option<&'static str>,
        hint: Div,
    ) -> Div {
        let issue = ready.open_issue(|issue| issue.condition.is_none());
        let message = error
            .map(|message| (NoticeLevel::Error, message.to_owned()))
            .or_else(|| issue.map(|issue| (issue_level(issue), issue.message.clone())));
        let hint = match message.filter(|_| !self.composing) {
            Some((level, message)) => div().child(
                widgets::settings_field_message(
                    "search-value-issue",
                    level,
                    message,
                    self.theme,
                    self.scale,
                )
                .justify_start()
                .debug_selector(|| "search-value-issue".into()),
            ),
            None => hint,
        };
        self.row()
            .flex_1()
            .min_w_0()
            .min_h(self.px(28.))
            .child(hint.flex_1().min_w_0())
            .child(view.poe_re_link(self.scale, self.cx))
    }

    fn wheel_hint(&self, text: impl Into<SharedString>, warning: bool, turns: bool) -> Div {
        let color = if warning {
            self.theme.colors.warning_text
        } else {
            self.theme.colors.muted_text
        };
        self.row()
            .gap(self.px(10.))
            .child(
                self.caption(text, color)
                    .flex_initial()
                    .min_w_0()
                    .truncate(),
            )
            .when(turns, |row| {
                row.child(
                    widgets::input_hint(
                        None,
                        &[(&[HintInput::Mouse(MousePart::Wheel)], "순환")],
                        self.theme,
                        self.scale,
                    )
                    .flex_shrink_0()
                    .debug_selector(|| "search-wheel-hint".into()),
                )
            })
    }

    fn value_level(
        &self,
        ready: &ReadyState,
        value: usize,
        composing: bool,
    ) -> Option<NoticeLevel> {
        ready
            .open_issue(|issue| issue.values.contains(&value))
            .filter(|_| !composing)
            .map(issue_level)
    }

    fn strings(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        strings: &[String],
        turns: bool,
    ) -> Div {
        let mut rows: Vec<Div> = strings
            .iter()
            .zip(&view.search.string_inputs)
            .enumerate()
            .map(|(index, (value, field))| {
                let number = (index + 1).to_string();
                let len = value.chars().count();
                let too_long = len > MAX_STRING_CHARS;
                let length = format!("{len}/{MAX_STRING_CHARS}");
                let dragged = DraggedRow::new(RowGroup::String.token(), index, single_line(value))
                    .prefix(number.clone())
                    .suffix(length.clone());
                let movable = self.movable(RowGroup::String, index);
                let deletable = strings.len() > 1;
                let delete = Edit::DeleteString(index, field.entity.entity_id());
                let can_delete = self.button_enabled(deletable, delete);
                let row = self
                    .row()
                    .items_start()
                    .min_h(self.px(30.))
                    .gap(self.px(4.))
                    .child(
                        self.button(
                            format!("search-string-{index}"),
                            number,
                            ButtonKind::Quiet,
                            true,
                            Edit::String(RowAction::Select(index)),
                        )
                        .px_0()
                        .min_w(self.px(16.))
                        .text_size(self.px(theme::TEXT_SUB))
                        .text_color(self.theme.colors.muted_text),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(
                                ready.selected_string == Some(index) && field.read_only.is_none(),
                                |input| input.debug_selector(|| "search-value".into()),
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(widgets::level_frame(
                                self.input(
                                    field,
                                    format!("search-string-input-{index}"),
                                    Some("게임 검색창에 붙여넣을 문자열"),
                                ),
                                self.value_level(ready, index, field.composing),
                                self.theme,
                                self.scale,
                            )),
                    )
                    .child(
                        reorder::drag_surface(movable, self.theme, self.scale)
                            .id(("search-string-count", index))
                            .debug_selector(move || format!("search-string-count-{index}"))
                            .px(self.px(4.))
                            .min_w(self.px(58.))
                            .justify_end()
                            .child(self.caption(
                                length,
                                if !field.composing && too_long {
                                    self.theme.colors.warning_text
                                } else {
                                    self.theme.colors.muted_text
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .children(self.copy_button(
                                ready,
                                format!("search-copy-expression-{index}"),
                                ready.string_at(index),
                            ))
                            .child(self.bind_button(
                                widgets::trash_button(can_delete, self.theme, self.scale),
                                format!("search-string-{index}-delete").into(),
                                can_delete,
                                delete,
                            )),
                    );
                let row = dragged.row(row, movable);
                let row = self.drop_target(div().child(row), RowGroup::String, index, true);
                self.reveal(row, Reveal::String(index))
            })
            .collect();
        let place = ready.selected_list.zip(ready.selected_entry);
        let own = |row: &Deleted| matches!(row, Deleted::SearchString { list, entry, .. } if Some((*list, *entry)) == place);
        if let Some((index, undo)) = view.undo_row(own, self.scale, self.cx) {
            let undo = div().child(undo.h(self.px(30.)));
            rows.insert(
                index.min(rows.len()),
                reorder::reorder_frame(undo, self.scale),
            );
        }
        let order = string_page_indices(strings)
            .map(|index| (index + 1).to_string())
            .collect::<Vec<_>>();
        let order = if order.len() > 1 {
            order.join(&format!(" {} ", theme::glyph::ARROW))
        } else {
            String::new()
        };
        self.column()
            .gap(self.px(2.))
            .child(
                self.column()
                    .gap_0()
                    .debug_selector(|| "search-strings".into())
                    .children(rows),
            )
            .child(
                self.row()
                    .gap(self.px(10.))
                    .pl(self.px(20.))
                    .child(
                        self.button(
                            "search-add-string",
                            self.add_label("문자열"),
                            ButtonKind::Normal,
                            true,
                            Edit::AddString,
                        )
                        .h(self.px(24.))
                        .px(self.px(7.))
                        .text_size(self.px(theme::TEXT_SUB)),
                    )
                    .child(
                        self.tools(
                            view,
                            ready,
                            None,
                            self.wheel_hint(order.clone(), false, turns)
                                .debug_selector(move || format!("search-order:{order}")),
                        ),
                    ),
            )
    }

    fn template(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        template: &str,
        n: &NumberRange,
        turns: bool,
    ) -> Div {
        let (preview, too_long) = NumberTemplate::split(template).map_or_else(
            |_| (String::new(), false),
            |parts| {
                (
                    single_line(&parts.expand(n.start)),
                    !self.composing && parts.max_chars(n) > MAX_STRING_CHARS,
                )
            },
        );
        let fields = [
            (Field::Start, "시작"),
            (Field::Min, "최소"),
            (Field::Max, "최대"),
        ];
        let invalid = |field: Field| view.search.inputs[field as usize].invalid_number();
        let error = fields
            .iter()
            .any(|(field, _)| invalid(*field))
            .then_some("시작, 최소, 최대는 32비트 정수로 입력하세요");
        self.column()
            .child(
                self.row()
                    .items_start()
                    .gap(self.px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(|| "search-template".into())
                            .child(widgets::level_frame(
                                self.field(view, Field::Value, Some("{n}을 포함한 정규식")),
                                self.value_level(ready, 0, self.composing),
                                self.theme,
                                self.scale,
                            )),
                    )
                    .children(self.copy_button(
                        ready,
                        "search-copy-expression-0".into(),
                        ready.string_at(0),
                    )),
            )
            .child(
                self.row()
                    .gap(self.px(12.))
                    .children(fields.map(|(field, label)| {
                        let outside = field.id() == Field::Start.id()
                            && self.number_errors == 0
                            && !n.contains_start();
                        self.row()
                            .child(self.caption(label, self.theme.colors.muted_text))
                            .child(
                                widgets::invalid_frame(
                                    self.field(view, field, None),
                                    !self.composing && (invalid(field) || outside),
                                    self.theme,
                                    self.scale,
                                )
                                .w(self.px(64.)),
                            )
                    }))
                    .child(self.tools(
                        view,
                        ready,
                        error,
                        self.wheel_hint(preview, too_long, turns),
                    )),
            )
    }
}
