//! 일반 설정 창(설계 §5.7). 게임 중 오버레이가 아니라 활성화되어 키보드 포커스를 받는 일반 창이다.
//! 왼쪽은 항목 목록, 오른쪽은 고른 항목의 내용이다. 오류는 짧은 알림이 아니라 설정 칸이나
//! 적용 띠에 보인다(게임이 전경이 아니라 짧은 알림이 보이지 않기 때문).
//!
//! `[ui]`는 [`SettingsEvent::Changed`]로 즉시 적용하고 앱의 [`UiSettings`]에서 저장한다.
//! 다시 시작이 필요한 변경은 항목을 넘나들어도 창의 적용 띠 하나에 모인다.

use futures::lock::Mutex;
use std::{cell::Cell, io, path::PathBuf, rc::Rc, sync::Arc};

use exile_core::{
    game::Game,
    geometry::physical_height_ceil,
    settings::{
        GUIDE_FADE_SECONDS_RANGE, Hotkey, KeyName, Modifiers as HotkeyModifiers, Settings, Ui,
        save_settings, save_ui,
    },
};
use gpui::{
    AnyElement, App, AsyncApp, AvailableSpace, Bounds, Context, Div, Element, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable as _, GlobalElementId, InspectorElementId, Keystroke,
    LayoutId, Modifiers, ModifiersChangedEvent, Pixels, ScrollStrategy, SharedString, Style,
    Subscription, Task, UniformListScrollHandle, WeakEntity, Window, WindowControlArea, div,
    prelude::*, px, relative, size, uniform_list,
};

use super::{
    SessionModel,
    character_settings::CharacterSettings,
    hotkey_record::{RecordOutcome, gpui_key_name, record_key},
    text_input::{TextInput, TextInputEvent},
    theme::{self, ButtonKind, Theme},
};

#[path = "settings_edit.rs"]
mod editing;

use editing::{PendingInputFocus, SettingsEdits};

/// 설계 §5.13의 오류 글자색. 설정 창 오류 줄도 같은 색을 쓴다.
const ERROR_TEXT: u32 = 0xF2C2B8;
/// 글꼴 견본 문구.
const SAMPLE: &str = "가나다 Abc";
const FONT_SIZE_MIN: u8 = 8;
const FONT_SIZE_MAX: u8 = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// 화면에 바로 적용하고 저장할 새 값.
    Changed(Ui),
    /// `✕`, 창의 자체 단축키, 창 닫기(Alt+F4)가 모두 이 하나로 온다.
    Close,
}

/// 앱 소유 저장 작업의 결과. 창을 닫아도 성공한 재시작은 조정 작업에 전달한다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyResult {
    RestartStarted(SettingsSection),
    RestartFailed,
    SaveFailed(String),
}

impl ApplyResult {
    fn error_message(&self) -> Option<&str> {
        match self {
            Self::SaveFailed(error) => Some(error),
            Self::RestartFailed => Some("저장됨 · 직접 재시작 필요"),
            Self::RestartStarted(_) => None,
        }
    }
}

/// 설정 창 왼쪽 항목 목록.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Client,
    Hotkeys,
    ScreenChecks,
    Guide,
}

impl SettingsSection {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Client,
        Self::Hotkeys,
        Self::ScreenChecks,
        Self::Guide,
    ];

    pub fn token(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Client => "client",
            Self::Hotkeys => "hotkeys",
            Self::ScreenChecks => "screen-checks",
            Self::Guide => "guide",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|section| section.token() == token)
    }

    fn label(self) -> &'static str {
        match self {
            Self::General => "일반",
            Self::Client => "클라이언트",
            Self::Hotkeys => "단축키",
            Self::ScreenChecks => "화면 감지",
            Self::Guide => "가이드",
        }
    }
}

/// 시스템 글꼴 모음이 그 이름을 어떤 지역화 이름으로든 family로 찾는지(`platform`의 DirectWrite 조회).
fn font_family_installed(name: &str) -> bool {
    exile_platform::fonts::family_installed(name)
}

/// 실행 중 `[ui]` 값과 그 저장. 글꼴이 바뀌면 `Theme` 전역을 바꾸고 모든 창을 다시 그린다.
/// 저장은 백그라운드에서 하나씩 하며, 저장하는 동안 들어온 값은 마지막 것만 남는다.
/// 저장이 실패해도 적용한 값은 실행 중 그대로 둔다.
pub struct UiSettings {
    ui: Ui,
    base: Settings,
    running_hotkey: Option<Hotkey>,
    restart: fn(SettingsSection) -> io::Result<()>,
    applying: bool,
    apply_error: Option<String>,
    apply_task: Option<Task<()>>,
    quitting: Cell<bool>,
    path: PathBuf,
    // `[ui]`와 다시 시작용 저장은 같은 파일의 읽기-변경-교체를 겹치지 않는다.
    file_write: Arc<Mutex<()>>,
    queue: SaveState,
    saving: Option<Task<()>>,
}

/// `[ui]` 저장 요청의 상태. 저장은 하나씩만 돌고, 도는 동안 들어온 값은 마지막 것만 남는다.
/// 결과는 더 새 값이 기다리지 않을 때만 화면의 오류 줄에 반영한다(낡은 결과가 최신 상태를 덮지 않게).
#[derive(Default)]
pub struct SaveState {
    pending: Option<Ui>,
    running: bool,
    error: Option<String>,
}

impl SaveState {
    /// 저장할 값을 올린다. 저장 작업을 새로 시작해야 하면 `true`.
    pub fn request(&mut self, ui: Ui) -> bool {
        self.pending = Some(ui);
        !std::mem::replace(&mut self.running, true)
    }

