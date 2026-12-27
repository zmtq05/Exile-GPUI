use crate::ui::widgets::Pressable as _;
use exile_core::{
    cheatsheets::SheetTab,
    game::Game,
    map_tracker::LeagueMechanic,
    settings::{Feature, SettingKey},
};
use exile_platform::instance::{open_folder, reveal_file_or_folder};
use gpui::{Context, Div, Task, div, prelude::*};

use super::{SettingsSection, SettingsWindow};
use crate::copy::action;
use crate::ui::{
    cheatsheets::{
        ClipboardReader, UserSheetEntry, paste_user_sheet, read_clipboard_image,
        try_scan_user_sheets,
    },
    theme::{self, Theme},
    widgets::{self, ButtonKind},
};

pub(super) const DIALOGUE_TO_CHAT_OFF: &str = "게임 설정의 output_all_dialogue_to_chat이 꺼져 있어 콘텐츠를 감지하지 못합니다. 게임 설정 파일에서 true로 바꾸세요.";
pub(super) const SHEET_PASTE_FAILURE: &str = "그림 붙여넣기 실패: ";

pub(super) fn sheet_paste_error(reason: &str) -> String {
    format!("{SHEET_PASTE_FAILURE}{reason}")
}

impl SettingsWindow {
    pub(super) fn map_tracker_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let keys = widgets::settings_key_section(
            "단축키",
            [
                self.key_row(SettingKey::ToggleMapTracker, scale, cx),
                self.key_row(SettingKey::PortalReminder, scale, cx),
            ],
            theme,
            scale,
        );
        let folder = widgets::settings_card_row(theme, scale).child(self.shortcut(
            action::OPEN_MAP_RUNS_FOLDER,
            "settings-open-map-runs",
            |this, cx| {
                let home = this.game_home(cx)?;
                Ok(move || reveal_file_or_folder(&home.join("map-runs.csv"), &home))
            },
            scale,
            cx,
        ));
        let record = widgets::settings_card_section(
            "기록",
            [
                SettingKey::MapTrackerHideWhenPaused,
                SettingKey::MapTrackerTrackSideAreas,
            ]
            .map(|key| self.toggle_row(key, key.label(self.game()), scale, cx))
            .into_iter()
            .chain([self.mechanic_chips_row(scale, cx), folder]),
            theme,
            scale,
        );
        self.feature_page(
            SettingsSection::MapTracker,
            [keys, record, div().child(self.map_notes.clone())],
            scale,
            cx,
        )
    }

    /// 업스트림 map-event notifications. 맵 기록을 꺼도 동작한다.
    pub(super) fn map_events_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let events = &self.edits.pending.pending().map_events;
        let hideout_tiers = [
            (SettingKey::MapEventHideoutT1, "1등급"),
            (SettingKey::MapEventHideoutT2, "2등급"),
            (SettingKey::MapEventHideoutT3, "3등급"),
        ]
        .map(|(key, label)| self.toggle_row_enabled(key, label, events.hideout, scale, cx));
        let hideout_tiers = widgets::settings_sub_rows(hideout_tiers, theme, scale);
        let rows = widgets::settings_card_section(
            "알림",
            [self.toggle_row(SettingKey::MapEventHideout, "은신처", scale, cx)]
                .into_iter()
                .chain([hideout_tiers])
                .chain(
                    [SettingKey::MapEventInfamous, SettingKey::MapEventGraftblood]
                        .map(|key| self.toggle_row(key, key.label(self.game()), scale, cx)),
                ),
            theme,
            scale,
        );
        let shown = widgets::settings_card_section(
            "표시",
            [self.map_event_secs_row(events.enabled, scale, cx)],
            theme,
            scale,
        );
        self.feature_page(SettingsSection::MapEvents, [rows, shown], scale, cx)
    }

    fn mechanic_chips_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let ready = self.feature_on(Feature::MapTracker) && !self.is_applying(cx);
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
                widgets::Surface::Settings,
                theme,
                scale,
            )
            .debug_selector(move || format!("settings-mechanic-{id}:{tracked}"))
            .pressable(
                id,
                ready,
                cx.listener(move |this, _, _, cx| {
                    if !this.is_applying(cx) {
                        this.edits.edit_string_list(
                            SettingKey::MapTrackerUntrackedMechanics,
                            |list| {
                                if tracked {
                                    list.push(id.to_owned());
                                    list.sort_unstable();
                                } else {
                                    list.retain(|untracked| untracked != id);
                                }
                            },
                        );
                        cx.notify();
                    }
                }),
            )
        });
        self.field_row(
            SettingKey::MapTrackerUntrackedMechanics,
            Some(SettingKey::MapTrackerUntrackedMechanics.label(self.game())),
            div()
                .flex()
                .flex_wrap()
                .gap(theme.px(6., scale))
                .children(chips),
            scale,
            cx,
        )
    }

    pub(super) fn refresh_user_sheets(&mut self, cx: &mut Context<Self>) {
        let home = self.game_home(cx);
        let scan = cx
            .background_executor()
            .spawn(async move { try_scan_user_sheets(&home.ok()?.join("cheatsheets")).ok() });
        self.await_user_sheets(scan, cx);
    }

    pub(super) fn await_user_sheets(
        &mut self,
        scan: Task<Option<Vec<UserSheetEntry>>>,
        cx: &mut Context<Self>,
    ) {
        // 다시 읽거나 창을 닫으면 이전 결과를 기다리던 작업도 취소된다.
        self.user_sheet_scan_failed = false;
        self.user_sheet_scan = Some(cx.spawn(async move |view, cx| {
            let sheets = scan.await;
            let _ = view.update(cx, |view, cx| {
                view.user_sheet_scan = None;
                if view.section.get() != SettingsSection::CheatSheets {
                    return;
                }
                if let Some(sheets) = sheets {
                    view.user_sheets = sheets;
                } else {
                    view.user_sheet_scan_failed = true;
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn paste_user_sheet(&mut self, read: ClipboardReader, cx: &mut Context<Self>) {
        if self.shortcut_task.is_some() {
            return;
        }
        let section = self.section.get();
        let dir = match self.game_home(cx) {
            Ok(home) => home.join("cheatsheets"),
            Err(reason) => {
                self.shortcut_error = Some(sheet_paste_error(&reason));
                return;
            }
        };
        self.shortcut_error = None;
        let save = cx
            .background_executor()
            .spawn(async move { paste_user_sheet(&dir, read) });
        self.shortcut_task = Some(cx.spawn(async move |view, cx| {
            let result = save.await;
            let _ = view.update(cx, |view, cx| {
                view.shortcut_task = None;
                if view.section.get() == section {
                    if let Err(reason) = result {
                        view.shortcut_error = Some(sheet_paste_error(&reason));
                    }
                    view.refresh_user_sheets(cx);
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn anoints_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let load_status = self.session.read(cx).session.anoints.1;
        let data_row = match load_status {
            exile_core::anoints::LoadStatus::Loaded(_) => {
                let status = load_status.label();
                Some(
                    widgets::settings_card_row(theme, scale).child(
                        widgets::settings_secondary(&status, theme, scale)
                            .debug_selector(move || format!("settings-anoints-data:{status}")),
                    ),
                )
            }
            exile_core::anoints::LoadStatus::Missing | exile_core::anoints::LoadStatus::Invalid => {
                None
            }
        };
        let body = widgets::settings_key_section(
            "단축키",
            [self.key_row(SettingKey::ToggleAnoints, scale, cx)]
                .into_iter()
                .chain(data_row),
            theme,
            scale,
        );
        self.feature_page(SettingsSection::Anoints, [body], scale, cx)
    }

    pub(super) fn cheatsheets_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.feature_on(Feature::CheatSheets);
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
                    .debug_selector(move || id.into())
                    .pressable(
                        id,
                        enabled,
                        cx.listener(move |this, _, _, cx| {
                            if this.feature_on(Feature::CheatSheets) {
                                run(this, cx);
                                cx.notify();
                            }
                        }),
                    )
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
            |this, cx| this.paste_user_sheet(read_clipboard_image, cx),
        );
        let refresh = user_sheet_button(
            action::RELOAD,
            "settings-refresh-user-sheets",
            Self::refresh_user_sheets,
        );

        let keys = widgets::settings_key_section(
            "단축키",
            [self.key_row(SettingKey::ToggleCheatSheet, scale, cx)],
            theme,
            scale,
        );
        let sheets = widgets::settings_card_section(
            "표시",
            [
                widgets::settings_card_row(theme, scale)
                    .child(widgets::settings_secondary(sheets, theme, scale)),
                self.toggle_row_enabled(
                    SettingKey::CheatSheetsEssenceTooltip,
                    SettingKey::CheatSheetsEssenceTooltip.label(self.game()),
                    enabled,
                    scale,
                    cx,
                ),
            ],
            theme,
            scale,
        );
        let betrayal = (self.edits.pending.game() == Game::Poe1)
            .then(|| self.preset_card(super::PresetKind::Betrayal, [], scale, cx));
        let mut list = widgets::settings_card_row(theme, scale);
        if self.user_sheet_scan.is_some() {
            list = list.child(
                widgets::settings_secondary("이미지 목록을 읽는 중…", theme, scale)
                    .debug_selector(|| "settings-user-sheets-loading".into()),
            );
        } else if self.user_sheet_scan_failed {
            list = list.child(
                widgets::settings_notice(
                    crate::session::NoticeLevel::Error,
                    "이미지 목록을 읽지 못했습니다. 폴더를 확인한 뒤 다시 읽으세요.",
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-user-sheets-error".into()),
            );
        } else if self.user_sheets.is_empty() {
            list = list.child(
                widgets::settings_secondary(
                    ".png, .jpg, .jpeg 파일을 폴더에 넣거나 캡처한 그림을 붙여넣으면 치트시트 탭에 표시됩니다",
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-user-sheets-empty".into()),
            );
        }
        if !self.user_sheets.is_empty() {
            let names = self.user_sheets.iter().map(|sheet| {
                let name = sheet.path.file_name().unwrap_or_default().to_string_lossy();
                let selector = format!("settings-user-sheet-{name}");
                div()
                    .truncate()
                    .debug_selector(move || selector)
                    .child(name.into_owned())
            });
            list = list.child(widgets::settings_secondary_box(
                div().flex().flex_col().children(names),
                theme,
                scale,
            ));
        }
        let images = widgets::settings_card_section(
            "이미지",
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
                list,
            ],
            theme,
            scale,
        )
        .debug_selector(|| "settings-user-sheets".into());
        self.feature_page(
            SettingsSection::CheatSheets,
            [keys, sheets].into_iter().chain(betrayal).chain([images]),
            scale,
            cx,
        )
    }
}
