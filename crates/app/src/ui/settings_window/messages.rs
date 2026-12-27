use crate::ui::widgets::Pressable as _;
use exile_core::{
    anoints::LoadStatus, guide::Conditions, map_events::MapEvent, settings::HotkeyTarget,
};
use gpui::{App, Context, Div, MouseButton, Pixels, SharedString, div, prelude::*};

use super::{
    GuideTab, SettingsSection, SettingsStore, SettingsWindow,
    editing::{
        PresetKind, SEARCH_COLUMN_GAP, SEARCH_PAGE_PADDING, SEARCH_TREE_WIDTH, SearchPageNotice,
    },
    feature_sections::SHEET_PASTE_FAILURE,
};
use crate::{
    copy::action,
    session::NoticeLevel,
    ui::{
        cheatsheets::{NO_CLIPBOARD_IMAGE, clipboard_image_hint},
        text_input::Overflow,
        theme::{self, Theme},
        widgets::{self, ButtonKind, HoldButton, HoldOwner},
    },
};

pub(super) const RESTART_BLOCKED: &str = "설정 편집을 마친 뒤 재시작하세요.";

/// 설정 창 하단 공용 띠에 올라오는 페이지 메시지. 여럿이면 `rank`가 가장 작은 것만 보인다.
pub(super) enum PageMessage {
    CloseWarning,
    RestartBlocked,
    LiveSaveError(SharedString),
    NoteSaveError(SharedString),
    ApplyBand {
        failed: bool,
    },
    ShortcutError(SharedString),
    CharacterError(SharedString),
    CharacterConditions {
        draft: Conditions,
        resets_progress: bool,
        generation: u64,
        writable: bool,
        /// 앞선 적용이 실패한 이유. 고쳐서 다시 적용할 단추와 함께 보인다.
        error: Option<SharedString>,
    },
    CharacterNotice {
        level: NoticeLevel,
        text: SharedString,
    },
    PresetError {
        kind: PresetKind,
        text: SharedString,
    },
    QolError(SharedString),
    QolLoadWarning(SharedString),
    QolBodyOverflow(Overflow),
    KeyRefused(HotkeyTarget),
    Search(SearchPageNotice),
    AnointsDataError(SharedString),
    ChatMacrosNoHotkey,
    DialogueToChatOff,
}

impl PageMessage {
    /// 순서: 방금 한 조작이 묻는 것, 저장 실패, 방금 생긴 오류, 값을 바꾼 뒤의 확인,
    /// 적용 대기, 재시작 차단, 계속 남는 안내. 띠에 단추가 있는 메시지는 재시작 차단보다
    /// 앞이어야 한다. 차단을 풀 단추가 가려지면 풀 수 없다.
    fn rank(&self) -> u8 {
        match self {
            Self::CloseWarning => 0,
            Self::KeyRefused(_) => 1,
            Self::NoteSaveError(_) => 2,
            Self::LiveSaveError(_) => 3,
            Self::ApplyBand { failed: true } => 4,
            Self::ShortcutError(_) => 5,
            Self::CharacterError(_) | Self::CharacterConditions { error: Some(_), .. } => 6,
            Self::PresetError { .. } => 7,
            Self::QolError(_) => 8,
            Self::QolBodyOverflow(_) => 9,
            Self::Search(SearchPageNotice::Status) => 10,
            Self::Search(SearchPageNotice::CopyError) => 11,
            Self::CharacterConditions { error: None, .. } => 12,
            Self::CharacterNotice { .. } => 13,
            Self::ApplyBand { failed: false } => 14,
            Self::Search(SearchPageNotice::Issues) => 15,
            Self::RestartBlocked => 16,
            Self::QolLoadWarning(_) => 17,
            Self::AnointsDataError(_) => 18,
            Self::ChatMacrosNoHotkey => 19,
            Self::DialogueToChatOff => 20,
        }
    }
}

impl SettingsWindow {
    pub(super) const CONDITIONS_HOLD: HoldOwner<Self, Conditions> = HoldOwner {
        hold: |view| &mut view.conditions_hold,
        generation: |view, cx| view.session.read(cx).session.view_generation(),
        button: MouseButton::Left,
        valid: |_, window, _| window.is_window_active(),
        confirmed: |view, conditions, _, cx| {
            let generation = view.session.read(cx).session.view_generation();
            view.character.update(cx, |character, cx| {
                character.confirm_conditions(conditions, generation, cx);
            });
            cx.notify();
        },
    };

