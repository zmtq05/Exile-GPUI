//! 다시 시작해서 적용하는 설정(Phase 6 설계 §7.1–7.4).

use std::{cell::Cell, ops::RangeInclusive, path::Path, rc::Rc, time::Duration};

use exile_core::settings::{
    COPY_WAIT_MS_RANGE, FieldError, Hotkey, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE,
    PASTE_DELAY_MS_RANGE, SettingKey, Settings, TOLERANCE_RANGE, WHEEL_THROTTLE_MS_RANGE,
    binding_label,
};
use gpui::{
    App, Context, Div, Entity, EntityInputHandler as _, FocusHandle, Focusable as _, SharedString,
    Subscription, Task, Window, div, prelude::*,
};

use super::{ApplyResult, ERROR_TEXT, SettingsWindow, TextInput, UiSettings};
use crate::ui::{
    pending_settings::{PendingSettings, PendingValue},
    theme::{self, ButtonKind, Theme},
};

use SettingKey::*;

const PATHS: [(SettingKey, &str, Option<&str>, &str); 5] = [
    (
        LogFile,
        "로그 파일",
        Some(r"자동: 게임 폴더\logs\KakaoClient.txt"),
        "진행을 감지하는 게임 로그입니다.",
    ),
    (
        GameDir,
        "게임 폴더",
        Some("자동: 감지한 게임 실행 파일의 폴더"),
        "게임이 설치된 폴더입니다.",
    ),
    (
        DatapackDir,
        "데이터 팩 폴더",
        Some("자동: 실행 파일 옆 datapack 폴더, 없으면 앱 데이터의 datapack 폴더"),
        "게임 데이터가 들어 있는 폴더입니다.",
    ),
    (
        GuideDir,
        "가이드 폴더(유지관리자)",
        Some("자동: 사용자 guide 폴더, 없으면 데이터 팩의 guide 폴더"),
        "기본 가이드 대신 읽을 폴더입니다.",
    ),
    (
        GameExeNames,
        "게임 실행 파일 이름",
        None,
        "쉼표로 이름을 나눕니다.",
    ),
];

struct NumberField {
    key: SettingKey,
    label: &'static str,
    help: &'static str,
    range: RangeInclusive<u32>,
    step: i32,
    value: fn(&Settings) -> u32,
}

const TIMINGS: [NumberField; 5] = [
    NumberField {
        key: OmniLongPressMs,
        label: "omni 길게 누름",
        help: "omni 키를 길게 누른 것으로 판정하는 시간입니다.",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.omni_long_press_ms,
    },
    NumberField {
        key: LongPressMs,
        label: "F3/F4 길게 누름",
        help: "이전·다음 단계 키를 길게 누른 것으로 판정하는 시간입니다.",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.long_press_ms,
    },
    NumberField {
        key: CopyWaitMs,
        label: "Ctrl+C 뒤 대기",
        help: "복사한 뒤 클립보드를 읽기 전에 기다리는 시간입니다.",
        range: COPY_WAIT_MS_RANGE,
        step: 10,
        value: |s| s.timing.copy_wait_ms,
    },
    NumberField {
        key: PasteDelayMs,
        label: "붙여넣기 간격",
        help: "자동 붙여넣기 입력 사이에 기다리는 시간입니다.",
        range: PASTE_DELAY_MS_RANGE,
        step: 10,
        value: |s| s.timing.paste_delay_ms,
    },
    NumberField {
        key: WheelThrottleMs,
        label: "휠 넘김 간격",
        help: "휠로 단계를 연달아 넘길 때의 최소 간격입니다.",
        range: WHEEL_THROTTLE_MS_RANGE,
        step: 10,
        value: |s| s.timing.wheel_throttle_ms,
    },
];

const DETECTION: [NumberField; 2] = [
    NumberField {
        key: LookaheadSteps,
        label: "자동 진행 앞보기(페이지)",
        help: "현재 쪽 뒤로 자동 진행 조건을 확인할 범위입니다.",
        range: LOOKAHEAD_STEPS_RANGE,
        step: 1,
        value: |s| s.progress.lookahead_steps,
    },
    NumberField {
        key: Tolerance,
        label: "화면 감지 허용 오차",
        help: "화면을 비교할 때 허용하는 색상 차이입니다.",
        range: TOLERANCE_RANGE,
        step: 1,
        value: |s| s.capture.tolerance,
    },
];

