use exile_core::map_tracker::{
    MAX_MAP_NOTES, MapNote, MapRunRecord, RUN_NOTE_CHARS, run_time_label, sanitize_run_note,
};
use gpui::{
    App, Context, Div, Entity, EventEmitter, SharedString, Subscription, Window, div, prelude::*,
};

use super::{
    SettingsEvent, SettingsSection, SettingsWindow, TextInput,
    editing::with_help,
    qol::{enter_button, page_button},
    undo::deleted_line,
};
use crate::copy::action;
use crate::ui::{
    map_tracker::{MapDisplay, MapNoteAction, note_label},
    text_input::TextInputEvent,
    theme::{self, Theme},
    widgets::{self, ButtonKind, Pressable as _, single_line},
};

/// 설정 창에서 고칠 수 있는 지난 기록 수.
const EDITABLE_RUNS: usize = 10;

/// 설정 `맵핑 트래커`의 맵 메모. 고친 내용은 `SettingsEvent::MapNote`로 보낸다.
pub(super) struct MapNotes {
    pub(super) add_input: Entity<TextInput>,
    run_input: Entity<TextInput>,
    /// 메모를 고치는 기록과 마지막으로 보낸 메모. 끝낼 때까지 최근 목록에서 밀려나도 남는다.
    editing: Option<MapRunRecord>,
    /// 방금 지운 메모와 있던 자리. 다음에 지우거나 화면을 떠날 때까지 되돌릴 수 있다.
    deleted: Option<(usize, MapNote)>,
    enabled: bool,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<SettingsEvent> for MapNotes {}

impl MapNotes {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        cx.default_global::<MapDisplay>();
        let add_input = cx.new(|cx| TextInput::new("", cx));
        let run_input = cx.new(|cx| TextInput::new("", cx).with_max_chars(RUN_NOTE_CHARS));
        let subscriptions = [
            cx.observe_global::<MapDisplay>(|_, cx| cx.notify()),
            cx.subscribe(&add_input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.add(cx),
            }),
            cx.subscribe(&run_input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.finish_run(cx),
            }),
            // 추가 버튼이 입력 글자를 따른다.
            cx.observe(&add_input, |_, _, cx| cx.notify()),
            cx.observe(&run_input, |this, _, cx| this.save_run(cx)),
        ];
        Self {
            add_input,
            run_input,
            editing: None,
            deleted: None,
            enabled: true,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// 화면을 떠나면 되돌릴 줄을 버린다.
    pub(super) fn leave(&mut self) {
        self.deleted = None;
    }

    pub(super) fn inputs(&self) -> [&Entity<TextInput>; 2] {
        [&self.add_input, &self.run_input]
    }

    /// 추가 칸의 글을 트래커가 받을 메모. 가득 차면 같은 글의 판 수 바꾸기만 받는다.
    fn addable_note(&self, cx: &App) -> Option<MapNote> {
        let display = cx.global::<MapDisplay>();
        if !display.notes_writable {
            return None;
        }
        let notes = &display.snapshot.notes;
        MapNote::parse(self.add_input.read(cx).text()).filter(|note| {
            notes.len() < MAX_MAP_NOTES || notes.iter().any(|existing| existing.text == note.text)
        })
    }

    pub(super) fn has_unsaved_changes(&self, cx: &App) -> bool {
        self.enabled && !self.add_input.read(cx).text().trim().is_empty()
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        if !cx.global::<MapDisplay>().enabled || self.addable_note(cx).is_none() {
            return;
        }
        let input = self.add_input.clone();
        let text = input.read(cx).text().to_owned();
        cx.emit(SettingsEvent::MapNote(MapNoteAction::Add(text)));
        input.update(cx, |input, cx| input.set_text("", cx));
    }

    fn edit_run(&mut self, run: &MapRunRecord, cx: &mut Context<Self>) {
        let mut editing = run.clone();
        let raw_note = editing.note;
        editing.note = sanitize_run_note(&raw_note);
        self.editing = Some(editing);
        self.run_input
            .update(cx, |input, cx| input.set_text(raw_note, cx));
        cx.notify();
    }

    fn save_run(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let input = self.run_input.read(cx);
        if !cx.global::<MapDisplay>().enabled {
            return;
        }
        let note = sanitize_run_note(input.text());
        let Some(run) = &mut self.editing else {
            return;
        };
        if run.note == note {
            return;
        }
        run.note.clone_from(&note);
        let action = MapNoteAction::EditRun {
            started_at: run.started_at.clone(),
            area_id: run.area_id.clone(),
            note,
        };
        cx.emit(SettingsEvent::MapNote(action));
    }

    fn finish_run(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        cx.notify();
    }

    fn input(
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
            let empty = input.read(cx).text().is_empty();
            widgets::input_with_placeholder(
                input.clone(),
                placeholder.filter(|_| empty),
                theme,
                scale,
            )
        } else {
            widgets::read_only_field(input.read(cx).text().to_owned(), theme, scale)
        };
        field.debug_selector(move || id.into())
    }

    fn undo_delete(&mut self, cx: &mut Context<Self>) {
        let notes = &cx.global::<MapDisplay>().snapshot.notes;
        if let Some((index, note)) = self.deleted.take_if(|(_, note)| note.fits_in(notes)) {
            cx.emit(SettingsEvent::MapNote(MapNoteAction::Restore {
                index,
                note,
            }));
            cx.notify();
        }
    }
}

