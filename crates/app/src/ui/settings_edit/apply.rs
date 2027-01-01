use crate::ui::widgets::Pressable as _;
use exile_core::settings::{SettingKey, SettingKey::*};
use gpui::{App, Context, Div, Focusable as _, SharedString, Window, div, prelude::*};

use super::{
    super::{
        Commit, GuideTab, SettingsSection, SettingsStore, SettingsWindow,
        finder_routes::destination,
    },
    issue,
};
use crate::copy::{action, notice, status};
use crate::session::NoticeLevel;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, Disable},
};

impl SettingsWindow {
    pub fn apply_save_error<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.settings.read(cx).apply_error()
    }

    /// 적용 띠가 오류를 알리는가. 아니면 재시작을 기다리는 주의다.
    pub(in crate::ui::settings_window) fn apply_band_failed(&self, cx: &App) -> bool {
        self.apply_save_error(cx).is_some()
            || self.edits.has_visible_errors()
            || self.settings.read(cx).save_failed()
    }

    fn can_restart(&self, cx: &App) -> bool {
        let store = self.settings.read(cx);
        self.needs_restart(cx)
            && !store.busy()
            && !store.has_unsaved_live_or_search()
            && !self.edits.pending.has_errors()
            && !self.edits.recording.as_ref().is_some_and(|recording| {
                matches!(
                    recording.refused,
                    Some(super::state::RefusedKey::Unsupported)
                )
            })
            && !self.has_separate_drafts(cx)
            && !self.has_unsaved_notes(cx)
    }

    fn blocking_field_errors(
        &self,
    ) -> impl Iterator<Item = (SettingKey, &str, Option<SettingsSection>)> {
        self.edits
            .visible_errors()
            .filter(|error| !error.warning)
            .filter_map(|error| {
                let key = error.key?;
                let section = destination(self.game(), key);
                Some((key, error.message.as_str(), section))
            })
    }

    fn error_jump(&self, cx: &App) -> Option<(SettingKey, SettingsSection, String)> {
        let current = self.section.get();
        let on_screen = |key: SettingKey, section| {
            if self.is_finding(cx) {
                return false;
            }
            current == SettingsSection::General && super::APP_HOTKEYS.contains(&key)
                || current == SettingsSection::Hotkeys && key.section() == "hotkeys"
                || section == current
                    && (section != SettingsSection::Guide
                        || self.section.guide_tab == GuideTab::General)
        };
        let mut hidden = self
            .blocking_field_errors()
            .filter_map(|(key, _, section)| Some((key, section?)))
            .filter(|&(key, section)| !on_screen(key, section));
        if let Some((key, first)) = hidden.next() {
            let count = 1 + hidden.filter(|&(_, section)| section == first).count();
            let label = format!("{} 오류 {count}개", first.label(self.game()));
            return Some((key, first, label));
        }
        // 고급 설정은 같은 페이지에서도 입력칸이 스크롤 밖에 있을 수 있다.
        if current != SettingsSection::Advanced {
            return None;
        }
        let (key, message, _) = self.blocking_field_errors().find(|&(key, _, section)| {
            section == Some(current) && self.edit_input(key).is_some()
        })?;
        Some((
            key,
            current,
            format!("{}  {message}", key.label(self.game())),
        ))
    }

    fn search_blocks_apply(&self, cx: &App) -> bool {
        self.has_unsaved_search(cx) || self.settings.read(cx).is_search_saving()
    }

    fn restart_to_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_restart(cx) {
            return;
        }
        self.edits.cancel_recording();
        window.focus(&self.focus_handle, cx);
        let pending = self.edits.pending.pending().clone();
        self.commit(pending, Commit::Restart(self.section.get()), cx);
        cx.notify();
    }

    /// 저장하지 못한 값과 이 창에 남은 편집을 버린다. 이미 저장한 값은 그대로다.
    fn revert_edits(&mut self, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |store, _| store.discard_failed_save());
        // 편집을 먼저 버려야 창의 기준이 저장된 값으로 옮겨 간다.
        let before = self.edits.pending.snapshot();
        self.edits.revert(cx);
        self.edits.sync(&self.settings, cx);
        self.drop_stale_undo(&before);
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn apply_band(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.can_restart(cx);
        let saving = self.is_applying(cx);
        let can_revert = !saving;
        let restart = self.needs_restart(cx);
        let save_failed = self.settings.read(cx).save_failed();
        let conflict = self.settings.read(cx).list_conflict().is_some();
        let level = if self.apply_band_failed(cx) {
            NoticeLevel::Error
        } else {
            NoticeLevel::Warning
        };
        let look = widgets::notice_look(level, theme);
        let summary = if self.edits.has_visible_errors() {
            notice::INVALID_NOT_SAVED
        } else if restart || saving {
            notice::NEEDS_RESTART
        } else {
            notice::NOT_SAVED
        };
        let control = widgets::settings_control_content(
            widgets::stable_label(
                saving,
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(status::RESTARTING),
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(action::RESTART_TO_APPLY),
            ),
            ButtonKind::Primary.enabled(enabled),
            theme,
            scale,
        )
        .debug_selector(move || {
            if enabled {
                "settings-apply"
            } else {
                "settings-apply-disabled"
            }
            .into()
        })
        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
            if !this.can_restart(cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .pressable(
            "settings-apply",
            enabled,
            cx.listener(|this, _, window, cx| {
                this.restart_to_apply(window, cx);
            }),
        )
        .disabled(!enabled);
        div()
            .debug_selector(|| "settings-apply-band".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .px(theme.px(20., scale))
            .py(theme.px(8., scale))
            .bg(look.bg)
            .border_t(theme::border_width(scale))
            .border_color(look.border)
            .children(
                self.edits
                    .visible_errors()
                    .filter(|error| error.key.is_none())
                    .map(|error| {
                        issue(
                            theme,
                            SharedString::from(error.message.as_str()),
                            error.warning,
                        )
                    }),
            )
            // 범용의 좁은 단축키 칸 옆에는 적을 자리가 없다.
            .children(
                self.blocking_field_errors()
                    .filter(|&(key, ..)| {
                        key == Universal
                            && !self.is_finding(cx)
                            && self.section.get() == SettingsSection::SearchStrings
                    })
                    .map(|(key, message, _)| {
                        let selector = format!("settings-{}-error:{message}", key.name());
                        issue(theme, SharedString::from(message.to_owned()), false)
                            .debug_selector(move || selector)
                    }),
            )
            .children(
                self.blocking_field_errors()
                    .filter(|(.., section)| section.is_none())
                    .map(|(key, message, _)| {
                        issue(
                            theme,
                            format!("settings.toml의 {} 값은 {message}", key.name()).into(),
                            false,
                        )
                        .debug_selector(move || format!("settings-apply-file-error-{}", key.name()))
                    }),
            )
            .when_some(self.apply_save_error(cx), |band, message| {
                band.child(
                    widgets::sentence(message)
                        .min_w_0()
                        .text_color(theme.colors.danger_text)
                        .debug_selector(|| "settings-apply-error".into()),
                )
            })
            .when_some(self.error_jump(cx), |band, (key, section, label)| {
                band.child(
                    issue(theme, format!("{label} | 해당 설정으로 이동").into(), false)
                        .underline()
                        .debug_selector(move || format!("settings-error-jump-{}", section.token()))
                        .pressable_fill(
                            "settings-error-jump",
                            true,
                            theme,
                            cx.listener(move |this, _, window, cx| {
                                this.open_finder_key(key, window, cx);
                                if section == SettingsSection::Advanced
                                    && !this.is_applying(cx)
                                    && let Some(input) = this.edit_input(key)
                                {
                                    window.focus(&input.read(cx).focus_handle(cx), cx);
                                    input.update(cx, |input, cx| input.select_all(cx));
                                }
                            }),
                        ),
                )
            })
            .when(
                restart && self.character.read(cx).has_tracked_draft(cx),
                |band| {
                    band.child(
                        issue(
                            theme,
                            "추적 캐릭터 이름을 확인하세요 | 해당 설정으로 이동".into(),
                            false,
                        )
                        .underline()
                        .debug_selector(|| "settings-apply-tracked-dirty".into())
                        .pressable_fill(
                            "settings-apply-tracked-dirty",
                            true,
                            theme,
                            cx.listener(|this, _, window, cx| {
                                this.select_section(SettingsSection::Guide, window, cx);
                                this.section.guide_tab = GuideTab::Character;
                            }),
                        ),
                    )
                },
            )
            .when_some(self.list_draft_key(cx).filter(|_| restart), |band, key| {
                let section = key_section(key).label(self.game());
                let message = format!("{section}에서 입력한 내용을 목록에 추가하거나 지우세요.");
                band.child(
                    issue(theme, message.into(), false)
                        .debug_selector(|| "settings-apply-list-dirty".into()),
                )
            })
            // 재시작을 막았다는 알림은 푸는 단추를 가리지 않게 이 띠 안의 한 줄로 보인다.
            .when(self.restart_blocked, |band| {
                band.child(
                    issue(theme, super::super::messages::RESTART_BLOCKED.into(), true)
                        .debug_selector(|| "settings-restart-blocked".into()),
                )
            })
            .when(restart && self.has_unsaved_notes(cx), |band| {
                band.child(issue(theme, "메모를 먼저 저장하세요.".into(), false))
            })
            .when(
                restart && self.map_notes.read(cx).has_unsaved_changes(cx),
                |band| {
                    band.child(
                        issue(theme, notice::FINISH_MAP_NOTE.into(), false)
                            .debug_selector(|| "settings-apply-map-note-dirty".into()),
                    )
                },
            )
            .when(restart && self.search_blocks_apply(cx), |band| {
                band.child(
                    issue(
                        theme,
                        "정규식 변경 사항을 먼저 저장하거나 되돌리세요.".into(),
                        false,
                    )
                    .debug_selector(|| "settings-apply-search-dirty".into()),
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
                            .flex()
                            .items_center()
                            .flex_auto()
                            .min_w_0()
                            .gap(theme.px(8., scale))
                            .child(widgets::notice_icon(level, theme.px(14., scale), theme))
                            .child(
                                widgets::sentence(summary)
                                    .min_w_0()
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .line_height(theme.px(16., scale))
                                    .text_color(look.text)
                                    .debug_selector(move || {
                                        format!("settings-apply-summary:{summary}")
                                    }),
                            ),
                    )
                    .when(conflict, |row| {
                        row.child(self.settings_button(
                            "settings-use-file-list",
                            action::USE_FILE_LIST,
                            true,
                            scale,
                            cx,
                            Self::use_file_list,
                        ))
                        .child(self.settings_button_kind(
                            "settings-keep-editing",
                            action::KEEP_EDITING,
                            widgets::ButtonKind::Primary,
                            scale,
                            cx,
                            |this, cx| this.settings.update(cx, SettingsStore::keep_editing),
                        ))
                    })
                    .when(!conflict, |row| {
                        row.child(
                            widgets::settings_control(
                                action::REVERT,
                                widgets::ButtonKind::Quiet.enabled(can_revert),
                                theme,
                                scale,
                            )
                            .debug_selector(|| "settings-revert".into())
                            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                                if this.is_applying(cx) {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            }))
                            .pressable(
                                "settings-revert",
                                can_revert,
                                cx.listener(|this, _, _, cx| {
                                    if !this.is_applying(cx) {
                                        this.revert_edits(cx);
                                    }
                                }),
                            ),
                        )
                    })
                    .when(save_failed && !conflict, |row| {
                        row.child(self.settings_button_kind(
                            "settings-save-retry",
                            action::SAVE_AGAIN,
                            widgets::ButtonKind::Primary,
                            scale,
                            cx,
                            |this, cx| {
                                this.settings.update(cx, SettingsStore::retry_save);
                            },
                        ))
                    })
                    .when(!conflict && (restart || saving), |row| row.child(control)),
            )
    }
}