fn path_text(settings: &Settings, key: SettingKey) -> String {
    let paths = &settings.paths;
    match key {
        LogFile => paths.log_file.clone(),
        GameDir => paths.game_dir.clone(),
        DatapackDir => paths.datapack_dir.clone(),
        GuideDir => paths.guide_dir.clone(),
        GameExeNames => paths.game_exe_names.join(", "),
        _ => unreachable!("경로 설정이 아닙니다"),
    }
}

struct EditInput {
    key: SettingKey,
    entity: Entity<TextInput>,
    // 커서만 옮긴 통지도 오므로 확정된 내용이 달라질 때만 다시 검사한다.
    committed: String,
    composing: bool,
    path_probe: PathProbe,
    _observer: Subscription,
}

#[derive(Default)]
struct PathProbe {
    timer: Option<Task<()>>,
    running: Option<Task<()>>,
    // 타이머가 끝났을 때 기존 탐침이 돌고 있으면 현재 설정값 하나만 대기시킨다.
    ready: bool,
}

impl EditInput {
    fn new(key: SettingKey, text: String, numeric: bool, cx: &mut Context<SettingsWindow>) -> Self {
        let entity = cx.new(|cx| TextInput::new(text, cx));
        let committed = entity.read(cx).text().to_owned();
        let observer = cx.observe(&entity, move |view, entity, cx| {
            let text = entity.read(cx);
            let composing = text.is_composing();
            let field = view.edits.field_mut(key);
            let composition_changed =
                std::mem::replace(&mut field.composing, composing) != composing;
            if !composing && field.committed != text.text() && !view.edits.is_saving() {
                let text = text.text();
                let field = view.edits.field_mut(key);
                field.committed.clear();
                field.committed.push_str(text);
                if numeric {
                    view.edits.pending.set_number_text(key, text);
                    view.edits.after_edit();
                } else {
                    view.edits.set(key, PendingValue::Text(text.to_owned()));
                    view.edits.probe_path(key, true, cx);
                }
                cx.notify();
            } else if composition_changed {
                cx.notify();
            }
        });
        Self {
            key,
            entity,
            committed,
            composing: false,
            path_probe: PathProbe::default(),
            _observer: observer,
        }
    }

    fn reset(&mut self, text: String, cx: &mut Context<SettingsWindow>) {
        if self.entity.read(cx).text() != text || self.composing {
            self.entity.update(cx, |input, cx| input.set_text(text, cx));
            self.committed.clear();
            self.committed.push_str(self.entity.read(cx).text());
            self.composing = false;
        }
    }
}

struct Recording {
    key: SettingKey,
    unsupported: bool,
}

pub(super) struct SettingsEdits {
    pending: PendingSettings,
    paths: [EditInput; PATHS.len()],
    timings: [EditInput; TIMINGS.len()],
    detection: [EditInput; DETECTION.len()],
    changed: usize,
    recording: Option<Recording>,
    saving: bool,
    save_error: Option<String>,
}

impl SettingsEdits {
    pub(super) fn new(
        base: Settings,
        saving: bool,
        apply_error: Option<String>,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let paths =
            PATHS.map(|(key, _, _, _)| EditInput::new(key, path_text(&base, key), false, cx));
        let mut numbers = |field: NumberField| {
            EditInput::new(field.key, (field.value)(&base).to_string(), true, cx)
        };
        let timings = TIMINGS.map(&mut numbers);
        let detection = DETECTION.map(numbers);
        let mut edits = Self {
            pending: PendingSettings::new(base),
            paths,
            timings,
            detection,
            changed: 0,
            recording: None,
            saving,
            save_error: apply_error,
        };
        for (key, ..) in PATHS {
            edits.probe_path(key, false, cx);
        }
        edits
    }

    fn probe_path(&mut self, key: SettingKey, debounce: bool, cx: &mut Context<SettingsWindow>) {
        let probe = &mut self.field_mut(key).path_probe;
        probe.timer = None;
        probe.ready = false;
        if self.pending.path(key).is_none_or(str::is_empty) {
            return;
        }
        if debounce {
            let timer = cx.background_executor().timer(Duration::from_millis(300));
            self.field_mut(key).path_probe.timer = Some(cx.spawn(async move |view, cx| {
                timer.await;
                let _ = view.update(cx, |view, cx| {
                    view.edits.field_mut(key).path_probe.timer = None;
                    view.edits.start_path_probe(key, cx);
                });
            }));
        } else {
            self.start_path_probe(key, cx);
        }
    }