impl Render for MapNotes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let cx: &Context<Self> = cx;
        let theme = cx.global::<Theme>();
        let display = cx.global::<MapDisplay>();
        let enabled = display.enabled && self.enabled;
        let snapshot = &display.snapshot;
        let recent = &snapshot.recent_runs[..snapshot.recent_runs.len().min(EDITABLE_RUNS)];
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme.px(6., scale))
        };
        let dim = |text: &'static str| {
            div()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .child(text)
        };
        let mut notes: Vec<Div> = snapshot
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| {
                let id = format!("settings-map-note-remove:{}", note.text);
                let selector = id.clone();
                let deleted = note.clone();
                widgets::settings_single_row(theme, scale)
                    .child(div().min_w_0().truncate().child(note_label(note)))
                    .child(
                        widgets::trash_button(enabled, theme, scale)
                            .debug_selector(move || selector)
                            .pressable(
                                SharedString::from(id),
                                enabled,
                                cx.listener(move |this, _, _, cx| {
                                    let action = MapNoteAction::Remove(deleted.text.clone());
                                    cx.emit(SettingsEvent::MapNote(action));
                                    this.deleted = Some((index, deleted.clone()));
                                    cx.notify();
                                }),
                            ),
                    )
            })
            .collect();
        if let Some((index, note)) = self
            .deleted
            .as_ref()
            .filter(|(_, note)| note.fits_in(&snapshot.notes))
        {
            let undo = page_button(
                "settings-undo",
                action::REVERT,
                ButtonKind::Normal,
                scale,
                cx,
                Self::undo_delete,
            );
            let line = deleted_line(&note_label(note), undo, theme, scale);
            notes.insert((*index).min(notes.len()), line);
        }
        if notes.is_empty() {
            notes.push(row().child(dim("메모 없음")));
        }
        // 새 기록에 밀려난 편집 대상은 목록 끝에 남겨 마저 고칠 수 있게 한다.
        let detached = self
            .editing
            .as_ref()
            .filter(|editing| !recent.iter().any(|run| same_run(run, editing)));
        let runs = recent
            .iter()
            .chain(detached)
            .enumerate()
            .map(|(index, run)| {
                let editing = self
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
                    )
                    .children(run_time_label(&run.started_at).map(|time| {
                        let selector = format!("settings-map-run-time-{index}:{time}");
                        div()
                            .debug_selector(move || selector)
                            .flex_shrink_0()
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .child(time)
                    }));
                if editing {
                    line.child(self.input(
                        "settings-map-run-input",
                        &self.run_input,
                        None,
                        enabled,
                        scale,
                        cx,
                    ))
                    .child(page_button(
                        "settings-map-run-done",
                        action::DONE,
                        ButtonKind::Normal,
                        scale,
                        cx,
                        Self::finish_run,
                    ))
                } else {
                    let run = run.clone();
                    line.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if run.note.is_empty() {
                                theme.colors.muted_text
                            } else {
                                theme.colors.text
                            })
                            .child(if run.note.is_empty() {
                                "메모 없음".to_owned()
                            } else {
                                run.note.clone()
                            }),
                    )
                    .child(page_button(
                        format!("settings-map-run-edit-{index}"),
                        "편집",
                        ButtonKind::Normal.enabled(enabled),
                        scale,
                        cx,
                        move |this, cx| this.edit_run(&run, cx),
                    ))
                }
            });
        let add = row()
            .child(self.input(
                "settings-map-note-input",
                &self.add_input,
                Some("예: 3#보스 처치"),
                enabled,
                scale,
                cx,
            ))
            .child(with_help(
                enter_button(
                    "settings-map-note-add",
                    action::ADD,
                    ButtonKind::Normal.enabled(enabled && self.addable_note(cx).is_some()),
                    scale,
                    cx,
                    Self::add,
                ),
                "끝나는 맵 기록마다 붙습니다. 3#처럼 앞에 숫자를 붙이면 그 판 수만큼 기록한 뒤 지웁니다.",
            ));
        widgets::settings_card_section(
            "맵 메모",
            [widgets::settings_card_row(theme, scale)
                .gap(theme.px(6., scale))
                .child(add)
                .when(enabled && !display.notes_writable, |row| {
                    row.child(dim(crate::copy::notice::MAP_NOTES_READ_ONLY))
                })
                .children(notes)]
            .into_iter()
            .chain((!recent.is_empty() || detached.is_some()).then(|| {
                widgets::settings_card_row(theme, scale)
                    .gap(theme.px(4., scale))
                    .child(dim("지난 기록 메모"))
                    .children(runs)
            })),
            theme,
            scale,
        )
        .debug_selector(|| "settings-map-notes".into())
    }
}