    /// 저장 작업이 다음에 쓸 값. 없으면 작업이 끝났음을 기록한다.
    pub fn take_next(&mut self) -> Option<Ui> {
        let next = self.pending.take();
        self.running = next.is_some();
        next
    }

    /// 방금 쓴 값의 결과.
    pub fn finished(&mut self, result: Result<(), String>) {
        if self.pending.is_none() {
            self.error = result.err().map(|error| format!("저장 실패: {error}"));
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl EventEmitter<ApplyResult> for UiSettings {}

impl UiSettings {
    pub fn new(
        base: Settings,
        path: PathBuf,
        restart: fn(SettingsSection) -> io::Result<()>,
    ) -> Self {
        Self {
            ui: base.ui.clone(),
            running_hotkey: base.hotkeys.toggle_settings,
            base,
            restart,
            applying: false,
            apply_error: None,
            apply_task: None,
            quitting: Cell::default(),
            path,
            file_write: Arc::default(),
            queue: SaveState::default(),
            saving: None,
        }
    }

    /// 실행 중 적용된 값. 시작 때는 `settings.toml`의 값이다.
    pub fn ui(&self) -> &Ui {
        &self.ui
    }

    /// 가장 최근 저장의 실패 문구. 그 뒤 저장이 성공하면 없어진다.
    pub fn save_error(&self) -> Option<&str> {
        self.queue.error()
    }

    pub fn apply(&mut self, ui: Ui, cx: &mut Context<Self>) {
        let font_changed = ui.font_family != self.ui.font_family;
        if font_changed || ui.font_size != self.ui.font_size {
            let theme = cx.global_mut::<Theme>();
            if font_changed {
                theme.font_family = ui.font_family.clone().into();
            }
            theme.font_size = ui.font_size;
            // 테마를 직접 관찰하지 않는 창도 새 글자로 다시 그린다. 가이드는 다시 높이를 잰다.
            cx.refresh_windows();
        }
        self.ui = ui.clone();
        if self.queue.request(ui) {
            self.saving = Some(cx.spawn(Self::save_pending));
        }
        cx.notify();
    }

    pub(crate) fn begin_quit(&self) {
        self.quitting.set(true);
    }

    /// 창을 닫은 뒤 두 저장 경로의 마지막 결과까지 처리해야 종료할 수 있다.
    pub(crate) async fn drain_saves(model: &Entity<Self>, cx: &mut AsyncApp) {
        let saves = model.update(cx, |model, _| {
            [model.saving.take(), model.apply_task.take()]
        });
        for save in saves.into_iter().flatten() {
            save.await;
        }
    }

    fn submit_apply(
        &mut self,
        pending: &Settings,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.applying {
            return;
        }
        self.applying = true;
        self.apply_error = None;
        let (base, pending) = (self.base.clone(), pending.clone());
        let (path, lock) = (self.path.clone(), self.file_write.clone());
        let write = cx.background_executor().spawn(async move {
            let _guard = lock.lock().await;
            save_settings(&path, &base, &pending, exile_platform::keys::resolve)
        });
        self.apply_task = Some(cx.spawn(async move |model, cx| {
            let result = write.await;
            let _ = model.update(cx, |model, cx| {
                let outcome = match result {
                    Ok(saved) => {
                        model.base = saved;
                        // Keep the quit check and process launch together on the main executor.
                        if model.quitting.get() {
                            None
                        } else {
                            Some(match (model.restart)(section) {
                                Ok(()) => ApplyResult::RestartStarted(section),
                                Err(error) => {
                                    log::warn!("저장 후 앱을 다시 시작하지 못했습니다: {error}");
                                    ApplyResult::RestartFailed
                                }
                            })
                        }
                    }
                    Err(error) => {
                        log::warn!("설정을 저장하지 못했습니다: {error}");
                        Some(ApplyResult::SaveFailed(error.to_string()))
                    }
                };
                model.applying = matches!(outcome, Some(ApplyResult::RestartStarted(_)));
                model.apply_task = None;
                if let Some(outcome) = outcome {
                    model.apply_error = outcome.error_message().map(str::to_owned);
                    cx.emit(outcome);
                }
                cx.notify();
            });
        }));
    }

    async fn save_pending(this: WeakEntity<Self>, cx: &mut AsyncApp) {
        loop {
            let job = this.update(cx, |settings, _| {
                settings
                    .queue
                    .take_next()
                    .map(|ui| (ui, settings.path.clone(), settings.file_write.clone()))
            });
            let Ok(Some((ui, path, file_write))) = job else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _write = file_write.lock().await;
                    save_ui(&path, &ui).map_err(|error| error.to_string())
                })
                .await;
            if let Err(error) = &result {
                log::warn!("[ui] 저장 실패: {error}");
            }
            let updated = this.update(cx, |settings, cx| {
                settings.queue.finished(result);
                cx.notify();
            });
            if updated.is_err() {
                return;
            }
        }
    }
}

/// 설정 창이 받은 키 입력. GPUI는 CapsLock을 키 누름이 아니라 잠금 상태 변화로만 알린다
/// (고정 `gpui_windows/src/events.rs`의 `handle_key_event`, `VK_CAPITAL`).
pub enum LocalKey<'a> {
    Down {
        keystroke: &'a Keystroke,
        /// 자동 반복(누른 채 있음). 창을 연 키를 누르고 있는 동안의 반복은 새 누름이 아니다.
        is_held: bool,
    },
    Capslock {
        /// 이 변화 전의 잠금 상태.
        was_on: bool,
        event: &'a ModifiersChangedEvent,
    },
}