    pub(super) fn active_page_message(
        &self,
        has_unsaved_edits: bool,
        cx: &App,
    ) -> Option<PageMessage> {
        let text = |text: &str| SharedString::from(text.to_owned());
        let settings = self.settings.read(cx);
        let mut messages = Vec::new();
        messages
            .extend((self.close_armed && has_unsaved_edits).then_some(PageMessage::CloseWarning));
        messages.extend(self.restart_blocked.then_some(PageMessage::RestartBlocked));
        messages.extend(
            settings
                .save_error()
                .map(|error| PageMessage::LiveSaveError(text(error))),
        );
        messages.extend(
            (self.notes.read(cx).has_drafts() || self.qol.read(cx).save_failed()).then(|| {
                let error = self
                    .notes
                    .read(cx)
                    .error()
                    .unwrap_or("메모와 알람을 저장하지 못했습니다.");
                PageMessage::NoteSaveError(text(error))
            }),
        );
        messages.extend(self.show_apply_band(cx).then(|| PageMessage::ApplyBand {
            failed: self.apply_band_failed(cx),
        }));
        messages.extend(
            self.shortcut_error
                .as_deref()
                .map(|error| PageMessage::ShortcutError(text(error))),
        );
        if !self.is_finding(cx) {
            self.section_messages(&mut messages, cx);
        }
        messages.into_iter().min_by_key(PageMessage::rank)
    }

    /// 확인 단추가 화면에 없는 동안에는 포인터가 벗어났는지 볼 수 없으므로 누르기를 버린다.
    pub(super) fn drop_hidden_hold(&mut self, shown: Option<&PageMessage>) {
        let target = match shown {
            Some(PageMessage::CharacterConditions { draft, .. }) => Some(*draft),
            Some(_) | None => None,
        };
        if self.conditions_hold.target() != target {
            self.conditions_hold.clear();
        }
    }

    /// 지금 보는 페이지에만 해당하는 메시지.
    fn section_messages(&self, messages: &mut Vec<PageMessage>, cx: &App) {
        let text = |text: &str| SharedString::from(text.to_owned());
        messages.extend(self.refused_key_in_band().map(PageMessage::KeyRefused));
        match self.section.get() {
            SettingsSection::Guide if self.section.guide_tab == GuideTab::Character => {
                let character = self.character.read(cx);
                let error = character.error().map(text);
                messages.extend(match character.pending_conditions(cx) {
                    Some((draft, resets_progress, generation, writable)) => {
                        Some(PageMessage::CharacterConditions {
                            draft,
                            resets_progress,
                            generation,
                            writable,
                            error,
                        })
                    }
                    None => error.map(PageMessage::CharacterError),
                });
                messages.extend(
                    self.session
                        .read(cx)
                        .session
                        .pob_copy_notice()
                        .map(|notice| PageMessage::CharacterNotice {
                            level: notice.level,
                            text: text(&notice.text),
                        }),
                );
            }
            SettingsSection::MapInfo | SettingsSection::CheatSheets => {
                messages.extend(self.active_preset_error(cx).map(|(kind, error)| {
                    PageMessage::PresetError {
                        kind,
                        text: error.into(),
                    }
                }));
            }
            page @ (SettingsSection::Memo | SettingsSection::Alarm) => {
                let on_alarm = page == SettingsSection::Alarm;
                let error = |error: &str| PageMessage::QolError(text(error));
                let paste_failed = if on_alarm {
                    self.timers
                        .read(cx)
                        .inputs()
                        .into_iter()
                        .any(|input| input.read(cx).paste_failed())
                } else {
                    self.quick_note.read(cx).input().read(cx).paste_failed()
                        || self
                            .notes
                            .read(cx)
                            .inputs()
                            .iter()
                            .any(|input| input.read(cx).paste_failed())
                };
                messages.extend(paste_failed.then(|| error(crate::copy::notice::PASTE_FAILED)));
                if on_alarm {
                    messages.extend(self.timers.read(cx).errors().map(error));
                } else {
                    messages.extend(self.notes.read(cx).error().map(error));
                }
                messages.extend(
                    self.qol
                        .read(cx)
                        .load_warning
                        .as_deref()
                        .map(|warning| PageMessage::QolLoadWarning(text(warning))),
                );
                messages.extend(
                    self.notes
                        .read(cx)
                        .body_overflow(cx)
                        .filter(|_| !on_alarm)
                        .map(PageMessage::QolBodyOverflow),
                );
            }
            SettingsSection::SearchStrings => {
                messages.extend(self.search_page_notices(cx).map(PageMessage::Search));
            }
            SettingsSection::Anoints => {
                let status = self.session.read(cx).session.anoints.1;
                match status {
                    LoadStatus::Missing | LoadStatus::Invalid => {
                        messages.push(PageMessage::AnointsDataError(status.label().into()));
                    }
                    LoadStatus::Loaded(_) => {}
                }
            }
            SettingsSection::ChatMacros => {
                messages.extend(
                    self.chat_macros_missing_hotkey()
                        .then_some(PageMessage::ChatMacrosNoHotkey),
                );
            }
            SettingsSection::MapTracker => {
                messages.extend(
                    self.game_ini
                        .is_some_and(|ini| !ini.dialogue_to_chat)
                        .then_some(PageMessage::DialogueToChatOff),
                );
            }
            // 이 설정이 필요한 알림은 대사로 찾는 악명 높은 용병뿐이다.
            SettingsSection::MapEvents => {
                messages.extend(
                    (MapEvent::InfamousMercenary
                        .is_enabled(&self.edits.pending.pending().map_events)
                        && self.game_ini.is_some_and(|ini| !ini.dialogue_to_chat))
                    .then_some(PageMessage::DialogueToChatOff),
                );
            }
            SettingsSection::General
            | SettingsSection::Hotkeys
            | SettingsSection::Advanced
            | SettingsSection::Windows
            | SettingsSection::Guide
            | SettingsSection::RuneNinja
            | SettingsSection::StashNinja => {}
        }
    }

