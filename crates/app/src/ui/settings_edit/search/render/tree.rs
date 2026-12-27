use exile_core::{
    search_strings::{EntryBody, List, UNIVERSAL_ID, string_page_indices},
    settings::{HotkeyTarget, SettingKey},
};
use gpui::{Div, FontWeight, MouseButton, Stateful, div, prelude::*};

use super::super::super::{
    super::context_menu::MenuTarget,
    SettingsSection,
    reorder::{self, DraggedRow, GRIP_WIDTH},
    rows::KeyBox,
};
use super::super::{
    AddTo, Edit, EntryKind, Field, ReadyState, RowGroup, SearchTarget, SettingsWindow, TreeRow,
};
use super::SearchSection;
use crate::copy::action;
use crate::omni::CalibrationNeed;
use crate::ui::theme::{self};
use crate::ui::widgets::{self, ButtonKind, HintInput, single_line};

/// 항목 줄이 목록 이름과 나란해지는 들여쓰기.
const ENTRY_INDENT: f32 = 16.;
const MORE_WIDTH: f32 = 20.;
const CALIBRATION_WIDTH: f32 = 30.;

impl SearchSection<'_, '_> {
    pub(super) fn tree(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let issues = self.visible_issues(ready);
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
                        self.theme.colors.warning
                    } else {
                        self.theme.colors.danger_text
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
        // 화면 전체가 흐릴 때 한 번 더 흐리게 하지 않는다.
        let page_on = !view.feature_is_off(SettingsSection::SearchStrings);
        let rows = ready.tree_rows().into_iter().enumerate().map(|(at, row)| {
            let (element, off) = match row {
                TreeRow::NewUniversal => (self.universal_header(view, None), false),
                TreeRow::List(index) => {
                    let list = &ready.draft.lists[index];
                    let row = self.list_row(view, ready, index, dot(index, None));
                    (row, !list.enabled)
                }
                TreeRow::Entry(list, entry) => {
                    let row = self.entry_row(ready, list, entry, dot(list, Some(entry)));
                    let list = &ready.draft.lists[list];
                    (row, !list.enabled || !list.entries[entry].enabled())
                }
                TreeRow::Add(to) => {
                    let row = self.add_entry_row(to);
                    let list = match to {
                        AddTo::List(index) => Some(index),
                        AddTo::Universal => {
                            (0..ready.draft.lists.len()).find(|&index| ready.is_universal(index))
                        }
                    };
                    match list {
                        Some(index) => (
                            self.drop_at_end(ready, index, row),
                            !ready.draft.lists[index].enabled,
                        ),
                        None => (row, false),
                    }
                }
            };
            let starts_list = matches!(row, TreeRow::NewUniversal | TreeRow::List(_));
            let row = element.when(at > 0 && starts_list, |row| row.mt(self.px(8.)));
            widgets::dimmed(row, off && page_on)
        });
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h_0()
            .w(self.px(super::SEARCH_TREE_WIDTH))
            .max_w(gpui::relative(0.4))
            .min_w_0()
            .child(
                self.scroll(
                    "search-entries",
                    None,
                    self.lists_scroll,
                    self.column().gap_0().children(rows),
                )
                .flex_initial(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(self.px(10.))
                    .pt(self.px(8.))
                    .pb(self.px(10.))
                    .pr(self.scroll_gutter())
                    .child(
                        self.button(
                            "search-add-list",
                            self.add_label("목록 추가"),
                            ButtonKind::Normal,
                            true,
                            Edit::AddForm(true),
                        )
                        .w_full(),
                    )
                    .child(widgets::input_hint(
                        None,
                        &[(&[HintInput::Key("Alt+↑↓")], "순서 바꾸기")],
                        self.theme,
                        self.scale,
                    )),
            )
    }

    /// 고른 목록이나 항목의 `⋯`. 좁은 칸에 맞춰 다른 `⋯`보다 작다.
    fn more_button(&self, target: MenuTarget) -> Stateful<Div> {
        SettingsWindow::menu_button("search-menu", target, self.theme, self.scale, self.cx)
            .size(self.px(MORE_WIDTH))
            .absolute()
            .right_0()
            // 숫자 오류로 아래 행이 클릭을 막아도 메뉴는 열고, 휠은 목록으로 보낸다.
            .block_mouse_except_scroll()
    }

    fn collapse_button(&self, ready: &ReadyState, index: usize) -> Stateful<Div> {
        let collapsed = ready.collapsed.contains(&ready.draft.lists[index].id);
        self.button(
            format!("search-list-{index}-collapse"),
            widgets::icon(
                if collapsed {
                    widgets::Icon::Forward
                } else {
                    widgets::Icon::Expand
                },
                self.px(14.),
            ),
            ButtonKind::Quiet,
            true,
            Edit::ToggleCollapsed(index),
        )
        .w(self.px(16.))
        .min_w_0()
        .h(self.px(24.))
        .px_0()
    }

    /// 범용 제목 줄. 범용만 여는 단축키 칸이 함께 있고, 기록하는 동안에는 칸이 줄 전체를 덮는다.
    fn universal_header(&self, view: &SettingsWindow, title: Option<Div>) -> Div {
        let target = HotkeyTarget::Setting(SettingKey::Universal);
        let recording = view.edits.recording_target() == Some(target);
        let key = div()
            .min_w_0()
            .debug_selector(|| "settings-universal".into())
            .child(view.key_box(target, KeyBox::Narrow, !self.busy, self.scale, self.cx));
        // 놓을 자리를 표시하는 테두리가 있는 다른 목록 줄과 높이를 맞춘다.
        let row = self
            .row()
            .gap_0()
            .min_h(self.px(28.) + theme::px(4., self.scale));
        if recording {
            return row.child(key.w_full());
        }
        let row = row.child(div().flex_shrink_0().w(self.px(GRIP_WIDTH)));
        let row = match title {
            Some(title) => row.child(title),
            None => row.child(
                div()
                    .flex_shrink_0()
                    .pl(self.px(16. + 6.))
                    .pr(self.px(4.))
                    .font_weight(FontWeight::BOLD)
                    .debug_selector(|| "search-universal".into())
                    .child("범용"),
            ),
        };
        row.child(div().flex_1())
            .child(key.w(self.px(104.)).flex_shrink(1.))
    }

    fn list_row(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        index: usize,
        dot: Option<Div>,
    ) -> Div {
        let list = &ready.draft.lists[index];
        let universal = list.id == UNIVERSAL_ID;
        let selected_list = ready.selected_list == Some(index);
        let selected = selected_list && ready.selected_entry.is_none();
        let dragged = DraggedRow::new(RowGroup::List.token(), index, single_line(&list.name));
        // 글자만 단추 자리를 비운다. 단추가 없을 때는 줄 끝까지 눌러 고를 수 있다.
        let actions = if universal {
            MORE_WIDTH
        } else {
            MORE_WIDTH + CALIBRATION_WIDTH
        };
        let choice = self
            .row_choice(
                format!("search-list-{index}"),
                self.row()
                    .gap(self.px(3.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(single_line(&list.name)),
                    )
                    .children(dot)
                    .when(!universal, |row| {
                        row.child(
                            self.caption(
                                list.entries.len().to_string(),
                                self.theme.colors.muted_text,
                            )
                            .font_weight(FontWeight::NORMAL)
                            .debug_selector(move || format!("search-list-{index}-count")),
                        )
                    }),
                selected,
                Edit::Select(index, None),
            )
            .pr(self.px(4. + actions))
            .min_h(self.px(24.))
            .h(self.px(24.));
        let collapse = self.collapse_button(ready, index);
        let target = MenuTarget::Search(SearchTarget::List(index));
        let menu = SettingsWindow::menu_on_right_click(target.clone(), self.cx);
        let more = selected.then(|| self.more_button(target));
        if universal {
            let title = self
                .row()
                .relative()
                .gap_0()
                .flex_shrink(1.)
                .min_w_0()
                .child(collapse)
                .child(choice.flex_initial())
                .children(more);
            return self
                .universal_header(view, Some(title))
                .on_mouse_down(MouseButton::Right, menu);
        }
        let row = self
            .row()
            .relative()
            .gap_0()
            .h(self.px(28.))
            .child(reorder::grip(
                dragged.clone(),
                self.movable(RowGroup::List, index),
                selected,
                self.theme,
                self.scale,
            ))
            .child(collapse)
            .child(dragged.measure(choice))
            .on_mouse_down(MouseButton::Right, menu)
            .when(list.enabled, |row| {
                row.child(self.calibration_slot(view, list, index, selected_list))
            })
            .children(more);
        self.drop_target(row, RowGroup::List, index, true)
    }

    /// 제목 줄 끝의 `보정`. 고르지 않은 목록에서는 보정이 필요하다는 점만 보이고, 올리면 단추가 된다.
    fn calibration_slot(
        &self,
        view: &SettingsWindow,
        list: &List,
        index: usize,
        selected: bool,
    ) -> Div {
        let needed = self.calibration_need(view, &list.id) != CalibrationNeed::Ready;
        let row_group = format!("{}-{index}-row", RowGroup::List.token());
        div()
            .absolute()
            .right(self.px(MORE_WIDTH))
            .cursor_default()
            // 아래의 목록 선택만 막고, 행의 호버와 목록 스크롤은 유지한다.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(self.px(CALIBRATION_WIDTH))
            .h(self.px(22.))
            .when(needed && !selected, |slot| {
                slot.child(
                    div()
                        .w(self.px(4.))
                        .h(self.px(4.))
                        .rounded_full()
                        .bg(self.theme.colors.warning)
                        .group_hover(row_group.clone(), |style| style.opacity(0.)),
                )
            })
            .child(
                self.calibration_button(view, list, index, true)
                    .absolute()
                    .right_0()
                    .h(self.px(22.))
                    .px(self.px(3.))
                    .text_size(self.px(theme::TEXT_SUB))
                    .when(!selected, |button| {
                        button
                            .opacity(0.)
                            .group_hover(row_group, |style| style.opacity(1.))
                    }),
            )
    }

    fn entry_row(
        &self,
        ready: &ReadyState,
        list_index: usize,
        entry_index: usize,
        dot: Option<Div>,
    ) -> Div {
        let entry = &ready.draft.lists[list_index].entries[entry_index];
        let selected_list = ready.selected_list == Some(list_index);
        let selected = selected_list && ready.selected_entry == Some(entry_index);
        let badge = match &entry.body {
            EntryBody::Strings(strings) => string_page_indices(strings).count().to_string(),
            EntryBody::Template { .. } => "숫자".into(),
        };
        let group = format!("search-entry-{list_index}");
        let target = MenuTarget::Search(SearchTarget::Entry {
            list: list_index,
            entry: entry_index,
        });
        let dragged = DraggedRow::new(group.clone(), entry_index, single_line(&entry.name))
            .suffix(badge.clone());
        let choice = dragged.measure(
            self.row_choice(
                if selected_list {
                    format!("search-entry-{entry_index}")
                } else {
                    format!("search-list-{list_index}-entry-{entry_index}")
                },
                self.row()
                    .gap(self.px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(single_line(&entry.name)),
                    )
                    .children(dot)
                    .child(
                        self.caption(badge, self.theme.colors.muted_text)
                            .font_weight(FontWeight::NORMAL)
                            .debug_selector(move || {
                                format!("search-list-{list_index}-entry-{entry_index}-count")
                            }),
                    ),
                selected,
                Edit::Select(list_index, Some(entry_index)),
            )
            .pr(self.px(4. + MORE_WIDTH))
            .min_h(self.px(24.))
            .h(self.px(24.)),
        );
        let row = self
            .row()
            .relative()
            .gap_0()
            .h(self.px(26.))
            .pl(self.px(ENTRY_INDENT))
            .child(
                reorder::grip(
                    dragged,
                    self.movable(RowGroup::Entry, entry_index),
                    selected,
                    self.theme,
                    self.scale,
                )
                .when(selected_list, |grip| {
                    grip.debug_selector(move || format!("search-entry-{entry_index}-handle"))
                }),
            )
            .child(choice)
            .children(selected.then(|| self.more_button(target.clone())))
            .on_mouse_down(
                MouseButton::Right,
                SettingsWindow::menu_on_right_click(target, self.cx),
            );
        reorder::drop_target(
            row,
            group,
            entry_index,
            true,
            self.scale,
            self.cx,
            move |this, from, to, window, cx| {
                this.search_action(Edit::MoveEntry(list_index, from, to), window, cx);
            },
        )
    }

    /// 항목을 추가 줄에 놓으면 목록의 끝으로 간다.
    fn drop_at_end(&self, ready: &ReadyState, list: usize, row: Div) -> Div {
        let Some(last) = ready.draft.lists[list].entries.len().checked_sub(1) else {
            return row;
        };
        reorder::drop_target(
            row,
            format!("search-entry-{list}"),
            last,
            true,
            self.scale,
            self.cx,
            move |this, from, to, window, cx| {
                this.search_action(Edit::MoveEntry(list, from, to), window, cx);
            },
        )
    }

    /// 목록 안에 항목을 더하는 글줄(R12). 숫자 항목은 오른쪽 끝에서 더한다.
    fn add_entry_row(&self, to: AddTo) -> Div {
        let id = match to {
            AddTo::Universal => "search-universal".to_owned(),
            AddTo::List(index) => format!("search-list-{index}"),
        };
        let line = |id: String, label: &'static str, kind| {
            self.button(
                id,
                self.add_label(label),
                ButtonKind::Quiet,
                true,
                Edit::AddEntry(to, kind),
            )
            .h(self.px(24.))
            .px(self.px(6.))
        };
        self.row()
            .gap_0()
            .h(self.px(26.))
            .pl(self.px(ENTRY_INDENT + GRIP_WIDTH))
            .child(
                line(format!("{id}-add"), "항목 추가", EntryKind::Strings)
                    .flex_shrink(1.)
                    .min_w_0()
                    .overflow_hidden(),
            )
            .child(div().flex_1())
            .child(line(format!("{id}-add-number"), "숫자", EntryKind::Number))
    }

    pub(super) fn editor(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        window: &gpui::Window,
    ) -> Div {
        let panel = self.column().flex_shrink_0();
        if ready.adding_list {
            let error = ready.new_list_id_error();
            let id_field = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .w_full()
                .gap(self.theme.px(3., self.scale))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(self.px(8.))
                        .min_w_0()
                        .child(
                            widgets::settings_secondary("목록 ID", self.theme, self.scale)
                                .flex_shrink_0(),
                        )
                        .when_some(error.filter(|_| !self.composing), |row, message| {
                            row.child(
                                widgets::settings_field_message(
                                    "search-new-id-error",
                                    crate::session::NoticeLevel::Error,
                                    message,
                                    self.theme,
                                    self.scale,
                                )
                                .debug_selector(|| "search-new-id-error".into()),
                            )
                        }),
                )
                .child(widgets::invalid_frame(
                    self.field(view, Field::NewId, None),
                    error.is_some() && !self.composing,
                    self.theme,
                    self.scale,
                ));
            return panel
                .child(self.caption(
                    if ready.duplicate_list.is_some() {
                        "목록 복제"
                    } else {
                        "새 목록"
                    },
                    self.theme.colors.muted_text,
                ))
                .child(id_field)
                .child(self.labeled_field(view, Field::NewName, "목록 이름", None))
                .child(
                    self.row()
                        .justify_end()
                        .child(self.button(
                            "search-add-list-cancel",
                            action::CANCEL,
                            ButtonKind::Quiet,
                            true,
                            Edit::AddForm(false),
                        ))
                        .child(self.button(
                            "search-add-list-submit",
                            action::ADD,
                            ButtonKind::Primary,
                            error.is_none(),
                            Edit::AddList,
                        )),
                );
        }
        let Some((list_index, list)) = ready.selected_list.zip(ready.list()) else {
            return panel;
        };
        if let Some(entry) = ready.entry() {
            let context = view.session.read(self.cx).session.search_context();
            let mut visible = list.entries.iter().filter(|other| other.visible(context));
            // 범용은 항목 안에서만 돌고, 나머지는 보이는 다음 항목으로도 넘어간다.
            let turns = list.enabled
                && entry.visible(context)
                && (entry.scrollable() || list.id != UNIVERSAL_ID && visible.nth(1).is_some());
            return panel
                .gap(self.px(theme::SETTINGS_GROUP_GAP))
                .child(self.field(view, Field::EntryName, None).flex_initial())
                .child(match &entry.body {
                    EntryBody::Strings(strings) => self.strings(view, ready, strings, turns),
                    EntryBody::Template { template, n } => {
                        self.template(view, ready, template, n, turns)
                    }
                })
                .when(list.id != UNIVERSAL_ID, |panel| {
                    panel.child(self.conditions(view, ready, &entry.when, window))
                });
        }
        let need = self.calibration_need(view, &list.id);
        panel
            .child(
                self.row()
                    .gap(self.px(10.))
                    .child(self.field(view, Field::ListName, None))
                    .child(self.bind_button(
                        div().cursor_pointer().child(widgets::settings_toggle(
                            list.enabled,
                            self.theme,
                            self.scale,
                        )),
                        "search-list-enabled".into(),
                        self.button_enabled(true, Edit::ToggleEnabled(list_index)),
                        Edit::ToggleEnabled(list_index),
                    )),
            )
            .when(list.enabled || list.id == UNIVERSAL_ID, |panel| {
                panel.child(
                    self.caption(
                        self.calibration_label(view, &list.id, need),
                        self.theme.colors.muted_text,
                    )
                    .whitespace_normal()
                    .debug_selector(move || format!("search-calibration-{need:?}")),
                )
            })
            .when(list.id != UNIVERSAL_ID, |panel| {
                panel.child(
                    self.row()
                        .child(self.calibration_button(view, list, list_index, false))
                        .when(list.enabled && need == CalibrationNeed::Ready, |row| {
                            row.child(self.calibration_test_button(view, list_index))
                                .children(self.calibration_test_caption(view, &list.id))
                        })
                        .when(list.enabled && need != CalibrationNeed::Ready, |row| {
                            row.child(
                                widgets::settings_secondary(
                                    "게임에서 이 목록의 창을 연 채 [보정]을 누르세요",
                                    self.theme,
                                    self.scale,
                                )
                                .flex_1()
                                .min_w_0(),
                            )
                        }),
                )
            })
    }
}
