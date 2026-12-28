use crate::copy::{action, notice};
use crate::omni::CalibrationNeed;
use crate::session::NoticeLevel;
use crate::ui::settings_window::CalibrationTestResult;
use exile_core::search_strings::{
    MAX_STRING_CHARS, NumberRange, UNIVERSAL_ID, string_page_indices,
};
use gpui::{ClickEvent, Context, Div, ScrollHandle, SharedString, Stateful, div, prelude::*};

use super::super::{
    super::{page_hold::PageHold, undo::Deleted},
    SettingHint, SettingsSection,
    reorder::{self, DraggedRow},
};
use super::{
    Action, Edit, Field, LoadState, ReadyState, RowAction, RowGroup, SearchStatus, SettingsWindow,
};
use crate::ui::{
    text_input::COPY_ERROR,
    theme::{self, Theme},
    widgets::{
        self, ButtonKind, Disable as _, HintInput, MousePart, TRACK_WIDTH, is_press, single_line,
    },
};

mod conditions;
mod tree;

/// 정규식 화면의 목록 칸 너비, 두 칸 사이(1x 기준). 목록 칸은 스크롤바 자리를 포함한다.
pub(in crate::ui::settings_window) const SEARCH_TREE_WIDTH: f32 = 204.;
pub(in crate::ui::settings_window) const SEARCH_COLUMN_GAP: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum SearchPageNotice {
    Status,
    CopyError,
    Issues,
}

impl ReadyState {
    fn visible_issues(&self) -> &[exile_core::search_strings::Issue] {
        if self.render_composing {
            &[]
        } else {
            &self.render_issues
        }
    }
}

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn prepare_search_render(&mut self, cx: &gpui::App) {
        let composing = self
            .search
            .inputs()
            .any(|input| input.read(cx).is_composing());
        if let LoadState::Ready(ready) = &mut self.search.state {
            // 지역 이름은 경고만 추가한다. 조합 중에도 다른 문자열의 테두리와 저장 가능 여부는 갱신한다.
            let names = (!composing).then(|| &self.session.read(cx).session.pack().names);
            ready.render_composing = composing;
            ready.render_issues = ready.draft.issues(names);
        }
    }

    /// 지금 알릴 것 모두. 어느 것을 보일지는 `PageMessage::rank`가 정한다.
    pub(in crate::ui::settings_window) fn search_page_notices(
        &self,
    ) -> impl Iterator<Item = SearchPageNotice> {
        let notices = match &self.search.state {
            LoadState::Ready(ready) => [
                ready.status.is_some().then_some(SearchPageNotice::Status),
                ready
                    .copy_feedback
                    .failed()
                    .then_some(SearchPageNotice::CopyError),
                (!ready.visible_issues().is_empty()).then_some(SearchPageNotice::Issues),
            ],
            LoadState::Idle | LoadState::Loading(_) | LoadState::Broken { .. } => [None; 3],
        };
        notices.into_iter().flatten()
    }

    pub(in crate::ui::settings_window) fn render_search_page_notice(
        &self,
        notice: SearchPageNotice,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let LoadState::Ready(ready) = &self.search.state else {
            return div();
        };
        self.search_ui(scale, cx).render_page_notice(notice, ready)
    }
    fn guard_search_input(
        &mut self,
        _: &gpui::MouseDownEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_busy(cx) {
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    pub(in crate::ui::settings_window) fn search_section(
        &self,
        window: &gpui::Window,
        band_space: Option<gpui::Pixels>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let ui = self.search_ui(scale, cx);
        let content = ui
            .column()
            .flex_1()
            .min_h_0()
            .debug_selector(|| "search-editor".into());
        let content = match &self.search.state {
            LoadState::Loading(None) => content.child(
                div()
                    .text_color(ui.theme.colors.muted_text)
                    .debug_selector(|| "search-saving".into())
                    .child("저장 중…"),
            ),
            LoadState::Idle | LoadState::Loading(Some(_)) => content.child(
                div()
                    .text_color(ui.theme.colors.muted_text)
                    .child("정규식 읽는 중…"),
            ),
            LoadState::Broken { message } => content
                .child(
                    div().debug_selector(|| "search-broken".into()).child(
                        widgets::settings_notice(NoticeLevel::Error, message, ui.theme, ui.scale)
                            .debug_selector(|| format!("search-broken-message:{message}")),
                    ),
                )
                .child(ui.row().child(ui.button(
                    "search-reload",
                    action::RELOAD,
                    ButtonKind::Normal,
                    true,
                    Action::Reload,
                ))),
            LoadState::Ready(ready) => content.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(ui.px(SEARCH_COLUMN_GAP))
                    .child(ui.tree(self, ready))
                    .child(
                        ui.scroll(
                            "search-entry-editor",
                            None,
                            ui.editor_scroll,
                            // 띠에 가린 마지막 줄을 위로 올릴 수 있게 비운다.
                            ui.column()
                                .flex_shrink_0()
                                .gap_0()
                                .child(ui.editor(self, ready, window))
                                .children(band_space.map(|space| div().flex_shrink_0().h(space))),
                        )
                        .flex_1()
                        .min_w_0()
                        // 스크롤바는 화면 여백에 두고 칸은 제목 줄의 오른쪽 끝에 맞춘다.
                        .mr(-ui.scroll_gutter()),
                    ),
            ),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            // 큰 글꼴에서 본문 스크롤 범위에 편집기와 목록의 끝까지 포함한다.
            .min_h(ui.px(260.))
            .child(content.disabled(self.feature_is_off(SettingsSection::SearchStrings)))
    }
    pub(in crate::ui::settings_window) fn search_footer(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let LoadState::Ready(ready) = &self.search.state else {
            return None;
        };
        Some(self.search_ui(scale, cx).footer(self, ready))
    }

    pub(in crate::ui::settings_window::editing) fn search_ui<'a, 'app>(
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
            busy: self.search_busy(cx),
            composing: matches!(&self.search.state, LoadState::Ready(ready) if ready.render_composing),
            number_errors: self.search.number_errors(),
        }
    }
}

