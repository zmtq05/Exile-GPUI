use exile_core::notepad::{self, ActiveAlarm, NotepadStore, SavedTimer};
use gpui::{prelude::*, *};

use super::{
    page_hold::{PageHoldButton, hold_button},
    qol::{enter_button, note_input, page_button, save_notes},
    undo::deleted_line,
};
use crate::{
    copy::action,
    ui::{
        notepad::{QolModel, unix_now},
        text_input::{TextInput, TextInputEvent},
        theme::Theme,
        widgets::{self, ButtonKind, HoldConfirm, HoldOwner, Pressable as _},
    },
};

/// 저장할 수 없어 되돌려보낸 타이머 입력.
struct TimerError {
    /// 고쳐야 할 입력 칸. 칸을 고쳐서 풀 수 없는 이유면 `None`이다.
    field: Option<TimerField>,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimerField {
    Name,
    Time,
}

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
    refused: Option<TimerError>,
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
        let name_input = cx.new(|cx| TextInput::new("", cx));
        let time_input = cx.new(|cx| TextInput::new("", cx));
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
            // 읽은 시간 미리보기가 입력 글자를 따른다.
            cx.observe(&time_input, |_, _, cx| cx.notify()),
        ];
        Self {
            model,
            name_input,
            time_input,
            refused: None,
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

    /// 입력을 고치라는 말, 그다음 저장하지 못한 이유.
    pub(super) fn errors(&self) -> impl Iterator<Item = &str> {
        let refused = self.refused.as_ref().map(|error| error.text.as_str());
        refused.into_iter().chain(self.error.as_deref())
    }

    /// 화면을 떠나면 되돌릴 줄과 입력 오류를 버린다.
    pub(super) fn leave(&mut self) {
        self.cancel_hold();
        self.refused = None;
        self.deleted = None;
    }

    pub(super) fn cancel_hold(&mut self) {
        self.reset_hold.clear();
    }

    fn refuse(&mut self, field: Option<TimerField>, text: String, cx: &mut Context<Self>) {
        self.refused = Some(TimerError { field, text });
        cx.notify();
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
        let typed = self.name_input.read(cx).text().trim();
        // 잘라 저장하면 앞부분이 같은 다른 이름을 덮으므로 긴 이름은 받지 않는다.
        if typed.chars().count() > notepad::MAX_TIMER_NAME_CHARS {
            let text = format!(
                "타이머 이름은 {}자까지 쓸 수 있습니다.",
                notepad::MAX_TIMER_NAME_CHARS
            );
            return self.refuse(Some(TimerField::Name), text, cx);
        }
        let name = notepad::timer_name(typed);
        let Some(secs) = notepad::parse_alarm_time(self.time_input.read(cx).text()) else {
            let text = "시간은 5(분), 1시간 30분, 45초, 5:00, 1:30:00처럼 12시간까지 입력하세요.";
            return self.refuse(Some(TimerField::Time), text.into(), cx);
        };
        let notes = &self.model.read(cx).notes;
        if name.is_empty()
            && notes
                .timers
                .iter()
                .any(|timer| timer.name.is_empty() && timer.total_secs == secs)
        {
            let text = "같은 시간의 타이머가 이미 있습니다.";
            return self.refuse(Some(TimerField::Time), text.into(), cx);
        }
        let updates_existing = !name.is_empty() && notes.timers.iter().any(|t| t.name == name);
        if notes.timers.len() >= notepad::MAX_SAVED_TIMERS && !updates_existing {
            let text = format!(
                "타이머는 {}개까지 저장합니다. 하나를 지운 뒤 추가하세요.",
                notepad::MAX_SAVED_TIMERS
            );
            return self.refuse(None, text, cx);
        }
        self.refused = None;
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
        let (id, name) = if timer.name.is_empty() {
            (
                format!("qol-delete-timer-secs-{}", timer.total_secs),
                div().text_color(theme.colors.muted_text).child("이름 없음"),
            )
        } else {
            (
                format!("qol-delete-timer-{}", timer.name),
                div().truncate().child(timer.name.clone()),
            )
        };
        let shown = timer.clone();
        let trash = widgets::trash_button(true, theme, scale)
            .debug_selector({
                let id = id.clone();
                move || id
            })
            .pressable(
                SharedString::from(id),
                true,
                cx.listener(move |this, _, _, cx| {
                    if this.model.read(cx).notes.timers.get(index) == Some(&shown) {
                        this.delete(index, cx);
                    }
                }),
            );
        widgets::settings_card_row(theme, scale).child(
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
        )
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
        let read = notepad::parse_alarm_time(self.time_input.read(cx).text());
        let refused = self.refused.as_ref().and_then(|error| error.field);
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
            .child(widgets::invalid_frame(
                note_input(
                    "qol-timer-name-input",
                    &self.name_input,
                    Some("이름 (선택)"),
                    scale,
                    cx,
                ),
                refused == Some(TimerField::Name),
                theme,
                scale,
            ))
            .children(read_time("timer-time", read, theme))
            .child(widgets::invalid_frame(
                note_input(
                    "qol-timer-time-input",
                    &self.time_input,
                    Some("5분, 1:30"),
                    scale,
                    cx,
                )
                .flex_none()
                .w(theme.px(150., scale)),
                refused == Some(TimerField::Time),
                theme,
                scale,
            ))
            .child(
                enter_button(
                    "qol-add-timer",
                    action::ADD,
                    ButtonKind::Normal,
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

/// 입력칸 옆에 보이는, 앱이 읽은 시간.
fn read_time(id: &'static str, secs: Option<u64>, theme: &Theme) -> Option<Div> {
    let label = format!("= {}", notepad::duration_label(secs?));
    Some(
        div()
            .flex_shrink_0()
            .text_color(theme.colors.muted_text)
            .debug_selector(|| format!("qol-{id}-read:{label}"))
            .child(label),
    )
}