/// 활성 설정 창이 `[hotkeys].toggle_settings`로 스스로 닫는지(설계 §5.15 설정 창 예외).
///
/// 단축키가 비어 있거나 창이 활성이 아니면 닫지 않는다. 고정 GPUI는 창이 활성화될 때 현재 CapsLock
/// 상태를 합성 `ModifiersChanged`로 먼저 보내고 활성 상태는 그 뒤에 바꾸므로(`events.rs`의
/// `handle_activate_msg`), 그 합성 변화는 비활성 창의 입력으로 걸러진다. 수정키 집합은 정확히 같아야 한다.
/// `shifted`는 Shift+숫자·`` ` ``를 GPUI가 보내는 모양(Shift를 뺀 바뀐 글자)으로 바꾼다. 앱에서는 플랫폼
/// 자판 대응(`PlatformKeyboardMapper::map_key_equivalent`)이다.
pub fn closes_settings(
    hotkey: Option<&Hotkey>,
    window_active: bool,
    key: LocalKey<'_>,
    shifted: &dyn Fn(Keystroke) -> Keystroke,
) -> bool {
    let Some(hotkey) = hotkey.filter(|_| window_active) else {
        return false;
    };
    let has = |bit| hotkey.modifiers.0 & bit != 0;
    let modifiers = Modifiers {
        control: has(HotkeyModifiers::CTRL),
        alt: has(HotkeyModifiers::ALT),
        shift: has(HotkeyModifiers::SHIFT),
        platform: has(HotkeyModifiers::WIN),
        function: false,
    };
    match key {
        LocalKey::Capslock { was_on, event } => {
            hotkey.key == KeyName::CapsLock
                && event.capslock.on != was_on
                && event.modifiers == modifiers
        }
        LocalKey::Down { keystroke, is_held } => {
            let Some(key) = gpui_key_name(hotkey.key) else {
                return false;
            };
            let mut expected = Keystroke {
                modifiers,
                key,
                key_char: None,
            };
            if modifiers.shift && matches!(hotkey.key, KeyName::Digit(_) | KeyName::Backtick) {
                expected = shifted(expected);
            }
            !is_held && keystroke.key == expected.key && keystroke.modifiers == expected.modifiers
        }
    }
}

pub struct SettingsWindow {
    focus_handle: FocusHandle,
    rendered_text_input: Option<Entity<TextInput>>,
    pending_input_focus: Option<PendingInputFocus>,
    settings: Entity<UiSettings>,
    pub(crate) character: Entity<CharacterSettings>,
    /// 이 창에서 마지막으로 보낸 값(열 때는 실행 중 값).
    ui: Ui,
    poe1: bool,
    fonts: Vec<SharedString>,
    font_search_keys: Vec<String>,
    filtered_fonts: Vec<usize>,
    font_query: String,
    input: Entity<TextInput>,
    font_composing: bool,
    font_error: bool,
    hotkey: Option<Hotkey>,
    capslock: bool,
    consume_recorded_repeats: bool,
    section: Rc<Cell<SettingsSection>>,
    label_width: Pixels,
    fit: Option<Rc<SettingsFit>>,
    remeasure: bool,
    font_list: UniformListScrollHandle,
    edits: SettingsEdits,
    _subscriptions: [Subscription; 6],
}

impl EventEmitter<SettingsEvent> for SettingsWindow {}

