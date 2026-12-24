use exile_core::settings::{SettingKey, SettingKey::*};
use gpui::{App, ClickEvent, Context, Div, SharedString, Window, div, prelude::*};

use super::{
    super::{Commit, GuideTab, SettingsSection, SettingsStore, SettingsWindow},
    button_kind, issue,
};
use crate::copy::{action, notice, preset, status};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, is_left_click},
};

impl SettingsWindow {
    pub fn apply_save_error<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.settings.read(cx).apply_error()
    }

    fn can_restart(&self, cx: &App) -> bool {
        self.needs_restart(cx)
            && !self.settings.read(cx).busy()
            && !self.edits.pending.has_errors()
            && !self
                .edits
                .recording
                .as_ref()
                .is_some_and(|recording| recording.unsupported)
            && !self.any_composing(cx)
            && !self.has_separate_drafts(cx)
    }

    fn blocking_field_errors(
        &self,
    ) -> impl Iterator<Item = (SettingKey, &str, Option<SettingsSection>)> {
        self.edits
            .pending
            .errors()
            .iter()
            .filter(|error| !error.warning)
            .filter_map(|error| {
                let key = error.key?;
                let section = key_section(key);
                let shown = !self.poe1 || !matches!(key, VendorAlert | VendorAlertMaxLevel);
                Some((key, error.message.as_str(), shown.then_some(section)))
            })
    }

    fn hidden_error_section(&self) -> Option<(SettingsSection, usize)> {
        let current = self.section.get();
        let on_screen = |key: SettingKey, section| {
            current == SettingsSection::Hotkeys && key.section() == "hotkeys"
                || section == current
                    && (section != SettingsSection::Guide
                        || self.section.guide_tab == GuideTab::General)
        };
        let mut hidden = self
            .blocking_field_errors()
            .filter_map(|(key, _, section)| Some((key, section?)))
            .filter(|&(key, section)| !on_screen(key, section))
            .map(|(_, section)| section);
        let first = hidden.next()?;
        Some((
            first,
            1 + hidden.filter(|&section| section == first).count(),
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
        self.pending_input_focus = None;
        window.focus(&self.focus_handle, cx);
        let pending = self.edits.pending.pending().clone();
        self.commit(pending, Commit::Restart(self.section.get()), cx);
        cx.notify();
    }

    /// 저장하지 못한 값과 이 창에 남은 편집을 버린다. 이미 저장한 값은 그대로다.
    fn revert_edits(&mut self, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |store, _| store.discard_failed_save());
        self.edits.sync(&self.settings, cx);
        self.edits.revert(cx);
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn apply_band(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.can_restart(cx);
        let saving = self.is_applying(cx);
        let can_revert = !saving && !self.any_composing(cx);
        let restart = self.needs_restart(cx);
        let save_failed = self.settings.read(cx).save_failed();
        let summary = if self.edits.pending.has_errors() {
            notice::INVALID_NOT_SAVED
        } else if restart || saving {
            notice::NEEDS_RESTART
        } else {
            notice::NOT_SAVED
        };
        let control = widgets::settings_control(
            if saving {
                status::RESTARTING
            } else {
                action::RESTART_TO_APPLY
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
            if !this.can_restart(cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .when(enabled, |button| {
            button.on_click(cx.listener(|this, event, window, cx| {
                if !matches!(event, ClickEvent::Mouse(_)) || is_left_click(event) {
                    this.restart_to_apply(window, cx);
                }
            }))
        });
        div()
            .debug_selector(|| "settings-apply-band".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .px(theme.px(20., scale))
            .py(theme.px(10., scale))
            .bg(theme::SETTINGS_CHROME)
            .border_t(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::SETTINGS_GOLD_RULE)
            .children(
                self.edits
                    .pending
                    .errors()
                    .iter()
                    .filter(|error| error.key.is_none())
                    .map(|error| issue(SharedString::from(error.message.as_str()), error.warning)),
            )
            .children(
                self.blocking_field_errors()
                    .filter(|(.., section)| section.is_none())
                    .map(|(key, message, _)| {
                        issue(
                            format!("settings.toml의 {} 값은 {message}", key.name()).into(),
                            false,
                        )
                        .debug_selector(move || format!("settings-apply-file-error-{}", key.name()))
                    }),
            )
            .when_some(self.apply_save_error(cx), |band, message| {
                band.child(
                    widgets::settings_notice(crate::session::NoticeLevel::Error, theme, scale)
                        .debug_selector(|| "settings-apply-error".into())
                        .child(div().flex_1().min_w_0().child(message.to_owned())),
                )
            })
            .when_some(self.hidden_error_section(), |band, (section, count)| {
                band.child(
                    issue(
                        format!("{} 오류 {count}개 | 해당 설정으로 이동", section.label()).into(),
                        false,
                    )
                    .cursor_pointer()
                    .underline()
                    .debug_selector(move || format!("settings-error-jump-{}", section.token()))
                    .id("settings-error-jump")
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .on_click(cx.listener(move |this, click, window, cx| {
                        if (!matches!(click, ClickEvent::Mouse(_)) || is_left_click(click))
                            && !this.any_composing(cx)
                        {
                            this.select_section(section, window, cx);
                        }
                    })),
                )
            })
            .when_some(self.list_draft_key(cx).filter(|_| restart), |band, key| {
                let section = key_section(key).label();
                let message = format!("{section}에서 입력한 내용을 목록에 추가하거나 지우세요");
                band.child(
                    issue(message.into(), false)
                        .debug_selector(|| "settings-apply-list-dirty".into()),
                )
            })
            .when(restart && !self.note_drafts.is_empty(), |band| {
                band.child(issue("편의 도구에서 메모를 먼저 저장하세요".into(), false))
            })
            .when(restart && self.map_notes.has_unsaved_changes(cx), |band| {
                band.child(
                    issue(notice::FINISH_MAP_NOTE.into(), false)
                        .debug_selector(|| "settings-apply-map-note-dirty".into()),
                )
            })
            .when(restart && self.preset_draft.is_some(), |band| {
                band.child(
                    issue(preset::FINISH_NAME.into(), false)
                        .debug_selector(|| "settings-apply-preset-dirty".into()),
                )
            })
            .when(restart && self.search_blocks_apply(cx), |band| {
                band.child(
                    issue(
                        "검색 목록 변경 사항을 먼저 저장하거나 되돌리세요".into(),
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
                        widgets::settings_secondary(theme, scale)
                            .flex()
                            .items_center()
                            .flex_auto()
                            .debug_selector(move || format!("settings-apply-summary:{summary}"))
                            .child(summary),
                    )
                    .child(
                        widgets::settings_control(
                            action::REVERT,
                            widgets::ButtonKind::Quiet.enabled(can_revert),
                            theme,
                            scale,
                        )
                        .id("settings-revert")
                        .debug_selector(|| "settings-revert".into())
                        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                            if this.is_applying(cx) || this.any_composing(cx) {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }))
                        .when(can_revert, |button| {
                            button.on_click(cx.listener(|this, event, _, cx| {
                                if (!matches!(event, ClickEvent::Mouse(_)) || is_left_click(event))
                                    && !this.is_applying(cx)
                                    && !this.any_composing(cx)
                                {
                                    this.revert_edits(cx);
                                }
                            }))
                        }),
                    )
                    .when(save_failed, |row| {
                        row.child(self.settings_button(
                            "settings-save-retry",
                            action::SAVE_AGAIN,
                            !self.any_composing(cx),
                            scale,
                            cx,
                            |this, cx| {
                                this.settings.update(cx, SettingsStore::retry_save);
                            },
                        ))
                    })
                    .when(restart || saving, |row| row.child(control)),
            )
    }
}

pub(super) fn key_section(key: SettingKey) -> SettingsSection {
    match key {
        Omni | ToggleSettings | MenuWidget | GuideHint | HoldViewNotepad | HoldViewAlarm
        | HoldViewMapInfo | HoldViewMapTracker => SettingsSection::General,
        GuideDir | GameDir | LogFile | DatapackDir | GameExeNames | CopyWaitMs | PasteDelayMs
        | WheelThrottleMs | Tolerance | Panel | ForceRedraw | SaveFailedCaptures | ToggleDebug => {
            SettingsSection::Advanced
        }
        LongPressMs | OmniLongPressMs | GuideHintHoldMs => SettingsSection::Hotkeys,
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
        | ToggleMapTracker
        | MapEventHideout
        | MapEventHideoutT1
        | MapEventHideoutT2
        | MapEventHideoutT3
        | MapEventInfamous
        | MapEventGraftblood => SettingsSection::MapTracker,
        CheatSheetsEnabled | CheatSheetsEssenceTooltip | ToggleCheatSheet => {
            SettingsSection::CheatSheets
        }
        AnointsEnabled | ToggleAnoints => SettingsSection::Anoints,
        NotepadEnabled | AlarmEnabled | ToggleNotepad | QuickNote | ToggleAlarm => {
            SettingsSection::Qol
        }
        ChatMacrosEnabled
        | FastTravelDestinations
        | CustomMacroCommands
        | FastTravel
        | CustomMacros => SettingsSection::ChatMacros,
        RuneNinjaEnabled
        | RuneNinjaHoldCtrl
        | RuneNinjaTroubleshoot
        | RuneNinjaOcrLanguage
        | RuneNinjaFontSize
        | RuneNinjaColorHigh
        | RuneNinjaColorStack
        | RuneNinjaColorUnknown
        | RuneNinjaAutocorrect => SettingsSection::RuneNinja,
        // 룬 닌자 화면은 PoE2에만 있다.
        PricesLeague
        | PricesLeaguePoe1
        | PricesControllerMode
        | StashNinjaEnabled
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
        Universal => SettingsSection::SearchStrings,
    }
}
