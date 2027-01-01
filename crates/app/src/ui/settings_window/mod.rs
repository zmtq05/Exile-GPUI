use futures::lock::Mutex;
use std::{cell::Cell, io, path::PathBuf, rc::Rc, sync::Arc, time::Instant};

use exile_core::{
    datapack::DataPack,
    game::Game,
    game_config::{self, GameKeys},
    geometry::PhysicalRect,
    search_strings::SearchStrings,
    settings::{
        Draft, Hotkey, KeyName, ListConflict, LiveSettings, Modifiers as HotkeyModifiers,
        SettingKey, Settings,
    },
};
use gpui::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable as _, Keystroke,
    Modifiers, ModifiersChangedEvent, Pixels, Point, ScrollHandle, SharedString, Subscription,
    Task, UniformListScrollHandle, Window, point,
};

use crate::{
    app_update::AppUpdateState,
    copy::{feature, status},
    datapack_update::{UpdateControl, UpdateState},
    omni::DetectOutcome,
};

use super::{
    SessionModel,
    character_settings::{
        CharacterMenuRequest, CharacterModal, CharacterSettings, SeenCharactersRequest,
    },
    hotkey_record::gpui_key_name,
    text_input::{TextInput, TextInputEvent},
    theme::{self, Theme},
    widgets::{self, ButtonKind},
};

#[cfg(test)]
use super::text_input::TextInputClipboard;
mod character_modal;
mod color_palette;
mod context_menu;
#[path = "../settings_edit/mod.rs"]
mod editing;
mod exit;
mod feature_sections;
mod finder;
mod finder_routes;
mod font_list;
mod frame;
mod home;
mod layers;
mod live_number;
mod map_notes;
mod messages;
mod note_editor;
mod page_hold;
mod persistence;
mod preview;
mod qol;
mod quick_note_form;
mod sections;
mod timer_list;
mod undo;
mod window_overrides;

pub(in crate::ui) use editing::setting_label;
pub(crate) use exit::{ExitKind, Unsettled};

pub const LOOKAHEAD_HELP: &str = "다음 몇 페이지까지 새로 들어간 지역을 찾을지 정합니다. 현재 지역이 이어지는 페이지는 세지 않습니다. 마을은 바로 다음 페이지나 현재 지역이 끝난 직후의 페이지에서만 찾습니다. 0이면 자동 진행을 끕니다.";
use editing::{PresetDraft, PresetKind, SearchEdits, SettingsEdits};
use finder::Finder;
use persistence::{Commit, SearchSaveMode};

#[derive(Clone, Copy)]
enum ButtonPress {
    Action,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationTestResult {
    Found,
    NotFound,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// `test`면 보정 화면 대신 저장된 보정을 지금 화면에서 한 번 감지한다.
    Calibrate {
        list_id: String,
        test: bool,
    },
    /// 창이 활성화될 때 게임 설정 파일에서 다시 읽은 키. 파일을 읽지 못하면 비어 있다.
    GameKeysRead {
        game: Game,
        keys: GameKeys,
    },
    MapNote(super::map_tracker::MapNoteAction),
    /// poe.ninja 리그 목록을 새로 받는다.
    LoadPriceLeagues,
    StashNinja(exile_core::stash_ninja::config::Edit),
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyResult {
    /// 저장한 설정을 재시작 없이 반영한다.
    Applied,
    RestartStarted(SettingsSection),
    RestartFailed,
    SaveFailed(String),
}

struct PendingSearch {
    strings: Arc<SearchStrings>,
    mode: SearchSaveMode,
    typing: bool,
}

/// 저장하지 못한 검색 목록. 창을 닫은 뒤 실패해도 다시 열면 이어서 고친다.
struct FailedSearch {
    strings: Arc<SearchStrings>,
    mode: SearchSaveMode,
    /// 쓰지 못한 이유. 파일이 밖에서 바뀌었으면 `None`이다.
    error: Option<String>,
}

enum SearchSave {
    /// 치는 동안은 저장을 미룬다.
    Typing {
        _pause: Task<()>,
    },
    Writing(Task<()>),
}

pub(crate) enum SearchSaveResult {
    Saved {
        strings: Arc<SearchStrings>,
        bytes: Vec<u8>,
        saved_at: Instant,
    },
    Stale,
    Error(String),
}

const RESTART_FAILED: &str = "저장됨 | 직접 재시작 필요";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Hotkeys,
    Advanced,
    Windows,
    Guide,
    MapInfo,
    MapTracker,
    MapEvents,
    CheatSheets,
    Anoints,
    RuneNinja,
    StashNinja,
    Memo,
    Alarm,
    ChatMacros,
    SearchStrings,
}

impl SettingsSection {
    const GROUPS: [(&str, &[Self]); 2] = [
        (
            "기본",
            &[Self::General, Self::Hotkeys, Self::Advanced, Self::Windows],
        ),
        (
            "기능",
            &[
                Self::Guide,
                Self::MapInfo,
                Self::MapTracker,
                Self::MapEvents,
                Self::CheatSheets,
                Self::Anoints,
                Self::RuneNinja,
                Self::StashNinja,
                Self::Memo,
                Self::Alarm,
                Self::ChatMacros,
                Self::SearchStrings,
            ],
        ),
    ];