    fn start_path_probe(&mut self, key: SettingKey, cx: &mut Context<SettingsWindow>) {
        let state = &mut self.field_mut(key).path_probe;
        if state.running.is_some() {
            state.ready = true;
            return;
        }
        state.ready = false;
        let Some(path) = self.pending.path(key).filter(|s| !s.is_empty()) else {
            return;
        };
        let path = path.to_owned();
        let probe = cx.background_executor().spawn(async move {
            let exists = if key == LogFile {
                Path::new(&path).is_file()
            } else {
                Path::new(&path).is_dir()
            };
            (path, exists)
        });
        self.field_mut(key).path_probe.running = Some(cx.spawn(async move |view, cx| {
            let (path, exists) = probe.await;
            let _ = view.update(cx, |view, cx| {
                let state = &mut view.edits.field_mut(key).path_probe;
                state.running = None;
                if state.ready {
                    view.edits.start_path_probe(key, cx);
                } else if state.timer.is_none() {
                    view.edits.pending.path_checked(key, &path, exists);
                    cx.notify();
                }
            });
        }));
    }

    fn fields(&self) -> impl Iterator<Item = &EditInput> {
        self.paths
            .iter()
            .chain(&self.timings)
            .chain(&self.detection)
    }

    fn field_mut(&mut self, key: SettingKey) -> &mut EditInput {
        self.paths
            .iter_mut()
            .chain(&mut self.timings)
            .chain(&mut self.detection)
            .find(|field| field.key == key)
            .expect("설정 입력 칸이 없습니다")
    }

    fn after_edit(&mut self) {
        self.changed = self.pending.changed_count();
        self.save_error = None;
    }

    fn set(&mut self, key: SettingKey, value: PendingValue) {
        self.pending.set(key, value);
        self.after_edit();
    }

    fn revert(&mut self, cx: &mut Context<SettingsWindow>) {
        self.pending.revert();
        self.after_edit();
        self.cancel_recording();
        for (key, ..) in PATHS {
            let text = path_text(self.pending.base(), key);
            let field = self.field_mut(key);
            let needs_probe = field.committed != text
                || field.path_probe.timer.is_some()
                || field.path_probe.ready;
            field.reset(text, cx);
            if needs_probe {
                self.probe_path(key, false, cx);
            }
        }
        let base = self.pending.base();
        for (input, field) in self
            .timings
            .iter_mut()
            .zip(TIMINGS)
            .chain(self.detection.iter_mut().zip(DETECTION))
        {
            input.reset((field.value)(base).to_string(), cx);
        }
    }

    pub(super) fn show_band(&self) -> bool {
        self.changed != 0 || self.pending.has_errors() || self.save_error.is_some() || self.saving
    }

    fn is_saving(&self) -> bool {
        self.saving
    }

    pub(super) fn apply_finished(
        &mut self,
        model: &Entity<UiSettings>,
        result: &ApplyResult,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.saving = model.read(cx).applying;
        if !matches!(result, ApplyResult::SaveFailed(_)) {
            self.pending.set_base(&model.read(cx).base);
            self.revert(cx);
        }
        self.save_error = result.error_message().map(str::to_owned);
    }

    pub(super) fn recording_key(&self) -> Option<SettingKey> {
        self.recording.as_ref().map(|recording| recording.key)
    }

    pub(super) fn cancel_recording(&mut self) -> bool {
        self.recording.take().is_some()
    }

    pub(super) fn unsupported_key(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.unsupported = true;
        }
    }

    pub(super) fn recorded(&mut self, key: SettingKey, hotkey: Hotkey) {
        self.cancel_recording();
        self.set(key, PendingValue::Hotkey(Some(hotkey)));
    }
}

pub(super) struct PendingInputFocus {
    target: FocusHandle,
    frame_started: Rc<Cell<bool>>,
    root_drawn: bool,
}

