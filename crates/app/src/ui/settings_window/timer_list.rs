use exile_core::notepad::{self, ActiveAlarm, NotepadStore, SavedTimer};
use gpui::{prelude::*, *};

use super::{
    page_hold::{PageHoldButton, hold_button},
    qol::{enter_button, page_button, save_notes},
    undo::deleted_line,
};
use crate::{
    copy::{action, notice},
    session::NoticeLevel,
    ui::{
        notepad::{QolModel, unix_now},
        text_input::{FieldNote, TextInput, TextInputEvent},
        theme::Theme,
        widgets::{self, ButtonKind, HoldConfirm, HoldOwner, Pressable as _},
    },
};

/// 방금 지운 타이머. 다음에 지우거나 화면을 떠날 때까지 되돌릴 수 있다.
struct DeletedTimer {
    index: usize,
    name: String,
    timer: SavedTimer,
    /// 이 타이머가 시작해 지울 때 함께 멈춘 알람.
    alarm: Option<ActiveAlarm>,
}

/// 설정 `알람`의 타이머 목록.
pub(super) struct TimerList {
    model: Entity<QolModel>,
    name_input: Entity<TextInput>,
    time_input: Entity<TextInput>,
    /// 시간을 비운 채 추가를 눌렀다. 시간을 적거나 화면을 떠날 때까지 칸을 두른다.
    time_missing: bool,
    /// 알람 파일에 저장하지 못한 이유.
    error: Option<String>,
    deleted: Option<DeletedTimer>,
    reset_hold: HoldConfirm<()>,
    enabled: bool,
    _subscriptions: [Subscription; 5],
}

impl TimerList {
    const RESET_HOLD: HoldOwner<Self, ()> = HoldOwner {
        hold: |view| &mut view.reset_hold,
        generation: |_, _| 0,
        button: MouseButton::Left,
        valid: |_, window, _| window.is_window_active(),
        confirmed: |view, (), _, cx| view.restore_defaults(cx),
    };

