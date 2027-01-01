use std::{cell::Cell, rc::Rc};

use crate::copy::{action, notice};
use crate::omni::CalibrationNeed;
use crate::session::NoticeLevel;
use crate::ui::settings_window::CalibrationTestResult;
use exile_core::search_strings::{Issue, UNIVERSAL_ID};
use gpui::{
    Context, Div, ScrollHandle, SharedString, Stateful, canvas, div, point, prelude::*, px,
};

use super::super::{
    super::{context_menu::MenuTarget, page_hold::PageHold},
    SettingsSection, reorder,
};
use super::{
    Action, Edit, Field, LoadState, ReadyState, Reveal, RowAction, RowGroup, SearchStatus,
    SearchTarget, SettingsWindow,
};
use crate::ui::{
    text_input::COPY_ERROR,
    theme::{self, Theme},
    widgets::{self, ButtonKind, Disable as _, Pressable as _, TRACK_WIDTH},
};

mod conditions;
mod entry;
mod lists;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_window) enum SearchPageNotice {
    Status,
    CopyError,
}

impl ReadyState {
    fn visible_issues(&self) -> &[Issue] {
        if self.render_composing {
            &[]
        } else {
            &self.render_issues
        }
    }

    /// 펼친 항목의 `wanted`에 드는 가장 무거운 문제.
    fn open_issue(&self, wanted: impl Fn(&Issue) -> bool) -> Option<&Issue> {
        let place = self.selected_list.zip(self.selected_entry)?;
        self.visible_issues()
            .iter()
            .filter(|issue| {
                issue.entry.map(|entry| (issue.list, entry)) == Some(place) && wanted(issue)
            })
            .min_by_key(|issue| issue.warning)
    }

    /// 아래줄에서 이동할 다음 문제의 자리. 저장을 막는 오류가 있으면 오류만 돈다.
    fn next_issue(&self) -> Option<(usize, Option<usize>)> {
        let issues = self.visible_issues();
        let errors = issues.iter().any(|issue| !issue.warning);
        let mut places: Vec<_> = issues
            .iter()
            .filter(|issue| issue.warning != errors)
            .map(|issue| (issue.list, issue.entry))
            .collect();
        places.sort_unstable();
        let open = self.selected_list.map(|list| (list, self.selected_entry));
        places
            .iter()
            .find(|place| Some(**place) > open)
            .or(places.first())
            .copied()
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
            ready.render_issues.retain(|issue| !issue.is_blank());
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
            ],
            LoadState::Idle | LoadState::Loading(_) | LoadState::Broken { .. } => [None; 2],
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
            LoadState::Ready(ready) => content.child(ui.lists(self, ready, band_space, window)),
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
            pack: self.session.read(cx).session.pack(),
            scale,
            cx,
            scroll: &self.search.page.scroll,
            reveal: &self.search.reveal,
            band_height: &self.message_band_height,
            busy: self.search_busy(cx),
            composing: matches!(&self.search.state, LoadState::Ready(ready) if ready.render_composing),
            number_errors: self.search.number_errors(),
        }
    }
}

pub(in crate::ui::settings_window::editing) struct SearchSection<'a, 'a_app> {
    theme: &'a Theme,
    pack: &'a exile_core::datapack::DataPack,
    scale: f32,
    cx: &'a Context<'a_app, SettingsWindow>,
    scroll: &'a ScrollHandle,
    reveal: &'a Rc<Cell<Option<Reveal>>>,
    band_height: &'a Rc<Cell<gpui::Pixels>>,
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