pub(in crate::ui::settings_window::editing) struct SearchSection<'a, 'a_app> {
    theme: &'a Theme,
    names: &'a exile_core::datapack::Names,
    scale: f32,
    cx: &'a Context<'a_app, SettingsWindow>,
    lists_scroll: &'a ScrollHandle,
    editor_scroll: &'a ScrollHandle,
    issues_scroll: &'a ScrollHandle,
    busy: bool,
    composing: bool,
    number_errors: usize,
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

    /// 스크롤 영역 오른쪽에 비우는 스크롤바 자리.
    fn scroll_gutter(&self) -> gpui::Pixels {
        self.px(4.) + theme::px(TRACK_WIDTH, self.scale)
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
            .py(self.theme.px(4., self.scale))
            .pr(self.scroll_gutter())
            .id(id)
            .debug_selector(move || id.into())
            .on_scroll(self.cx.listener(SettingsWindow::on_page_scroll))
            .drag_over::<DraggedRow>(reorder::auto_scroll(handle, self.theme.px(24., self.scale)));
        widgets::scroll_area(viewport, handle, id, self.scale)
            .when(height.is_some(), |view| view.flex_shrink_0())
    }

    fn add_label(&self, label: &'static str) -> Div {
        widgets::settings_add_label(label, self.theme, self.scale).flex_shrink_0()
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl IntoElement,
        kind: ButtonKind,
        valid: bool,
        action: impl Into<Action>,
    ) -> Stateful<Div> {
        let action = action.into();
        let enabled = self.button_enabled(valid, action);
        self.bind_button(
            widgets::settings_control_content(label, kind.enabled(enabled), self.theme, self.scale),
            id.into(),
            enabled,
            action,
        )
    }

    fn button_enabled(&self, valid: bool, action: impl Into<Action>) -> bool {
        valid && !self.busy && (self.number_errors == 0 || !action.into().needs_valid_number())
    }