impl SettingsWindow {
    pub(super) fn defer_input_focus(
        &mut self,
        target: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.focus_handle.is_focused(window)
            && let Some(pending) = &mut self.pending_input_focus
        {
            pending.target = target.clone();
            return true;
        }
        let leaving_composition = self.rendered_text_input.as_ref().is_some_and(|input| {
            let input = input.read(cx);
            input.is_composing() && &input.focus_handle(cx) != target
        });
        if !leaving_composition {
            return false;
        }
        window.focus(&self.focus_handle, cx);
        let frame_started = Rc::new(Cell::new(false));
        self.pending_input_focus = Some(PendingInputFocus {
            target: target.clone(),
            frame_started: frame_started.clone(),
            root_drawn: false,
        });
        // Key dispatch can also draw the root, outside the Windows paint that updates IME.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            frame_started.set(true);
            let _ = view.update(cx, |this, cx| {
                if this.pending_input_focus.as_ref().is_some_and(|pending| {
                    Rc::ptr_eq(&pending.frame_started, &frame_started) && pending.root_drawn
                }) {
                    this.focus_input_next_frame(window, cx, frame_started);
                }
            });
        });
        true
    }

    fn focused_input(&self, window: &Window, cx: &App) -> Option<&Entity<TextInput>> {
        std::iter::once(&self.input)
            .chain(self.edits.fields().map(|field| &field.entity))
            .find(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    pub(super) fn cancel_text_selections(&self, cx: &mut Context<Self>) {
        for input in
            std::iter::once(&self.input).chain(self.edits.fields().map(|field| &field.entity))
        {
            input.update(cx, |input, _| input.cancel_mouse_selection());
        }
    }

    pub(super) fn update_rendered_input_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self.focused_input(window, cx).cloned();
        if self.rendered_text_input == focused {
            return;
        }
        let Some(blurred) = std::mem::replace(&mut self.rendered_text_input, focused) else {
            return;
        };
        blurred.update(cx, |input, _| input.cancel_mouse_selection());
        if blurred.read(cx).is_composing() {
            // Notify the parent observer outside the draw, when GPUI delivers notifications.
            window.defer(cx, move |window, cx| {
                blurred.update(cx, |input, cx| input.unmark_text(window, cx));
            });
        }
    }

    pub(super) fn focus_input_after_root_draw(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The root's on_focus runs after GPUI draws the active window without a text handler.
        if let Some(pending) = &mut self.pending_input_focus
            && !pending.root_drawn
        {
            pending.root_drawn = true;
            if pending.frame_started.get() {
                let frame_started = pending.frame_started.clone();
                self.focus_input_next_frame(window, cx, frame_started);
            }
        }
    }

    fn focus_input_next_frame(
        &self,
        window: &Window,
        cx: &Context<Self>,
        frame_started: Rc<Cell<bool>>,
    ) {
        // Stay on the root until the platform frame returns and Windows updates IME.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(pending) = this
                    .pending_input_focus
                    .take_if(|pending| Rc::ptr_eq(&pending.frame_started, &frame_started))
                    && window.is_window_active()
                    && this.focus_handle.is_focused(window)
                    && pending.target.is_rendered(window)
                {
                    window.focus(&pending.target, cx);
                }
            });
        });
    }

    /// 경로·실행 파일 이름·숫자 칸의 한 줄 편집기. 키 기록 칸은 글자 입력을 받지 않는다.
    pub fn edit_input(&self, key: SettingKey) -> Option<&Entity<TextInput>> {
        self.edits
            .fields()
            .find(|field| field.key == key)
            .map(|field| &field.entity)
    }

    /// 다시 시작 적용 띠에 표시할 오류.
    pub fn apply_save_error(&self) -> Option<&str> {
        self.edits.save_error.as_deref()
    }

    fn can_apply(&self, cx: &App) -> bool {
        self.edits.changed != 0
            && !self.edits.is_saving()
            && !self.edits.pending.has_errors()
            && !self
                .edits
                .recording
                .as_ref()
                .is_some_and(|recording| recording.unsupported)
            && !self.input.read(cx).is_composing()
            && !self
                .edits
                .fields()
                .any(|field| field.entity.read(cx).is_composing())
    }

    fn apply_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_apply(cx) {
            return;
        }
        self.edits.saving = true;
        self.edits.save_error = None;
        self.edits.cancel_recording();
        window.focus(&self.focus_handle, cx);
        self.settings.update(cx, |settings, cx| {
            settings.submit_apply(self.edits.pending.pending(), self.section, cx)
        });
        cx.notify();
    }

    pub(super) fn input_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let keys = &self.edits.pending.pending().hotkeys;
        let theme = cx.global::<Theme>();
        section("settings-input-scroll", theme, scale, |content| {
            content
                .child(heading("프로그램 단축키", theme, scale))
                .children(
                    [
                        (
                            GuidePrev,
                            Some(keys.guide_prev),
                            "가이드의 이전 단계로 이동합니다.",
                        ),
                        (
                            GuideNext,
                            Some(keys.guide_next),
                            "가이드의 다음 단계로 이동합니다.",
                        ),
                        (
                            Omni,
                            Some(keys.omni),
                            "커서 아래 대상에 맞는 기능을 실행합니다.",
                        ),
                        (
                            Universal,
                            keys.universal,
                            "대상과 관계없이 범용 목록을 엽니다.",
                        ),
                        (ToggleGuide, keys.toggle_guide, "가이드 표시를 전환합니다."),
                        (
                            ToggleGuideSelect,
                            keys.toggle_guide_select,
                            "가이드 선택 창을 엽니다.",
                        ),
                        (
                            ToggleSettings,
                            keys.toggle_settings,
                            "설정 창을 열거나 닫습니다.",
                        ),
                        (
                            ToggleDebug,
                            keys.toggle_debug,
                            "디버그 패널 표시를 전환합니다.",
                        ),
                    ]
                    .into_iter()
                    .map(|(key, value, help)| self.key_row(key, value, help, scale, cx)),
                )
                .child(heading("게임 키 (게임 설정과 같게)", theme, scale))
                .child(self.key_row(
                    GamePassiveTree,
                    Some(keys.game_passive_tree),
                    "프로그램이 가로채지 않습니다. 트리 도식을 닫을 때를 알기 위해 씁니다.",
                    scale,
                    cx,
                ))
                .child(heading("키 입력 타이밍 (ms)", theme, scale))
                .children(
                    TIMINGS
                        .iter()
                        .map(|field| self.number_row(field, scale, cx)),
                )
        })
    }

    pub(super) fn advanced_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let debug = &self.edits.pending.pending().debug;
        section("settings-advanced-scroll", theme, scale, |content| {
            content
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme::MUTED_TEXT)
                        .child("보통은 바꿀 필요가 없습니다. 비워 두면 자동입니다."),
                )
                .child(heading("경로", theme, scale))
                .children(PATHS.into_iter().map(|(key, label, placeholder, help)| {
                    self.field_row(
                        key,
                        label,
                        self.text_field(key, placeholder, scale, cx),
                        help,
                        scale,
                        cx,
                    )
                }))
                .child(heading("진행 · 감지", theme, scale))
                .children(
                    DETECTION
                        .iter()
                        .map(|field| self.number_row(field, scale, cx)),
                )
                .child(heading("디버그", theme, scale))
                .children(
                    [
                        (
                            Panel,
                            "디버그 패널",
                            "프로그램의 진단 정보를 표시합니다.",
                            debug.panel,
                        ),
                        (
                            ForceRedraw,
                            "강제 다시 그리기",
                            "같은 내용도 다시 그려 성능을 비교합니다.",
                            debug.force_redraw,
                        ),
                        (
                            SaveFailedCaptures,
                            "실패한 캡처 저장",
                            "판독에 실패한 화면 캡처를 저장합니다.",
                            debug.save_failed_captures,
                        ),
                    ]
                    .into_iter()
                    .map(|(key, label, help, checked)| {
                        let ready = !self.edits.is_saving();
                        let control = div()
                            .flex()
                            .items_center()
                            .self_stretch()
                            .px(theme.px(6., scale))
                            .border(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(gpui::transparent_black())
                            .when(ready, |control| theme::settings_hover(control, false))
                            .id(key.name())
                            .debug_selector(move || format!("settings-{}", key.name()))
                            .child(theme::checkbox(checked, theme, scale))
                            .when(ready, |control| {
                                control.on_click(cx.listener(move |this, _, _, cx| {
                                    this.edits.set(key, PendingValue::Bool(!checked));
                                    cx.notify();
                                }))
                            });
                        self.field_row(key, label, div().flex().child(control), help, scale, cx)
                    }),
                )
        })
    }

    fn key_row(
        &self,
        key: SettingKey,
        value: Option<Hotkey>,
        help: &'static str,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let editing = self.edits.recording_key() == Some(key);
        let label: SharedString = if editing {
            "키를 누르세요…".into()
        } else {
            value.map_or_else(|| "(없음)".into(), |key| key.label().into())
        };
        let debug_label = label.clone();
        let ready = !self.edits.is_saving();
        let control = theme::settings_button(label, button_kind(ready, editing), theme, scale)
            .min_w(theme.px(119., scale))
            .id(key.name())
            .debug_selector(move || format!("settings-{}-value:{debug_label}", key.name()))
            .when(ready, |control| {
                control.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.pending_input_focus = None;
                        this.edits.recording = Some(Recording {
                            key,
                            unsupported: false,
                        });
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }),
                )
            })
            .when(editing, |control| {
                control.on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                    if this.edits.recording_key() == Some(key) {
                        this.edits.cancel_recording();
                        cx.notify();
                    }
                }))
            });
        let control = div()
            .flex()
            .items_center()
            .gap(theme.px(5., scale))
            .child(
                div()
                    .debug_selector(move || format!("settings-{}", key.name()))
                    .child(control),
            )
            .when(
                matches!(
                    key,
                    Universal | ToggleGuide | ToggleGuideSelect | ToggleSettings | ToggleDebug
                ),
                |row| {
                    row.child(
                        theme::settings_button(
                            "지우기",
                            button_kind(ready && value.is_some(), false),
                            theme,
                            scale,
                        )
                        .id((key.name(), 1_u32))
                        .debug_selector(move || format!("settings-{}-clear", key.name()))
                        .when(ready && value.is_some(), |button| {
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                this.edits.set(key, PendingValue::Hotkey(None));
                                cx.notify();
                            }))
                        }),
                    )
                },
            );
        self.field_row(key, binding_label(key.name()), control, help, scale, cx)
    }

    fn number_row(&self, field: &'static NumberField, scale: f32, cx: &Context<Self>) -> Div {
        let key = field.key;
        let theme = cx.global::<Theme>();
        let value = (field.value)(self.edits.pending.pending());
        let input = self.edit_input(key).expect("숫자 입력 칸").read(cx);
        let ready = !self.edits.is_saving() && !input.is_composing();
        let button = |label, suffix, enabled, delta| {
            theme::settings_button(label, button_kind(enabled, false), theme, scale)
                .id((key.name(), u32::from(delta > 0)))
                .debug_selector(move || {
                    let state = if enabled { "" } else { "-disabled" };
                    format!("settings-{}-{suffix}{state}", key.name())
                })
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        let value = (field.value)(this.edits.pending.pending())
                            .saturating_add_signed(delta)
                            .clamp(*field.range.start(), *field.range.end());
                        this.edits.set(key, PendingValue::Number(value));
                        this.edits.field_mut(key).reset(value.to_string(), cx);
                        cx.notify();
                    }))
                })
        };
        let control = div()
            .flex()
            .items_center()
            .gap(theme.px(5., scale))
            .child(button(
                "−",
                "minus",
                ready && value > *field.range.start(),
                -field.step,
            ))
            .child(
                div()
                    .w(theme.px(65., scale))
                    .child(self.text_field(key, None, scale, cx)),
            )
            .child(button(
                "+",
                "plus",
                ready && value < *field.range.end(),
                field.step,
            ));
        self.field_row(key, field.label, control, field.help, scale, cx)
    }

    fn text_field(
        &self,
        key: SettingKey,
        placeholder: Option<&'static str>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let input = self.edit_input(key).expect("편집 입력 칸");
        let text = input.read(cx).text();
        let theme = cx.global::<Theme>();
        let field = div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .debug_selector(move || format!("settings-{}", key.name()));
        if self.edits.is_saving() {
            return field
                .text_color(theme::MUTED_TEXT)
                .child(SharedString::from(text));
        }
        field
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                let target = this.edit_input(key).expect("편집 입력 칸");
                let target = target.read(cx).focus_handle(cx);
                if this.defer_input_focus(&target, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| format!("settings-{}-value:{text}", key.name()))
                    .child(input.clone()),
            )
            .when_some(
                placeholder.filter(|_| text.is_empty()),
                |field, placeholder| {
                    field.child(
                        div()
                            .absolute()
                            .left(theme.px(7., scale))
                            .right(theme.px(7., scale))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(theme::MUTED_TEXT)
                            .child(placeholder),
                    )
                },
            )
    }

    fn field_row(
        &self,
        key: SettingKey,
        label: &'static str,
        control: Div,
        help: &'static str,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let label_width = theme.px(180., scale);
        let issues = self
            .edits
            .pending
            .errors()
            .iter()
            .filter(|error| error.key == Some(key));
        let unsupported = self
            .edits
            .recording
            .as_ref()
            .is_some_and(|r| r.key == key && r.unsupported);
        div()
            .flex()
            .flex_col()
            .when(self.edits.recording_key() == Some(key), |row| {
                row.debug_selector(|| "settings-recording".into())
            })
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(theme.px(25., scale))
                    .child(
                        div()
                            .w(label_width)
                            .pr(theme.px(9., scale))
                            .flex_shrink_0()
                            .child(label),
                    )
                    .child(control.flex_1().min_w_0()),
            )
            .child(
                div()
                    .pl(label_width)
                    .text_size(theme.px(12., scale))
                    .line_height(theme.px(16., scale))
                    .text_color(theme::MUTED_TEXT)
                    .child(help),
            )
            .children(issues.map(|error| field_issue(error).pl(label_width)))
            .when(unsupported, |row| {
                row.child(
                    issue("지원하지 않는 키입니다".into(), false)
                        .pl(label_width)
                        .debug_selector(|| "settings-unsupported-key".into()),
                )
            })
    }

    pub(super) fn apply_band(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.can_apply(cx);
        let saving = self.edits.is_saving();
        let count: SharedString = format!("변경 {}개", self.edits.changed).into();
        let control = theme::settings_button(
            if saving {
                "저장 후 재시작 중…"
            } else {
                "다시 시작해서 적용"
            },
            button_kind(enabled, true),
            theme,
            scale,
        )
        .id("settings-apply")
        .debug_selector(move || {
            if enabled {
                "settings-apply"
            } else {
                "settings-apply-disabled"
            }
            .into()
        })
        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
            if !this.can_apply(cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .when(enabled, |button| {
            button.on_click(cx.listener(|this, _, window, cx| this.apply_edits(window, cx)))
        });
        div()
            .debug_selector(|| "settings-apply-band".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .px(theme.px(9., scale))
            .py(theme.px(6., scale))
            .border_t(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::BUTTON_BORDER)
            .children(
                self.edits
                    .pending
                    .errors()
                    .iter()
                    .filter(|error| error.key.is_none())
                    .map(|error| issue(SharedString::from(error.message.as_str()), error.warning)),
            )
            .when_some(self.apply_save_error(), |band, message| {
                band.child(
                    issue(message.into(), false).debug_selector(|| "settings-apply-error".into()),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme.px(7., scale))
                    .child(
                        div()
                            .debug_selector(|| format!("settings-change-count:{count}"))
                            .child(count),
                    )
                    .child(
                        theme::settings_button(
                            "되돌리기",
                            button_kind(!saving, false),
                            theme,
                            scale,
                        )
                        .id("settings-revert")
                        .debug_selector(|| "settings-revert".into())
                        .when(!saving, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                this.edits.revert(cx);
                                cx.notify();
                            }))
                        }),
                    )
                    .child(control),
            )
    }
}

