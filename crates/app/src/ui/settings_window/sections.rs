use std::path::{Path, PathBuf};

use exile_core::{
    cheatsheets::SheetTab,
    settings::{
        AUTO_CLOSE_MINUTES_RANGE, GUIDE_FADE_SECONDS_RANGE, OVERLAY_OPACITY_RANGE, SettingKey, Ui,
    },
};
use exile_platform::instance::{open_folder, open_url, reveal_file_or_folder};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, ScrollStrategy, SharedString, Window, div,
    prelude::*, uniform_list,
};

use super::{GuideTab, SettingsEvent, SettingsSection, SettingsWindow};
use crate::ui::{
    character_settings::CharacterViewMode,
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, uniform_list_scrollbar},
    text_input::{COPY_ERROR, TextInput},
    theme::{self, ButtonKind, Theme},
};

const SAMPLE: &str = "가나다 Abc";
const FONT_SIZE_MIN: u8 = 8;
const FONT_SIZE_MAX: u8 = 48;

fn font_family_installed(name: &str) -> bool {
    exile_platform::fonts::family_installed(name)
}

impl SettingsWindow {
    fn shortcut(
        &self,
        label: &'static str,
        id: &'static str,
        open: impl Fn(&Self, &Context<Self>) -> Result<(), String> + 'static,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        theme::settings_control(label, ButtonKind::Normal, cx.global::<Theme>(), scale)
            .self_start()
            .id(id)
            .debug_selector(move || id.into())
            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
            .on_click(cx.listener(move |this, click, _, cx| {
                if (is_left_click(click) || matches!(click, ClickEvent::Keyboard(_)))
                    && !this.any_composing(cx)
                {
                    this.shortcut_error = open(this, cx)
                        .err()
                        .map(|error| format!("{label} 실패 · {error}"));
                    cx.notify();
                }
            }))
    }