    pub(super) fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| TextInput::new("", cx).with_note(name_note));
        let time_input = cx.new(|cx| TextInput::new("", cx).with_note(time_note));
        let subscriptions = [
            cx.observe(&model, |_, _, cx| cx.notify()),
            cx.subscribe(&name_input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.add(cx),
            }),
            cx.subscribe(&time_input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.add(cx),
            }),
            // 마지막 입력을 지우면 닫기 경고도 사라져야 한다.
            cx.observe(&name_input, |_, _, cx| cx.notify()),
            cx.observe(&time_input, |this, input, cx| {
                this.time_missing &= blank(&input, cx);
                cx.notify();
            }),
        ];
        Self {
            model,
            name_input,
            time_input,
            time_missing: false,
            error: None,
            deleted: None,
            reset_hold: Default::default(),
            enabled: true,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(super) fn inputs(&self) -> [&Entity<TextInput>; 2] {
        [&self.name_input, &self.time_input]
    }

    /// 저장하지 못한 이유. 입력을 고치라는 말은 입력 칸과 목록에 보인다.
    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// 화면을 떠나면 되돌릴 줄과 빈 시간 표시를 버린다.
    pub(super) fn leave(&mut self) {
        self.cancel_hold();
        self.time_missing = false;
        self.deleted = None;
    }

    pub(super) fn cancel_hold(&mut self) {
        self.reset_hold.clear();
    }

    /// 적은 것과 같은, 이름 없는 타이머의 자리.
    fn same_timer(&self, cx: &App) -> Option<usize> {
        let (name, secs) = self.draft(cx)?;
        self.model
            .read(cx)
            .notes
            .timers
            .iter()
            .position(|timer| name.is_empty() && timer.name.is_empty() && timer.total_secs == secs)
    }

    /// 적은 이름과 시간. 이름이 길거나 시간을 읽지 못하면 `None`이다.
    fn draft(&self, cx: &App) -> Option<(String, u64)> {
        let name = self.name_input.read(cx).text();
        // 잘라 저장하면 앞부분이 같은 다른 이름을 덮으므로 긴 이름은 받지 않는다.
        if name_note(name).is_some() {
            return None;
        }
        let secs = notepad::parse_alarm_time(self.time_input.read(cx).text())?;
        Some((notepad::timer_name(name.trim()), secs))
    }

    fn is_full(&self, cx: &App) -> bool {
        self.model.read(cx).notes.timers.len() >= notepad::MAX_SAVED_TIMERS
    }

    /// 저장할 타이머. 이름이 같은 타이머는 시간을 바꾸므로 가득 차도 저장한다.
    fn addable(&self, cx: &App) -> Option<(String, u64)> {
        let (name, secs) = self.draft(cx)?;
        let timers = &self.model.read(cx).notes.timers;
        let updates = !name.is_empty() && timers.iter().any(|timer| timer.name == name);
        (updates || !self.is_full(cx) && self.same_timer(cx).is_none()).then_some((name, secs))
    }

    pub(super) fn add(&mut self, cx: &mut Context<Self>) {
        if !self.enabled
            || self
                .inputs()
                .into_iter()
                .any(|input| input.read(cx).paste_failed() || input.read(cx).is_pasting())
        {
            return;
        }
        if blank(&self.time_input, cx) {
            self.time_missing = true;
            cx.notify();
            return;
        }
        let Some((name, secs)) = self.addable(cx) else {
            return;
        };
        if self.edit(cx, |notes| {
            notes.save_timer(&name, secs);
        }) {
            for input in [&self.name_input, &self.time_input] {
                input.update(cx, |input, cx| input.set_text("", cx));
            }
        }
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut NotepadStore)) -> bool {
        let mut notes = self.model.read(cx).notes.clone();
        change(&mut notes);
        self.error = save_notes(&self.model, notes, cx).err();
        cx.notify();
        self.error.is_none()
    }

    fn delete(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut removed = None;
        if self.edit(cx, |notes| removed = notes.delete_timer(index))
            && let Some(timer) = removed
        {
            let alarm = (!timer.name.is_empty())
                .then(|| {
                    self.model
                        .update(cx, |model, _| model.clock.cancel_timer(&timer.name))
                })
                .flatten();
            let name = if timer.name.is_empty() {
                notepad::duration_label(timer.total_secs)
            } else {
                timer.name.clone()
            };
            self.deleted = Some(DeletedTimer {
                index,
                name,
                timer,
                alarm,
            });
            cx.notify();
        }
    }

    /// 지울 때 멈춘 알람도 끝나는 시각 그대로 다시 돌린다. 이미 끝났거나 알람이 가득 찼으면 줄만
    /// 되돌린다.
    fn restore(
        &mut self,
        index: usize,
        timer: SavedTimer,
        alarm: Option<ActiveAlarm>,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = std::time::Instant::now();
        let mut clock = self.model.read(cx).clock.clone();
        let resumed = alarm.is_some_and(|alarm| clock.resume(alarm, now));
        let restored = self.edit(cx, |notes| {
            notes.insert_timer(index, timer);
            if resumed {
                notes.alarms = clock.saved(now, unix_now());
            }
        });
        if restored && resumed {
            self.model.update(cx, |model, cx| {
                model.clock = clock;
                cx.notify();
            });
        }
        restored
    }

    fn restore_defaults(&mut self, cx: &mut Context<Self>) {
        if self.edit(cx, NotepadStore::restore_default_timers) {
            self.deleted = None;
        }
    }

    fn row(&self, index: usize, timer: &SavedTimer, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let id = format!("qol-delete-timer-{}", timer.name);
        let (selector, name) = if timer.name.is_empty() {
            (
                format!("{id}secs-{}", timer.total_secs),
                div().text_color(theme.colors.muted_text).child("이름 없음"),
            )
        } else {
            (id.clone(), div().truncate().child(timer.name.clone()))
        };
        let shown = timer.clone();
        let trash = widgets::trash_button(true, theme, scale)
            .debug_selector(move || selector)
            .pressable(
                ElementId::NamedInteger(id.into(), timer.total_secs),
                true,
                cx.listener(move |this, _, _, cx| {
                    if this.model.read(cx).notes.timers.get(index) == Some(&shown) {
                        this.delete(index, cx);
                    }
                }),
            );
        let same = self.same_timer(cx) == Some(index);
        let line = widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .child(name.flex_1().min_w_0())
                .child(
                    div()
                        .w(theme.px(110., scale))
                        .flex_shrink_0()
                        .child(notepad::duration_label(timer.total_secs)),
                )
                .child(trash),
        );
        widgets::same_entry_frame(line, same, theme, scale)
    }

    fn undo_delete(&mut self, cx: &mut Context<Self>) {
        let Some(deleted) = self.deleted.take() else {
            return;
        };
        let DeletedTimer {
            index,
            timer,
            alarm,
            ..
        } = &deleted;
        if !(self.model.read(cx).notes.accepts_timer(timer)
            && self.restore(*index, timer.clone(), alarm.clone(), cx))
        {
            self.deleted = Some(deleted);
        }
        cx.notify();
    }
}