fn section(
    id: &'static str,
    theme: &Theme,
    scale: f32,
    content: impl FnOnce(gpui::Stateful<Div>) -> gpui::Stateful<Div>,
) -> Div {
    let viewport = div()
        .id(id)
        .flex()
        .flex_1()
        .min_h_0()
        .flex_col()
        .gap(theme.px(3., scale))
        .overflow_y_scroll();
    div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .child(content(viewport))
}

fn heading(label: &'static str, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .pt(theme.px(8., scale))
        .font_weight(gpui::FontWeight::BOLD)
        .child(label)
}

fn button_kind(enabled: bool, primary: bool) -> ButtonKind {
    if !enabled {
        ButtonKind::Disabled
    } else if primary {
        ButtonKind::Primary
    } else {
        ButtonKind::Normal
    }
}

fn issue(message: SharedString, warning: bool) -> Div {
    div()
        .min_w_0()
        .text_color(if warning {
            theme::WARNING
        } else {
            gpui::rgb(ERROR_TEXT)
        })
        .child(message)
}

fn field_issue(error: &FieldError) -> Div {
    let key = error.key.expect("칸 오류에 키가 없습니다");
    issue(error.message.as_str().into(), error.warning).debug_selector(|| {
        if error.warning {
            format!("settings-{}-warning", key.name())
        } else {
            format!("settings-{}-error:{}", key.name(), error.message)
        }
    })
}
