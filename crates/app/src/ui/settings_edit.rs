use std::{cell::Cell, ops::RangeInclusive, path::Path, rc::Rc, time::Duration};

use exile_core::settings::{
    COPY_WAIT_MS_RANGE, FieldError, Hotkey, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE,
    PASTE_DELAY_MS_RANGE, SettingKey, Settings, TOLERANCE_RANGE, WHEEL_THROTTLE_MS_RANGE,
    binding_label, chat_macro_list_text,
};
use gpui::{
    App, Context, Div, Entity, EntityInputHandler as _, FocusHandle, Focusable as _, SharedString,
    Subscription, Task, Window, div, prelude::*,
};

use super::{ApplyResult, ERROR_TEXT, SettingsSection, SettingsWindow, TextInput, UiSettings};
use crate::ui::{
    pending_settings::{PendingSettings, PendingValue},
    theme::{self, ButtonKind, Theme},
};

use SettingKey::*;

type PathField = (SettingKey, &'static str, Option<&'static str>);
const GUIDE_PATH: PathField = (GuideDir, "가이드 폴더", Some("자동"));
const PATHS: [PathField; 5] = [
    (LogFile, "로그 파일", Some("자동")),
    (GameDir, "게임 폴더", Some("자동")),
    (GameExeNames, "실행 파일", None),
    (DatapackDir, "데이터 팩", Some("자동")),
    GUIDE_PATH,
];
const CHAT_LISTS: [(SettingKey, &str); 2] = [
    (FastTravelDestinations, "이동 목적지"),
    (CustomMacroCommands, "사용자 명령"),
];

struct NumberField {
    key: SettingKey,
    label: &'static str,
    range: RangeInclusive<u32>,
    step: i32,
    value: fn(&Settings) -> u32,
}

const TIMINGS: [NumberField; 5] = [
    NumberField {
        key: OmniLongPressMs,
        label: "omni 키 길게",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.omni_long_press_ms,
    },
    NumberField {
        key: LongPressMs,
        label: "단계 키 길게",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.long_press_ms,
    },
    NumberField {
        key: CopyWaitMs,
        label: "복사 대기",
        range: COPY_WAIT_MS_RANGE,
        step: 10,
        value: |s| s.timing.copy_wait_ms,
    },
    NumberField {
        key: PasteDelayMs,
        label: "붙여넣기 간격",
        range: PASTE_DELAY_MS_RANGE,
        step: 10,
        value: |s| s.timing.paste_delay_ms,
    },
    NumberField {
        key: WheelThrottleMs,
        label: "휠 간격",
        range: WHEEL_THROTTLE_MS_RANGE,
        step: 10,
        value: |s| s.timing.wheel_throttle_ms,
    },
];

const LOOKAHEAD: NumberField = NumberField {
    key: LookaheadSteps,
    label: "앞보기",
    range: LOOKAHEAD_STEPS_RANGE,
    step: 1,
    value: |s| s.progress.lookahead_steps,
};
const CAPTURE_TOLERANCE: NumberField = NumberField {
    key: Tolerance,
    label: "감지 오차",
    range: TOLERANCE_RANGE,
    step: 1,
    value: |s| s.capture.tolerance,
};
const OTHER_NUMBERS: [NumberField; 2] = [LOOKAHEAD, CAPTURE_TOLERANCE];

const HOTKEYS: [SettingKey; 12] = [
    GuidePrev,
    GuideNext,
    GuideHint,
    Omni,
    Universal,
    ToggleGuide,
    ToggleGuideSelect,
    ToggleSettings,
    ToggleDebug,
    ToggleCheatSheet,
    FastTravel,
    CustomMacros,
];
const DEBUG_FLAGS: [(SettingKey, &str); 2] =
    [(Panel, "디버그 패널"), (ForceRedraw, "강제 다시 그리기")];
const SAVE_FAILED_CAPTURE_LABEL: &str = "실패 캡처 저장";

