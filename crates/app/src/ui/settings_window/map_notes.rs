use exile_core::map_tracker::{MAX_MAP_NOTES, MapNote, MapRunRecord};
use gpui::{App, Context, Div, Entity, Window, div, prelude::*};

use super::{InputPress, SettingsEvent, SettingsSection, SettingsWindow, TextInput};
use crate::ui::{
    map_tracker::{MapNoteAction, note_label},
    text_input::TextInputEvent,
    theme::{self, Theme},
    widgets::{self, single_line},
};

/// 설정 창에서 고칠 수 있는 지난 기록 수.
const EDITABLE_RUNS: usize = 10;

/// 맵 트래커가 가진 메모의 사본. 고친 내용은 `SettingsEvent::MapNote`로 보낸다.
pub(super) struct MapNotes {
    notes: Vec<MapNote>,
    runs: Vec<MapRunRecord>,
    add_input: Entity<TextInput>,
    run_input: Entity<TextInput>,
    /// 메모를 고치는 기록. 저장하거나 취소할 때까지 `runs`에서 밀려나도 남는다.
    editing: Option<MapRunRecord>,
    /// 실행 중인 트래커가 메모를 받는지. 편집 중인 값이 아니라 적용한 설정을 따른다.
    accepting: bool,
}

impl MapNotes {
    pub(super) fn new(cx: &mut Context<SettingsWindow>) -> Self {
        let add_input = cx.new(|cx| TextInput::new("", cx));
        let run_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&add_input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.add_map_note(cx),
        })
        .detach();
        cx.subscribe(&run_input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.save_run_note(cx),
        })
        .detach();
        // 추가 버튼과 다른 기록의 편집 버튼이 입력 글자를 따른다.
        for input in [&add_input, &run_input] {
            cx.observe(input, |_, _, cx| cx.notify()).detach();
        }
        Self {
            notes: Vec::new(),
            runs: Vec::new(),
            add_input,
            run_input,
            editing: None,
            accepting: false,
        }
    }

    pub(super) fn inputs(&self) -> [&Entity<TextInput>; 2] {
        [&self.add_input, &self.run_input]
    }

    /// 추가 칸의 글을 트래커가 받을 메모. 가득 차면 같은 글의 판 수 바꾸기만 받는다.
    fn addable_note(&self, cx: &App) -> Option<MapNote> {
        MapNote::parse(self.add_input.read(cx).text()).filter(|note| {
            self.notes.len() < MAX_MAP_NOTES
                || self.notes.iter().any(|existing| existing.text == note.text)
        })
    }

    pub(super) fn has_unsaved_changes(&self, cx: &App) -> bool {
        !self.add_input.read(cx).text().trim().is_empty() || self.has_unsaved_run_note(cx)
    }

    fn has_unsaved_run_note(&self, cx: &App) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|run| run.note != self.run_input.read(cx).text())
    }
}

/// 트래커가 기록을 찾는 열쇠인 (시작 시각, 지역 ID)가 같다.
fn same_run(a: &MapRunRecord, b: &MapRunRecord) -> bool {
    a.started_at == b.started_at && a.area_id == b.area_id
}

impl SettingsWindow {
    /// `accepting`은 실행 중인 맵 트래커가 켜져 있는지다.
    pub fn set_map_notes(
        &mut self,
        accepting: bool,
        notes: Vec<MapNote>,
        mut runs: Vec<MapRunRecord>,
        cx: &mut Context<Self>,
    ) {
        runs.truncate(EDITABLE_RUNS);
        let state = &mut self.map_notes;
        if state.accepting == accepting && state.notes == notes && state.runs == runs {
            return;
        }
        state.accepting = accepting;
        state.notes = notes;
        state.runs = runs;
        cx.notify();
    }

