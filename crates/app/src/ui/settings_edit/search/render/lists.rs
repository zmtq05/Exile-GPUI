use exile_core::{
    search_strings::{
        Condition, Entry, EntryBody, List, NumberRange, UNIVERSAL_ID, string_page_indices,
    },
    settings::{HotkeyTarget, SettingKey},
};
use gpui::{Div, FontWeight, MouseButton, div, prelude::*};

use super::super::super::{
    super::context_menu::MenuTarget,
    SettingsSection,
    reorder::{self, DraggedRow},
    rows::KeyBox,
};
use super::super::{
    AddTo, Edit, Field, PageRow, ReadyState, Reveal, RowGroup, SearchTarget, SettingsWindow,
    StringAt,
};
use super::{SearchSection, issue_level};
use crate::copy::action;
use crate::omni::CalibrationNeed;
use crate::session::NoticeLevel;
use crate::ui::theme;
use crate::ui::widgets::{self, ButtonKind, HintInput, single_line};

const NAME_WIDTH: f32 = 160.;
const SUMMARY_WIDTH: f32 = 150.;

impl SearchSection<'_, '_> {
    pub(super) fn lists(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        band_space: Option<gpui::Pixels>,
        window: &gpui::Window,
    ) -> Div {
        // 화면 전체가 흐릴 때 한 번 더 흐리게 하지 않는다.
        let page_on = !view.feature_is_off(SettingsSection::SearchStrings);
        let rows = ready.rows();
        let elements = rows.iter().enumerate().map(|(at, row)| {
            let header = |row: &PageRow| matches!(row, PageRow::NewUniversal | PageRow::List(_));
            let first = at == 0 || header(&rows[at - 1]);
            let last = rows.get(at + 1).is_none_or(header);
            let list = |index: usize| &ready.draft.lists[index];
            let (element, off) = match *row {
                PageRow::NewUniversal => return self.new_universal_header(view),
                PageRow::List(index) => {
                    return self
                        .list_header(view, ready, index, page_on)
                        .when(at > 0, |row| row.mt(self.px(12.)));
                }
                PageRow::ListSettings(index) => (
                    self.reveal(
                        self.list_settings(view, ready, list(index), index),
                        Reveal::Open,
                    ),
                    false,
                ),
                PageRow::Entry(index, entry)
                    if ready.selected_list == Some(index)
                        && ready.selected_entry == Some(entry) =>
                {
                    let open = self.open_entry(view, ready, index, entry, window);
                    (self.reveal(open, Reveal::Open), false)
                }
                PageRow::Entry(index, entry) => (
                    self.entry_row(ready, index, entry),
                    !list(index).enabled || !list(index).entries[entry].enabled(),
                ),
                PageRow::Empty(index) => (
                    div()
                        .flex()
                        .items_center()
                        .h(self.px(30.))
                        .px(self.px(8.))
                        .child(self.caption("항목 없음", self.theme.colors.muted_text)),
                    index.is_some_and(|index| !list(index).enabled),
                ),
            };
            div()
                .flex_shrink_0()
                .px(self.px(4.))
                .py(self.px(1.))
                .bg(self.theme.colors.settings_box)
                .when(first, |row| {
                    row.rounded_t(self.theme.radius(theme::Radius::Card, self.scale))
                })
                .when(last, |row| {
                    row.rounded_b(self.theme.radius(theme::Radius::Card, self.scale))
                })
                .when(!first, |row| {
                    row.border_t(theme::border_width(self.scale))
                        .border_color(self.theme.colors.line)
                })
                .child(widgets::dimmed(element, off && page_on))
        });
        let bottom = if ready.adding_list {
            self.reveal(self.add_list_form(view, ready), Reveal::AddList)
        } else {
            self.row()
                .gap(self.px(12.))
                .child(
                    self.button(
                        "search-add-list",
                        self.add_label("목록 추가"),
                        ButtonKind::Normal,
                        true,
                        Edit::AddForm(true),
                    )
                    .flex_1(),
                )
                .child(widgets::input_hint(
                    None,
                    &[(&[HintInput::Key("Alt+↑↓")], "순서 바꾸기")],
                    self.theme,
                    self.scale,
                ))
        };
        let viewport = self
            .column()
            .gap_0()
            .min_h_0()
            .flex_1()
            .pr(self.scroll_gutter())
            .children(elements)
            .child(bottom.mt(self.px(12.)).mb(self.px(10.)))
            // 띠에 가린 마지막 줄을 위로 올릴 수 있게 비운다.
            .children(band_space.map(|space| div().flex_shrink_0().h(space)))
            .id("search-entries")
            .debug_selector(|| "search-entries".into())
            .drag_over::<DraggedRow>(reorder::auto_scroll(
                self.scroll,
                self.theme.px(24., self.scale),
            ));
        widgets::scroll_area(viewport, self.scroll, "search-entries", self.scale)
            .flex_1()
            // 스크롤바는 화면 여백에 두고 칸은 제목 줄의 오른쪽 끝에 맞춘다.
            .mr(-self.scroll_gutter())
    }