impl SettingsWindow {
    /// `fonts`는 설치(및 앱이 등록한) 글꼴 이름이다(`TextSystem::all_font_names`). 이름순으로 정렬하고
    /// 같은 이름은 하나만 남긴다.
    pub fn new(
        settings: Entity<UiSettings>,
        model: Entity<SessionModel>,
        fonts: Vec<String>,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ui = settings.read(cx).ui().clone();
        let poe1 = model.read(cx).session.game() == Game::Poe1;
        let character = cx.new(|cx| CharacterSettings::new(model, window, cx));
        let input = cx.new(|cx| TextInput::new(ui.font_family.clone(), cx));
        let model = settings.read(cx);
        let hotkey = model.running_hotkey;
        let edits = SettingsEdits::new(
            model.base.clone(),
            model.applying,
            model.apply_error.clone(),
            cx,
        );
        let focus_handle = cx.focus_handle();
        let subscriptions = [
            cx.subscribe(&input, |this, _, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => this.apply_typed(cx),
            }),
            cx.observe(&input, |this, input, cx| {
                let input = input.read(cx);
                let composing = input.is_composing();
                let composition_changed =
                    std::mem::replace(&mut this.font_composing, composing) != composing;
                if this.update_font_filter(input) || composition_changed || this.edits.show_band() {
                    cx.notify();
                }
            }),
            cx.on_focus(&focus_handle, window, Self::focus_input_after_root_draw),
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.subscribe(&settings, |this, model, result: &ApplyResult, cx| {
                this.edits.apply_finished(&model, result, cx);
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.cancel_text_selections(cx);
                    if this.edits.cancel_recording() {
                        cx.notify();
                    }
                }
            }),
        ];
        let mut fonts: Vec<SharedString> = fonts.into_iter().map(SharedString::from).collect();
        fonts.sort_unstable();
        fonts.dedup();
        let font_search_keys = fonts.iter().map(|font| font.to_lowercase()).collect();
        let filtered_fonts = (0..fonts.len()).collect();
        // 처음에는 전체 목록에서 적용된 글꼴을 보여 주고, 입력을 편집하면 검색한다.
        let font_query = input.read(cx).text().to_owned();
        // 창 닫기(Alt+F4 등)도 `✕`와 같은 닫기 경로로 보낸다. 창은 앱이 없앤다.
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = view.update(cx, |_, cx| cx.emit(SettingsEvent::Close));
            false
        });
        // 설정 창 안의 포커스만 정한다. 창의 활성화는 platform이 한다.
        let this = Self {
            focus_handle,
            rendered_text_input: None,
            pending_input_focus: None,
            character,
            settings,
            ui,
            poe1,
            fonts,
            font_search_keys,
            filtered_fonts,
            font_query,
            input,
            font_composing: false,
            font_error: false,
            hotkey,
            capslock: window.capslock().on,
            consume_recorded_repeats: false,
            section: Rc::new(Cell::new(section)),
            label_width: px(0.),
            fit: None,
            remeasure: true,
            font_list: UniformListScrollHandle::new(),
            edits,
            _subscriptions: subscriptions,
        };
        if section == SettingsSection::General {
            this.scroll_to_current_font();
            window.focus(&this.input.read(cx).focus_handle(cx), cx);
        } else {
            window.focus(&this.focus_handle, cx);
        }
        this
    }

    pub(crate) fn fit_to_work_area(mut self, fit: Rc<SettingsFit>) -> Self {
        self.fit = Some(fit);
        self
    }

    pub(crate) fn section_handle(&self) -> Rc<Cell<SettingsSection>> {
        self.section.clone()
    }

    pub(crate) fn remeasure(&mut self, window: &mut Window) {
        self.remeasure = true;
        window.refresh();
    }

    pub fn input(&self) -> &Entity<TextInput> {
        &self.input
    }

    pub fn ui(&self) -> &Ui {
        &self.ui
    }

    /// 목록에 보이는 글꼴 이름(정렬·중복 제거).
    pub fn font_names(&self) -> &[SharedString] {
        &self.fonts
    }

    fn update_font_filter(&mut self, input: &TextInput) -> bool {
        if input.is_composing() || input.text() == self.font_query {
            return false;
        }
        input.text().clone_into(&mut self.font_query);
        let query = self.font_query.to_lowercase();
        self.filtered_fonts.clear();
        self.filtered_fonts.extend(
            self.font_search_keys
                .iter()
                .enumerate()
                .filter_map(|(index, name)| name.contains(query.as_str()).then_some(index)),
        );
        if !self.filtered_fonts.is_empty() {
            self.font_list.scroll_to_item(0, ScrollStrategy::Top);
        }
        true
    }

    fn scroll_to_current_font(&self) {
        if let Some(index) = self
            .filtered_fonts
            .iter()
            .position(|&index| self.fonts[index].eq_ignore_ascii_case(&self.ui.font_family))
        {
            self.font_list
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    /// 이미 적용된 값과 같으면 아무것도 보내지 않는다(테마 재설정·다시 그리기·재저장 방지).
    fn change(&mut self, ui: Ui, cx: &mut Context<Self>) {
        if ui == self.ui {
            return;
        }
        self.remeasure |=
            ui.font_family != self.ui.font_family || ui.font_size != self.ui.font_size;
        self.ui = ui.clone();
        cx.emit(SettingsEvent::Changed(ui));
        cx.notify();
    }

    /// `Enter`와 `적용`. IME 조합 중에는 조합 중인 글자가 섞인 이름을 적용하지 않는다.
    fn apply_typed(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        if input.is_composing() {
            return;
        }
        let name = input.text().trim().to_owned();
        self.apply_font(&name, cx);
    }

    /// 설치된 글꼴이면 적용한다. 목록(현재 로캘 이름)에 있으면 그 철자로, 없어도 시스템이 어떤 지역화
    /// 이름으로든 그 family를 찾으면(`Malgun Gothic` 대 `맑은 고딕`) 적은 그대로 적용한다.
    fn apply_font(&mut self, name: &str, cx: &mut Context<Self>) {
        let family = match self
            .fonts
            .iter()
            .find(|font| font.eq_ignore_ascii_case(name))
        {
            Some(listed) => listed.to_string(),
            None if font_family_installed(name) => name.to_owned(),
            None => {
                self.font_error = true;
                cx.notify();
                return;
            }
        };
        self.font_error = false;
        let ui = Ui {
            font_family: family,
            ..self.ui.clone()
        };
        self.change(ui, cx);
        cx.notify();
    }

    fn pick_font(&mut self, name: SharedString, cx: &mut Context<Self>) {
        // Keep the current results when the click fills the input.
        str::clone_into(&name, &mut self.font_query);
        self.input
            .update(cx, |input, cx| input.set_text(name.to_string(), cx));
        self.apply_font(&name, cx);
    }

    fn step_size(&mut self, delta: i8, cx: &mut Context<Self>) {
        let size = self
            .ui
            .font_size
            .saturating_add_signed(delta)
            .clamp(FONT_SIZE_MIN, FONT_SIZE_MAX);
        if size != self.ui.font_size {
            let ui = Ui {
                font_size: size,
                ..self.ui.clone()
            };
            self.change(ui, cx);
        }
    }

    fn toggle_guide_fade(&mut self, cx: &mut Context<Self>) {
        self.change(
            Ui {
                guide_fade: !self.ui.guide_fade,
                ..self.ui.clone()
            },
            cx,
        );
    }

    fn toggle_campaign_timer(&mut self, cx: &mut Context<Self>) {
        self.change(
            Ui {
                campaign_timer: !self.ui.campaign_timer,
                ..self.ui.clone()
            },
            cx,
        );
    }

    fn toggle_zone_layouts(&mut self, cx: &mut Context<Self>) {
        self.change(
            Ui {
                zone_layouts: !self.ui.zone_layouts,
                ..self.ui.clone()
            },
            cx,
        );
    }

    fn toggle_lab_layout(&mut self, cx: &mut Context<Self>) {
        self.change(
            Ui {
                lab_layout: !self.ui.lab_layout,
                ..self.ui.clone()
            },
            cx,
        );
    }

    fn step_guide_fade_seconds(&mut self, delta: i8, cx: &mut Context<Self>) {
        if !self.ui.guide_fade {
            return;
        }
        let seconds = self
            .ui
            .guide_fade_seconds
            .saturating_add_signed(delta)
            .clamp(
                *GUIDE_FADE_SECONDS_RANGE.start(),
                *GUIDE_FADE_SECONDS_RANGE.end(),
            );
        if seconds != self.ui.guide_fade_seconds {
            self.change(
                Ui {
                    guide_fade_seconds: seconds,
                    ..self.ui.clone()
                },
                cx,
            );
        }
    }

    fn handle_key(&mut self, key: LocalKey<'_>, window: &Window, cx: &mut Context<Self>) {
        if let LocalKey::Down { is_held, .. } = key {
            if self.consume_recorded_repeats && is_held {
                cx.stop_propagation();
                return;
            }
            if !is_held {
                self.consume_recorded_repeats = false;
            }
        }
        let mapper = cx.keyboard_mapper().clone();
        let shifted = move |keystroke| mapper.map_key_equivalent(keystroke, false).inner().clone();
        if let Some(field) = self.edits.recording_key() {
            // KeyDown 전파를 멈춰야 WM_SYSKEYDOWN이 시스템 메뉴나 창 닫기로 가지 않는다.
            cx.stop_propagation();
            // 재활성화 전에 들어오는 합성 CapsLock 변화는 기록하지 않는다.
            if matches!(key, LocalKey::Capslock { .. }) && !window.is_window_active() {
                return;
            }
            match record_key(
                key,
                &shifted,
                field == exile_core::settings::SettingKey::GamePassiveTree,
            ) {
                RecordOutcome::Pending => return,
                RecordOutcome::Unsupported => self.edits.unsupported_key(),
                RecordOutcome::Cancel => {
                    self.edits.cancel_recording();
                }
                RecordOutcome::Recorded(hotkey) => {
                    self.consume_recorded_repeats = true;
                    self.edits.recorded(field, hotkey);
                }
            }
            cx.notify();
            return;
        }
        if closes_settings(
            self.hotkey.as_ref(),
            window.is_window_active(),
            key,
            &shifted,
        ) {
            cx.stop_propagation();
            cx.emit(SettingsEvent::Close);
        }
    }

    fn step_button(
        delta: i8,
        enabled: bool,
        selector: &'static str,
        step: fn(&mut Self, i8, &mut Context<Self>),
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let kind = if enabled {
            ButtonKind::Normal
        } else {
            ButtonKind::Disabled
        };
        theme::settings_button(if delta < 0 { "−" } else { "+" }, kind, theme, scale)
            .debug_selector(move || selector.into())
            .id(selector)
            .when(enabled, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| step(this, delta, cx)))
            })
    }

    fn general_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let gap = theme.px(3., scale);
        let row_height = theme.px(theme::FONT_SIZE * 1.35 + 4., scale);
        let error_line = |text: SharedString, selector: &'static str| {
            div()
                .flex_shrink_0()
                .text_color(gpui::rgb(ERROR_TEXT))
                .debug_selector(move || selector.into())
                .child(text)
        };
        let step_button = |delta, enabled, selector, step| {
            Self::step_button(delta, enabled, selector, step, scale, cx)
        };
        let fonts = if self.filtered_fonts.is_empty() {
            div()
                .text_color(theme::MUTED_TEXT)
                .child("일치 없음")
                .debug_selector(|| "settings-font-empty".into())
                .into_any_element()
        } else {
            uniform_list(
                "settings-fonts",
                self.filtered_fonts.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    let scale = window.scale_factor();
                    let theme = cx.global::<Theme>();
                    this.filtered_fonts[range]
                        .iter()
                        .map(|&index| {
                            let name = &this.fonts[index];
                            let selected = name.eq_ignore_ascii_case(&this.ui.font_family);
                            let picked = name.clone();
                            let selector = format!("settings-font-row:{name}");
                            let row = theme::settings_choice(selected, theme, scale);
                            theme::settings_hover(row)
                                .h(row_height)
                                .flex()
                                .items_center()
                                .gap(theme.px(10., scale))
                                .debug_selector(move || selector)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(name.clone())
                                        .text_color(theme::MUTED_TEXT)
                                        .child(SAMPLE),
                                )
                                .id(name.clone())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pick_font(picked.clone(), cx)
                                }))
                        })
                        .collect()
                }),
            )
            .debug_selector(|| "settings-font-list".into())
            .track_scroll(&self.font_list)
            .flex_1()
            .min_h_0()
            .into_any_element()
        };
        let list_height = row_height * self.fonts.len().clamp(1, 6) as f32;
        let composing = self.input.read(cx).is_composing();
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(theme::settings_heading("글꼴과 크기", theme, scale))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(self.setting_label("글꼴", None, scale, theme))
                    .child(
                        div()
                            .flex()
                            .w(theme.px(210., scale))
                            .min_w_0()
                            .debug_selector(|| "settings-font-input".into())
                            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                                let target = this.input.read(cx).focus_handle(cx);
                                if this.defer_input_focus(&target, window, cx) {
                                    cx.stop_propagation();
                                }
                            }))
                            .child(self.input.clone()),
                    )
                    .child(
                        theme::settings_button(
                            "적용",
                            if composing {
                                ButtonKind::Disabled
                            } else {
                                ButtonKind::Normal
                            },
                            theme,
                            scale,
                        )
                        .debug_selector(|| "settings-font-apply".into())
                        .id("settings-font-apply")
                        .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                            // The rendered click listener can predate the IME composition.
                            if this.input.read(cx).is_composing() {
                                cx.stop_propagation();
                            }
                        }))
                        .when(!composing, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| this.apply_typed(cx)))
                        }),
                    ),
            )
            .when(self.font_error, |section| {
                section.child(error_line("미설치 글꼴".into(), "settings-font-error"))
            })
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(self.setting_label("글자 크기", None, scale, theme))
                    .child(step_button(
                        -1,
                        self.ui.font_size > FONT_SIZE_MIN,
                        "settings-size-minus",
                        Self::step_size,
                    ))
                    .child(
                        div()
                            .min_w(theme.px(28., scale))
                            .flex()
                            .justify_center()
                            .child(self.ui.font_size.to_string()),
                    )
                    .child(step_button(
                        1,
                        self.ui.font_size < FONT_SIZE_MAX,
                        "settings-size-plus",
                        Self::step_size,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h(list_height)
                    .pl(self.label_width)
                    .child(fonts),
            )
            .child(theme::settings_heading("디버그", theme, scale))
            .children(self.debug_flags(scale, cx))
    }

    fn guide_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let fade_enabled = self.ui.guide_fade;
        let gap = theme.px(3., scale);
        let step_button = |delta, enabled, selector| {
            Self::step_button(
                delta,
                enabled,
                selector,
                Self::step_guide_fade_seconds,
                scale,
                cx,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(theme::settings_heading("가이드 표시와 진행", theme, scale))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(self.setting_label("자동 숨김", None, scale, theme))
                    .child(
                        if fade_enabled {
                            theme::settings_button("켬", ButtonKind::Primary, theme, scale)
                        } else {
                            theme::settings_button("끔", ButtonKind::Normal, theme, scale)
                        }
                        .debug_selector(|| "settings-guide-fade".into())
                        .id("settings-guide-fade")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_guide_fade(cx))),
                    )
                    .child(step_button(
                        -1,
                        fade_enabled
                            && self.ui.guide_fade_seconds > *GUIDE_FADE_SECONDS_RANGE.start(),
                        "settings-guide-fade-minus",
                    ))
                    .child(
                        div()
                            .min_w(theme.px(44., scale))
                            .flex()
                            .justify_center()
                            .when(!fade_enabled, |label| label.text_color(theme::MUTED_TEXT))
                            .child(format!("{}초", self.ui.guide_fade_seconds)),
                    )
                    .child(step_button(
                        1,
                        fade_enabled
                            && self.ui.guide_fade_seconds < *GUIDE_FADE_SECONDS_RANGE.end(),
                        "settings-guide-fade-plus",
                    )),
            )
            .child(
                div().flex().child(
                    theme::settings_hover(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(gap)
                            .p(gap)
                            .child(theme::checkbox(self.ui.campaign_timer, theme, scale))
                            .child("캠페인 타이머"),
                    )
                    .id("settings-campaign-timer")
                    .debug_selector(|| "settings-campaign-timer".into())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_campaign_timer(cx))),
                ),
            )
            .child(
                div().flex().child(
                    theme::settings_hover(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(gap)
                            .p(gap)
                            .child(theme::checkbox(self.ui.zone_layouts, theme, scale))
                            .child("지역 배치 그림"),
                    )
                    .id("settings-zone-layouts")
                    .debug_selector(|| "settings-zone-layouts".into())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_zone_layouts(cx))),
                ),
            )
            .when(self.poe1, |section| {
                section.child(
                    div().flex().child(
                        theme::settings_hover(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(gap)
                                .p(gap)
                                .child(theme::checkbox(self.ui.lab_layout, theme, scale))
                                .child("미궁 배치 오버레이"),
                        )
                        .id("settings-lab-layout")
                        .debug_selector(|| "settings-lab-layout".into())
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_lab_layout(cx))),
                    ),
                )
            })
            .children(self.guide_fields(scale, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_auto()
                    .min_h(theme.px(120., scale))
                    .min_w(theme.px(510., scale))
                    .child(self.character.clone()),
            )
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_rendered_input_focus(window, cx);
        let scale = window.scale_factor();
        let selected_section = self.section.get();
        let theme = cx.global::<Theme>();
        self.label_width = editing::measure_labels(selected_section, theme, scale, window);
        let content = match selected_section {
            SettingsSection::General => self.general_section(scale, cx),
            SettingsSection::Client => self.client_section(scale, cx),
            SettingsSection::Hotkeys => self.hotkey_section(scale, cx),
            SettingsSection::ScreenChecks => self.screen_section(scale, cx),
            SettingsSection::Guide => self.guide_section(scale, cx),
        };
        let mut nav = div()
            .id("settings-nav")
            .px(theme.px(5., scale))
            .py(theme.px(4., scale))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h_0()
            .overflow_y_scroll()
            .gap(theme.px(2., scale));
        for section in SettingsSection::ALL {
            let row = theme::settings_choice(section == selected_section, theme, scale);
            nav = nav.child(
                theme::settings_hover(row)
                    .debug_selector(move || format!("settings-section-{}", section.label()))
                    .id(section.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.section.get() == section {
                            return;
                        }
                        this.character.update(cx, |view, _| view.reset());
                        this.edits.cancel_recording();
                        this.section.set(section);
                        this.remeasure = true;
                        if section == SettingsSection::General {
                            this.scroll_to_current_font();
                            let target = this.input.read(cx).focus_handle(cx);
                            if !this.defer_input_focus(&target, window, cx) {
                                window.focus(&target, cx);
                            }
                        } else {
                            this.pending_input_focus = None;
                            window.focus(&this.focus_handle, cx);
                        }
                        cx.notify();
                    }))
                    .child(section.label()),
            );
        }
        let save_error = self.settings.read(cx).save_error().map(SharedString::from);
        let frame = theme::panel_frame(theme, scale)
            .gap_0()
            .text_color(gpui::white())
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_key(
                    LocalKey::Down {
                        keystroke: &event.keystroke,
                        is_held: event.is_held,
                    },
                    window,
                    cx,
                );
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    let was_on = std::mem::replace(&mut this.capslock, event.capslock.on);
                    this.handle_key(LocalKey::Capslock { was_on, event }, window, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .pr(theme.px(3., scale))
                    .min_h(theme.px(22., scale))
                    .child(
                        theme::title_row()
                            .flex_auto()
                            .text_color(gpui::white())
                            .px(theme.px(10., scale))
                            .py(theme.px(4., scale))
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        theme::settings_button("✕", ButtonKind::Normal, theme, scale)
                            .debug_selector(|| "settings-close".into())
                            .id("settings-close")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
                    ),
            )
            .child(
                div().flex().flex_auto().min_h_0().child(nav).child(
                    theme::padded(div(), theme, scale)
                        .id(selected_section.token())
                        .flex()
                        .flex_col()
                        .flex_auto()
                        .min_w_0()
                        .min_h_0()
                        .overflow_scroll()
                        .child(content)
                        .when_some(save_error, |content, error| {
                            content.child(
                                div()
                                    .text_color(gpui::rgb(ERROR_TEXT))
                                    .debug_selector(|| "settings-save-error".into())
                                    .child(error),
                            )
                        }),
                ),
            )
            .when(self.edits.show_band(), |frame| {
                frame.child(self.apply_band(scale, cx))
            });
        let remeasure = std::mem::take(&mut self.remeasure);
        let Some(fit) = &self.fit else {
            return frame.size_full().into_any_element();
        };
        let (max_w, max_h) = fit.limits.get();
        let frame = frame
            .max_w(theme::px(max_w as f32, scale))
            .max_h(theme::px(max_h as f32, scale));
        let frozen = !remeasure && self.input_focused();
        let frame = if let Some((_, (w, h))) = fit.measured.get().filter(|_| frozen) {
            frame
                .w(theme::px(w as f32, scale))
                .h(theme::px(h as f32, scale))
        } else {
            frame
        };
        FittedSettings {
            frame: frame.into_any_element(),
            update: (!frozen).then(|| (fit.clone(), selected_section)),
        }
        .into_any_element()
    }
}

