use exile_core::settings::{SettingKey, SettingKey::*};
use gpui::{App, ClickEvent, Context, Div, FontWeight, SharedString, Window, div, prelude::*};

use super::{
    super::{GuideTab, SettingsSection, SettingsWindow},
    button_kind, issue,
};
use crate::copy::{action, notice, preset, status};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, is_left_click},
};

impl SettingsWindow {
    pub fn apply_save_error(&self) -> Option<&str> {
        self.edits.save_error.as_deref()
    }

    fn can_apply(&self, changed: usize, cx: &App) -> bool {
        changed != 0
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
        self.search.has_unsaved_changes() || self.settings.read(cx).is_search_saving()
    }

    fn apply_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_apply(self.edits.pending.changed_count(), cx) {
            return;
        }
        self.edits.save_error = None;
        self.edits.cancel_recording();
        self.pending_input_focus = None;
        window.focus(&self.focus_handle, cx);
        let pack = self.session.read(cx).session.pack().clone();
        self.settings.update(cx, |settings, cx| {
            settings.submit_apply(self.edits.pending.snapshot(), pack, self.section.get(), cx)
        });
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn apply_band(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let changed = self.edits.pending.changed_count();
        let enabled = self.can_apply(changed, cx);
        let saving = self.is_applying(cx);
        let can_revert = !saving && !self.any_composing(cx);
        let restart = self
            .settings
            .read(cx)
            .running()
            .needs_restart(self.edits.pending.pending());
        let control = widgets::settings_control(
            match (saving, restart) {
                (true, true) => status::RESTARTING,
                (true, false) => status::APPLYING,
                (false, true) => action::RESTART_TO_APPLY,
                (false, false) => action::APPLY,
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
            if !this.can_apply(this.edits.pending.changed_count(), cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .when(enabled, |button| {
            button.on_click(cx.listener(|this, event, window, cx| {
                if !matches!(event, ClickEvent::Mouse(_)) || is_left_click(event) {
                    this.apply_edits(window, cx);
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
            .when_some(self.apply_save_error(), |band, message| {
                band.child(
                    widgets::settings_notice(false, theme, scale)
                        .debug_selector(|| "settings-apply-error".into())
                        .child(message.to_owned()),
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
            .when_some(self.list_draft_key(cx), |band, key| {
                let section = key_section(key).label();
                let message = format!("{section}에서 입력한 내용을 목록에 추가하거나 지우세요");
                band.child(
                    issue(message.into(), false)
                        .debug_selector(|| "settings-apply-list-dirty".into()),
                )
            })
            .when(!self.note_drafts.is_empty(), |band| {
                band.child(issue("편의 도구에서 메모를 먼저 저장하세요".into(), false))
            })
            .when(self.map_notes.has_unsaved_changes(cx), |band| {
                band.child(
                    issue(notice::FINISH_MAP_NOTE.into(), false)
                        .debug_selector(|| "settings-apply-map-note-dirty".into()),
                )
            })
            .when(self.preset_draft.is_some(), |band| {
                band.child(
                    issue(preset::FINISH_NAME.into(), false)
                        .debug_selector(|| "settings-apply-preset-dirty".into()),
                )
            })
            .when(self.character.read(cx).has_unsaved_guide_name(cx), |band| {
                band.child(
                    issue(notice::FINISH_SLOT_NAME.into(), false)
                        .debug_selector(|| "settings-apply-guide-name-dirty".into()),
                )
            })
            .when(self.search_blocks_apply(cx), |band| {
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
                            .debug_selector(move || {
                                format!("settings-change-count:변경 {changed}개")
                            })
                            .child("앱 설정 변경\u{a0}")
                            .child(
                                div()
                                    .text_color(theme::BONE)
                                    .font_weight(FontWeight::BOLD)
                                    .child(changed.to_string()),
                            )
                            .child("개"),
                    )
                    .child(
                        widgets::settings_control(
                            "앱 설정 되돌리기",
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
                                    this.edits.revert(cx);
                                    this.settings
                                        .update(cx, |model, _| model.discard_failed_apply());
                                    cx.notify();
                                }
                            }))
                        }),
                    )
                    .child(control),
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
        NotepadEnabled | AlarmEnabled | ToggleNotepad | ToggleAlarm => SettingsSection::Qol,
        ChatMacrosEnabled
        | FastTravelDestinations
        | CustomMacroCommands
        | FastTravel
        | CustomMacros => SettingsSection::ChatMacros,
        RuneNinjaEnabled
        | RuneNinjaLeague
        | RuneNinjaHoldCtrl
        | RuneNinjaControllerMode
        | RuneNinjaTroubleshoot
        | RuneNinjaOcrLanguage
        | RuneNinjaFontSize
        | RuneNinjaColorHigh
        | RuneNinjaColorStack
        | RuneNinjaColorUnknown
        | RuneNinjaAutocorrect => SettingsSection::RuneNinja,
        StashNinjaEnabled
        | StashNinjaLeague
        | StashNinjaLeaguePoe1
        | StashNinjaControllerMode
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