    fn header(&self) -> Div {
        self.row().gap(self.px(4.)).h(self.px(28.)).mb(self.px(4.))
    }

    fn universal_key(&self, view: &SettingsWindow) -> Div {
        let target = HotkeyTarget::Setting(SettingKey::Universal);
        let recording = view.edits.recording_target() == Some(target);
        div()
            .flex_shrink_0()
            .w(self.px(if recording { 140. } else { 110. }))
            .debug_selector(|| "settings-universal".into())
            .child(view.key_box(target, KeyBox::Narrow, !self.busy, self.scale, self.cx))
    }

    fn new_universal_header(&self, view: &SettingsWindow) -> Div {
        self.header()
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::BOLD)
                    .debug_selector(|| "search-universal".into())
                    .child("범용"),
            )
            .child(self.universal_key(view))
            .child(self.add_entry_button("search-universal-add".into(), AddTo::Universal))
    }

    fn add_entry_button(&self, id: String, to: AddTo) -> gpui::Stateful<Div> {
        self.button(
            id,
            self.add_label("항목"),
            ButtonKind::Normal,
            true,
            Edit::AddEntry(to),
        )
        .h(self.px(24.))
        .text_size(self.px(theme::TEXT_SUB))
        .px(self.px(7.))
    }

    fn list_header(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        index: usize,
        page_on: bool,
    ) -> Div {
        let list = &ready.draft.lists[index];
        let universal = list.id == UNIVERSAL_ID;
        let open = ready.selected_list == Some(index) && ready.selected_entry.is_none();
        let dragged = DraggedRow::new(RowGroup::List.token(), index, single_line(&list.name));
        let title = self
            .row_choice(
                format!("search-list-{index}"),
                div().child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::BOLD)
                        .child(single_line(&list.name)),
                ),
                if open {
                    Edit::Close
                } else {
                    Edit::Select(index, None)
                },
            )
            .flex_initial()
            .min_h(self.px(24.))
            .h(self.px(24.))
            .ml(-self.px(6.));
        let issue = ready
            .visible_issues()
            .iter()
            .find(|issue| issue.list == index && issue.entry.is_none());
        let add_to = if universal {
            AddTo::Universal
        } else {
            AddTo::List(index)
        };
        let target = SearchTarget::List(index);
        let row =
            self.header()
                .mb_0()
                .child(widgets::dimmed(
                    div().flex().flex_initial().min_w_0().child(
                        dragged.bind(title, !universal && self.movable(RowGroup::List, index)),
                    ),
                    !list.enabled && page_on,
                ))
                .child(div().flex().flex_1().min_w_0().children(issue.map(|issue| {
                    widgets::settings_field_message(
                        gpui::SharedString::from(format!("search-list-{index}-issue")),
                        issue_level(issue),
                        issue.message.clone(),
                        self.theme,
                        self.scale,
                    )
                    .justify_start()
                })))
                .map(|row| {
                    if universal {
                        return row.child(self.universal_key(view));
                    }
                    row.when(list.enabled, |row| {
                        row.child(self.calibration_state(view, list, index))
                    })
                    .child(self.enabled_toggle(list, index).mx(self.px(4.)))
                })
                .child(self.more_button(format!("search-list-{index}-more"), target))
                .child(self.add_entry_button(format!("search-list-{index}-add"), add_to))
                .on_mouse_down(
                    MouseButton::Right,
                    SettingsWindow::menu_on_right_click(MenuTarget::Search(target), self.cx),
                );
        let row = if universal {
            reorder::reorder_frame(row, self.scale)
        } else {
            self.drop_target(row, RowGroup::List, index, true)
        };
        row.mb(self.px(2.))
    }

    fn enabled_toggle(&self, list: &List, index: usize) -> gpui::Stateful<Div> {
        self.bind_button(
            div().cursor_pointer().child(widgets::settings_toggle(
                list.enabled,
                self.theme,
                self.scale,
            )),
            format!("search-list-{index}-enabled").into(),
            self.button_enabled(true, Edit::ToggleEnabled(index)),
            Edit::ToggleEnabled(index),
        )
    }

    /// 화면 보정의 상태. 누르면 보정 단추가 있는 목록 설정을 펼친다.
    fn calibration_state(
        &self,
        view: &SettingsWindow,
        list: &List,
        index: usize,
    ) -> gpui::Stateful<Div> {
        let needed = self.calibration_need(view, &list.id) != CalibrationNeed::Ready;
        let (label, tone) = if needed {
            ("보정 필요", self.theme.colors.warning_text)
        } else {
            ("보정됨", self.theme.colors.muted_text)
        };
        let action = Edit::Select(index, None);
        let enabled = self.button_enabled(true, action);
        self.bind_button(
            widgets::settings_control_toned(
                label,
                ButtonKind::Normal.enabled(enabled),
                tone,
                self.theme,
                self.scale,
            )
            .h(self.px(24.))
            .px(self.px(7.))
            .text_size(self.px(theme::TEXT_SUB)),
            format!("search-calibrate-{index}").into(),
            enabled,
            action,
        )
    }

    fn list_settings(
        &self,
        view: &SettingsWindow,
        ready: &ReadyState,
        list: &List,
        index: usize,
    ) -> Div {
        let need = self.calibration_need(view, &list.id);
        let universal = list.id == UNIVERSAL_ID;
        debug_assert_eq!(ready.selected_list, Some(index));
        self.column()
            .px(self.px(4.))
            .py(self.px(6.))
            .child(
                self.row()
                    .gap(self.px(10.))
                    .child(self.field(view, Field::ListName, None))
                    .when(universal, |row| row.child(self.enabled_toggle(list, index))),
            )
            .child(
                self.row()
                    .when(!universal, |row| {
                        row.child(self.calibration_button(view, list, index))
                            .when(list.enabled && need == CalibrationNeed::Ready, |row| {
                                row.child(self.calibration_test_button(view, index))
                            })
                    })
                    .when(list.enabled || universal, |row| {
                        row.child(
                            self.caption(
                                self.calibration_label(view, &list.id, need),
                                self.theme.colors.muted_text,
                            )
                            .whitespace_normal()
                            .debug_selector(move || format!("search-calibration-{need:?}")),
                        )
                    })
                    .when(!universal && list.enabled, |row| {
                        if need == CalibrationNeed::Ready {
                            row.children(self.calibration_test_caption(view, &list.id))
                        } else {
                            row.child(
                                widgets::settings_secondary(
                                    "게임에서 이 목록의 창을 연 채 [보정]을 누르세요.",
                                    self.theme,
                                    self.scale,
                                )
                                .flex_1()
                                .min_w_0(),
                            )
                        }
                    }),
            )
    }

    fn entry_row(&self, ready: &ReadyState, list_index: usize, entry_index: usize) -> Div {
        let entry = &ready.draft.lists[list_index].entries[entry_index];
        let id = if ready.selected_list == Some(list_index) {
            format!("search-entry-{entry_index}")
        } else {
            format!("search-list-{list_index}-entry-{entry_index}")
        };
        let (preview, tag, copied) = match &entry.body {
            EntryBody::Strings(strings) => {
                let first = string_page_indices(strings).next();
                let tag = match string_page_indices(strings).count() {
                    0 => "비어 있음".into(),
                    1 => String::new(),
                    count => format!("{count}개"),
                };
                (first.map_or("", |index| &strings[index]), tag, first)
            }
            EntryBody::Template {
                template,
                n: NumberRange { min, max, .. },
            } => (template.as_str(), format!("{min}~{max}"), Some(0)),
        };
        let level = ready
            .visible_issues()
            .iter()
            .filter(|issue| issue.list == list_index && issue.entry == Some(entry_index))
            .min_by_key(|issue| issue.warning)
            .map(issue_level);
        let group = format!("search-entry-{list_index}");
        let target = MenuTarget::Search(SearchTarget::Entry {
            list: list_index,
            entry: entry_index,
        });
        let dragged = DraggedRow::new(group.clone(), entry_index, single_line(&entry.name))
            .suffix(tag.clone());
        let muted = self.theme.colors.muted_text;
        let count = format!("{id}-count");
        let choice = dragged.bind(
            self.row_choice(
                id.clone(),
                self.row()
                    .flex_shrink(1.)
                    .gap(self.px(8.))
                    .child(widgets::icon(widgets::Icon::Forward, self.px(14.)).text_color(muted))
                    .child(
                        div()
                            .flex_shrink(1.)
                            .w(self.px(NAME_WIDTH))
                            .min_w(self.px(60.))
                            .truncate()
                            .child(single_line(&entry.name)),
                    )
                    .child(
                        self.caption(single_line(preview), muted)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(level.map(|level| {
                        widgets::notice_icon(level, self.px(14.), self.theme).flex_shrink_0()
                    }))
                    .when(!tag.is_empty(), |row| {
                        row.child(self.caption(tag, muted).debug_selector(move || count))
                    })
                    .children(condition_summary(entry).map(|summary| {
                        self.caption(summary, muted)
                            .max_w(self.px(SUMMARY_WIDTH))
                            .truncate()
                    })),
                Edit::Select(list_index, Some(entry_index)),
            )
            .min_h(self.px(28.))
            .h(self.px(28.)),
            self.movable(RowGroup::Entry, entry_index),
        );
        let row = self
            .row()
            .gap(self.px(4.))
            .child(choice)
            .children(self.copy_button(
                ready,
                format!("{id}-copy"),
                Some(StringAt {
                    list: list_index,
                    entry: entry_index,
                    string: copied.unwrap_or(0),
                }),
            ))
            .on_mouse_down(
                MouseButton::Right,
                SettingsWindow::menu_on_right_click(target, self.cx),
            );
        self.entry_drop_target(row, list_index, entry_index)
    }

    pub(super) fn entry_drop_target(&self, row: Div, list: usize, entry: usize) -> Div {
        reorder::drop_target(
            row,
            format!("search-entry-{list}"),
            entry,
            true,
            self.scale,
            self.cx,
            move |this, from, to, window, cx| {
                this.search_action(Edit::MoveEntry(list, from, to), window, cx);
            },
        )
    }

    fn add_list_form(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let error = ready.new_list_id_error();
        let shown = error.filter(|_| !self.composing && !ready.new_id_text.is_empty());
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
                    .when_some(shown, |row, message| {
                        row.child(
                            widgets::settings_field_message(
                                "search-new-id-error",
                                NoticeLevel::Error,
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
                shown.is_some(),
                self.theme,
                self.scale,
            ));
        self.column()
            .child(widgets::settings_title(
                if ready.duplicate_list.is_some() {
                    "목록 복제"
                } else {
                    "새 목록"
                },
                self.theme,
                self.scale,
            ))
            .child(
                self.column()
                    .p(self.px(8.))
                    .rounded(self.theme.radius(theme::Radius::Card, self.scale))
                    .bg(self.theme.colors.settings_box)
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
                                ButtonKind::Normal,
                                error.is_none(),
                                Edit::AddList,
                            )),
                    ),
            )
    }
}

/// 접은 줄에 보일 조건. 묶음이 하나면 내용을, 여럿이면 수를 보인다.
fn condition_summary(entry: &Entry) -> Option<String> {
    let mut groups = entry.when.iter().filter(|condition| !condition.is_empty());
    let Condition {
        town,
        level,
        previous,
    } = groups.next()?;
    let more = groups.count();
    if more > 0 {
        return Some(format!("조건 {}개", more + 1));
    }
    let bound = |bound: Option<u32>| bound.map_or_else(String::new, |level| level.to_string());
    let areas = [town, previous].into_iter().flatten().flatten().cloned();
    let level = level.map(|level| format!("레벨 {}~{}", bound(level.min), bound(level.max)));
    Some(areas.chain(level).collect::<Vec<_>>().join(", "))
}