pub(crate) struct SettingsFit {
    pub(crate) limits: Cell<(u32, u32)>,
    pub(crate) measured: Cell<Option<(SettingsSection, (u32, u32))>>,
    pub(crate) updates: async_channel::Sender<()>,
}

/// Measure the real frame at its content size, independently of the old HWND viewport.
/// A maximum size on the frame limits its scrolling body; the subtree is laid out only once.
struct FittedSettings {
    frame: AnyElement,
    update: Option<(Rc<SettingsFit>, SettingsSection)>,
}

impl Element for FittedSettings {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let measured = self.frame.layout_as_root(
            size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            window,
            cx,
        );
        if let Some((fit, section)) = &self.update {
            let scale = window.scale_factor();
            let sample = Some((
                *section,
                (
                    physical_height_ceil(measured.width.into(), scale),
                    physical_height_ceil(measured.height.into(), scale),
                ),
            ));
            if fit.measured.replace(sample) != sample {
                let _ = fit.updates.try_send(());
            }
        }
        self.frame.prepaint_at(bounds.origin, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.frame.paint(window, cx);
    }
}

#[cfg(test)]
mod apply_lifetime_tests {
    use super::*;
    use gpui::{TestAppContext, TestDispatcher, VisualTestContext, WindowHandle};
    use std::{
        cell::Cell,
        rc::Rc,
        sync::atomic::{AtomicUsize, Ordering},
    };

