use exile_core::{
    cheatsheets::SheetTab, game::Game, map_tracker::LeagueMechanic, settings::SettingKey,
};
use exile_platform::instance::{open_folder, reveal_file_or_folder};
use gpui::{ClickEvent, Context, Div, div, prelude::*};

use super::SettingsWindow;
use crate::copy::action;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, is_left_click},
};

const MAP_EVENTS_NOTE: &str = "맵 이벤트 알림: 맵에서 은신처, 악명 높은 용병, 이식 피가 거의 찬 경고가 나오면 화면에 알립니다. 은신처는 맵에 들어가고 10초 뒤에도 같은 맵에 있을 때 알립니다. 용병과 이식 피는 카카오 클라이언트의 로그 문구를 아직 확인하지 못해 알리지 못할 수 있습니다.";
const DIALOGUE_TO_CHAT_OFF: &str = "게임 설정의 output_all_dialogue_to_chat이 꺼져 있어 콘텐츠를 감지하지 못합니다. 게임 설정 파일에서 true로 바꾸세요.";

impl SettingsWindow {
    pub(super) fn map_tracker_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(
                SettingKey::MapTrackerEnabled,
                settings.map_tracker.enabled,
                scale,
                cx,
            ))
            .child(
                widgets::settings_card_rows(
                    [
                        (
                            SettingKey::MapTrackerHideWhenPaused,
                            settings.map_tracker.hide_when_paused,
                        ),
                        (
                            SettingKey::MapTrackerTrackSideAreas,
                            settings.map_tracker.track_side_areas,
                        ),
                    ]
                    .map(|(key, checked)| {
                        self.toggle_row_enabled(
                            key,
                            key.label(),
                            checked,
                            settings.map_tracker.enabled,
                            scale,
                            cx,
                        )
                    })
                    .into_iter()
                    .chain([self.mechanic_chips_row(scale, cx)])
                    .chain(
                        self.game_ini
                            .is_some_and(|ini| !ini.dialogue_to_chat)
                            .then(|| {
                                widgets::settings_card_row(theme, scale)
                                    .debug_selector(|| "settings-dialogue-to-chat-off".into())
                                    .text_size(theme.px(theme::TEXT_MD, scale))
                                    .text_color(theme::WARNING_TEXT)
                                    .child(DIALOGUE_TO_CHAT_OFF)
                            }),
                    ),
                    theme,
                    scale,
                )
                .when(!settings.map_tracker.enabled, |group| group.opacity(0.55)),
            )
            .when(self.edits.pending.game() == Game::Poe1, |section| {
                section.child(self.map_events_card(scale, cx))
            })
            .child(self.map_notes_card(scale, cx))
            .child(
                widgets::settings_card_rows(
                    [
                        self.key_row(
                            SettingKey::ToggleMapTracker,
                            settings.hotkeys.toggle_map_tracker,
                            scale,
                            cx,
                        ),
                        self.key_row(
                            SettingKey::PortalReminder,
                            settings.hotkeys.portal_reminder,
                            scale,
                            cx,
                        ),
                        widgets::settings_card_row(theme, scale).child(self.shortcut(
                            action::OPEN_MAP_RUNS_FOLDER,
                            "settings-open-map-runs",
                            |this, cx| {
                                let home = this.game_home(cx)?;
                                Ok(
                                    move || {
                                        reveal_file_or_folder(&home.join("map-runs.csv"), &home)
                                    },
                                )
                            },
                            scale,
                            cx,
                        )),
                    ],
                    theme,
                    scale,
                )
                .when(!settings.map_tracker.enabled, |group| group.opacity(0.55)),
            )
    }

    /// 업스트림 map-event notifications. 맵핑 트래커를 꺼도 동작하므로 흐리게 하지 않는다.
    fn map_events_card(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let events = &self.edits.pending.pending().map_events;
        let hideout_tiers = [
            (SettingKey::MapEventHideoutT1, events.hideout_t1),
            (SettingKey::MapEventHideoutT2, events.hideout_t2),
            (SettingKey::MapEventHideoutT3, events.hideout_t3),
        ]
        .map(|(key, checked)| {
            self.toggle_row_enabled(key, key.label(), checked, events.hideout, scale, cx)
        });
        widgets::settings_card_rows(
            [self.toggle_row(
                SettingKey::MapEventHideout,
                SettingKey::MapEventHideout.label(),
                events.hideout,
                scale,
                cx,
            )]
            .into_iter()
            .chain(hideout_tiers)
            .chain(
                [
                    (SettingKey::MapEventInfamous, events.infamous),
                    (SettingKey::MapEventGraftblood, events.graftblood),
                ]
                .map(|(key, checked)| self.toggle_row(key, key.label(), checked, scale, cx)),
            )
            .chain([widgets::settings_card_row(theme, scale)
                .debug_selector(|| "settings-map-events-note".into())
                .text_size(theme.px(theme::TEXT_MD, scale))
                .text_color(theme::DIM_TEXT)
                .child(MAP_EVENTS_NOTE)]),
            theme,
            scale,
        )
    }

    fn mechanic_chips_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let ready = settings.map_tracker.enabled && !self.is_applying(cx);
        let chips = LeagueMechanic::ALL.map(|mechanic| {
            let id = mechanic.id();
            let tracked = !settings
                .map_tracker
                .untracked_mechanics
                .iter()
                .any(|untracked| untracked == id);
            widgets::filter_chip(
                mechanic.label(),
                widgets::ChipState::on(tracked),
                ready,
                theme,
                scale,
            )
            .id(id)
            .debug_selector(move || format!("settings-mechanic-{id}:{tracked}"))
            .when(ready, |chip| {
                chip.on_click(cx.listener(move |this, click, _, cx| {
                    if is_left_click(click) && !this.is_applying(cx) && !this.any_composing(cx) {
                        this.edits.edit_string_list(
                            SettingKey::MapTrackerUntrackedMechanics,
                            |list| {
                                if tracked {
                                    list.push(id.to_owned());
                                } else {
                                    list.retain(|untracked| untracked != id);
                                }
                            },
                        );
                        cx.notify();
                    }
                }))
            })
        });
        self.field_row(
            SettingKey::MapTrackerUntrackedMechanics,
            Some(SettingKey::MapTrackerUntrackedMechanics.label()),
            div()
                .flex()
                .flex_wrap()
                .gap(theme.px(6., scale))
                .children(chips),
            scale,
            cx,
        )
    }

    pub(super) fn refresh_user_sheets(&mut self, cx: &Context<Self>) {
        self.user_sheets = self.game_home(cx).map_or_else(
            |_| Vec::new(),
            |home| crate::ui::cheatsheets::scan_user_sheets(&home.join("cheatsheets")),
        );
    }

    fn paste_user_sheet(&mut self, cx: &mut Context<Self>) {
        const LABEL: &str = "그림 붙여넣기";
        if self.shortcut_task.is_some() {
            return;
        }
        let section = self.section.get();
        let dir = match self.game_home(cx) {
            Ok(home) => home.join("cheatsheets"),
            Err(error) => {
                self.shortcut_error = Some(format!("{LABEL} 실패: {error}"));
                return;
            }
        };
        self.shortcut_error = None;
        let save = cx.background_executor().spawn(async move {
            use crate::ui::cheatsheets::{paste_user_sheet, read_clipboard_image};
            paste_user_sheet(&dir, read_clipboard_image)
        });
        self.shortcut_task = Some(cx.spawn(async move |view, cx| {
            let result = save.await;
            let _ = view.update(cx, |view, cx| {
                view.shortcut_task = None;
                view.refresh_user_sheets(cx);
                if let Err(error) = result
                    && view.section.get() == section
                {
                    view.shortcut_error = Some(format!("{LABEL} 실패: {error}"));
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn anoints_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let enabled = settings.anoints.enabled;
        let status = self.session.read(cx).session.anoints.1.label();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(SettingKey::AnointsEnabled, enabled, scale, cx))
            .child(widgets::settings_card_rows(
                [
                    self.key_row(
                        SettingKey::ToggleAnoints,
                        settings.hotkeys.toggle_anoints,
                        scale,
                        cx,
                    )
                    .when(!enabled, |row| row.opacity(0.55)),
                    widgets::settings_card_row(theme, scale).child(
                        widgets::settings_secondary(theme, scale)
                            .debug_selector({
                                let status = status.clone();
                                move || format!("settings-anoints-data:{status}")
                            })
                            .child(status),
                    ),
                ],
                theme,
                scale,
            ))
    }

    pub(super) fn cheatsheets_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let enabled = settings.cheatsheets.enabled;
        let sheets = SheetTab::for_game(self.session.read(cx).session.game())
            .iter()
            .map(|sheet| sheet.label())
            .collect::<Vec<_>>()
            .join(" | ");
        let kind = if enabled {
            ButtonKind::Normal
        } else {
            ButtonKind::Disabled
        };
        let user_sheet_button =
            |label: &'static str, id: &'static str, run: fn(&mut Self, &mut Context<Self>)| {
                widgets::settings_control(label, kind, theme, scale)
                    .id(id)
                    .debug_selector(move || id.into())
                    .when(enabled, |button| {
                        button
                            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                            .on_click(cx.listener(move |this, click, _, cx| {
                                if this.edits.pending.pending().cheatsheets.enabled
                                    && (is_left_click(click)
                                        || matches!(click, ClickEvent::Keyboard(_)))
                                    && !this.any_composing(cx)
                                {
                                    run(this, cx);
                                    cx.notify();
                                }
                            }))
                    })
            };
        let open = user_sheet_button(
            "이미지 폴더 열기",
            "settings-open-user-sheets",
            |this, cx| {
                let open = this.game_home(cx).map(|home| {
                    move || {
                        let dir = home.join("cheatsheets");
                        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
                        open_folder(&dir)
                    }
                });
                this.run_shortcut("이미지 폴더 열기", open, cx);
            },
        );
        let paste = user_sheet_button(
            "클립보드 그림 붙여넣기",
            "settings-paste-user-sheet",
            Self::paste_user_sheet,
        );
        let refresh = user_sheet_button(
            action::RELOAD,
            "settings-refresh-user-sheets",
            |this, cx| this.refresh_user_sheets(cx),
        );

        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(
                SettingKey::CheatSheetsEnabled,
                enabled,
                scale,
                cx,
            ))
            .child(
                widgets::settings_card_rows(
                    [
                        self.key_row(
                            SettingKey::ToggleCheatSheet,
                            settings.hotkeys.toggle_cheatsheet,
                            scale,
                            cx,
                        ),
                        widgets::settings_card_row(theme, scale)
                            .child(widgets::settings_secondary(theme, scale).child(sheets)),
                        self.toggle_row_enabled(
                            SettingKey::CheatSheetsEssenceTooltip,
                            SettingKey::CheatSheetsEssenceTooltip.label(),
                            settings.cheatsheets.essence_tooltip,
                            enabled,
                            scale,
                            cx,
                        ),
                    ],
                    theme,
                    scale,
                )
                .when(!enabled, |group| group.opacity(0.55)),
            )
            .when(self.edits.pending.game() == exile_core::game::Game::Poe1, |sections| {
                sections.child(self.preset_card(super::PresetKind::Betrayal, scale, cx))
            })
            .child(
                widgets::settings_card_rows(
                        [
                            widgets::settings_card_row(theme, scale)
                                .flex_row()
                                .flex_wrap()
                                .justify_start()
                                .items_center()
                                .gap(theme.px(theme::SETTINGS_GAP, scale))
                                .child(open.self_start())
                                .child(paste)
                                .child(refresh),
                            widgets::settings_card_row(theme, scale).child(
                                widgets::settings_secondary(theme, scale)
                                    .flex()
                                    .flex_col()
                                    .when(self.user_sheets.is_empty(), |list| {
                                        list.child(".png, .jpg, .jpeg 파일을 폴더에 넣거나 캡처한 그림을 붙여넣으면 치트시트 탭에 표시됩니다")
                                    })
                                    .children(self.user_sheets.iter().map(|sheet| {
                                        let name = sheet
                                            .path
                                            .file_name()
                                            .unwrap_or_default()
                                            .to_string_lossy()
                                            .into_owned();
                                        let selector = format!("settings-user-sheet-{name}");
                                        div()
                                            .truncate()
                                            .debug_selector(move || selector)
                                            .child(name)
                                    })),
                            ),
                        ],
                        theme,
                        scale,
                    )
                .debug_selector(|| "settings-user-sheets".into())
                .when(!settings.cheatsheets.enabled, |group| group.opacity(0.55)),
            )
    }
}