    pub fn token(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Hotkeys => "hotkeys",
            Self::Advanced => "advanced",
            Self::Windows => "windows",
            Self::Guide => "guide",
            Self::MapInfo => "map-info",
            Self::MapTracker => "map-tracker",
            Self::MapEvents => "map-events",
            Self::CheatSheets => "cheatsheets",
            Self::Anoints => "anoints",
            Self::RuneNinja => "rune-ninja",
            Self::StashNinja => "stash-ninja",
            Self::Memo => "memo",
            Self::Alarm => "alarm",
            Self::ChatMacros => "chat-macros",
            Self::SearchStrings => "search-strings",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::GROUPS
            .into_iter()
            .flat_map(|(_, sections)| sections.iter().copied())
            .find(|section| section.token() == token)
    }

    fn shown_in(self, game: Game) -> bool {
        match self {
            Self::MapEvents => game == Game::Poe1,
            Self::RuneNinja => game == Game::Poe2,
            Self::General
            | Self::Hotkeys
            | Self::Advanced
            | Self::Windows
            | Self::Guide
            | Self::MapInfo
            | Self::MapTracker
            | Self::CheatSheets
            | Self::Anoints
            | Self::StashNinja
            | Self::Memo
            | Self::Alarm
            | Self::ChatMacros
            | Self::SearchStrings => true,
        }
    }

    fn label(self, game: Game) -> &'static str {
        match self {
            Self::General => "홈",
            Self::Hotkeys => "모든 단축키",
            Self::Advanced => "고급 설정",
            Self::Windows => "창별 설정",
            Self::Guide => feature::ACT_GUIDE,
            Self::MapInfo => feature::MAP_INFO,
            Self::MapTracker => feature::MAP_TRACKER,
            Self::MapEvents => feature::MAP_EVENTS,
            Self::CheatSheets => feature::CHEAT_SHEETS,
            Self::Anoints => feature::anoints(game),
            Self::RuneNinja => feature::RUNE_PRICES,
            Self::StashNinja => feature::STASH_PRICES,
            Self::Memo => feature::MEMO,
            Self::Alarm => feature::ALARM,
            Self::ChatMacros => feature::CHAT_COMMANDS,
            Self::SearchStrings => feature::REGEX,
        }
    }
}

enum ApplyState {
    Idle,
    /// 입력칸의 글이 멈추기를 기다린다.
    Typing {
        _pause: Task<()>,
    },
    /// `restart`가 있으면 저장을 마치고 재시작이 필요한 값을 적용한다.
    Saving {
        task: Task<()>,
        submitted: Arc<Settings>,
        restart: Option<SettingsSection>,
        /// 저장하는 동안 마지막으로 맡은 편집이 입력칸에 치는 글인지.
        typing: bool,
    },
    SaveFailed {
        error: String,
        conflict: Option<ListConflict>,
        /// 재시작하려던 값. 저장하지 못했으므로 저장소가 맡지 않고 설정 창에 돌려준다.
        restart_draft: Option<Arc<Settings>>,
    },
    Restarting,
    RestartFailed,
}

pub struct SettingsStore {
    live: Arc<LiveSettings>,
    saved_live: Arc<LiveSettings>,
    /// 파일에 저장된 설정.
    base: Arc<Settings>,
    draft: Draft,
    /// 가이드 폴더를 검사할 때 쓰는 데이터 팩. 저장을 맡길 때마다 받는다.
    pack: Option<Arc<DataPack>>,
    exe_dir: Option<PathBuf>,
    /// 실행 중인 앱이 따르는 설정. 재시작이 필요한 값은 재시작해야 바뀐다.
    running: Arc<Settings>,
    restart: fn(SettingsSection) -> io::Result<()>,
    /// 설정을 쓰는 동안 메모가 바뀌면 창을 닫았어도 재시작 직전에 다시 확인한다.
    qol: Option<gpui::WeakEntity<super::notepad::QolModel>>,
    /// 설정을 쓰는 동안 창에 친 글도 재시작 직전에 다시 확인한다.
    window: Option<gpui::WeakEntity<SettingsWindow>>,
    apply_state: ApplyState,
    search_save: Option<SearchSave>,
    search_pending: Option<PendingSearch>,
    search_failed: Option<FailedSearch>,
    quitting: bool,
    path: PathBuf,
    search_strings_file: PathBuf,
    file_write: Arc<Mutex<()>>,
    save_error: Option<String>,
    saving: Option<Task<()>>,
    updates: Option<UpdateStatus>,
}

struct UpdateStatus {
    app: Option<AppUpdateState>,
    datapack: Option<UpdateState>,
    control: Arc<UpdateControl>,
    restart_failed: bool,
}

/// 설정 창이 받은 키 입력. GPUI는 CapsLock을 키 누름이 아니라 잠금 상태 변화로만 알린다
/// (고정 `gpui_windows/src/events.rs`의 `handle_key_event`, `VK_CAPITAL`).
#[derive(Clone, Copy)]
pub enum LocalKey<'a> {
    Down {
        keystroke: &'a Keystroke,
        is_held: bool,
        /// 숫자패드에서 온 글자. GPUI 키 이름만으로는 글자쇠와 구분되지 않는다.
        numpad: bool,
    },
    Capslock {
        was_on: bool,
        event: &'a ModifiersChangedEvent,
    },
}