pub(super) fn measure_labels(
    section: SettingsSection,
    theme: &Theme,
    scale: f32,
    window: &Window,
) -> gpui::Pixels {
    let font = gpui::font(theme.font_family.clone());
    let font_size = theme.px(theme::FONT_SIZE, scale);
    let width = |label: &'static str| {
        let run = gpui::TextRun {
            len: label.len(),
            font: font.clone(),
            color: gpui::white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .layout_line(label, font_size, &[run], None)
            .width
    };
    let widest = match section {
        SettingsSection::General => ["글꼴", "글자 크기", binding_label(MapInfoEnabled.name())]
            .into_iter()
            .chain(DEBUG_FLAGS.map(|(_, label)| label))
            .map(width)
            .fold(gpui::px(0.), gpui::Pixels::max),
        SettingsSection::Client => PATHS[..4]
            .iter()
            .map(|&(_, label, _)| label)
            .map(width)
            .fold(gpui::px(0.), gpui::Pixels::max),
        SettingsSection::Hotkeys => HOTKEYS
            .into_iter()
            .chain([GamePassiveTree])
            .map(|key| width(binding_label(key.name())))
            .chain(TIMINGS.iter().map(|field| width(field.label)))
            .chain(CHAT_LISTS.map(|(_, label)| width(label)))
            .fold(gpui::px(0.), gpui::Pixels::max),
        SettingsSection::ScreenChecks => {
            width(CAPTURE_TOLERANCE.label).max(width(SAVE_FAILED_CAPTURE_LABEL))
        }
        SettingsSection::Guide => width("자동 숨김")
            .max(width(LOOKAHEAD.label))
            .max(width(GUIDE_PATH.1)),
    };
    gpui::px(f32::from(widest).ceil()) + theme.px(9., scale)
}

fn value_help(key: SettingKey) -> Option<&'static str> {
    Some(match key {
        LookaheadSteps => "현재 가이드 단계부터 완료 조건을 확인할 다음 단계 수입니다.",
        Tolerance => "보정 이미지와 비교할 때 허용할 화면 오차입니다.",
        CopyWaitMs => "아이템 정보를 복사한 뒤 클립보드를 읽기까지 기다리는 시간입니다.",
        PasteDelayMs => "검색 문자열을 붙여넣을 때 다음 입력 전까지 기다리는 시간입니다.",
        WheelThrottleMs => "연달아 돌린 휠을 새 붙여넣기로 처리하는 최소 간격입니다.",
        OmniLongPressMs => "omni 키나 채팅 매크로 키를 길게 눌렀다고 판단하는 시간입니다.",
        FastTravelDestinations => "허용할 이동 목적지를 메뉴 순서대로 입력합니다. 예: [\"guild\"]",
        CustomMacroCommands => {
            "첫 명령은 짧게 눌렀을 때, 이후 명령은 길게 눌렀을 때의 메뉴에 씁니다. 예: [\"/exit\", \"/dnd\"]"
        }
        LongPressMs => "이전·다음 단계 단축키를 길게 눌렀다고 판단하는 시간입니다.",
        _ => return None,
    })
}

struct SettingHint(&'static str);

impl gpui::Render for SettingHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        theme::panel(theme, scale)
            .bg(gpui::rgb(0x202020))
            .max_w(theme.px(280., scale))
            .text_color(gpui::white())
            .child(self.0)
    }
}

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
    committed: String,
    composing: bool,
    path_probe: PathProbe,
    _observer: Subscription,
}