    /// 맵 트래커의 메모 입력 버튼. 맵핑 트래커 페이지로 옮기고 입력란에 포커스를 둔다.
    pub fn show_map_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.section.get() != SettingsSection::MapTracker {
            self.select_section(SettingsSection::MapTracker, window, cx);
        }
        let target = gpui::Focusable::focus_handle(self.map_notes.add_input.read(cx), cx);
        cx.defer_in(window, move |_, window, cx| window.focus(&target, cx));
    }

    fn map_notes_enabled(&self) -> bool {
        self.map_notes.accepting
    }

    fn add_map_note(&mut self, cx: &mut Context<Self>) {
        if !self.map_notes_enabled()
            || self.any_composing(cx)
            || self.map_notes.addable_note(cx).is_none()
        {
            return;
        }
        let input = self.map_notes.add_input.clone();
        let text = input.read(cx).text().to_owned();
        cx.emit(SettingsEvent::MapNote(MapNoteAction::Add(text)));
        input.update(cx, |input, cx| input.set_text("", cx));
    }

    fn edit_run_note(&mut self, run: &MapRunRecord, cx: &mut Context<Self>) {
        self.map_notes.editing = Some(run.clone());
        let note = run.note.clone();
        self.map_notes
            .run_input
            .update(cx, |input, cx| input.set_text(note, cx));
        cx.notify();
    }

    fn save_run_note(&mut self, cx: &mut Context<Self>) {
        if !self.map_notes_enabled() || self.any_composing(cx) {
            return;
        }
        let Some(run) = self.map_notes.editing.take() else {
            return;
        };
        let note = self.map_notes.run_input.read(cx).text().to_owned();
        cx.notify();
        if run.note == note {
            return;
        }
        cx.emit(SettingsEvent::MapNote(MapNoteAction::EditRun {
            started_at: run.started_at,
            area_id: run.area_id,
            note,
        }));
    }

    fn map_note_input(
        &self,
        id: &'static str,
        input: &Entity<TextInput>,
        placeholder: Option<&'static str>,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let field = if enabled {
            let empty = input.read(cx).text().is_empty() && !input.read(cx).is_composing();
            widgets::input_with_placeholder(
                input.clone(),
                placeholder.filter(|_| empty),
                theme,
                scale,
            )
            .capture_any_mouse_down(Self::input_press(input, InputPress::Left, cx))
        } else {
            widgets::read_only_field(input.read(cx).text().to_owned(), theme, scale)
        };
        field.debug_selector(move || id.into())
    }

    pub(super) fn map_notes_card(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.map_notes_enabled();
        let state = &self.map_notes;
        let run_draft = state.has_unsaved_run_note(cx);
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme.px(6., scale))
        };
        let dim = |text: &'static str| {
            div()
                .text_size(theme.px(theme::TEXT_MD, scale))
                .text_color(theme::DIM_TEXT)
                .child(text)
        };
        let notes = if state.notes.is_empty() {
            row().child(dim("메모 없음"))
        } else {
            row().children(state.notes.iter().map(|note| {
                let text = note.text.clone();
                self.settings_button(
                    format!("settings-map-note-remove:{}", note.text),
                    format!("{} {}", note_label(note), theme::glyph::CLOSE),
                    enabled,
                    scale,
                    cx,
                    move |this, cx| {
                        cx.emit(SettingsEvent::MapNote(MapNoteAction::Remove(text.clone())));
                        this.disarm_close(cx);
                    },
                )
            }))
        };
        // 새 기록에 밀려난 편집 대상은 목록 끝에 남겨 저장하거나 취소할 수 있게 한다.
        let detached = state
            .editing
            .as_ref()
            .filter(|editing| !state.runs.iter().any(|run| same_run(run, editing)));
        let runs = state
            .runs
            .iter()
            .chain(detached)
            .enumerate()
            .map(|(index, run)| {
                let editing = state
                    .editing
                    .as_ref()
                    .is_some_and(|editing| same_run(run, editing));
                let line = row()
                    .debug_selector(move || format!("settings-map-run-{index}"))
                    .child(
                        div()
                            .w(theme.px(150., scale))
                            .flex_shrink_0()
                            .truncate()
                            .child(format!(
                                "{} {:02}:{:02}",
                                single_line(&run.name),
                                run.elapsed_secs / 60,
                                run.elapsed_secs % 60
                            )),
                    );
                if editing {
                    line.child(self.map_note_input(
                        "settings-map-run-input",
                        &state.run_input,
                        None,
                        enabled,
                        scale,
                        cx,
                    ))
                    .child(self.settings_button(
                        "settings-map-run-save",
                        "저장",
                        enabled,
                        scale,
                        cx,
                        Self::save_run_note,
                    ))
                    .child(self.settings_button(
                        "settings-map-run-cancel",
                        "취소",
                        true,
                        scale,
                        cx,
                        |this, cx| {
                            this.map_notes.editing = None;
                            cx.notify();
                        },
                    ))
                } else {
                    let run = run.clone();
                    line.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if run.note.is_empty() {
                                theme::MUTED_TEXT
                            } else {
                                theme::BODY_TEXT
                            })
                            .child(if run.note.is_empty() {
                                "메모 없음".to_owned()
                            } else {
                                run.note.clone()
                            }),
                    )
                    .child(self.settings_button(
                        format!("settings-map-run-edit-{index}"),
                        "편집",
                        enabled && !run_draft,
                        scale,
                        cx,
                        move |this, cx| this.edit_run_note(&run, cx),
                    ))
                }
            });
        let add = row()
            .child(self.map_note_input(
                "settings-map-note-input",
                &state.add_input,
                Some("예: 3#보스 처치"),
                enabled,
                scale,
                cx,
            ))
            .child(self.settings_button(
                "settings-map-note-add",
                crate::copy::action::ADD,
                enabled && state.addable_note(cx).is_some(),
                scale,
                cx,
                Self::add_map_note,
            ));
        widgets::settings_card_rows(
            [
                widgets::settings_card_row(theme, scale)
                    .gap(theme.px(4., scale))
                    .child(div().font_weight(gpui::FontWeight::BOLD).child("맵 메모"))
                    .child(dim(
                        "끝나는 맵 기록마다 붙습니다. 3#처럼 앞에 숫자를 붙이면 그 판 수만큼 기록한 뒤 지웁니다.",
                    )),
                widgets::settings_card_row(theme, scale)
                    .gap(theme.px(6., scale))
                    .child(add)
                    .child(notes),
            ]
            .into_iter()
            .chain((!state.runs.is_empty() || detached.is_some()).then(|| {
                widgets::settings_card_row(theme, scale)
                    .gap(theme.px(4., scale))
                    .child(dim("지난 기록 메모"))
                    .children(runs)
            })),
            theme,
            scale,
        )
        .debug_selector(|| "settings-map-notes".into())
        .when(!enabled, |card| card.opacity(0.55))
    }
}