    fn bind_button(
        &self,
        button: Div,
        id: SharedString,
        enabled: bool,
        action: impl Into<Action>,
    ) -> Stateful<Div> {
        let action = action.into();
        let copy_expression = matches!(action, Action::CopyExpression(_));
        let keep_focus = matches!(
            action,
            Action::CopyExpression(_)
                | Action::Edit(
                    Edit::ToggleCollapsed(_)
                        | Edit::AddString
                        | Edit::String(RowAction::Select(_))
                        | Edit::AddEntry(..)
                        | Edit::Entry(RowAction::Move(..))
                )
        );
        button
            .id(id.clone())
            .debug_selector(move || {
                if copy_expression && !enabled {
                    format!("{id}-disabled")
                } else {
                    id.to_string()
                }
            })
            .capture_any_mouse_down(self.cx.listener(
                move |this, event: &gpui::MouseDownEvent, window, cx| {
                    let busy = this.search_busy(cx);
                    let blocked = busy
                        || (action.needs_valid_number() && this.search.has_number_parse_error());
                    if blocked || keep_focus {
                        window.prevent_default();
                    }
                    if busy || (blocked && event.button != gpui::MouseButton::Right) {
                        cx.stop_propagation();
                    }
                },
            ))
            // 터치를 동작마다 다르게 받아 `pressable`을 쓰지 않는다.
            .when(enabled, |button| {
                #[allow(clippy::disallowed_methods, reason = "터치를 동작마다 다르게 받는다")]
                button.on_click(self.cx.listener(move |this, event, window, cx| {
                    let activate = match event {
                        ClickEvent::Mouse(_) | ClickEvent::Keyboard(_) => is_press(event),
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
        self.input(field, id.into(), placeholder)
    }

    fn input(
        &self,
        field: &super::SearchInput,
        id: String,
        placeholder: Option<&'static str>,
    ) -> Div {
        if let Some(value) = &field.read_only {
            if id.starts_with("search-string-input-") {
                return widgets::read_only_field(
                    "제어 문자 포함: search_strings.toml에서 편집하세요",
                    self.theme,
                    self.scale,
                )
                .border_dashed()
                .debug_selector(move || format!("{id}-read-only"))
                .text_size(self.px(theme::TEXT_SUB));
            }
            return self
                .column()
                .flex_1()
                .min_w_0()
                .debug_selector(move || format!("{id}-read-only"))
                .child(
                    widgets::read_only_field(
                        value.escape_debug().to_string(),
                        self.theme,
                        self.scale,
                    )
                    .border_dashed(),
                )
                .child(
                    div()
                        .text_color(self.theme.colors.muted_text)
                        .child("줄바꿈이나 탭 같은 제어 문자가 있어 search_strings.toml에서 직접 편집해야 합니다"),
                );
        }
        let input = &field.entity;
        let text = input.read(self.cx).text();
        widgets::input_with_placeholder(
            input.clone(),
            placeholder.filter(|_| text.is_empty()),
            self.theme,
            self.scale,
        )
        .debug_selector(move || id)
        .capture_any_mouse_down(self.cx.listener(SettingsWindow::guard_search_input))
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
            .child(widgets::settings_secondary(label, self.theme, self.scale))
            .child(self.field(view, key, placeholder))
    }

    fn row_choice(
        &self,
        id: String,
        content: Div,
        selected: bool,
        action: impl Into<Action>,
    ) -> Stateful<Div> {
        let action = action.into();
        let enabled = self.button_enabled(true, action);
        let row = widgets::settings_choice(selected, self.theme, self.scale)
            .when(enabled, |row| {
                widgets::settings_control_hover(row, selected, self.theme)
            })
            .text_color(if enabled {
                self.theme.colors.text
            } else {
                self.theme.colors.muted_text
            })
            .pl(self.theme.px(6., self.scale))
            .pr(self.theme.px(4., self.scale))
            .flex_1()
            .min_w_0()
            .child(content.w_full());
        self.bind_button(row, id.into(), enabled, action)
    }

    fn movable(&self, group: RowGroup, index: usize) -> bool {
        self.button_enabled(true, group.wrap(RowAction::Move(index, index)))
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

    pub(in crate::ui::settings_window::editing) fn calibration_need(
        &self,
        view: &SettingsWindow,
        id: &str,
    ) -> CalibrationNeed {
        view.search
            .calibration
            .get(id)
            .map_or(CalibrationNeed::NotCalibrated, |(need, _)| *need)
    }

    pub(in crate::ui::settings_window::editing) fn calibration_label(
        &self,
        view: &SettingsWindow,
        id: &str,
        need: CalibrationNeed,
    ) -> String {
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
            CalibrationNeed::ContextMismatch => "캡처 환경이 달라 다시 보정 필요".into(),
            CalibrationNeed::FileMissing => "보정 파일 없음".into(),
            CalibrationNeed::InvalidCalibration => "보정 데이터 읽기 또는 검증 실패".into(),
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
        let unavailable = if !list.enabled {
            Some(notice::CALIBRATION_NEEDS_LIST)
        } else if !view.search.game_connected {
            Some("게임 연결 필요")
        } else if !view.search.calibration_hook_ready {
            Some(notice::INPUT_HOOK_UNAVAILABLE)
        } else if !view.search.calibration.contains_key(&list.id) {
            Some("저장 후 보정")
        } else {
            None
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
            if ready || compact {
                ButtonKind::Quiet
            } else {
                ButtonKind::Normal
            },
            unavailable.is_none(),
            Action::Calibrate(index),
        )
        .when(!compact && !list.enabled, |button| {
            button.debug_selector(|| format!("search-calibrate-editor:{label}"))
        })
        .when_some(unavailable.filter(|_| compact), |button, reason| {
            button.tooltip(move |_, cx| cx.new(|_| SettingHint::Text(reason)).into())
        })
    }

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

    pub(in crate::ui::settings_window::editing) fn calibration_test_caption(
        &self,
        view: &SettingsWindow,
        id: &str,
    ) -> Option<Stateful<Div>> {
        let (_, result) = view
            .search
            .calibration_test
            .as_ref()
            .filter(|(test_id, _)| test_id == id)?;
        let (level, text) = match result {
            CalibrationTestResult::Found => (NoticeLevel::Success, "테스트: 화면에서 찾음"),
            CalibrationTestResult::NotFound => (
                NoticeLevel::Error,
                "테스트: 찾지 못함. 게임에서 보정한 화면을 열고 다시 누르세요",
            ),
            CalibrationTestResult::Failed => (NoticeLevel::Error, "테스트: 화면 캡처 실패"),
        };
        let selector = format!("search-calibration-test-{result:?}");
        Some(
            widgets::settings_field_message(
                SharedString::from(format!("search-calibration-test-{id}")),
                level,
                text,
                self.theme,
                self.scale,
            )
            .justify_start()
            .debug_selector(move || selector),
        )
    }

    fn caption(&self, text: impl Into<SharedString>, color: gpui::Rgba) -> Div {
        div()
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_size(self.theme.px(theme::TEXT_SUB, self.scale))
            .text_color(color)
            .child(text.into())
    }

    /// 구역 제목 줄. 정규식을 만드는 사이트가 오른쪽 끝에 있다.
    fn body_title(&self, view: &SettingsWindow, title: &'static str) -> Div {
        self.row()
            .child(widgets::settings_title(title, self.theme, self.scale).flex_1())
            .child(view.poe_re_link(self.scale, self.cx))
    }

    /// 붙여넣을 순서나 글과 휠 안내. 비어도 자리를 지켜 아래 줄을 밀지 않는다.
    fn wheel_line(&self, text: impl Into<SharedString>, color: gpui::Rgba, turns: bool) -> Div {
        let text = text.into();
        self.row()
            .gap(self.px(10.))
            .h(self.px(20.))
            .when(!text.is_empty(), |row| {
                row.child(
                    self.caption(text, color)
                        .flex_initial()
                        .min_w_0()
                        .truncate(),
                )
            })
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

    fn copy_button(&self, ready: &ReadyState, string: usize) -> Stateful<Div> {
        let action = Action::CopyExpression(string);
        let enabled = self.button_enabled(ready.copy_expression(string).is_some(), action);
        let copied = ready.copy_feedback.copied() && ready.copied_string == string;
        self.bind_button(
            widgets::copy_button(copied, enabled, self.theme, self.scale).when(copied, |button| {
                button.child(
                    div()
                        .absolute()
                        .debug_selector(|| "search-copy-expression-copied".into()),
                )
            }),
            format!("search-copy-expression-{string}").into(),
            enabled,
            action,
        )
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
                let number = format!("#{}", index + 1);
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
                    .h(self.px(30.))
                    .gap(self.px(4.))
                    .child(
                        self.button(
                            format!("search-string-{index}"),
                            number,
                            ButtonKind::Quiet,
                            true,
                            Edit::String(RowAction::Select(index)),
                        )
                        .px_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(
                                ready.selected_string == Some(index) && field.read_only.is_none(),
                                |input| input.debug_selector(|| "search-value".into()),
                            )
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(widgets::level_frame(
                                self.input(
                                    field,
                                    format!("search-string-input-{index}"),
                                    Some("게임 검색창에 붙여넣을 문자열"),
                                ),
                                value_level(ready, index).filter(|_| !field.composing),
                                self.theme,
                                self.scale,
                            )),
                    )
                    .child(
                        reorder::drag_surface(movable, self.theme, self.scale)
                            .id(("search-string-count", index))
                            .debug_selector(move || format!("search-string-count-{index}"))
                            .px(self.px(4.))
                            .min_w(self.px(44.))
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
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(self.copy_button(ready, index))
                            .child(self.bind_button(
                                widgets::trash_button(can_delete, self.theme, self.scale),
                                format!("search-string-{index}-delete").into(),
                                can_delete,
                                delete,
                            )),
                    );
                let row = dragged.row(row, movable);
                self.drop_target(div().child(row), RowGroup::String, index, true)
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
            .map(|index| format!("#{}", index + 1))
            .collect::<Vec<_>>();
        let order = if order.len() > 1 {
            order.join(&format!(" {} ", theme::glyph::ARROW))
        } else {
            String::new()
        };
        self.column()
            .child(self.body_title(view, "문자열"))
            .child(
                self.column()
                    .gap_0()
                    .debug_selector(|| "search-strings".into())
                    .children(rows),
            )
            .child(
                self.button(
                    "search-add-string",
                    self.add_label("문자열 추가"),
                    ButtonKind::Normal,
                    true,
                    Edit::AddString,
                )
                .w_full(),
            )
            .child(
                self.wheel_line(order.clone(), self.theme.colors.muted_text, turns)
                    .debug_selector(move || format!("search-order:{order}")),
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
        let valid_placeholder = template.matches("{n}").count() == 1;
        let (preview, too_long) = if valid_placeholder {
            let chars = template.chars().count() - "{n}".len();
            let too_long = [n.min, n.max]
                .into_iter()
                .any(|value| chars + value.to_string().len() > MAX_STRING_CHARS);
            let preview = single_line(&template.replace("{n}", &n.start.to_string()));
            (preview, !self.composing && too_long)
        } else {
            (String::new(), false)
        };
        self.column()
            .child(self.body_title(view, "숫자"))
            .child(
                self.column()
                    .gap(self.theme.px(3., self.scale))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(self.px(8.))
                            .min_w_0()
                            .child(
                                widgets::settings_secondary(
                                    "템플릿: {n}이 정확히 한 번",
                                    self.theme,
                                    self.scale,
                                )
                                .flex_shrink_0(),
                            )
                            .when(!valid_placeholder && !self.composing, |row| {
                                row.child(
                                    widgets::settings_field_message(
                                        "search-template-error",
                                        NoticeLevel::Error,
                                        "템플릿에는 {n}이 정확히 한 번 있어야 합니다",
                                        self.theme,
                                        self.scale,
                                    )
                                    .debug_selector(|| "search-template-error".into()),
                                )
                            }),
                    )
                    .child(
                        self.row()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(|| "search-template".into())
                                    .child(widgets::level_frame(
                                        self.field(view, Field::Value, Some("{n}을 포함한 정규식")),
                                        value_level(ready, 0).filter(|_| !self.composing),
                                        self.theme,
                                        self.scale,
                                    )),
                            )
                            .child(self.copy_button(ready, 0)),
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
                    .map(|(field, label)| {
                        let invalid =
                            !self.composing && view.search.inputs[field as usize].invalid_number();
                        let outside = matches!(field, Field::Start)
                            && !self.composing
                            && self.number_errors == 0
                            && !(n.min..=n.max).contains(&n.start);
                        let error_id = format!("{}-error", field.id());
                        self.column()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(self.px(6.))
                                    .min_w_0()
                                    .child(div().flex_shrink_0().child(label))
                                    .when(invalid, |row| {
                                        row.child(
                                            widgets::settings_field_message(
                                                SharedString::from(error_id.clone()),
                                                NoticeLevel::Error,
                                                "32비트 정수를 입력하세요",
                                                self.theme,
                                                self.scale,
                                            )
                                            .justify_start()
                                            .debug_selector(move || error_id),
                                        )
                                    }),
                            )
                            .child(
                                widgets::invalid_frame(
                                    self.field(view, field, None),
                                    invalid || outside,
                                    self.theme,
                                    self.scale,
                                )
                                .flex_initial(),
                            )
                    }),
                ),
            )
            .child(self.wheel_line(
                preview,
                if too_long {
                    self.theme.colors.warning_text
                } else {
                    self.theme.colors.muted_text
                },
                turns,
            ))
    }

    fn render_page_notice(&self, notice: SearchPageNotice, ready: &ReadyState) -> Div {
        let band = |level: NoticeLevel, text: &str| {
            widgets::settings_notice(level, text, self.theme, self.scale)
                .w_full()
                .items_center()
                .px(self.theme.px(20., self.scale))
                .py(self.theme.px(8., self.scale))
                .border_t(theme::border_width(self.scale))
        };
        match notice {
            SearchPageNotice::Status => match ready.status.as_ref() {
                Some(SearchStatus::Stale) => {
                    band(NoticeLevel::Error, "편집 중에 정규식 파일이 바뀌었습니다")
                        .debug_selector(|| "search-stale".into())
                }
                Some(SearchStatus::Error(message)) => {
                    band(NoticeLevel::Error, message).debug_selector(|| "search-save-error".into())
                }
                None => div(),
            },
            SearchPageNotice::CopyError => band(NoticeLevel::Error, COPY_ERROR)
                .debug_selector(|| "search-copy-expression-error".into()),
            SearchPageNotice::Issues => {
                let issues = ready.visible_issues();
                if issues.is_empty() {
                    return div();
                }
                let level = if issues.iter().any(|issue| !issue.warning) {
                    NoticeLevel::Error
                } else {
                    NoticeLevel::Warning
                };
                let look = widgets::notice_look(level, self.theme);
                let notices =
                    self.column()
                        .gap(self.px(4.))
                        .children(issues.iter().enumerate().map(|(index, issue)| {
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
                            let action = Edit::Select(issue.list, issue.entry);
                            let enabled = self.button_enabled(true, action);
                            let tone = if issue.warning {
                                self.theme.colors.warning_text
                            } else {
                                self.theme.colors.danger_text
                            };
                            self.bind_button(
                                widgets::settings_control_toned(
                                    "",
                                    ButtonKind::Quiet.enabled(enabled),
                                    tone,
                                    self.theme,
                                    self.scale,
                                ),
                                format!("search-issue-{index}").into(),
                                enabled,
                                action,
                            )
                            .justify_start()
                            .gap(self.px(8.))
                            .child(widgets::icon(widgets::Icon::Dot, self.px(12.)))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{position}: {}", issue.message)),
                            )
                            .child(
                                self.row()
                                    .gap(self.px(4.))
                                    .child("이동")
                                    .child(widgets::icon(widgets::Icon::Right, self.px(14.))),
                            )
                        }));
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(self.theme.px(8., self.scale))
                    .px(self.theme.px(20., self.scale))
                    .py(self.theme.px(6., self.scale))
                    .bg(look.bg)
                    .border_t(theme::border_width(self.scale))
                    .border_color(look.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(self.theme.px(28., self.scale))
                            .flex_shrink_0()
                            .child(widgets::notice_icon(
                                level,
                                self.theme.px(14., self.scale),
                                self.theme,
                            )),
                    )
                    .child(
                        self.scroll("search-issues", Some(58.), self.issues_scroll, notices)
                            .flex_1()
                            .min_w_0(),
                    )
            }
        }
    }

    fn footer(&self, view: &SettingsWindow, ready: &ReadyState) -> Div {
        let dirty = ready.dirty();
        let stale = matches!(ready.status, Some(SearchStatus::Stale));
        let errors = ready
            .render_issues
            .iter()
            .filter(|issue| !issue.warning)
            .count()
            + self.number_errors;
        let can_save = dirty && errors == 0;
        let autosave_note = |text: &'static str| {
            div()
                .truncate()
                .debug_selector(|| format!("search-autosave:{text}"))
                .child(text)
        };
        // 저장하지 않은 편집을 버리는 동안에는 길게 눌러야 한다.
        let unsaved = view.search.has_unsaved_changes();
        let discard = |hold, label: &'static str, id: &'static str, kind, enabled, action| {
            if unsaved {
                let enabled = self.button_enabled(enabled, action);
                view.page_hold_button(hold, label, id, enabled, self.scale, self.cx)
            } else {
                div()
                    .flex_shrink_0()
                    .child(self.button(id, label, kind, enabled, action))
            }
        };
        self.row()
            .min_h(self.theme.px(44., self.scale))
            .px(self.theme.px(20., self.scale))
            .py(self.theme.px(8., self.scale))
            .border_t(theme::border_width(self.scale))
            .border_color(self.theme.colors.line)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .text_size(self.theme.px(theme::TEXT_SUB, self.scale))
                    .text_color(self.theme.colors.muted_text)
                    .when(dirty, |status| {
                        status.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .debug_selector(|| "search-dirty".into())
                                .child("변경됨 | "),
                        )
                    })
                    .child(if ready.drops_comments {
                        div()
                            .truncate()
                            .debug_selector(|| "search-drops-comments".into())
                            .child("저장하면 주석, 서식이 정리됩니다")
                    } else if stale {
                        autosave_note("자동 저장 중단 | 다시 읽기 또는 덮어쓰기")
                    } else if matches!(ready.status, Some(SearchStatus::Error(_))) {
                        autosave_note("자동 저장 중단 | 다시 저장을 누르세요")
                    } else {
                        autosave_note("바꾸면 바로 저장됩니다")
                    }),
            )
            .when(!self.composing && errors > 0, |row| {
                row.child(self.caption(
                    format!("오류 {errors}개 | 저장 안 됨"),
                    self.theme.colors.danger_text,
                ))
            })
            .child(discard(
                PageHold::ReloadSearch,
                action::RELOAD,
                "search-reload",
                if stale {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Quiet
                },
                true,
                Action::Reload,
            ))
            .child(discard(
                PageHold::RevertSearch,
                "처음으로 되돌리기",
                "search-revert",
                ButtonKind::Quiet,
                ready.draft != *ready.opened || ready.has_add_draft() || self.number_errors > 0,
                Edit::Revert.into(),
            ))
            .when(stale, |row| {
                row.child(self.button(
                    "search-overwrite",
                    "덮어쓰기",
                    ButtonKind::Danger,
                    can_save,
                    Action::Overwrite,
                ))
            })
            .when(!stale && ready.needs_save_button(), |row| {
                row.child(self.button(
                    "search-save",
                    if ready.drops_comments {
                        "정규식 저장"
                    } else {
                        action::SAVE_AGAIN
                    },
                    ButtonKind::Primary,
                    can_save,
                    Action::Save,
                ))
            })
    }
}

/// 고른 항목의 `value`번째 값에 달린 가장 무거운 문제의 단계.
fn value_level(ready: &ReadyState, value: usize) -> Option<NoticeLevel> {
    let place = ready.selected_list.zip(ready.selected_entry)?;
    ready
        .render_issues
        .iter()
        .filter(|issue| {
            Some(place) == issue.entry.map(|entry| (issue.list, entry))
                && issue.values.contains(&value)
        })
        .map(|issue| issue.warning)
        .min()
        .map(|warning| {
            if warning {
                NoticeLevel::Warning
            } else {
                NoticeLevel::Error
            }
        })
}