#[derive(Default)]
struct PathProbe {
    timer: Option<Task<()>>,
    running: Option<Task<()>>,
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
                } else if matches!(key, FastTravelDestinations | CustomMacroCommands) {
                    view.edits.pending.set_chat_macro_text(key, text);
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
    chat_lists: [EditInput; CHAT_LISTS.len()],
    timings: [EditInput; TIMINGS.len()],
    other_numbers: [EditInput; OTHER_NUMBERS.len()],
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
        let paths = PATHS.map(|(key, _, _)| EditInput::new(key, path_text(&base, key), false, cx));
        let chat_lists = CHAT_LISTS
            .map(|(key, _)| EditInput::new(key, chat_macro_list_text(&base, key), false, cx));
        let mut numbers = |field: NumberField| {
            EditInput::new(field.key, (field.value)(&base).to_string(), true, cx)
        };
        let timings = TIMINGS.map(&mut numbers);
        let other_numbers = OTHER_NUMBERS.map(numbers);
        let mut edits = Self {
            pending: PendingSettings::new(base),
            paths,
            chat_lists,
            timings,
            other_numbers,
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
            .chain(&self.chat_lists)
            .chain(&self.timings)
            .chain(&self.other_numbers)
    }

    fn field_mut(&mut self, key: SettingKey) -> &mut EditInput {
        self.paths
            .iter_mut()
            .chain(&mut self.chat_lists)
            .chain(&mut self.timings)
            .chain(&mut self.other_numbers)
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
        for input in &mut self.chat_lists {
            input.reset(chat_macro_list_text(base, input.key), cx);
        }
        for (input, field) in self
            .timings
            .iter_mut()
            .zip(TIMINGS)
            .chain(self.other_numbers.iter_mut().zip(OTHER_NUMBERS))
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
        // The root's on_focus runs after GPUI draws the active window without a text handler:
        // Windows `update_ime_enabled` commits and clears the previous input's IME composition here
        // before focusing the target input on the next frame (inactive test windows do not fire root on_focus).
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

    pub(super) fn input_focused(&self) -> bool {
        self.rendered_text_input.is_some()
    }

    pub fn edit_input(&self, key: SettingKey) -> Option<&Entity<TextInput>> {
        self.edits
            .fields()
            .find(|field| field.key == key)
            .map(|field| &field.entity)
    }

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
            settings.submit_apply(self.edits.pending.pending(), self.section.get(), cx)
        });
        cx.notify();
    }

    pub(super) fn hotkey_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let keys = &self.edits.pending.pending().hotkeys;
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("프로그램 단축키", theme, scale))
            .children(
                HOTKEYS
                    .into_iter()
                    .zip([
                        Some(keys.guide_prev),
                        Some(keys.guide_next),
                        keys.guide_hint,
                        Some(keys.omni),
                        keys.universal,
                        keys.toggle_guide,
                        keys.toggle_guide_select,
                        keys.toggle_settings,
                        keys.toggle_debug,
                        keys.toggle_cheatsheet,
                        keys.fast_travel,
                        keys.custom_macros,
                    ])
                    .map(|(key, value)| self.key_row(key, value, scale, cx)),
            )
            .child(theme::settings_heading("게임 키", theme, scale))
            .child(self.key_row(GamePassiveTree, Some(keys.game_passive_tree), scale, cx))
            .child(theme::settings_heading("키 타이밍 (ms)", theme, scale))
            .children(
                TIMINGS
                    .iter()
                    .map(|field| self.number_row(field, scale, cx)),
            )
            .child(theme::settings_heading(
                "채팅 매크로 목록 (TOML 배열)",
                theme,
                scale,
            ))
            .children(CHAT_LISTS.map(|(key, label)| self.path_row(key, label, None, scale, cx)))
    }

    pub(super) fn debug_flags(&self, scale: f32, cx: &Context<Self>) -> impl Iterator<Item = Div> {
        let debug = &self.edits.pending.pending().debug;
        DEBUG_FLAGS
            .into_iter()
            .zip([debug.panel, debug.force_redraw])
            .map(move |((key, label), checked)| self.toggle_row(key, label, checked, scale, cx))
    }

    pub(super) fn map_info_toggle(&self, scale: f32, cx: &Context<Self>) -> Div {
        self.toggle_row(
            MapInfoEnabled,
            binding_label(MapInfoEnabled.name()),
            self.edits.pending.pending().map_info.enabled,
            scale,
            cx,
        )
    }

    pub(super) fn client_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("경로", theme, scale))
            .children(PATHS[..4].iter().map(|&(key, label, placeholder)| {
                self.path_row(key, label, placeholder, scale, cx)
            }))
    }

    pub(super) fn screen_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("감지와 캡처", theme, scale))
            .child(self.number_row(&CAPTURE_TOLERANCE, scale, cx))
            .child(self.toggle_row(
                SaveFailedCaptures,
                SAVE_FAILED_CAPTURE_LABEL,
                self.edits.pending.pending().debug.save_failed_captures,
                scale,
                cx,
            ))
    }

    pub(super) fn guide_fields(&self, scale: f32, cx: &Context<Self>) -> [Div; 2] {
        let (key, label, placeholder) = GUIDE_PATH;
        [
            self.number_row(&LOOKAHEAD, scale, cx),
            self.path_row(key, label, placeholder, scale, cx),
        ]
    }

    fn path_row(
        &self,
        key: SettingKey,
        label: &'static str,
        placeholder: Option<&'static str>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let control = self
            .text_field(key, placeholder, scale, cx)
            .flex_initial()
            .w(theme.px(250., scale));
        self.field_row(key, label, control, scale, cx)
    }

    fn toggle_row(
        &self,
        key: SettingKey,
        label: &'static str,
        checked: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let ready = !self.edits.is_saving();
        let toggle = div()
            .p(theme.px(3., scale))
            .when(ready, theme::settings_hover)
            .id(key.name())
            .debug_selector(move || format!("settings-{}", key.name()))
            .child(theme::checkbox(checked, theme, scale))
            .when(ready, |control| {
                control.on_click(cx.listener(move |this, _, _, cx| {
                    this.edits.set(key, PendingValue::Bool(!checked));
                    cx.notify();
                }))
            });
        self.field_row(key, label, div().flex().child(toggle), scale, cx)
    }

    fn key_row(
        &self,
        key: SettingKey,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let editing = self.edits.recording_key() == Some(key);
        let label: SharedString = if editing {
            "키 입력…".into()
        } else {
            value.map_or_else(|| "(없음)".into(), |key| key.label().into())
        };
        let debug_label = label.clone();
        let ready = !self.edits.is_saving();
        let control = theme::settings_button(label, button_kind(ready, editing), theme, scale)
            .min_w(theme.px(84., scale))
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
                    GuideHint
                        | Universal
                        | ToggleGuide
                        | ToggleGuideSelect
                        | ToggleSettings
                        | ToggleDebug
                        | ToggleCheatSheet
                        | FastTravel
                        | CustomMacros
                ),
                |row| {
                    row.child(
                        theme::settings_button(
                            "해제",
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
        self.field_row(key, binding_label(key.name()), control, scale, cx)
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
        self.field_row(key, field.label, control, scale, cx)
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
        let selector = match key {
            FastTravelDestinations => "fast_travel_destinations",
            _ => key.name(),
        };
        let field = div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .debug_selector(move || format!("settings-{selector}"));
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
                    .debug_selector(|| format!("settings-{selector}-value:{text}"))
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
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let label_width = self.label_width;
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
                    .min_h(theme.px(20., scale))
                    .child(self.setting_label(label, value_help(key), scale, theme))
                    .child(control.min_w_0()),
            )
            .children(issues.map(|error| field_issue(error).pl(label_width)))
            .when(unsupported, |row| {
                row.child(
                    issue("지원 불가".into(), false)
                        .pl(label_width)
                        .debug_selector(|| "settings-unsupported-key".into()),
                )
            })
    }

    pub(super) fn setting_label(
        &self,
        label: &'static str,
        help: Option<&'static str>,
        scale: f32,
        theme: &Theme,
    ) -> Div {
        let row = div()
            .w(self.label_width)
            .flex_shrink_0()
            .pr(theme.px(9., scale));
        if let Some(help) = help {
            row.child(
                div()
                    .id(label)
                    .child(label)
                    .tooltip(move |_, cx| cx.new(|_| SettingHint(help)).into()),
            )
        } else {
            row.child(label)
        }
    }

    pub(super) fn apply_band(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.can_apply(cx);
        let saving = self.edits.is_saving();
        let count: SharedString = format!("변경 {}개", self.edits.changed).into();
        let control = theme::settings_button(
            if saving {
                "다시 시작하는 중…"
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
                    .flex_wrap()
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