/// 고정 GPUI는 창이 활성화될 때 현재 CapsLock 상태를 합성 `ModifiersChanged`로 먼저 보내고
/// 활성 상태는 그 뒤에 바꾸므로(`events.rs`의 `handle_activate_msg`), 그 합성 변화는 비활성 창의
/// 입력으로 걸러진다. `shifted`는 Shift+숫자·기호를 GPUI가 보내는 모양(Shift를 뺀 바뀐 글자)으로
/// 바꾼다. 앱에서는 플랫폼 자판 대응(`PlatformKeyboardMapper::map_key_equivalent`)이다.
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
        LocalKey::Down {
            keystroke,
            is_held,
            numpad,
        } => {
            let Some(key) = gpui_key_name(hotkey.key) else {
                return false;
            };
            let mut expected = Keystroke {
                modifiers,
                key,
                key_char: None,
            };
            if modifiers.shift && matches!(hotkey.key, KeyName::Digit(_) | KeyName::Symbol(_)) {
                expected = shifted(expected);
            }
            !is_held
                && numpad == matches!(hotkey.key, KeyName::Numpad(_))
                && keystroke.key == expected.key
                && keystroke.modifiers == expected.modifiers
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum GuideTab {
    #[default]
    Character,
    General,
}

struct SettingsNavigation {
    section: Rc<Cell<SettingsSection>>,
    guide_tab: GuideTab,
}

impl SettingsNavigation {
    fn get(&self) -> SettingsSection {
        self.section.get()
    }

    fn set(&mut self, section: SettingsSection) {
        self.section.set(section);
        self.guide_tab = GuideTab::default();
    }
}

enum SizeBlur {
    Idle,
    Pressed,
    ApplyOnRelease,
}

pub struct SettingsWindow {
    focus_handle: FocusHandle,
    feature_switch_focus: FocusHandle,
    finder: Finder,
    reveal: Option<(finder_routes::RevealTarget, gpui::ScrollAnchor)>,
    rendered_text_input: Option<Entity<TextInput>>,
    settings: Entity<SettingsStore>,
    session: Entity<SessionModel>,
    pub(crate) character: Entity<CharacterSettings>,
    character_modal: Option<CharacterModal>,
    context_menu: Option<context_menu::ContextMenu>,
    menu_hold: super::widgets::HoldConfirm<context_menu::MenuHoldTarget>,
    conditions_hold: super::widgets::HoldConfirm<exile_core::guide::Conditions>,
    message_band_height: Rc<Cell<Pixels>>,
    menu_hold_scroll_y: Pixels,
    menu_scroll: ScrollHandle,
    modal_scroll: ScrollHandle,
    modal_active_slot: u8,
    /// `단축키` 화면에서 스마트키로 여는 것의 목록을 펼쳤는지.
    omni_guide_open: bool,
    poe1: bool,
    /// 게임 설정 파일에서 읽은 값. 파일을 못 읽으면 `None`이다.
    game_ini: Option<GameIni>,
    _game_ini_read: Task<()>,
    /// 게임 설정 파일이 있는 `문서` 폴더. 앱만 넘기므로 테스트는 사용자의 파일을 읽지 못한다.
    documents_dir: DocumentsDir,
    fonts: Vec<SharedString>,
    font_search_keys: Option<Vec<String>>,
    filtered_fonts: Vec<usize>,
    font_query: String,
    input: Entity<TextInput>,
    font_list_open: bool,
    /// 지금 글꼴의 모든 지역화 이름. 목록에는 그중 하나만 있다.
    current_font_names: Vec<String>,
    font_error: bool,
    size_input: Entity<TextInput>,
    number_inputs: Vec<live_number::NumberInput>,
    size_blur: SizeBlur,
    size_error: bool,
    /// `창별 설정`에 넣었지만 아직 값을 바꾸지 않은 창. 화면을 떠나면 사라진다.
    added_windows: Vec<exile_core::settings::OverlayKind>,
    diagnostics_feedback: super::widgets::CopyFeedback,
    guide_transfer_done: Option<String>,
    shortcut_error: Option<String>,
    shortcut_task: Option<Task<()>>,
    user_sheets: Vec<super::cheatsheets::UserSheetEntry>,
    user_sheet_scan: Option<Task<()>>,
    user_sheet_scan_failed: bool,
    map_mod_search: Entity<TextInput>,
    presets: Entity<crate::presets::PresetModel>,
    preset_name: Entity<TextInput>,
    preset_draft: Option<PresetDraft>,
    preset_error: Option<(PresetKind, String)>,
    focus_preset_name: bool,
    qol: Entity<super::notepad::QolModel>,
    notes: Entity<note_editor::NoteEditor>,
    quick_note: Entity<quick_note_form::QuickNoteForm>,
    timers: Entity<timer_list::TimerList>,
    /// `다른 색` 팝업과 그 16진수 입력란(`RRGGBB`).
    color_popup: Option<qol::ColorPopup>,
    color_input: Entity<TextInput>,
    deleted_row: Option<undo::DeletedRow>,
    page_hold: super::widgets::HoldConfirm<page_hold::PageHold>,
    page_hold_scroll_y: Pixels,
    map_notes: Entity<map_notes::MapNotes>,
    map_mod_query: String,
    capslock: bool,
    consume_recorded_repeats: bool,
    held_close_key: Option<(String, bool)>,
    section: SettingsNavigation,
    content_scroll: ScrollHandle,
    size_steps: [Rc<Cell<Bounds<Pixels>>>; 2],
    size_anchor: Option<SizeAnchor>,
    home_scroll_y: Pixels,
    font_list: UniformListScrollHandle,
    edits: SettingsEdits,
    search: SearchEdits,
    price_leagues: editing::PriceLeagues,
    rune: editing::RunePage,
    stash: Entity<editing::StashTabs>,
    close_armed: bool,
    restart_blocked: bool,
    _subscriptions: Vec<Subscription>,
}

pub struct SizeAnchor {
    button: Rc<Cell<Bounds<Pixels>>>,
    clicked: Point<Pixels>,
    spot: Point<f32>,
}

impl SizeAnchor {
    fn new(button: Rc<Cell<Bounds<Pixels>>>, clicked: Point<Pixels>) -> Self {
        let bounds = button.get();
        let offset = clicked - bounds.origin;
        Self {
            button,
            clicked,
            spot: point(offset.x / bounds.size.width, offset.y / bounds.size.height),
        }
    }

    /// Preserve the clicked point in screen coordinates after laying out the resized window.
    pub fn moved_origin(&self, before: PhysicalRect, scale: f32) -> PhysicalRect {
        let bounds = self.button.get();
        let shift = |clicked: Pixels, origin: Pixels, size: Pixels, spot: f32| {
            (f32::from(clicked - origin - size * spot) * scale).round() as i32
        };
        PhysicalRect {
            x: before.x.saturating_add(shift(
                self.clicked.x,
                bounds.origin.x,
                bounds.size.width,
                self.spot.x,
            )),
            y: before.y.saturating_add(shift(
                self.clicked.y,
                bounds.origin.y,
                bounds.size.height,
                self.spot.y,
            )),
            ..before
        }
    }
}

/// 설정 창이 경고에 쓰는 게임 설정 값.
type DocumentsDir = fn() -> Option<PathBuf>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GameIni {
    dialogue_to_chat: bool,
    keys: GameKeys,
}

impl EventEmitter<SettingsEvent> for SettingsWindow {}

impl SettingsWindow {
    fn read_game_ini(documents_dir: DocumentsDir, game: Game, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |view, cx| {
            let game_ini = cx
                .background_executor()
                .spawn(async move {
                    let documents = documents_dir()?;
                    let path = game_config::config_path(&documents, game);
                    let text = std::fs::read_to_string(path).ok()?;
                    Some(GameIni {
                        dialogue_to_chat: game_config::dialogue_to_chat(&text),
                        keys: game_config::parse_game_keys(&text),
                    })
                })
                .await;
            view.update(cx, |view, cx| view.game_ini_read(game, game_ini, cx))
                .ok();
        })
    }

    fn game_ini_read(&mut self, game: Game, game_ini: Option<GameIni>, cx: &mut Context<Self>) {
        // 읽지 못해도 알려야 이전에 읽은 게임 키 대신 앱 설정의 키로 돌아간다.
        cx.emit(SettingsEvent::GameKeysRead {
            game,
            keys: game_ini.map(|ini| ini.keys).unwrap_or_default(),
        });
        if self.game_ini != game_ini {
            self.game_ini = game_ini;
            cx.notify();
        }
    }

    pub fn new(
        settings: Entity<SettingsStore>,
        session: Entity<SessionModel>,
        fonts: Vec<String>,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let game = session.read(cx).session.game();
        let poe1 = game == Game::Poe1;
        // 재시작하면서 게임을 바꾸면 이 게임에 없는 화면을 받을 수 있다.
        let section = if section.shown_in(game) {
            section
        } else {
            SettingsSection::General
        };
        let character = cx.new(|cx| CharacterSettings::new(session.clone(), settings.clone(), cx));
        let ui = &settings.read(cx).live().ui;
        let size = ui.font_size.to_string();
        let input = cx.new(|cx| TextInput::new("", cx).frameless());
        let size_input = cx.new(|cx| TextInput::new(size, cx).with_stepper_style(true));
        let size_focus = size_input.read(cx).focus_handle(cx);
        let map_mod_search = cx.new(|cx| TextInput::new("", cx));
        let preset_name = cx.new(|cx| {
            TextInput::new("", cx)
                .with_max_chars(exile_core::state::MAX_PRESET_NAME_CHARS)
                .tab_label()
        });
        let color_input = cx.new(|cx| TextInput::new("", cx));
        let edits = SettingsEdits::new(&settings, game, cx);
        let message_band_height = Rc::new(Cell::new(gpui::px(0.)));
        let search = SearchEdits::new(message_band_height.clone(), window, cx);
        let focus_handle = cx.focus_handle();
        cx.set_global(widgets::TabStops::new(focus_handle.clone()));
        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &TextInputEvent, window, cx| match event {
                    TextInputEvent::Submit => this.apply_typed(window, cx),
                },
            ),
            cx.observe(&input, |this, input, cx| {
                this.disarm_close(cx);
                if this.update_font_filter(input.read(cx).text()) || this.show_apply_band(cx) {
                    cx.notify();
                }
            }),
            cx.subscribe(
                &size_input,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => this.submit_font_size(cx),
                },
            ),
            cx.observe(&size_input, |this, _, cx| {
                this.disarm_close(cx);
                this.size_error = false;
                cx.notify();
            }),
            cx.on_blur(&size_focus, window, |this, window, cx| {
                match this.size_blur {
                    SizeBlur::Idle => cx.defer_in(window, |this, _, cx| this.leave_font_size(cx)),
                    SizeBlur::Pressed | SizeBlur::ApplyOnRelease => {
                        this.size_blur = SizeBlur::ApplyOnRelease;
                    }
                }
            }),
            cx.observe(&map_mod_search, |this, input, cx| {
                let input = input.read(cx);
                this.map_mod_query = input.text().trim().to_lowercase();
                cx.notify();
            }),
            cx.subscribe(
                &preset_name,
                |this, _, event: &TextInputEvent, cx| match event {
                    TextInputEvent::Submit => this.finish_preset_rename(cx),
                },
            ),
            cx.subscribe_in(
                &color_input,
                window,
                |this, _, event: &TextInputEvent, window, cx| match event {
                    TextInputEvent::Submit => this.submit_color(window, cx),
                },
            ),
            cx.observe(&color_input, |this, _, cx| this.color_edited(cx)),
            cx.on_focus_lost(window, |this, window, cx| {
                window.focus(&this.focus_handle, cx);
            }),
            cx.observe(&settings, |this, store, cx| {
                if store.read(cx).quitting {
                    this.finish_preset_rename(cx);
                }
                cx.notify();
            }),
            // 편집한 곳마다 저장을 부르지 않도록, 값을 바꾼 뒤 보내는 알림 한 곳에서 저장을 맡긴다.
            cx.observe_self(|this, cx| {
                this.commit_edits(cx);
                this.sync_pages_enabled(cx);
            }),
            cx.subscribe(&character, |this, _, &modal: &CharacterModal, cx| {
                this.open_character_modal(modal, cx)
            }),
            cx.observe(&character, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &character,
                window,
                |this, _, request: &CharacterMenuRequest, window, cx| {
                    let target = context_menu::MenuTarget::Slot {
                        number: request.slot,
                        generation: request.generation,
                    };
                    this.open_menu(target, request.position, window, cx);
                },
            ),
            cx.subscribe_in(
                &character,
                window,
                |this, _, request: &SeenCharactersRequest, window, cx| {
                    let target = context_menu::MenuTarget::SeenCharacters {
                        slot: request.slot,
                        generation: request.generation,
                        names: this.session.read(cx).session.seen_characters().to_vec(),
                    };
                    this.open_menu(target, request.position, window, cx);
                },
            ),
            cx.observe(&session, |this, model, cx| {
                this.slot_menu_session_changed(cx);
                if this.character_modal.is_some() {
                    if model.read(cx).session.active_slot() != this.modal_active_slot {
                        this.close_character_modal(cx);
                    } else {
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&settings, |this, model, result: &ApplyResult, cx| {
                // 바로 저장은 다른 조작 중에도 끝나므로 목록이 달라졌을 때만 메뉴를 닫는다.
                let before = this.edits.pending.snapshot();
                let synced = this.edits.sync(&model, cx);
                this.drop_stale_undo(&before);
                if synced || *result != ApplyResult::Applied {
                    this.disarm_close(cx);
                    this.close_menu(cx);
                }
                cx.notify();
            }),
            cx.subscribe(&settings, |this, _, result: &SearchSaveResult, cx| {
                this.disarm_close(cx);
                this.search.save_finished(&this.settings, result, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this._game_ini_read =
                        Self::read_game_ini(this.documents_dir, this.edits.pending.game(), cx);
                } else {
                    this.close_menu(cx);
                    this.conditions_hold.clear();
                    this.page_hold.clear();
                    this.timers.update(cx, |timers, _| timers.cancel_hold());
                    this.finish_size_press(window, cx);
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
        if let Some(index) = fonts
            .iter()
            .position(|name| name.eq_ignore_ascii_case(super::fonts::BUNDLED_FAMILY))
        {
            fonts[..=index].rotate_right(1);
        }
        let filtered_fonts = (0..fonts.len()).collect();
        let view = cx.weak_entity();
        settings.update(cx, |store, _| store.window = Some(view.clone()));
        window.on_window_should_close(cx, move |_, cx| {
            let _ = view.update(cx, Self::request_close);
            false
        });
        let qol = cx.new(|_| super::notepad::QolModel::default());
        let notes = cx.new(|cx| note_editor::NoteEditor::new(qol.clone(), cx));
        let quick_note = cx.new(|cx| quick_note_form::QuickNoteForm::new(qol.clone(), cx));
        let timers = cx.new(|cx| timer_list::TimerList::new(qol.clone(), cx));
        let map_notes = cx.new(map_notes::MapNotes::new);
        let stash = cx.new(|cx| editing::StashTabs::new(settings.clone(), cx));
        let mut this = Self {
            map_notes,
            presets: cx.new(|_| crate::presets::PresetModel::default()),
            preset_name,
            preset_draft: None,
            preset_error: None,
            focus_preset_name: false,
            qol,
            notes,
            quick_note,
            timers,
            color_popup: None,
            color_input,
            deleted_row: None,
            page_hold: Default::default(),
            page_hold_scroll_y: gpui::px(0.),
            focus_handle,
            feature_switch_focus: cx.focus_handle().tab_stop(true),
            finder: Finder::new(window, cx),
            reveal: None,
            rendered_text_input: None,
            character,
            character_modal: None,
            context_menu: None,
            menu_scroll: ScrollHandle::new(),
            menu_hold: Default::default(),
            conditions_hold: Default::default(),
            message_band_height,
            menu_hold_scroll_y: gpui::px(0.),
            modal_scroll: ScrollHandle::new(),
            modal_active_slot: session.read(cx).session.active_slot(),
            omni_guide_open: false,
            settings,
            session,
            poe1,
            game_ini: None,
            _game_ini_read: Task::ready(()),
            documents_dir: || None,
            fonts,
            font_search_keys: None,
            filtered_fonts,
            font_query: String::new(),
            input,
            font_list_open: false,
            current_font_names: Vec::new(),
            font_error: false,
            size_input,
            number_inputs: Vec::new(),
            size_blur: SizeBlur::Idle,
            size_error: false,
            added_windows: Vec::new(),
            diagnostics_feedback: Default::default(),
            guide_transfer_done: None,
            shortcut_error: None,
            shortcut_task: None,
            user_sheets: Vec::new(),
            user_sheet_scan: None,
            user_sheet_scan_failed: false,
            map_mod_search,
            map_mod_query: String::new(),
            capslock: window.capslock().on,
            consume_recorded_repeats: false,
            held_close_key: None,
            section: SettingsNavigation {
                section: Rc::new(Cell::new(section)),
                guide_tab: GuideTab::default(),
            },
            content_scroll: ScrollHandle::new(),
            size_steps: Default::default(),
            size_anchor: None,
            home_scroll_y: gpui::px(0.),
            font_list: UniformListScrollHandle::new(),
            edits,
            search,
            price_leagues: Default::default(),
            rune: Default::default(),
            stash,
            close_armed: false,
            restart_blocked: false,
            _subscriptions: subscriptions,
        };
        for key in SettingKey::ALL {
            if let Some(input) = this.edit_input(key) {
                let subscription = cx.observe(input, |this, _, cx| this.disarm_close(cx));
                this._subscriptions.push(subscription);
            }
        }
        if section == SettingsSection::SearchStrings {
            this.enter_search(cx);
        }
        if section == SettingsSection::CheatSheets {
            this.refresh_user_sheets(cx);
        }
        if section == SettingsSection::RuneNinja {
            this.load_ocr_languages(cx);
        }
        this.watch_note_pages(window, cx);
        this.watch_number_inputs(window, cx);
        this.forward_page_events(cx);
        window.focus(&this.focus_handle, cx);
        this
    }

    /// 화면이 앱에 보내는 일을 그대로 넘긴다.
    fn forward_page_events(&mut self, cx: &mut Context<Self>) {
        let subscriptions = [
            cx.subscribe(&self.map_notes, |this, _, event: &SettingsEvent, cx| {
                this.disarm_close(cx);
                cx.emit(event.clone());
            }),
            cx.subscribe(&self.stash, |_, _, event: &SettingsEvent, cx| {
                cx.emit(event.clone());
            }),
        ];
        self._subscriptions.extend(subscriptions);
    }

    fn settings_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let kind = ButtonKind::Normal.enabled(enabled);
        self.settings_button_kind(id, label, kind, scale, cx, action)
    }

    fn settings_button_kind(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        kind: ButtonKind,
        scale: f32,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        use gpui::prelude::*;
        let id = id.into();
        let selector = id.clone();
        Self::bind_button(
            widgets::settings_control(label, kind, cx.global::<Theme>(), scale)
                .debug_selector(move || selector.to_string()),
            id,
            kind.interactive(),
            ButtonPress::Action,
            cx,
            action,
        )
    }

    fn bind_button(
        button: gpui::Div,
        id: impl Into<gpui::ElementId>,
        enabled: bool,
        mode: ButtonPress,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let button = Self::bind_press(button, id, enabled, mode, cx, action);
        widgets::tab_stop(button, enabled, cx)
    }

    fn bind_press(
        button: gpui::Div,
        id: impl Into<gpui::ElementId>,
        enabled: bool,
        mode: ButtonPress,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        use super::widgets::Pressable;
        use gpui::prelude::*;
        let blocked = move |view: &Self, cx: &gpui::App| {
            matches!(mode, ButtonPress::Edit) && view.is_applying(cx)
        };
        button
            .pressable(
                id,
                enabled,
                cx.listener(move |this, _, _, cx| {
                    if !blocked(this, cx) {
                        action(this, cx);
                    }
                }),
            )
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                if blocked(this, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }

    fn copy_diagnostics(&mut self, cx: &mut Context<Self>) {
        let model = self.session.read(cx);
        let debug = &model.debug;
        let game = model.session.game().token();
        let log_reader = match model.session.log_status_label() {
            status::FILE_MISSING => "missing",
            status::READ_ERROR => "error",
            status::OK if debug.last_log_line.is_some() => "reading",
            _ => "waiting",
        };
        let input_hook = if debug
            .stats
            .is_some_and(|stats| stats.last_install_error.is_some())
            || debug.key_start_error.is_some()
        {
            "error"
        } else if debug.stats.is_some() || debug.hook_ready {
            "ready"
        } else {
            "waiting"
        };
        let screen_detection = match debug.last_detect.as_ref().map(|last| &last.outcome) {
            None => "not_run",
            Some(DetectOutcome::List(_)) => "matched",
            Some(DetectOutcome::NotFound) => "not_found",
            Some(DetectOutcome::NeedsCalibration(_)) => "needs_calibration",
            Some(DetectOutcome::CaptureError) => "capture_error",
        };
        let pack = model.session.pack();
        let pack_patch = pack
            .patch()
            .map_or_else(|_| "invalid".into(), |patch| patch.to_string());
        let summary = format!(
            "version={}\ncommit={}\ngame={game}\npack_patch={pack_patch}\npack_format={}\nlog_reader={log_reader}\nlog_paused={}\ninput_hook={input_hook}\nscreen_detection={screen_detection}",
            env!("CARGO_PKG_VERSION"),
            crate::logging::BUILD_COMMIT,
            pack.meta.format_version,
            model.session.log_paused(),
        );
        self.diagnostics_feedback.clear();
        self.diagnostics_feedback
            .copy(summary, cx, |view| Some(&mut view.diagnostics_feedback));
    }

    pub(crate) fn request_close(&mut self, cx: &mut Context<Self>) {
        if !self.warn_before_close(cx) {
            self.discard_and_close(cx);
        }
    }

    pub(crate) fn warn_before_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.finish_preset_rename(cx);
        self.commit_numbers(cx);
        if self.character.read(cx).has_tracked_draft(cx) {
            self.character.update(cx, CharacterSettings::submit_tracked);
        }
        if self.has_unsaved_edits(cx) {
            if !self.close_armed {
                self.close_armed = true;
                cx.notify();
            }
            return true;
        }
        false
    }

    fn is_applying(&self, cx: &App) -> bool {
        self.settings.read(cx).is_applying()
    }

    /// 창을 닫으면 버려지는 입력이 있다. 파일에 쓰지 못한 메모는 앱에 남아 다시 저장되므로 세지 않는다.
    fn has_unsaved_edits(&self, cx: &App) -> bool {
        self.blocks_exit(ExitKind::Quit, cx)
    }

    /// 검색 목록 화면을 열지 않았어도 이전 창에서 저장하지 못한 목록이 남아 있을 수 있다.
    fn has_unsaved_search(&self, cx: &App) -> bool {
        self.search.has_unsaved_changes() || self.settings.read(cx).search_failed.is_some()
    }

    // 설정 적용으로 저장되지 않는 입력은 먼저 해당 화면에서 마무리한다.
    fn has_separate_drafts(&self, cx: &App) -> bool {
        let finder = self.finder.input.read(cx);
        finder.is_composing() || finder.is_pasting() || self.has_typed_drafts(cx)
    }

    /// 재시작하면 사라지는 글이 있거나, 붙여넣기와 한글 조합처럼 아직 칸에 들어가지 않은 글이 있다.
    /// 저장소가 재시작 직전에 자신을 고치는 동안 부르므로 `settings`를 읽지 않는다.
    fn has_input_in_progress(&self, cx: &App) -> bool {
        self.has_typed_drafts(cx)
            || self.has_typed_numbers(cx)
            || self.text_inputs(cx).any(|input| {
                let input = input.read(cx);
                input.is_pasting() || input.is_composing()
            })
    }

    fn has_typed_drafts(&self, cx: &App) -> bool {
        self.search.has_unsaved_changes()
            || self.character.read(cx).has_tracked_draft(cx)
            || self.list_draft_key(cx).is_some()
            || self.notes.read(cx).has_drafts()
            || self.map_notes.read(cx).has_unsaved_changes(cx)
    }

    fn blocks_external_restart(&self, cx: &App) -> bool {
        self.blocks_exit(ExitKind::ManualRestart, cx)
    }

    fn blocks_exit(&self, exit: ExitKind, cx: &App) -> bool {
        use Unsettled::*;
        self.settings.read(cx).blocks_exit(exit)
            || (exit.blocks(Draft) && self.has_unsaved_settings(cx))
            || (exit.blocks(TextDraft) && self.has_separate_drafts(cx))
            || (exit.blocks(Notes) && self.has_unsaved_notes(cx))
            || (exit.blocks(RestartInput)
                && (self.has_note_input(cx)
                    || self.has_typed_numbers(cx)
                    || self
                        .text_inputs(cx)
                        .any(|input| input.read(cx).is_composing())
                    || self.character.read(cx).is_renaming_guide()
                    || self.preset_draft.is_some()))
            || (exit.blocks(OffGameDraft) && self.has_retained_input(cx))
    }

    /// 설정 창을 닫아도 저장 작업과 이미 시작한 재시작은 저장소에 남는다.
    pub(crate) fn allow_external_restart(
        settings: &Entity<SettingsStore>,
        window: Option<crate::overlay::OverlayHandle<Self>>,
        cx: &mut impl AppContext,
    ) -> bool {
        Self::allow_restart(ExitKind::ManualRestart, settings, window, cx)
    }

    pub(crate) fn allow_restart(
        exit: ExitKind,
        settings: &Entity<SettingsStore>,
        window: Option<crate::overlay::OverlayHandle<Self>>,
        cx: &mut impl AppContext,
    ) -> bool {
        if let Some(window) = window {
            return window
                .update(cx, |view, _, cx| {
                    let warn = view.blocks_exit(ExitKind::ManualRestart, cx);
                    if warn != view.restart_blocked {
                        view.restart_blocked = warn;
                        cx.notify();
                    }
                    !view.blocks_exit(exit, cx)
                })
                .unwrap_or_else(|_| {
                    !exit.blocks(Unsettled::OffGameDraft)
                        && settings.read_with(cx, |s, _| !s.blocks_exit(exit))
                });
        }
        settings.read_with(cx, |s, _| !s.blocks_exit(exit))
    }

    fn discard_and_close(&mut self, cx: &mut Context<Self>) {
        // 실제로 창이 닫히기 전에 포커스를 잃으면 입력칸이 다시 제출된다.
        if self.character.read(cx).has_tracked_draft(cx) {
            self.character
                .update(cx, CharacterSettings::discard_tracked);
        }
        self.disarm_close(cx);
        self.settings.update(cx, |settings, cx| {
            settings.discard_failed_save();
            settings.discard_failed_live(cx);
            settings.search_failed = None;
        });
        cx.emit(SettingsEvent::Close);
    }

    fn disarm_close(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.close_armed) {
            cx.notify();
        }
    }

    pub fn content_size(font_size: u8) -> (u32, u32) {
        let scaled = |base: u32| theme::ceil_px(base, font_size);
        (scaled(780), scaled(680))
    }

    fn finish_size_press(&mut self, window: &Window, cx: &mut Context<Self>) {
        if matches!(
            std::mem::replace(&mut self.size_blur, SizeBlur::Idle),
            SizeBlur::ApplyOnRelease
        ) {
            cx.defer_in(window, |this, _, cx| this.leave_font_size(cx));
        }
    }

    /// The step click that caused the current font size change, if one did.
    pub fn take_size_anchor(&mut self) -> Option<SizeAnchor> {
        self.size_anchor.take()
    }

    pub(crate) fn section_handle(&self) -> Rc<Cell<SettingsSection>> {
        self.section.section.clone()
    }

    pub fn map_preset_names(&self, cx: &App) -> Vec<String> {
        let presets = self.presets.read(cx).map_mod_book().presets();
        presets.iter().map(|preset| preset.name.clone()).collect()
    }

    pub fn input(&self) -> &Entity<TextInput> {
        &self.input
    }

    /// 게임 설정 파일의 단축키를 읽는다. 부르지 않으면 앱 설정의 키만 쓴다.
    pub(crate) fn with_game_config(
        mut self,
        documents_dir: DocumentsDir,
        cx: &mut Context<Self>,
    ) -> Self {
        self.documents_dir = documents_dir;
        self._game_ini_read = Self::read_game_ini(documents_dir, self.game(), cx);
        self
    }

    pub(crate) fn with_presets(
        mut self,
        presets: Entity<crate::presets::PresetModel>,
        cx: &mut Context<Self>,
    ) -> Self {
        self._subscriptions
            .push(cx.observe(&presets, |_, _, cx| cx.notify()));
        self.presets = presets;
        self
    }

    pub fn with_qol(
        mut self,
        model: Entity<super::notepad::QolModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        self._subscriptions
            .push(cx.observe(&model, |_, _, cx| cx.notify()));
        self.notes = cx.new(|cx| note_editor::NoteEditor::new(model.clone(), cx));
        self.settings.update(cx, |store, _| {
            store.qol = Some(model.downgrade());
        });
        self.quick_note = cx.new(|cx| quick_note_form::QuickNoteForm::new(model.clone(), cx));
        self.timers = cx.new(|cx| timer_list::TimerList::new(model.clone(), cx));
        self.qol = model;
        self.watch_note_pages(window, cx);
        self
    }

    fn enter_search(&mut self, cx: &mut Context<Self>) {
        self.search.enter(&self.settings, cx);
    }

    pub(crate) fn live<'a>(&self, cx: &'a App) -> &'a LiveSettings {
        self.settings.read(cx).live()
    }
}

#[cfg(test)]
mod apply_lifetime_tests;