    /// `target`을 화면 안으로 들여야 하면 이 줄이 그려질 때 스크롤한다.
    fn reveal(&self, row: Div, target: Reveal) -> Div {
        if self.reveal.get() != Some(target) {
            return row;
        }
        let (reveal, scroll, band) = (
            self.reveal.clone(),
            self.scroll.clone(),
            self.band_height.clone(),
        );
        let margin = self.px(6.);
        row.relative().child(
            canvas(
                move |bounds, window, _| {
                    if reveal.get() != Some(target) {
                        return;
                    }
                    reveal.set(None);
                    let view = scroll.bounds();
                    let below = (bounds.bottom() + margin + band.get() - view.bottom()).max(px(0.));
                    // 화면보다 길면 윗부분을 보인다.
                    let shift = (view.top() + margin - bounds.top()).max(-below);
                    if shift != px(0.) {
                        scroll.set_offset(scroll.offset() + point(px(0.), shift));
                        window.on_next_frame(|window, _| window.refresh());
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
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
                    Edit::AddString
                        | Edit::String(RowAction::Select(_))
                        | Edit::AddEntry(..)
                        | Edit::Entry(RowAction::Move(..))
                )
        );
        button
            .pressable(
                id.clone(),
                enabled,
                self.cx.listener(move |this, _, window, cx| {
                    this.search_action(action, window, cx);
                }),
            )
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
                        .child("줄바꿈이나 탭 같은 제어 문자가 있어 search_strings.toml에서 직접 편집해야 합니다."),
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

    fn row_choice(&self, id: String, content: Div, action: impl Into<Action>) -> Stateful<Div> {
        let action = action.into();
        let enabled = self.button_enabled(true, action);
        let row = widgets::settings_choice(false, self.theme, self.scale)
            .when(enabled, |row| {
                widgets::settings_control_hover(row, false, self.theme)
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
        let label = unavailable.unwrap_or(if ready { "다시 보정" } else { "보정" });
        self.button(
            "search-calibrate-editor",
            label,
            if ready {
                ButtonKind::Quiet
            } else {
                ButtonKind::Normal
            },
            unavailable.is_none(),
            Action::Calibrate(index),
        )
        .when(!list.enabled, |button| {
            button.debug_selector(|| format!("search-calibrate-editor:{label}"))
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
                "테스트: 찾지 못함. 게임에서 보정한 화면을 열고 다시 누르세요.",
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

    fn copy_button(
        &self,
        ready: &ReadyState,
        id: String,
        at: Option<super::StringAt>,
    ) -> Option<Stateful<Div>> {
        let at = at?;
        let action = Action::CopyExpression(at);
        let enabled = self.button_enabled(ready.copy_expression(at).is_some(), action);
        let copied = ready.copy_feedback.copied() && ready.copied == Some(at);
        Some(self.bind_button(
            widgets::copy_button(copied, enabled, self.theme, self.scale).when(copied, |button| {
                button.child(
                    div()
                        .absolute()
                        .debug_selector(|| "search-copy-expression-copied".into()),
                )
            }),
            id.into(),
            enabled,
            action,
        ))
    }

    fn more_button(&self, id: String, target: SearchTarget) -> Stateful<Div> {
        let bounds = Rc::new(Cell::new(gpui::Bounds::default()));
        let drawn = bounds.clone();
        let selector = id.clone();
        widgets::more_button(self.theme, self.scale)
            .relative()
            .child(
                canvas(move |at, _, _| drawn.set(at), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .debug_selector(move || selector)
            .pressable(
                SharedString::from(id),
                true,
                self.cx.listener(move |this, _, window, cx| {
                    let position = bounds.get().bottom_left();
                    this.open_menu(MenuTarget::Search(target), position, window, cx);
                }),
            )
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
                    band(NoticeLevel::Error, "편집 중에 정규식 파일이 바뀌었습니다.")
                        .debug_selector(|| "search-stale".into())
                }
                Some(SearchStatus::Error(message)) => {
                    band(NoticeLevel::Error, message).debug_selector(|| "search-save-error".into())
                }
                None => div(),
            },
            SearchPageNotice::CopyError => band(NoticeLevel::Error, COPY_ERROR)
                .debug_selector(|| "search-copy-expression-error".into()),
        }
    }

    fn issue_link(&self, ready: &ReadyState, errors: usize) -> Option<Stateful<Div>> {
        let warnings = ready.render_issues.len();
        let (level, label, tone) = if errors > 0 {
            (
                NoticeLevel::Error,
                format!("오류 {errors}개 | 저장 안 됨"),
                self.theme.colors.danger_text,
            )
        } else if warnings > 0 {
            (
                NoticeLevel::Warning,
                format!("경고 {warnings}개"),
                self.theme.colors.warning_text,
            )
        } else {
            return None;
        };
        let next = ready.next_issue();
        let action = next.map_or(Edit::Close, |(list, entry)| Edit::Select(list, entry));
        let enabled = self.button_enabled(next.is_some(), action);
        Some(
            self.bind_button(
                widgets::settings_control_toned(
                    "",
                    ButtonKind::Quiet.enabled(enabled),
                    tone,
                    self.theme,
                    self.scale,
                )
                .gap(self.px(6.))
                .text_size(self.px(theme::TEXT_SUB))
                .text_color(tone)
                .child(widgets::notice_icon(level, self.px(14.), self.theme))
                .child(label)
                .when(next.is_some(), |button| {
                    button.child(widgets::icon(widgets::Icon::Right, self.px(12.)))
                }),
                "search-next-issue".into(),
                enabled,
                action,
            ),
        )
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
                            .child("저장하면 주석, 서식이 정리됩니다.")
                    } else if stale {
                        autosave_note("자동 저장 중단 | 다시 읽기 또는 덮어쓰기")
                    } else if matches!(ready.status, Some(SearchStatus::Error(_))) {
                        autosave_note("자동 저장 중단 | 다시 저장을 누르세요")
                    } else {
                        autosave_note("바꾸면 바로 저장됩니다.")
                    }),
            )
            .when(!self.composing, |row| {
                row.children(self.issue_link(ready, errors))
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

fn issue_level(issue: &Issue) -> NoticeLevel {
    if issue.warning {
        NoticeLevel::Warning
    } else {
        NoticeLevel::Error
    }
}