    pub(super) fn page_bottom_padding(&self, has_band: bool, theme: &Theme, scale: f32) -> Pixels {
        let base = theme.px(10., scale);
        if has_band {
            self.message_band_height.get() + base
        } else {
            base
        }
    }

    /// 띠는 페이지 위에 겹쳐 그린다. 검색 목록에서는 왼쪽 목록의 추가 단추를 가리지 않게
    /// 편집 칸 위에만 놓는다.
    pub(super) fn render_message_band(
        &self,
        message: PageMessage,
        above_search_footer: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let left = if above_search_footer && !matches!(message, PageMessage::KeyRefused(_)) {
            theme.px(
                SEARCH_PAGE_PADDING + SEARCH_TREE_WIDTH + SEARCH_COLUMN_GAP,
                scale,
            )
        } else {
            gpui::px(0.)
        };
        let is_close_warning = matches!(message, PageMessage::CloseWarning);
        let needs_hold_tracker = matches!(
            message,
            PageMessage::CharacterConditions {
                resets_progress: true,
                ..
            }
        );
        let round_band = |band: Div| {
            if above_search_footer {
                band.rounded_none()
            } else {
                band.rounded_b(theme.radius(theme::Radius::Window, scale))
            }
        };
        let content = self.render_page_message(message, scale, cx);
        let measured = self.message_band_height.clone();
        let view = cx.weak_entity();
        round_band(div())
            .absolute()
            .left(left)
            .right_0()
            .bottom_0()
            .bg(theme.colors.settings_chrome)
            .block_mouse_except_scroll()
            .debug_selector(|| "settings-message-band".into())
            .when(!is_close_warning, |band| {
                band.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                    this.disarm_close(cx);
                }))
            })
            .on_children_prepainted(move |children, window, cx| {
                // 첫 자식이 메시지다. 높이가 바뀌면 페이지 여백을 다시 잡는다.
                if let Some(bounds) = children.first()
                    && measured.replace(bounds.size.height) != bounds.size.height
                {
                    let view = view.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .child(round_band(content))
            .when(needs_hold_tracker, |band| {
                band.child(widgets::hold_tracker(Self::CONDITIONS_HOLD, cx))
            })
    }

    fn notice_band(level: NoticeLevel, text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
        Self::frame_notice(
            widgets::settings_notice(level, text, theme, scale),
            theme,
            scale,
        )
    }

    fn frame_notice(notice: Div, theme: &Theme, scale: f32) -> Div {
        notice
            .w_full()
            .items_center()
            .flex_wrap()
            .px(theme.px(20., scale))
            .py(theme.px(8., scale))
            .border_t(theme::border_width(scale))
    }

    fn render_page_message(&self, message: PageMessage, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        match message {
            PageMessage::CloseWarning => {
                let button = |id: &'static str, label: &'static str, kind, discard: bool| {
                    widgets::settings_control(label, kind, theme, scale)
                        .debug_selector(move || id.into())
                        .pressable(
                            id,
                            true,
                            cx.listener(move |this, _, _, cx| {
                                if discard {
                                    this.discard_and_close(cx);
                                } else {
                                    this.disarm_close(cx);
                                }
                            }),
                        )
                };
                Self::notice_band(
                    NoticeLevel::Warning,
                    "저장하지 않은 변경이 있습니다.",
                    theme,
                    scale,
                )
                .gap(theme.px(theme::SETTINGS_GAP, scale))
                .debug_selector(|| "settings-close-warning".into())
                .child(button(
                    "settings-close-keep",
                    "계속 편집",
                    ButtonKind::Normal,
                    false,
                ))
                .child(button(
                    "settings-close-discard",
                    "변경 버리고 닫기",
                    ButtonKind::Danger,
                    true,
                ))
            }
            PageMessage::RestartBlocked => {
                Self::notice_band(NoticeLevel::Warning, RESTART_BLOCKED, theme, scale)
                    .debug_selector(|| "settings-restart-blocked".into())
            }
            PageMessage::LiveSaveError(error) => {
                Self::notice_band(NoticeLevel::Error, error.as_ref(), theme, scale)
                    .debug_selector(|| "settings-save-error".into())
                    .child(self.settings_button_kind(
                        "settings-save-retry",
                        action::SAVE_AGAIN,
                        ButtonKind::Primary,
                        scale,
                        cx,
                        |this, cx| {
                            this.settings.update(cx, SettingsStore::retry_live_save);
                        },
                    ))
            }
            PageMessage::NoteSaveError(error) => {
                Self::notice_band(NoticeLevel::Error, error.as_ref(), theme, scale)
                    .debug_selector(|| "qol-error".into())
                    .child(self.settings_button_kind(
                        "qol-retry-note",
                        "메모 다시 저장",
                        ButtonKind::Primary,
                        scale,
                        cx,
                        Self::retry_note_save,
                    ))
            }
            PageMessage::ApplyBand { .. } => self.apply_band(scale, cx),
            PageMessage::ChatMacrosNoHotkey => Self::notice_band(
                NoticeLevel::Warning,
                "단축키가 없어 채팅 명령이 동작하지 않습니다. 단축키를 지정하세요.",
                theme,
                scale,
            )
            .debug_selector(|| "settings-chat-macros-no-hotkey".into()),
            PageMessage::DialogueToChatOff => Self::notice_band(
                NoticeLevel::Warning,
                super::feature_sections::DIALOGUE_TO_CHAT_OFF,
                theme,
                scale,
            )
            .debug_selector(|| "settings-dialogue-to-chat-off".into()),
            PageMessage::ShortcutError(error) => {
                let notice = if self.section.get() == SettingsSection::CheatSheets
                    && error.strip_prefix(SHEET_PASTE_FAILURE) == Some(NO_CLIPBOARD_IMAGE)
                {
                    let hint = div()
                        .id("settings-clipboard-image-hint")
                        .role(gpui::Role::Label)
                        .aria_label(error)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.px(4., scale))
                        .child(SHEET_PASTE_FAILURE.trim_end())
                        .child(clipboard_image_hint(theme, scale, false).flex_wrap());
                    widgets::settings_notice_body(NoticeLevel::Error, hint, theme, scale)
                } else {
                    widgets::settings_notice(NoticeLevel::Error, error.as_ref(), theme, scale)
                };
                Self::frame_notice(notice, theme, scale)
                    .debug_selector(|| "settings-shortcut-error".into())
            }
            PageMessage::CharacterError(error) => {
                Self::notice_band(NoticeLevel::Error, error.as_ref(), theme, scale)
            }
            PageMessage::CharacterConditions {
                draft,
                resets_progress,
                generation,
                writable,
                error,
            } => {
                const RESETS: &str = "적용하면 진행이 초기화됩니다";
                let (level, text) = match (error, resets_progress) {
                    // 오류는 초기화와 무관할 수 있으므로 무엇이 사라지는지도 함께 알린다.
                    (Some(error), true) => {
                        (NoticeLevel::Error, format!("{error}\n{RESETS}").into())
                    }
                    (Some(error), false) => (NoticeLevel::Error, error),
                    (None, true) => (NoticeLevel::Warning, RESETS.into()),
                    (None, false) => (NoticeLevel::Info, "진행 조건이 변경되었습니다.".into()),
                };
                let selector = format!("character-conditions:{text}");
                let cancel =
                    widgets::settings_control(action::CANCEL, ButtonKind::Quiet, theme, scale)
                        .debug_selector(|| "character-conditions-cancel".into())
                        .pressable(
                            "character-conditions-cancel",
                            true,
                            cx.listener(|this, _, _, cx| {
                                this.conditions_hold.clear();
                                this.character.update(cx, |character, cx| {
                                    character.cancel_conditions(cx);
                                });
                                cx.notify();
                            }),
                        );
                let apply = if resets_progress {
                    self.conditions_hold.button(
                        widgets::settings_control(
                            "",
                            ButtonKind::Danger.enabled(writable),
                            theme,
                            scale,
                        ),
                        HoldButton {
                            target: draft,
                            label: action::APPLY.into(),
                            id: "character-conditions-apply".into(),
                            selector: "character-conditions-apply".into(),
                            fill_selector: "character-conditions-apply-fill".into(),
                            generation,
                            enabled: writable,
                        },
                        Self::CONDITIONS_HOLD,
                        theme,
                        scale,
                        cx,
                    )
                } else {
                    div().child(
                        widgets::settings_control(
                            action::APPLY,
                            ButtonKind::Primary.enabled(writable),
                            theme,
                            scale,
                        )
                        .debug_selector(|| "character-conditions-apply".into())
                        .pressable(
                            "character-conditions-apply",
                            writable,
                            cx.listener(move |this, _, _, cx| {
                                this.character.update(cx, |character, cx| {
                                    character.confirm_conditions(draft, generation, cx);
                                });
                                cx.notify();
                            }),
                        ),
                    )
                };
                Self::notice_band(level, text.as_ref(), theme, scale)
                    .debug_selector(move || selector)
                    .child(cancel)
                    .child(apply)
            }
            PageMessage::CharacterNotice { level, text } => {
                Self::notice_band(level, text.as_ref(), theme, scale)
            }
            PageMessage::PresetError { kind, text } => {
                let selector = format!("settings-preset-{}-error:{text}", kind.slug());
                Self::notice_band(NoticeLevel::Error, text.as_ref(), theme, scale)
                    .debug_selector(move || selector)
            }
            PageMessage::QolError(error) | PageMessage::QolLoadWarning(error) => {
                Self::notice_band(NoticeLevel::Error, error.as_ref(), theme, scale)
                    .debug_selector(|| "qol-error".into())
            }
            PageMessage::QolBodyOverflow(overflow) => Self::notice_band(
                NoticeLevel::Error,
                super::qol::overflow_message(overflow),
                theme,
                scale,
            )
            .debug_selector(|| "qol-body-overflow".into()),
            PageMessage::KeyRefused(target) => self.refused_key_band(target, scale, cx),
            PageMessage::Search(notice) => {
                // 막힌 이유와 푸는 단추를 함께 보인다.
                let blocked = matches!(notice, SearchPageNotice::Issues) && self.restart_blocked;
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .when(blocked, |band| {
                        band.child(
                            Self::notice_band(NoticeLevel::Warning, RESTART_BLOCKED, theme, scale)
                                .debug_selector(|| "settings-restart-blocked".into()),
                        )
                    })
                    .child(self.render_search_page_notice(notice, scale, cx))
            }
            PageMessage::AnointsDataError(status) => {
                let selector = format!("settings-anoints-data:{status}");
                Self::notice_band(NoticeLevel::Error, status.as_ref(), theme, scale)
                    .debug_selector(move || selector)
            }
        }
    }
}