    fn game_home(&self, cx: &Context<Self>) -> Result<PathBuf, String> {
        self.settings
            .read(cx)
            .search_strings_file()
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| "게임 설정 폴더를 찾을 수 없습니다".into())
    }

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
                theme::settings_group(
                    "표시와 추적",
                    theme::settings_card_rows(
                        [
                            (
                                SettingKey::MapTrackerHideWhenPaused,
                                settings.map_tracker.hide_when_paused,
                            ),
                            (
                                SettingKey::MapTrackerTrackSideAreas,
                                settings.map_tracker.track_side_areas,
                            ),
                            (SettingKey::MapTrackerTrackLeagueMechanics, settings.map_tracker.track_league_mechanics),
                            (SettingKey::MapTrackerPortalReminder, settings.map_tracker.portal_reminder),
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
                        }).into_iter().chain([
                            theme::settings_card_row(theme, scale)
                                .text_size(theme.px(12., scale))
                                .text_color(theme::DIM_TEXT)
                                .child("콘텐츠 감지에는 production_Config.ini의 output_all_dialogue_to_chat=true 설정이 필요합니다."),
                        ]),
                        theme,
                        scale,
                    ),
                    theme,
                    scale,
                )
                .when(!settings.map_tracker.enabled, |group| group.opacity(0.55)),
            )
            .child(
                theme::settings_group(
                    "단축키와 기록",
                    theme::settings_card_rows(
                    [
                        self.key_row(
                            SettingKey::ToggleMapTracker,
                            settings.hotkeys.toggle_map_tracker,
                            scale,
                            cx,
                        ),
                        theme::settings_card_row(theme, scale).child(self.shortcut(
                            "맵 기록 폴더 열기",
                            "settings-open-map-runs",
                            |this, cx| {
                                let home = this.game_home(cx)?;
                                reveal_file_or_folder(&home.join("map-runs.csv"), &home)
                            },
                            scale,
                            cx,
                        )),
                    ],
                    theme,
                    scale,
                    ),
                    theme,
                    scale,
                )
                .when(!settings.map_tracker.enabled, |group| group.opacity(0.55)),
            )
    }

    pub(super) fn refresh_user_sheets(&mut self, cx: &Context<Self>) {
        self.user_sheets = self.game_home(cx).map_or_else(
            |_| Vec::new(),
            |home| crate::ui::cheatsheets::scan_user_sheets(&home.join("cheatsheets")),
        );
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
            .child(theme::settings_group(
                "단축키와 자료",
                theme::settings_card_rows(
                    [
                        self.key_row(
                            SettingKey::ToggleAnoints,
                            settings.hotkeys.toggle_anoints,
                            scale,
                            cx,
                        )
                        .when(!enabled, |row| row.opacity(0.55)),
                        theme::settings_card_row(theme, scale).child(
                            theme::settings_secondary(theme, scale)
                                .debug_selector({
                                    let status = status.clone();
                                    move || format!("settings-anoints-data:{status}")
                                })
                                .child(status),
                        ),
                    ],
                    theme,
                    scale,
                ),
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
            .join(" · ");
        let kind = if enabled {
            ButtonKind::Normal
        } else {
            ButtonKind::Disabled
        };
        let user_sheet_button =
            |label: &'static str, id: &'static str, run: fn(&mut Self, &Context<Self>)| {
                theme::settings_control(label, kind, theme, scale)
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
                let result = this.game_home(cx).and_then(|home| {
                    let dir = home.join("cheatsheets");
                    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
                    open_folder(&dir)
                });
                this.shortcut_error = result
                    .err()
                    .map(|error| format!("이미지 폴더 열기 실패 · {error}"));
            },
        );
        let refresh = user_sheet_button(
            "다시 읽기",
            "settings-refresh-user-sheets",
            Self::refresh_user_sheets,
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
                theme::settings_group(
                    "단축키와 표",
                    theme::settings_card_rows(
                    [
                        self.key_row(
                            SettingKey::ToggleCheatSheet,
                            settings.hotkeys.toggle_cheatsheet,
                            scale,
                            cx,
                        ),
                        theme::settings_card_row(theme, scale)
                            .child(theme::settings_secondary(theme, scale).child(sheets)),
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
                    ),
                    theme,
                    scale,
                )
                .when(!enabled, |group| group.opacity(0.55)),
            )
            .child(
                theme::settings_group(
                    "사용자 이미지 시트",
                    theme::settings_card_rows(
                        [
                            theme::settings_card_row(theme, scale)
                                .flex_row()
                                .justify_start()
                                .items_center()
                                .gap(theme.px(theme::SETTINGS_GAP, scale))
                                .child(open.self_start())
                                .child(refresh),
                            theme::settings_card_row(theme, scale).child(
                                theme::settings_secondary(theme, scale)
                                    .flex()
                                    .flex_col()
                                    .when(self.user_sheets.is_empty(), |list| {
                                        list.child(".png, .jpg, .jpeg 파일을 폴더에 넣으면 치트시트 탭에 표시됩니다")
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
                    ),
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-user-sheets".into())
                .when(!settings.cheatsheets.enabled, |group| group.opacity(0.55)),
            )
    }

    pub(super) fn search_controls(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let (site, label) = if self.poe1 {
            ("https://poe.re", "poe.re 열기")
        } else {
            ("https://poe2.re", "poe2.re 열기")
        };
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(
                self.key_row(
                    SettingKey::Universal,
                    self.edits.pending.pending().hotkeys.universal,
                    scale,
                    cx,
                )
                .flex_1(),
            )
            .child(div().child(self.shortcut(
                label,
                "settings-open-poe-re",
                move |_, _| open_url(site),
                scale,
                cx,
            )))
    }

    fn calibration_summary(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let total = self.search.calibration.len();
        let ready = self
            .search
            .calibration
            .values()
            .filter(|(need, _)| *need == crate::omni::CalibrationNeed::Ready)
            .count();
        let summary = if !self.search.calibration_loaded {
            "검색 목록에서 확인".into()
        } else if total == 0 {
            "보정 대상 없음".into()
        } else {
            format!("보정 완료 {ready}/{total}")
        };
        theme::settings_card_row(theme, scale).child(
            theme::settings_single_row(theme, scale)
                .child(
                    theme::settings_secondary(theme, scale)
                        .debug_selector(|| format!("settings-calibration-summary:{summary}"))
                        .child(summary),
                )
                .child(
                    theme::settings_control("검색 목록", ButtonKind::Normal, theme, scale)
                        .id("settings-open-search-calibration")
                        .debug_selector(|| "settings-open-search-calibration".into())
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .on_click(cx.listener(|this, click, window, cx| {
                            if (is_left_click(click) || matches!(click, ClickEvent::Keyboard(_)))
                                && !this.any_composing(cx)
                            {
                                this.select_section(SettingsSection::SearchStrings, window, cx);
                            }
                        })),
                ),
        )
    }

    pub(super) fn update_font_filter(&mut self, input: &TextInput) -> bool {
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

    fn scroll_to_current_font(&mut self) {
        if let Some(index) = self
            .filtered_fonts
            .iter()
            .position(|&index| self.fonts[index].eq_ignore_ascii_case(&self.ui.font_family))
        {
            self.font_list
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    fn change(&mut self, ui: Ui, cx: &mut Context<Self>) {
        if ui == self.ui {
            return;
        }
        self.ui = ui.clone();
        cx.emit(SettingsEvent::Changed(ui));
        cx.notify();
    }

    pub(super) fn apply_typed(&mut self, cx: &mut Context<Self>) {
        if self.any_composing(cx) {
            return;
        }
        let name = self.input.read(cx).text().trim().to_owned();
        self.apply_font(&name, cx);
    }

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

    pub(super) fn close_font_dropdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_open = false;
        self.pending_input_focus = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn pick_font(&mut self, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.close_font_dropdown(window, cx);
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
        self.set_font_size(size, cx);
    }

    fn set_font_size(&mut self, size: u8, cx: &mut Context<Self>) {
        self.change(
            Ui {
                font_size: size,
                ..self.ui.clone()
            },
            cx,
        );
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

    fn toggle_guide_xp_penalty(&mut self, cx: &mut Context<Self>) {
        self.change(
            Ui {
                guide_xp_penalty: !self.ui.guide_xp_penalty,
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

    fn step_overlay_opacity(&mut self, delta: i8, cx: &mut Context<Self>) {
        let overlay_opacity = self
            .ui
            .overlay_opacity
            .saturating_add_signed(delta)
            .clamp(*OVERLAY_OPACITY_RANGE.start(), *OVERLAY_OPACITY_RANGE.end());
        self.change(
            Ui {
                overlay_opacity,
                ..self.ui.clone()
            },
            cx,
        );
    }

    fn step_auto_close(&mut self, delta: i8, cx: &mut Context<Self>) {
        let auto_close_minutes = self
            .ui
            .auto_close_minutes
            .saturating_add_signed(i16::from(delta))
            .clamp(
                *AUTO_CLOSE_MINUTES_RANGE.start(),
                *AUTO_CLOSE_MINUTES_RANGE.end(),
            );
        self.change(
            Ui {
                auto_close_minutes,
                ..self.ui.clone()
            },
            cx,
        );
    }

    pub(super) fn step_button(
        delta: i8,
        enabled: bool,
        selector: &'static str,
        step: fn(&mut Self, i8, &mut Context<Self>),
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        theme::settings_stepper_button(delta > 0, enabled, theme, scale)
            .debug_selector(move || selector.into())
            .id(selector)
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                if this.any_composing(cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .when(enabled, |button| {
                button.on_click(cx.listener(move |this, click, _, cx| {
                    if is_left_click(click) && !this.any_composing(cx) {
                        step(this, delta, cx);
                    }
                }))
            })
    }

    fn font_dropdown(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let gap = theme.px(theme::SETTINGS_GAP, scale);
        let row_height = theme.px(32., scale);
        let fonts = if self.filtered_fonts.is_empty() {
            theme::settings_secondary(theme, scale)
                .p(gap)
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
                            theme::settings_control_hover(
                                theme::settings_choice(selected, theme, scale),
                                selected,
                            )
                            .w_full()
                            .h(row_height)
                            .gap(theme.px(10., scale))
                            .debug_selector(move || selector)
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(name.clone())
                                    .text_color(theme::SETTINGS_LABEL)
                                    .child(SAMPLE),
                            )
                            .id(name.clone())
                            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                            .on_click(cx.listener(
                                move |this, click, window, cx| {
                                    if is_left_click(click) && !this.any_composing(cx) {
                                        this.pick_font(picked.clone(), window, cx);
                                    }
                                },
                            ))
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
        let composing = self.any_composing(cx);
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(gap)
            .p(gap)
            .bg(theme::SETTINGS_INSET)
            .rounded(theme.px(theme::SETTINGS_RADIUS, scale))
            .border(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::SETTINGS_INSET_BORDER)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(
                        div()
                            .flex()
                            .flex_1()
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
                        theme::settings_control(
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
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .when(!composing, |button| {
                            button.on_click(cx.listener(|this, click, _, cx| {
                                if is_left_click(click) {
                                    this.apply_typed(cx);
                                }
                            }))
                        }),
                    ),
            )
            .when(self.font_error, |section| {
                section.child(
                    theme::settings_notice(false, theme, scale)
                        .debug_selector(|| "settings-font-error".into())
                        .child("미설치 글꼴"),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h(row_height * 5.)
                    .relative()
                    .pr(theme::px(TRACK_WIDTH, scale))
                    .child(fonts)
                    .when(!self.filtered_fonts.is_empty(), |list| {
                        list.child(uniform_list_scrollbar(
                            &self.font_list,
                            "settings-fonts",
                            scale,
                        ))
                    }),
            )
    }

    pub(super) fn general_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let font = theme::settings_card_row(theme, scale)
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(
                theme::settings_single_row(theme, scale)
                    .child(self.setting_label("글꼴", None))
                    .child(
                        theme::select_box(
                            self.ui.font_family.clone(),
                            self.font_open,
                            theme,
                            scale,
                        )
                        .id("settings-font-select")
                        .debug_selector(|| "settings-font-select".into())
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .on_click(cx.listener(
                            |this, click, window, cx| {
                                if !(matches!(click, ClickEvent::Keyboard(_))
                                    || is_left_click(click))
                                    || this.any_composing(cx)
                                {
                                    return;
                                }
                                if this.font_open {
                                    this.close_font_dropdown(window, cx);
                                } else {
                                    this.font_open = true;
                                    this.scroll_to_current_font();
                                    let target = this.input.read(cx).focus_handle(cx);
                                    if !this.defer_input_focus(&target, window, cx) {
                                        window.focus(&target, cx);
                                    }
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            )
            .when(self.font_open, |row| {
                row.child(self.font_dropdown(scale, cx))
            });
        let size = theme::settings_card_row(theme, scale).child(
            theme::settings_single_row(theme, scale)
                .child(self.setting_label("글자 크기", Some("오버레이 전체에 적용")))
                .child(self.font_size_control(scale, cx)),
        );
        let opacity = self.ui.overlay_opacity;
        let minutes = self.ui.auto_close_minutes;
        let rows = [
            (
                "오버레이 불투명도",
                format!("{opacity}%"),
                opacity > *OVERLAY_OPACITY_RANGE.start(),
                opacity < *OVERLAY_OPACITY_RANGE.end(),
                [
                    "settings-overlay-opacity-minus",
                    "settings-overlay-opacity-plus",
                ],
                Self::step_overlay_opacity as fn(&mut Self, i8, &mut Context<Self>),
            ),
            (
                "게임 종료 후 자동 종료",
                if minutes == 0 {
                    "끄기".into()
                } else {
                    format!("{minutes}분")
                },
                minutes > *AUTO_CLOSE_MINUTES_RANGE.start(),
                minutes < *AUTO_CLOSE_MINUTES_RANGE.end(),
                ["settings-auto-close-minus", "settings-auto-close-plus"],
                Self::step_auto_close,
            ),
        ]
        .map(
            |(label, value, can_decrease, can_increase, [minus, plus], step)| {
                theme::settings_card_row(theme, scale).child(
                    theme::settings_single_row(theme, scale)
                        .child(self.setting_label(label, None))
                        .child(
                            theme::settings_stepper(theme, scale)
                                .child(Self::step_button(-5, can_decrease, minus, step, scale, cx))
                                .child(theme::settings_stepper_value(theme, scale).child(value))
                                .child(Self::step_button(5, can_increase, plus, step, scale, cx)),
                        ),
                )
            },
        );
        let [opacity, auto_close] = rows;
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(theme::settings_group(
                "화면과 오버레이",
                theme::settings_card_rows([font, size, opacity, auto_close], theme, scale),
                theme,
                scale,
            ))
            .child(self.common_hotkeys(scale, cx))
            .child(theme::settings_group(
                "바로가기",
                theme::settings_card_rows(
                    [theme::settings_card_row(theme, scale).child(self.shortcut(
                        "설정 폴더 열기",
                        "settings-open-folder",
                        |this, cx| {
                            let dir = this
                                .settings
                                .read(cx)
                                .path
                                .parent()
                                .filter(|path| !path.as_os_str().is_empty())
                                .ok_or("설정 폴더를 찾을 수 없습니다")?;
                            open_folder(dir)
                        },
                        scale,
                        cx,
                    ))],
                    theme,
                    scale,
                ),
                theme,
                scale,
            ))
    }

    fn font_size_control(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let current = self.ui.font_size;
        let mut sizes: Vec<_> = (12..=16).collect();
        if let Err(index) = sizes.binary_search(&current) {
            sizes.insert(index, current);
        }
        let items = std::iter::once(("‹".into(), false))
            .chain(
                sizes
                    .iter()
                    .map(|&size| (size.to_string().into(), size == current)),
            )
            .chain([("›".into(), false)]);
        let cells = theme::segmented(items, theme, scale);
        let last = cells.len() - 1;
        theme::segmented_frame(theme, scale)
            .flex_shrink_0()
            .children(cells.into_iter().enumerate().map(|(index, cell)| {
                let (selector, preset, delta, enabled) = match index {
                    0 => (
                        "settings-size-minus".to_owned(),
                        None,
                        -1,
                        current > FONT_SIZE_MIN,
                    ),
                    index if index == last => (
                        "settings-size-plus".to_owned(),
                        None,
                        1,
                        current < FONT_SIZE_MAX,
                    ),
                    index => {
                        let size = sizes[index - 1];
                        (format!("settings-size-{size}"), Some(size), 0, true)
                    }
                };
                cell.when(!enabled, |cell| cell.cursor_default().opacity(0.55))
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .when(enabled, |cell| {
                        cell.on_click(cx.listener(move |this, click, _, cx| {
                            if is_left_click(click) && !this.any_composing(cx) {
                                if let Some(size) = preset {
                                    this.set_font_size(size, cx);
                                } else {
                                    this.step_size(delta, cx);
                                }
                            }
                        }))
                    })
            }))
    }

    pub(super) fn advanced_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let diagnostics = theme::settings_card_row(theme, scale)
            .child(
                theme::settings_control("진단 정보 복사", ButtonKind::Normal, theme, scale)
                    .self_start()
                    .id("settings-copy-diagnostics")
                    .debug_selector(|| "settings-copy-diagnostics".into())
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .on_click(cx.listener(|this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.copy_diagnostics(cx);
                        }
                    })),
            )
            .when(self.copy_diagnostics_error, |section| {
                section.child(
                    theme::settings_notice(false, theme, scale)
                        .debug_selector(|| "settings-copy-diagnostics-error".into())
                        .child(COPY_ERROR),
                )
            });
        let gap = theme.px(theme::SETTINGS_GROUP_GAP, scale);
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .children(self.client_groups(scale, cx))
            .child(theme::settings_group(
                "키 타이밍 (ms)",
                theme::settings_card_rows(self.timing_fields(scale, cx), theme, scale),
                theme,
                scale,
            ))
            .child(
                div()
                    .flex()
                    .items_stretch()
                    .gap(gap)
                    .child(
                        theme::settings_group(
                            "화면 감지",
                            theme::settings_card_rows(
                                self.screen_fields(scale, cx)
                                    .into_iter()
                                    .chain([self.calibration_summary(scale, cx)]),
                                theme,
                                scale,
                            )
                            .flex_1(),
                            theme,
                            scale,
                        )
                        .flex_1(),
                    )
                    .child(
                        theme::settings_group(
                            "디버그",
                            theme::settings_card_rows(
                                self.debug_flags(scale, cx).chain([
                                    self.key_row(
                                        SettingKey::ToggleDebug,
                                        self.edits.pending.pending().hotkeys.toggle_debug,
                                        scale,
                                        cx,
                                    ),
                                    diagnostics,
                                ]),
                                theme,
                                scale,
                            )
                            .flex_1(),
                            theme,
                            scale,
                        )
                        .flex_1(),
                    ),
            )
    }

    pub(crate) fn guide_enabled(&self) -> bool {
        self.edits.pending.pending().guide.enabled
    }

    pub(super) fn guide_section(&self, wide: bool, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.guide_enabled();
        let selected = match self.section.guide_tab {
            GuideTab::Gems if !self.poe1 => GuideTab::General,
            tab => tab,
        };
        let tabs = [
            (
                GuideTab::General,
                "가이드 설정",
                "settings-guide-tab-general",
            ),
            (
                GuideTab::Character,
                "캐릭터·PoB",
                "settings-guide-tab-character",
            ),
            (GuideTab::Gems, "젬", "settings-guide-tab-gems"),
        ];
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(SettingKey::GuideEnabled, enabled, scale, cx))
            .child(
                div()
                    .flex()
                    .gap(theme.px(theme::SETTINGS_GAP, scale))
                    .border_b(theme::px(1., scale))
                    .border_color(theme::LINE)
                    .children(
                        tabs.into_iter()
                            .filter(|(tab, _, _)| self.poe1 || *tab != GuideTab::Gems)
                            .map(|(tab, label, id)| {
                                theme::ledger_tab(label, selected == tab, theme, scale)
                                    .id(id)
                                    .debug_selector(move || id.into())
                                    .capture_any_mouse_down(
                                        cx.listener(Self::block_composing_press),
                                    )
                                    .on_click(cx.listener(move |this, click, _, cx| {
                                        if !(matches!(click, ClickEvent::Keyboard(_))
                                            || is_left_click(click))
                                            || this.section.guide_tab == tab
                                            || this.any_composing(cx)
                                        {
                                            return;
                                        }
                                        this.section.guide_tab = tab;
                                        this.edits.cancel_recording();
                                        this.content_scroll
                                            .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                                        this.character.update(cx, |view, cx| {
                                            view.cancel_delete_hold();
                                            match tab {
                                                GuideTab::General => {}
                                                GuideTab::Character => {
                                                    view.set_mode(CharacterViewMode::Character, cx)
                                                }
                                                GuideTab::Gems => {
                                                    view.set_mode(CharacterViewMode::Gems, cx)
                                                }
                                            }
                                        });
                                        cx.notify();
                                    }))
                            }),
                    ),
            )
            .when(selected == GuideTab::General, |content| {
                content.child(
                    self.guide_general(wide, scale, cx)
                        .when(!enabled, |group| group.opacity(0.55)),
                )
            })
            .when(selected != GuideTab::General, |content| {
                content.child(self.character.clone())
            })
    }

    fn guide_general(&self, wide: bool, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let fade_enabled = self.ui.guide_fade;
        let gap = theme.px(theme::SETTINGS_GROUP_GAP, scale);
        let toggle = |checked, id: &'static str, toggle: fn(&mut Self, &mut Context<Self>)| {
            theme::settings_control_hover(theme::settings_toggle(checked, theme, scale), false)
                .id(id)
                .debug_selector(move || id.into())
                .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                .on_click(cx.listener(move |this, click, _, cx| {
                    if is_left_click(click) && !this.any_composing(cx) {
                        toggle(this, cx);
                    }
                }))
        };
        let toggle_row = |label, checked, id, action| {
            theme::settings_card_row(theme, scale).child(
                theme::settings_single_row(theme, scale)
                    .child(label)
                    .child(toggle(checked, id, action)),
            )
        };
        let step = |delta, enabled, id| {
            Self::step_button(delta, enabled, id, Self::step_guide_fade_seconds, scale, cx)
        };
        let fade = theme::settings_card_row(theme, scale).child(
            theme::settings_single_row(theme, scale)
                .child(self.setting_label("자동 숨김", None))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(10., scale))
                        .child(
                            toggle(fade_enabled, "settings-guide-fade", Self::toggle_guide_fade)
                                .px_0(),
                        )
                        .child(
                            theme::settings_stepper(theme, scale)
                                .child(step(
                                    -1,
                                    fade_enabled
                                        && self.ui.guide_fade_seconds
                                            > *GUIDE_FADE_SECONDS_RANGE.start(),
                                    "settings-guide-fade-minus",
                                ))
                                .child(
                                    theme::settings_stepper_value(theme, scale)
                                        .when(!fade_enabled, |label| {
                                            label.text_color(theme::SETTINGS_DISABLED_TEXT)
                                        })
                                        .child(format!("{}초", self.ui.guide_fade_seconds)),
                                )
                                .child(step(
                                    1,
                                    fade_enabled
                                        && self.ui.guide_fade_seconds
                                            < *GUIDE_FADE_SECONDS_RANGE.end(),
                                    "settings-guide-fade-plus",
                                )),
                        ),
                ),
        );
        let display_rows = [
            fade,
            toggle_row(
                "캠페인 타이머",
                self.ui.campaign_timer,
                "settings-campaign-timer",
                Self::toggle_campaign_timer,
            ),
        ]
        .into_iter()
        .chain(self.ui.campaign_timer.then(|| {
            theme::settings_card_row(theme, scale).child(self.shortcut(
                "캠페인 기록 폴더 열기",
                "settings-open-campaign-runs",
                |this, cx| {
                    let home = this.game_home(cx)?;
                    reveal_file_or_folder(&home.join("campaign-runs.csv"), &home)
                },
                scale,
                cx,
            ))
        }))
        .chain([
            toggle_row(
                "경험치 패널티",
                self.ui.guide_xp_penalty,
                "settings-guide-xp-penalty",
                Self::toggle_guide_xp_penalty,
            ),
            toggle_row(
                "지역 배치 그림",
                self.ui.zone_layouts,
                "settings-zone-layouts",
                Self::toggle_zone_layouts,
            ),
        ])
        .chain(self.poe1.then(|| {
            toggle_row(
                "미궁 배치 오버레이",
                self.ui.lab_layout,
                "settings-lab-layout",
                Self::toggle_lab_layout,
            )
        }))
        .chain([self.guide_progress_row(scale, cx)])
        .chain(
            (!self.poe1)
                .then(|| self.vendor_alert_rows(scale, cx))
                .into_iter()
                .flatten(),
        );
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(gap)
            .pb(gap)
            .child(
                div()
                    .flex()
                    .when(!wide, |group| group.flex_col())
                    .gap(gap)
                    .child(
                        theme::settings_group(
                            "가이드 단축키",
                            theme::settings_card_rows(
                                self.guide_hotkey_rows(scale, cx),
                                theme,
                                scale,
                            ),
                            theme,
                            scale,
                        )
                        .when(wide, |group| group.flex_1()),
                    )
                    .child(
                        theme::settings_group(
                            "표시와 진행",
                            theme::settings_card_rows(display_rows, theme, scale),
                            theme,
                            scale,
                        )
                        .when(wide, |group| group.flex_1()),
                    ),
            )
            .child(theme::settings_group(
                "가이드 폴더",
                theme::settings_card_rows(
                    [
                        self.guide_folder_row(scale, cx),
                        theme::settings_card_row(theme, scale).child(self.shortcut(
                            "폴더 열기",
                            "settings-open-guide-folder",
                            |this, cx| {
                                let configured = &this.edits.pending.pending().paths.guide_dir;
                                if configured.is_empty() {
                                    open_folder(&this.game_home(cx)?.join("guide"))
                                } else {
                                    open_folder(Path::new(configured))
                                }
                            },
                            scale,
                            cx,
                        )),
                    ],
                    theme,
                    scale,
                ),
                theme,
                scale,
            ))
    }
}