impl Render for TimerList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.reset_hold.is_animating(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let model = self.model.read(cx);
        let mut rows: Vec<Div> = model
            .notes
            .timers
            .iter()
            .enumerate()
            .map(|(index, timer)| self.row(index, timer, scale, cx))
            .collect();
        if let Some(deleted) = self
            .deleted
            .as_ref()
            .filter(|deleted| model.notes.accepts_timer(&deleted.timer))
        {
            let undo = page_button(
                "settings-undo",
                action::REVERT,
                ButtonKind::Normal,
                scale,
                cx,
                Self::undo_delete,
            );
            let line = deleted_line(&deleted.name, undo, theme, scale);
            let line = widgets::settings_card_row(theme, scale).child(line);
            rows.insert(deleted.index.min(rows.len()), line);
        }
        // 적던 것이 있으면 지울 수 있게 잠그지 않는다.
        let full = self.is_full(cx);
        let drafting = self
            .inputs()
            .into_iter()
            .any(|input| !input.read(cx).text().is_empty());
        let locked = full && !drafting;
        let same = self.same_timer(cx).is_some();
        let can_add = !locked && (blank(&self.time_input, cx) || self.addable(cx).is_some());
        let time_level = if self.time_missing {
            Some(NoticeLevel::Error)
        } else {
            (same || full && self.draft(cx).is_some() && !can_add).then_some(NoticeLevel::Warning)
        };
        // 누를 때 포커스를 잃으면 붙여넣기가 취소되고 뗄 때 이전 값이 저장된다.
        let guard_paste = cx.listener(|this, event: &MouseDownEvent, window, cx| {
            if event.button == MouseButton::Left
                && this
                    .inputs()
                    .into_iter()
                    .any(|input| input.read(cx).is_pasting())
            {
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        let add = div()
            .flex()
            .items_center()
            .gap(theme.px(6., scale))
            .pt(theme.px(6., scale))
            .pb(theme.px(4., scale))
            .child(
                widgets::input_field(
                    &self.name_input,
                    Some(if locked {
                        notice::TIMERS_FULL
                    } else {
                        "이름 (선택)"
                    }),
                    !locked,
                    scale,
                    cx,
                )
                .debug_selector(|| "qol-timer-name-input".into()),
            )
            .child(
                widgets::level_frame(
                    widgets::input_field(
                        &self.time_input,
                        (!locked).then_some("5분, 1:30"),
                        !locked,
                        scale,
                        cx,
                    ),
                    time_level,
                    theme,
                    scale,
                )
                .flex_none()
                .w(theme.px(180., scale))
                .debug_selector(|| "qol-timer-time-input".into()),
            )
            .child(
                enter_button(
                    "qol-add-timer",
                    action::ADD,
                    ButtonKind::Normal.enabled(can_add),
                    scale,
                    cx,
                    Self::add,
                )
                .capture_any_mouse_down(guard_paste),
            );
        rows.push(add);
        let restore = div().flex().justify_end().child(hold_button(
            &self.reset_hold,
            PageHoldButton {
                target: (),
                label: action::RESTORE_DEFAULTS,
                id: "qol-reset-timers".into(),
                enabled: true,
            },
            Self::RESET_HOLD,
            scale,
            cx,
        ));
        widgets::settings_groups(
            [
                widgets::settings_card_section("타이머 목록", rows, theme, scale),
                restore,
            ],
            theme,
            scale,
        )
    }
}

#[cfg(test)]
#[path = "../../../tests/race_stress/alarm.rs"]
mod race_stress;

fn blank(input: &Entity<TextInput>, cx: &App) -> bool {
    input.read(cx).text().trim().is_empty()
}

fn name_note(text: &str) -> Option<FieldNote> {
    FieldNote::over_limit(text.trim(), notepad::MAX_TIMER_NAME_CHARS)
}

/// 앱이 읽은 시간이나, 읽지 못한 글을 고칠 예시.
fn time_note(text: &str) -> Option<FieldNote> {
    if text.trim().is_empty() {
        return None;
    }
    Some(match notepad::parse_alarm_time(text) {
        Some(secs) => FieldNote {
            text: notepad::duration_label(secs).into(),
            error: false,
        },
        None => FieldNote::error("예: 5분, 1:30"),
    })
}