    const SOURCE: &str = "[timing]\ncopy_wait_ms = 100\n";

    fn setup(
        app: &mut TestAppContext,
        case: &str,
        restart: fn(SettingsSection) -> io::Result<()>,
    ) -> (PathBuf, Entity<UiSettings>, Entity<SessionModel>) {
        let path = std::env::temp_dir().join(format!(
            "exile-apply-lifetime-{}-{case}.toml",
            std::process::id()
        ));
        std::fs::write(&path, SOURCE).unwrap();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
            })
        });
        let settings = app.new(|_| UiSettings::new(Settings::default(), path.clone(), restart));
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(
            exile_core::datapack::DataPack::load(
                &root.join("datapack-mini"),
                exile_core::game::Game::Poe1,
            )
            .unwrap(),
        );
        let guide = exile_core::guide::read_guide_files(&exile_core::guide::guide_files_in(
            &root.join("guide/valid"),
        ))
        .unwrap();
        let bank = crate::slots::SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let session = app.new(|_| SessionModel {
            session: crate::session::Session::new(pack, guide, bank, &Settings::default()).unwrap(),
            debug: Default::default(),
            force_redraw: false,
        });
        (path, settings, session)
    }

    fn open_window(
        app: &mut TestAppContext,
        settings: &Entity<UiSettings>,
        session: &Entity<SessionModel>,
    ) -> WindowHandle<SettingsWindow> {
        app.add_window(|window, cx| {
            SettingsWindow::new(
                settings.clone(),
                session.clone(),
                Vec::new(),
                SettingsSection::Hotkeys,
                window,
                cx,
            )
        })
    }

    #[test]
    fn measured_settings_resize_for_sections_but_not_for_text_edits() {
        let mut app = TestAppContext::single();
        let (path, settings, session) = setup(&mut app, "fit", |_| Ok(()));
        let (updates, _changed) = async_channel::bounded(1);
        let fit = Rc::new(SettingsFit {
            limits: Cell::new((420, 250)),
            measured: Cell::default(),
            updates,
        });
        let handle = app.add_window(|window, cx| {
            SettingsWindow::new(
                settings,
                session,
                Vec::new(),
                SettingsSection::Client,
                window,
                cx,
            )
            .fit_to_work_area(fit.clone())
        });
        let cx = VisualTestContext::from_window(*handle, &app).into_mut();
        cx.run_until_parked();
        let start = fit.measured.get().unwrap();
        assert!(
            start.1.1 < 250,
            "a short section should not fill the work area: {start:?}"
        );
        let field = cx.debug_bounds("settings-log_file").unwrap().center();
        cx.simulate_click(field, Modifiers::default());
        cx.simulate_input("log.txt");
        cx.run_until_parked();
        assert_eq!(fit.measured.get(), Some(start));
        assert!(cx.debug_bounds("settings-apply-band").unwrap().bottom() <= px(start.1.1 as f32));

        let hotkeys = cx.debug_bounds("settings-section-단축키").unwrap().center();
        cx.simulate_click(hotkeys, Modifiers::default());
        cx.run_until_parked();
        let (section, (width, height)) = fit.measured.get().unwrap();
        assert_eq!(section, SettingsSection::Hotkeys);
        assert!(width <= 420);
        assert_eq!(height, 250);
        std::fs::remove_file(path).unwrap();
    }

    fn submit_and_close(handle: WindowHandle<SettingsWindow>, app: &TestAppContext) {
        let cx = VisualTestContext::from_window(*handle, app).into_mut();
        cx.run_until_parked();
        for id in ["settings-copy_wait_ms-plus", "settings-apply"] {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
        }
        cx.update(|window, _| window.remove_window());
    }

    #[test]
    fn closing_during_apply_restarts_once_and_quit_drains_the_writer() {
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        for quit in [false, true] {
            let before = STARTS.load(Ordering::Relaxed);
            let mut app = TestAppContext::single();
            let (path, settings, session) =
                setup(&mut app, if quit { "quit" } else { "close" }, |_| {
                    STARTS.fetch_add(1, Ordering::Relaxed);
                    Err(io::Error::other("spawn failed"))
                });
            let lock = settings.read_with(&app, |s, _| s.file_write.clone());
            let gate = lock.try_lock().unwrap();
            let handle = open_window(&mut app, &settings, &session);
            submit_and_close(handle, &app);
            let drained = Rc::new(Cell::new(false));
            if quit {
                settings.read_with(&app, |s, _| s.begin_quit());
                let model = settings.clone();
                let drained = drained.clone();
                app.update(|cx| {
                    cx.spawn(async move |cx| {
                        UiSettings::drain_saves(&model, cx).await;
                        drained.set(true);
                    })
                    .detach()
                });
            }
            app.run_until_parked();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
            assert!(!drained.get());
            assert_eq!(STARTS.load(Ordering::Relaxed), before);
            drop(gate);
            app.run_until_parked();
            assert_eq!(STARTS.load(Ordering::Relaxed), before + usize::from(!quit));
            assert_eq!(drained.get(), quit);
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "[timing]\ncopy_wait_ms = 110\n"
            );
            settings.read_with(&app, |settings, _| {
                assert_eq!(settings.base.timing.copy_wait_ms, 110);
                assert!(!settings.applying);
            });
            if !quit {
                let reopened = open_window(&mut app, &settings, &session);
                let cx = VisualTestContext::from_window(*reopened, &app).into_mut();
                cx.run_until_parked();
                assert!(cx.debug_bounds("settings-copy_wait_ms-value:110").is_some());
                assert!(cx.debug_bounds("settings-apply-band").is_some());
                assert!(cx.debug_bounds("settings-apply-error").is_some());
                reopened
                    .read_with(cx, |view, _| {
                        assert!(
                            view.apply_save_error()
                                .unwrap()
                                .contains("직접 재시작 필요")
                        );
                    })
                    .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn quit_after_background_save_prevents_restart() {
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        let dispatcher = TestDispatcher::new(0);
        let mut app = TestAppContext::build(dispatcher.clone(), None);
        let (path, settings, _) = setup(&mut app, "before-restart", |_| {
            STARTS.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        settings.update(&mut app, |settings, cx| {
            let mut pending = settings.base.clone();
            pending.timing.copy_wait_ms = 110;
            settings.submit_apply(&pending, SettingsSection::Hotkeys, cx);
        });

        // Finish the write while the foreground continuation is still queued.
        while dispatcher.tick(true) {}
        let saved = std::fs::read_to_string(&path).unwrap();
        settings.read_with(&app, |settings, _| settings.begin_quit());
        app.run_until_parked();
        std::fs::remove_file(path).unwrap();

        assert_eq!(saved, "[timing]\ncopy_wait_ms = 110\n");
        assert_eq!(STARTS.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn reopening_during_apply_shows_the_saving_band() {
        let mut app = TestAppContext::single();
        let (path, settings, session) = setup(&mut app, "reopen", |_| {
            Err(io::Error::other("spawn failed"))
        });
        let lock = settings.read_with(&app, |s, _| s.file_write.clone());
        let gate = lock.try_lock().unwrap();
        let handle = open_window(&mut app, &settings, &session);
        submit_and_close(handle, &app);

        let reopened = open_window(&mut app, &settings, &session);
        let cx = VisualTestContext::from_window(*reopened, &app).into_mut();
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-apply-band").is_some());
        assert!(cx.debug_bounds("settings-apply-disabled").is_some());
        assert!(cx.debug_bounds("settings-apply-error").is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);

        drop(gate);
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-apply-error").is_some());
        std::fs::remove_file(path).unwrap();
    }
}