pub(in crate::ui::settings_window) fn key_section(key: SettingKey) -> SettingsSection {
    match key {
        GuideHint | HoldViewGuideHint | HoldViewZoneLayout | HoldViewFadedGuide
        | HoldViewNotepad | HoldViewAlarm | HoldViewMapInfo | HoldViewMapTracker | PricesLeague
        | PricesLeaguePoe1 | PricesControllerMode => SettingsSection::General,
        GuideDir | GameDir | LogFile | DatapackDir | GameExeNames | CopyWaitMs | PasteDelayMs
        | WheelThrottleMs | Tolerance | Panel | ForceRedraw | SaveFailedCaptures | ToggleDebug => {
            SettingsSection::Advanced
        }
        Omni | ToggleSettings | MenuWidget | StashWheel | StashWheelReverse | LongPressMs
        | OmniLongPressMs | GuideHintHoldMs => SettingsSection::Hotkeys,
        GuidePrev | GuideNext | ZoneLayout | GamePassiveTree | ToggleGuide | ToggleGuideSelect
        | GuideEnabled | LayoutScale | HintScale | LookaheadSteps | VendorAlert
        | VendorAlertMaxLevel => SettingsSection::Guide,
        MapInfoEnabled | MapInfoMinQuantity | MapInfoMinRarity | MapInfoMinPackSize
        | MapInfoRecall | MapInfoRecallHold => SettingsSection::MapInfo,
        MapTrackerEnabled
        | MapTrackerHideWhenPaused
        | MapTrackerTrackSideAreas
        | MapTrackerUntrackedMechanics
        | PortalReminder
        | ToggleMapTracker => SettingsSection::MapTracker,
        MapEventsEnabled | MapEventHideout | MapEventHideoutT1 | MapEventHideoutT2
        | MapEventHideoutT3 | MapEventInfamous | MapEventGraftblood | MapEventNoticeSecs => {
            SettingsSection::MapEvents
        }
        CheatSheetsEnabled | CheatSheetsEssenceTooltip | ToggleCheatSheet => {
            SettingsSection::CheatSheets
        }
        AnointsEnabled | ToggleAnoints => SettingsSection::Anoints,
        NotepadEnabled | ToggleNotepad | QuickNote => SettingsSection::Memo,
        AlarmEnabled | ToggleAlarm => SettingsSection::Alarm,
        ChatMacrosEnabled | ChatMacroGroups => SettingsSection::ChatMacros,
        RuneNinjaEnabled
        | RuneNinjaHoldCtrl
        | RuneNinjaTroubleshoot
        | RuneNinjaOcrLanguage
        | RuneNinjaFontSize
        | RuneNinjaColorHigh
        | RuneNinjaColorStack
        | RuneNinjaColorUnknown
        | RuneNinjaAutocorrect => SettingsSection::RuneNinja,
        StashNinjaEnabled
        | StashNinjaFontSize
        | StashNinjaHistory
        | StashNinjaShowExalt
        | StashNinjaTextColor
        | StashNinjaBackgroundColor
        | StashNinjaBookmarkTextColor
        | StashNinjaBookmarkBackgroundColor
        | StashNinjaOpenBreachTab
        | StashNinjaOpenDeliriumTab
        | StashNinjaOpenRitualTab
        | StashNinjaOpenAbyssTab => SettingsSection::StashNinja,
        SearchStringsEnabled | Universal => SettingsSection::SearchStrings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_keys_belong_to_general_section() {
        for key in [PricesLeague, PricesLeaguePoe1, PricesControllerMode] {
            assert_eq!(key_section(key), SettingsSection::General, "{key:?}");
        }
    }
}