/// 트래커가 기록을 찾는 열쇠인 (시작 시각, 지역 ID)가 같다.
fn same_run(a: &MapRunRecord, b: &MapRunRecord) -> bool {
    a.started_at == b.started_at && a.area_id == b.area_id
}

impl SettingsWindow {
    /// 맵 트래커의 메모 입력 버튼. 맵핑 트래커 페이지로 옮기고 입력란에 포커스를 둔다.
    pub fn show_map_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.section.get() != SettingsSection::MapTracker {
            self.select_section(SettingsSection::MapTracker, window, cx);
        }
        let target = gpui::Focusable::focus_handle(self.map_notes.read(cx).add_input.read(cx), cx);
        cx.defer_in(window, move |_, window, cx| window.focus(&target, cx));
    }
}

#[gpui::test]
fn undo_waits_while_the_note_does_not_fit(app: &mut gpui::TestAppContext) {
    let note = MapNote::parse("note").unwrap();
    let show = |app: &mut gpui::TestAppContext, notes: Vec<MapNote>| {
        let mut display = MapDisplay::default();
        std::rc::Rc::make_mut(&mut display.snapshot).notes = notes;
        app.set_global(display);
    };
    show(app, vec![note.clone()]);
    let view = app.new(MapNotes::new);
    view.update(app, |view, cx| {
        view.deleted = Some((0, note));
        view.undo_delete(cx);
        assert!(view.deleted.is_some());
    });
    show(app, Vec::new());
    view.update(app, |view, cx| {
        view.undo_delete(cx);
        assert!(view.deleted.is_none());
    });
}
