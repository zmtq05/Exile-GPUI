use exile_core::{
    chat_macros::{FAST_TRAVEL_DESTINATIONS, MAX_CUSTOM_COMMANDS, normalize_command},
    map_info::{ModDanger, all_rules, effective_danger},
    settings::{
        FieldError, Hotkey, MAP_ROLL_THRESHOLD_RANGE, SettingKey, SettingKey::*,
        VENDOR_ALERT_MAX_LEVEL_RANGE, VendorAlert as VendorAlertMode, binding_label,
    },
};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, SharedString, TextRun, container_query, div,
    prelude::*,
};

use super::{
    super::SettingsWindow,
    CAPTURE_TOLERANCE, CLIENT_PATHS, COMMON_HOTKEYS, CUSTOM_MACRO_LABEL, DEBUG_FLAGS,
    FAST_TRAVEL_LABEL, GAME_EXE_NAMES_LABEL, GUIDE_HOTKEYS, GUIDE_PATH, HotkeyField, LOOKAHEAD,
    NumberField, SAVE_FAILED_CAPTURE_LABEL, TIMINGS, button_kind, issue,
    reorder::{self, DraggedRow},
    state::Recording,
};
use crate::ui::{
    map_info::is_left_click,
    pending_settings::PendingValue,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, Theme},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn common_hotkeys(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let can_reset = self.edits.can_restore_hotkey_defaults();
        let reset = div().flex().flex_wrap().child(edit_button(
            "모든 섹션의 단축키를 기본값으로 복원",
            if can_reset {
                "settings-hotkeys-reset"
            } else {
                "settings-hotkeys-reset-disabled"
            }
            .into(),
            can_reset,
            theme,
            scale,
            cx,
            |this, cx| {
                if this.edits.restore_hotkey_defaults() {
                    cx.notify();
                }
            },
        ));
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(theme::settings_group(
                "공통 단축키",
                theme::settings_card_rows(
                    self.hotkey_rows(&COMMON_HOTKEYS, scale, cx)
                        .chain([theme::settings_card_row(theme, scale).child(reset)]),
                    theme,
                    scale,
                ),
                theme,
                scale,
            ))
    }

    pub(in crate::ui::settings_window) fn chat_macro_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let enabled = settings.chat_macros.enabled;
        let keys = &settings.hotkeys;
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(ChatMacrosEnabled, enabled, scale, cx))
            .when(
                enabled && keys.fast_travel.is_none() && keys.custom_macros.is_none(),
                |section| {
                    section.child(
                        theme::settings_secondary(theme, scale)
                            .child("단축키를 지정하면 채팅 매크로가 활성화됩니다"),
                    )
                },
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
                    .when(!enabled, |group| group.opacity(0.55))
                    .child(theme::settings_group(
                        "빠른 이동",
                        theme::settings_card_rows(
                            [
                                self.key_row(FastTravel, keys.fast_travel, scale, cx),
                                self.fast_travel_row(scale, cx),
                            ],
                            theme,
                            scale,
                        ),
                        theme,
                        scale,
                    ))
                    .child(theme::settings_group(
                        "사용자 매크로",
                        theme::settings_card_rows(
                            [
                                self.key_row(CustomMacros, keys.custom_macros, scale, cx),
                                self.custom_macro_row(scale, cx),
                            ],
                            theme,
                            scale,
                        ),
                        theme,
                        scale,
                    )),
            )
    }

    fn step_vendor_alert_level(&mut self, delta: i8, cx: &mut Context<Self>) {
        let settings = self.edits.pending.pending();
        if settings.vendor_alert == VendorAlertMode::Off || self.edits.is_saving() {
            return;
        }
        let level = settings
            .vendor_alert_max_level
            .saturating_add_signed(i32::from(delta))
            .clamp(
                *VENDOR_ALERT_MAX_LEVEL_RANGE.start(),
                *VENDOR_ALERT_MAX_LEVEL_RANGE.end(),
            );
        self.edits
            .set(SettingKey::VendorAlertMaxLevel, PendingValue::Number(level));
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn vendor_alert_rows(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let ready = !self.edits.is_saving();
        let mode = settings.vendor_alert;
        let level = settings.vendor_alert_max_level;
        let enabled = ready && mode != VendorAlertMode::Off;
        let choices = div().flex().gap(theme.px(4., scale)).children(
            [
                (VendorAlertMode::Off, "끄기", "settings-vendor-alert-off"),
                (VendorAlertMode::Town, "마을", "settings-vendor-alert-town"),
                (
                    VendorAlertMode::LevelUp,
                    "레벨업",
                    "settings-vendor-alert-level-up",
                ),
            ]
            .map(|(choice, label, id)| {
                let kind = button_kind(ready, choice == mode);
                theme::settings_control(label, kind, theme, scale)
                    .debug_selector(move || id.into())
                    .id(id)
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .when(ready, |button| {
                        button.on_click(cx.listener(move |this, click, _, cx| {
                            if is_left_click(click) && !this.any_composing(cx) {
                                this.edits
                                    .set(SettingKey::VendorAlert, PendingValue::VendorMode(choice));
                                cx.notify();
                            }
                        }))
                    })
            }),
        );
        let step = |delta, enabled, id| {
            Self::step_button(delta, enabled, id, Self::step_vendor_alert_level, scale, cx)
        };
        [
            theme::settings_card_row(theme, scale).child(
                theme::settings_single_row(theme, scale)
                    .child(self.setting_label("상점 갱신 배지", None))
                    .child(choices),
            ),
            theme::settings_card_row(theme, scale).child(
                theme::settings_single_row(theme, scale)
                    .child(self.setting_label("배지 최대 레벨", None))
                    .child(
                        theme::settings_stepper(theme, scale)
                            .child(step(
                                -1,
                                enabled && level > *VENDOR_ALERT_MAX_LEVEL_RANGE.start(),
                                "settings-vendor-alert-level-minus",
                            ))
                            .child(
                                theme::settings_stepper_value(theme, scale)
                                    .when(!enabled, |value| {
                                        value.text_color(theme::SETTINGS_DISABLED_TEXT)
                                    })
                                    .debug_selector(move || {
                                        format!("settings-vendor-alert-level:{level}")
                                    })
                                    .child(level.to_string()),
                            )
                            .child(step(
                                1,
                                enabled && level < *VENDOR_ALERT_MAX_LEVEL_RANGE.end(),
                                "settings-vendor-alert-level-plus",
                            )),
                    ),
            ),
        ]
    }

    pub(in crate::ui::settings_window) fn guide_hotkey_rows(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Div> {
        self.hotkey_rows(&GUIDE_HOTKEYS, scale, cx)
    }

    fn hotkey_rows(
        &self,
        fields: &'static [HotkeyField],
        scale: f32,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Div> {
        let keys = &self.edits.pending.pending().hotkeys;
        fields
            .iter()
            .map(move |&(key, value)| self.key_row(key, value(keys), scale, cx))
    }

    fn fast_travel_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let list = &self.edits.pending.pending().chat_macros.fast_travel;
        let ready = !self.edits.is_saving();
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(4., scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(theme::settings_secondary(theme, scale).child("짧게 누름"))
                    .child("/hideout (고정)"),
            )
            .children(list.iter().enumerate().map(|(i, dest)| {
                let prefix = format!("settings-fast_travel-{i}");
                let selector = format!("{prefix}:{dest}");
                let dragged = DraggedRow::new("settings-fast_travel", i, format!("/{dest}"));
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(32., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(!self.poe1 && dest != "guild", |label| {
                                label.text_color(theme::MUTED_TEXT)
                            })
                            .debug_selector(move || selector)
                            .child(format!("/{dest}")),
                    )
                    .child(self.remove_button(FastTravelDestinations, &prefix, i, scale, cx));
                self.reorder_row(row, dragged, FastTravelDestinations, scale, cx)
            }))
            .child(
                div().flex().flex_wrap().gap(theme.px(4., scale)).children(
                    FAST_TRAVEL_DESTINATIONS
                        .into_iter()
                        .filter(|dest| !list.iter().any(|item| item == dest))
                        .map(|dest| {
                            edit_button(
                                format!("+ /{dest}"),
                                format!("settings-fast_travel-add-{dest}"),
                                ready,
                                theme,
                                scale,
                                cx,
                                move |this, cx| {
                                    this.edits.edit_string_list(FastTravelDestinations, |list| {
                                        if !list.iter().any(|item| item == dest) {
                                            list.push(dest.into());
                                        }
                                    });
                                    cx.notify();
                                },
                            )
                        }),
                ),
            )
            .when(!self.poe1, |column| {
                column.child(
                    theme::settings_secondary(theme, scale)
                        .debug_selector(|| "settings-fast_travel-poe2-note".into())
                        .child("PoE2에서는 /guild만 메뉴에 나옵니다"),
                )
            });
        self.field_row(
            FastTravelDestinations,
            Some(FAST_TRAVEL_LABEL),
            column,
            scale,
            cx,
        )
    }

    fn custom_macro_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let list = &self.edits.pending.pending().chat_macros.custom;
        let ready = !self.edits.is_saving();
        let draft = self
            .edit_input(CustomMacroCommands)
            .expect("사용자 명령 입력 칸");
        let draft = draft.read(cx);
        let text = if draft.is_composing() {
            ""
        } else {
            draft.text()
        };
        let command = normalize_command(text);
        let at_limit = list.len() >= MAX_CUSTOM_COMMANDS;
        let enabled = ready && command.is_ok() && !at_limit;
        let error = if at_limit {
            Some("사용자 명령은 최대 9개입니다")
        } else if !text.trim().is_empty() {
            command.err()
        } else {
            None
        };
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(4., scale))
            .children(list.iter().enumerate().map(|(i, cmd)| {
                let prefix = format!("settings-custom-{i}");
                let selector = format!("{prefix}:{cmd}");
                let dragged = DraggedRow::new("settings-custom", i, cmd.clone())
                    .prefix(if i == 0 { "짧게 누름" } else { "메뉴" });
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(32., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        theme::settings_secondary(theme, scale)
                            .flex_shrink_0()
                            .child(if i == 0 { "짧게 누름" } else { "메뉴" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .debug_selector(move || selector)
                            .child(cmd.clone()),
                    )
                    .child(self.remove_button(CustomMacroCommands, &prefix, i, scale, cx));
                self.reorder_row(row, dragged, CustomMacroCommands, scale, cx)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(self.text_field(CustomMacroCommands, Some("/명령"), scale, cx))
                    .child(edit_button(
                        "추가",
                        if enabled {
                            "settings-custom-add"
                        } else {
                            "settings-custom-add-disabled"
                        }
                        .into(),
                        enabled,
                        theme,
                        scale,
                        cx,
                        Self::add_custom_macro,
                    )),
            )
            .when_some(error, |column, message| {
                column.child(
                    issue(message.into(), false)
                        .debug_selector(|| "settings-custom-add-error".into()),
                )
            });
        self.field_row(
            CustomMacroCommands,
            Some(CUSTOM_MACRO_LABEL),
            column,
            scale,
            cx,
        )
    }

    fn remove_button(
        &self,
        key: SettingKey,
        prefix: &str,
        i: usize,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let enabled = !self.edits.is_saving();
        bind_edit_button(
            theme::settings_control(
                "삭제",
                theme::ButtonKind::Danger.enabled(enabled),
                theme,
                scale,
            ),
            format!("{prefix}-remove"),
            enabled,
            cx,
            move |this, cx| {
                this.edits.edit_string_list(key, |list| {
                    if i < list.len() {
                        list.remove(i);
                    }
                });
                cx.notify();
            },
        )
        .h(theme.px(26., scale))
        .px(theme.px(7., scale))
    }

    /// Put a drag grip before a string-list row and accept drops of the same list onto it.
    fn reorder_row(
        &self,
        row: Div,
        dragged: DraggedRow,
        key: SettingKey,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let group = dragged.group();
        let index = dragged.index();
        let row = dragged.measure(row.flex_1().min_w_0());
        let grip = reorder::grip(dragged, !self.edits.is_saving(), false, theme, scale)
            .capture_any_mouse_down(cx.listener(Self::block_composing_press));
        reorder::drop_target(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(theme.px(4., scale))
                .child(grip)
                .child(row),
            group,
            index,
            true,
            scale,
            cx,
            move |this, from, to, _, cx| {
                if this.edits.is_saving() || this.any_composing(cx) {
                    return;
                }
                this.edits.edit_string_list(key, |list| {
                    reorder::move_item(list, from, to);
                });
                cx.notify();
            },
        )
    }

    fn add_custom_macro(&mut self, cx: &mut Context<Self>) {
        let input = self
            .edit_input(CustomMacroCommands)
            .expect("사용자 명령 입력 칸");
        let input = input.read(cx);
        if self.edits.is_saving()
            || input.is_composing()
            || self.edits.pending.pending().chat_macros.custom.len() >= MAX_CUSTOM_COMMANDS
        {
            return;
        }
        let Ok(command) = normalize_command(input.text()) else {
            return;
        };
        let command = command.to_owned();
        self.edits
            .edit_string_list(CustomMacroCommands, |list| list.push(command));
        self.edits
            .field_mut(CustomMacroCommands)
            .reset(String::new(), cx);
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn timing_fields(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Div> {
        TIMINGS
            .iter()
            .map(move |field| self.number_row(field, scale, cx))
    }

    pub(in crate::ui::settings_window) fn debug_flags(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Div> {
        let theme = cx.global::<Theme>();
        let debug = &self.edits.pending.pending().debug;
        DEBUG_FLAGS
            .into_iter()
            .zip([debug.panel, debug.force_redraw])
            .map(move |((key, label), checked)| {
                let row = self.toggle_row(key, label, checked, scale, cx);
                if key == ForceRedraw {
                    row.child(
                        div()
                            .text_size(theme.px(11., scale))
                            .line_height(theme.px(15., scale))
                            .text_color(theme::DIM_TEXT)
                            .child("입력·로그 이벤트를 묶지 않고 하나씩 처리해 중간 화면을 확인합니다 (디버그용)"),
                    )
                } else {
                    row
                }
            })
    }

    pub(in crate::ui::settings_window) fn map_info_controls(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let settings = &self.edits.pending.pending().map_info;
        let ready = !self.edits.is_saving();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(MapInfoEnabled, settings.enabled, scale, cx))
            .child(
                theme::settings_group(
                    "수치 기준치 (%, 0=끔)",
                    theme::settings_card_rows(
                        [theme::settings_card_row(theme, scale).child(
                            div().flex().gap(theme.px(8., scale)).children(
                                [
                                    (MapInfoMinQuantity, settings.min_quantity),
                                    (MapInfoMinRarity, settings.min_rarity),
                                    (MapInfoMinPackSize, settings.min_pack_size),
                                ]
                                .map(|(key, value)| {
                                    self.map_roll_stepper(
                                        key,
                                        value,
                                        ready && settings.enabled,
                                        scale,
                                        cx,
                                    )
                                }),
                            ),
                        )],
                        theme,
                        scale,
                    ),
                    theme,
                    scale,
                )
                .flex_shrink_0()
                .when(!settings.enabled, |group| group.opacity(0.55)),
            )
            .child({
                let customized = all_rules()
                    .iter()
                    .filter(|rule| effective_danger(rule, settings) != rule.default_danger)
                    .count();
                let count: SharedString = format!("변경한 위험도 {customized}개").into();
                let count_label = count.clone();
                let can_reset = ready
                    && (!settings.critical.is_empty()
                        || !settings.warn.is_empty()
                        || !settings.ignored.is_empty());
                let reset = theme::settings_control(
                    "기본값으로 복원",
                    button_kind(can_reset, false),
                    theme,
                    scale,
                )
                .id("settings-map_info-reset")
                .debug_selector(move || {
                    if can_reset {
                        "settings-map_info-reset"
                    } else {
                        "settings-map_info-reset-disabled"
                    }
                    .into()
                })
                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                    if this.any_composing(cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .when(can_reset, |button| {
                    button.on_click(cx.listener(|this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.edits.reset_map_mod_overrides();
                            cx.notify();
                        }
                    }))
                });
                let toolbar = theme::settings_card_row(theme, scale)
                    .border_b(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::SETTINGS_DIVIDER)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.px(10., scale))
                            .debug_selector(move || {
                                format!("settings-map_info-override-count:{count_label}")
                            })
                            .child(self.map_mod_search_field(scale, cx).flex_1())
                            .child(
                                theme::settings_secondary(theme, scale)
                                    .flex_shrink_0()
                                    .debug_selector(|| "settings-map_info-override-count".into())
                                    .child(count),
                            )
                            .child(reset),
                    )
                    .child(
                        theme::settings_secondary(theme, scale)
                            .mt(theme.px(5., scale))
                            .child("모드를 클릭해 치명·주의·무시로 바꿀 수 있습니다"),
                    );

                let query = self.map_mod_query.as_str();
                static SEARCH_FIELDS: std::sync::LazyLock<Vec<Vec<String>>> =
                    std::sync::LazyLock::new(|| {
                        all_rules()
                            .iter()
                            .map(|rule| {
                                [rule.label, rule.id]
                                    .into_iter()
                                    .chain(rule.patterns.iter().copied())
                                    .map(str::to_lowercase)
                                    .collect()
                            })
                            .collect()
                    });
                let rules = all_rules()
                    .iter()
                    .zip(SEARCH_FIELDS.iter())
                    .filter(|(_, fields)| {
                        query.is_empty() || fields.iter().any(|text| text.contains(query))
                    })
                    .map(|(rule, _)| rule);
                let chip = |rule: &exile_core::map_info::MapModRule| {
                    let id = rule.id;
                    let label = rule.label;
                    let danger = effective_danger(rule, settings);
                    let (badge, text) = match danger {
                        ModDanger::Critical => ("치명", theme::SETTINGS_CRITICAL),
                        ModDanger::Warn => ("주의", theme::SETTINGS_CAUTION),
                        ModDanger::Info => ("참고", theme::SETTINGS_INFO),
                        ModDanger::Safe => ("무시", theme::SETTINGS_SAFE),
                    };
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap(theme.px(8., scale))
                        .h(theme.px(34., scale))
                        .px(theme.px(10., scale))
                        .bg(theme::SETTINGS_CARD)
                        .rounded(theme.px(theme::RADIUS, scale))
                        .overflow_hidden()
                        .border(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(if danger == rule.default_danger {
                            theme::SETTINGS_CARD_BORDER
                        } else {
                            theme::SETTINGS_ACCENT
                        })
                        .when(ready, |chip| theme::settings_control_hover(chip, false))
                        .id(id)
                        .debug_selector(move || format!("map-mod-chip-{id}"))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(theme.px(3., scale))
                                .bg(text),
                        )
                        .child(
                            container_query(move |bounds, window, cx| {
                                let theme = cx.global::<Theme>();
                                let text = window.text_style();
                                let run = TextRun {
                                    len: label.len(),
                                    font: text.font(),
                                    color: text.color,
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                };
                                let normal = theme.px(theme::FONT_SIZE, scale);
                                let width = window
                                    .text_system()
                                    .layout_line(label, normal, &[run], None)
                                    .width;
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(if width > bounds.width {
                                        theme.px(13., scale)
                                    } else {
                                        normal
                                    })
                                    .child(label)
                            })
                            .flex_1()
                            .min_w_0()
                            .h(theme.px(19., scale)),
                        )
                        .child(
                            theme::settings_secondary(theme, scale)
                                .flex_shrink_0()
                                .px(theme.px(7., scale))
                                .py(theme.px(3., scale))
                                .rounded(theme.px(theme::RADIUS, scale))
                                .bg(gpui::Rgba { a: 0.12, ..text })
                                .text_color(text)
                                .debug_selector(move || format!("map-mod-chip-{id}-badge:{badge}"))
                                .child(badge),
                        )
                        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                            if this.any_composing(cx) {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }))
                        .when(ready, |chip| {
                            chip.on_click(cx.listener(move |this, click, _, cx| {
                                if is_left_click(click) && !this.any_composing(cx) {
                                    this.edits.cycle_map_mod_danger(id);
                                    cx.notify();
                                }
                            }))
                        })
                };
                let mut chips = rules.map(chip).peekable();
                let empty = chips.peek().is_none();
                let gap = theme.px(8., scale);
                let list = div()
                    .id("settings-map-mod-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(gap)
                    .pl(theme.px(14., scale))
                    .pr(theme.px(4., scale) + theme::px(TRACK_WIDTH, scale))
                    .pt(theme.px(9., scale))
                    .pb(theme.px(18., scale))
                    .overflow_y_scroll()
                    .track_scroll(&self.map_mod_scroll)
                    .when(empty, |list| {
                        list.child(
                            theme::settings_secondary(theme, scale)
                                .debug_selector(|| "settings-map_info-search-empty".into())
                                .child("검색 결과 없음"),
                        )
                    })
                    .children(std::iter::from_fn(|| {
                        let first = chips.next()?;
                        Some(
                            div().flex().flex_shrink_0().gap(gap).child(first).child(
                                chips
                                    .next()
                                    .map(IntoElement::into_any_element)
                                    .unwrap_or_else(|| div().flex_1().min_w_0().into_any_element()),
                            ),
                        )
                    }));
                theme::settings_group(
                    "모드 위험도",
                    theme::settings_card(theme, scale)
                        .flex_1()
                        .min_h_0()
                        .child(toolbar)
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_h_0()
                                .child(list)
                                .child(vertical_scrollbar(
                                    &self.map_mod_scroll,
                                    "settings-map-mods",
                                    scale,
                                )),
                        )
                        .when(!empty, |card| {
                            card.child(
                                theme::settings_secondary(theme, scale)
                                    .flex_shrink_0()
                                    .px(theme.px(14., scale))
                                    .py(theme.px(4., scale))
                                    .border_t(theme::px(theme::BORDER_WIDTH, scale))
                                    .border_color(theme::SETTINGS_DIVIDER)
                                    .child("스크롤하여 모드 더 보기"),
                            )
                        }),
                    theme,
                    scale,
                )
                .flex_1()
                .min_h_0()
                .when(!settings.enabled, |group| group.opacity(0.55))
            })
            .children(
                self.edits
                    .pending
                    .errors()
                    .iter()
                    .filter(|error| {
                        matches!(
                            error.key,
                            Some(MapInfoCritical | MapInfoWarn | MapInfoIgnored)
                        )
                    })
                    .map(field_issue),
            )
    }

    fn map_mod_search_field(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        div()
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .debug_selector(|| "settings-map_info-search".into())
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                let target = this.map_mod_search.read(cx).focus_handle(cx);
                if this.defer_input_focus(&target, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .child(self.map_mod_search.clone()),
            )
            .when(self.map_mod_search.read(cx).text().is_empty(), |field| {
                field.child(
                    div()
                        .absolute()
                        .left(theme::settings_field_inset(theme, scale))
                        .right(theme::settings_field_inset(theme, scale))
                        .truncate()
                        .text_color(theme::SETTINGS_PLACEHOLDER)
                        .child("모드 검색"),
                )
            })
    }

    pub(in crate::ui::settings_window) fn client_groups(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        [
            theme::settings_group(
                "경로",
                theme::settings_card_rows(
                    CLIENT_PATHS.iter().map(|&(key, label, placeholder)| {
                        self.path_row(key, label, placeholder, scale, cx)
                    }),
                    theme,
                    scale,
                ),
                theme,
                scale,
            ),
            theme::settings_group(
                GAME_EXE_NAMES_LABEL,
                theme::settings_card_rows([self.game_exe_names_row(scale, cx)], theme, scale),
                theme,
                scale,
            ),
        ]
    }

    fn game_exe_names_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let names = &self.edits.pending.pending().paths.game_exe_names;
        let input = self
            .edit_input(GameExeNames)
            .expect("실행 파일 이름 입력 칸")
            .read(cx);
        let can_add =
            !self.edits.is_saving() && !input.is_composing() && !input.text().trim().is_empty();
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(3., scale))
            .children(names.iter().enumerate().map(|(index, name)| {
                let prefix = format!("settings-game_exe_names-{index}");
                let dragged = DraggedRow::new(
                    "settings-game_exe_names",
                    index,
                    name.replace(['\r', '\n'], " "),
                );
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(32., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .debug_selector(|| prefix.clone())
                            .child(name.replace(['\r', '\n'], " ")),
                    )
                    .child(self.remove_button(GameExeNames, &prefix, index, scale, cx));
                self.reorder_row(row, dragged, GameExeNames, scale, cx)
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(self.text_field(GameExeNames, Some("파일 이름"), scale, cx))
                    .child(edit_button(
                        "추가",
                        if can_add {
                            "settings-game_exe_names-add"
                        } else {
                            "settings-game_exe_names-add-disabled"
                        }
                        .into(),
                        can_add,
                        theme,
                        scale,
                        cx,
                        |this, cx| {
                            if this.edits.add_game_exe_name(cx) {
                                cx.notify();
                            }
                        },
                    )),
            );
        self.field_row(GameExeNames, None, column, scale, cx)
    }

    pub(in crate::ui::settings_window) fn screen_fields(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        [
            self.number_row(&CAPTURE_TOLERANCE, scale, cx),
            self.toggle_row(
                SaveFailedCaptures,
                SAVE_FAILED_CAPTURE_LABEL,
                self.edits.pending.pending().debug.save_failed_captures,
                scale,
                cx,
            ),
        ]
    }

    pub(in crate::ui::settings_window) fn guide_progress_row(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        self.number_row(&LOOKAHEAD, scale, cx)
    }

    pub(in crate::ui::settings_window) fn guide_folder_row(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let (key, label, placeholder) = GUIDE_PATH;
        self.path_row(key, label, placeholder, scale, cx)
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
            .w(theme.px(300., scale));
        self.field_row(key, Some(label), control, scale, cx)
    }

    pub(in crate::ui::settings_window) fn module_switch(
        &self,
        key: SettingKey,
        checked: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        theme::settings_card_rows(
            [self.toggle_row(key, key.label(), checked, scale, cx)],
            cx.global::<Theme>(),
            scale,
        )
        .flex_shrink_0()
    }

    pub(in crate::ui::settings_window) fn toggle_row(
        &self,
        key: SettingKey,
        label: &'static str,
        checked: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        self.toggle_row_enabled(key, label, checked, true, scale, cx)
    }

    pub(in crate::ui::settings_window) fn toggle_row_enabled(
        &self,
        key: SettingKey,
        label: &'static str,
        checked: bool,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let ready = enabled && !self.edits.is_saving();
        let toggle = theme::settings_toggle(checked, theme, scale)
            .when(ready, |toggle| theme::settings_control_hover(toggle, false))
            .when(!ready, |toggle| toggle.opacity(0.65))
            .id((gpui::ElementId::from(key.section()), key.name()))
            .debug_selector(move || {
                if key.name() == "enabled" {
                    format!("settings-{}-enabled", key.section())
                } else {
                    format!("settings-{}", key.name())
                }
            })
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                if this.any_composing(cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .when(ready, |control| {
                control.on_click(cx.listener(move |this, click, _, cx| {
                    if is_left_click(click) && !this.any_composing(cx) {
                        this.edits.set(key, PendingValue::Bool(!checked));
                        cx.notify();
                    }
                }))
            });
        self.field_row(key, Some(label), div().flex().child(toggle), scale, cx)
    }

    pub(in crate::ui::settings_window) fn key_row(
        &self,
        key: SettingKey,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let editing = self.edits.recording_key() == Some(key);
        let label = value.map(|key| key.label());
        let debug_label = if editing {
            "키 입력…".to_owned()
        } else {
            label.clone().unwrap_or_else(|| "(없음)".to_owned())
        };
        let ready = !self.edits.is_saving()
            && (key != ToggleAnoints || self.edits.pending.pending().anoints.enabled)
            && (key != ToggleNotepad || self.edits.pending.pending().qol.notepad_enabled)
            && (key != ToggleAlarm || self.edits.pending.pending().qol.alarm_enabled);
        let control = theme::settings_key(label.as_deref(), editing, ready, theme, scale)
            .id(key.name())
            .debug_selector(move || format!("settings-{}-value:{debug_label}", key.name()))
            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
            .when(ready, |control| {
                control.on_click(cx.listener(move |this, click, window, cx| {
                    if is_left_click(click) && !this.any_composing(cx) {
                        this.pending_input_focus = None;
                        this.edits.recording = Some(Recording {
                            key,
                            unsupported: false,
                        });
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }
                }))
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
                    .min_w_0()
                    .debug_selector(move || format!("settings-{}", key.name()))
                    .child(control),
            )
            .when_else(
                matches!(
                    key,
                    GuideHint
                        | Universal
                        | ToggleGuide
                        | ToggleGuideSelect
                        | ToggleSettings
                        | ToggleDebug
                        | ToggleCheatSheet
                        | ToggleNotepad
                        | ToggleAlarm
                        | ToggleAnoints
                        | ToggleMapTracker
                        | FastTravel
                        | CustomMacros
                ),
                |row| {
                    row.child(
                        theme::settings_clear(ready && value.is_some(), theme, scale)
                            .id((key.name(), 1_u32))
                            .debug_selector(move || format!("settings-{}-clear", key.name()))
                            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                            .when(ready && value.is_some(), |button| {
                                button.on_click(cx.listener(move |this, click, _, cx| {
                                    if is_left_click(click) && !this.any_composing(cx) {
                                        this.edits.set(key, PendingValue::Hotkey(None));
                                        cx.notify();
                                    }
                                }))
                            }),
                    )
                },
                |row| row.child(theme::settings_clear(false, theme, scale).opacity(0.)),
            );
        let label = if key == FastTravel {
            "빠른 이동"
        } else {
            binding_label(key.name())
        };
        self.field_row(key, Some(label), control, scale, cx)
    }

    fn map_roll_stepper(
        &self,
        key: SettingKey,
        value: u32,
        ready: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let button = |suffix, delta| {
            let next = value.saturating_add_signed(delta).clamp(
                *MAP_ROLL_THRESHOLD_RANGE.start(),
                *MAP_ROLL_THRESHOLD_RANGE.end(),
            );
            let enabled = ready && next != value;
            theme::settings_stepper_button(delta > 0, enabled, theme, scale)
                .id((key.name(), u32::from(delta > 0)))
                .debug_selector(move || {
                    let state = if enabled { "" } else { "-disabled" };
                    format!("settings-{}-{suffix}{state}", key.name())
                })
                .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.edits.set(key, PendingValue::Number(next));
                            cx.notify();
                        }
                    }))
                })
        };
        let label = if value == 0 {
            "끔".to_owned()
        } else {
            format!("{value}%")
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .gap(theme.px(4., scale))
            .child(theme::settings_secondary(theme, scale).child(key.label()))
            .child(
                theme::settings_stepper(theme, scale)
                    .child(button("minus", -5))
                    .child(
                        theme::settings_stepper_value(theme, scale)
                            .child(label.clone())
                            .debug_selector(move || {
                                format!("settings-{}-value:{label}", key.name())
                            }),
                    )
                    .child(button("plus", 5)),
            )
    }

    fn number_row(&self, field: &'static NumberField, scale: f32, cx: &Context<Self>) -> Div {
        let key = field.key;
        let theme = cx.global::<Theme>();
        let value = (field.value)(self.edits.pending.pending());
        let input = self.edit_input(key).expect("숫자 입력 칸").read(cx);
        let ready = !self.edits.is_saving() && !input.is_composing();
        let button = |suffix, enabled, delta| {
            theme::settings_stepper_button(delta > 0, enabled, theme, scale)
                .id((key.name(), u32::from(delta > 0)))
                .debug_selector(move || {
                    let state = if enabled { "" } else { "-disabled" };
                    format!("settings-{}-{suffix}{state}", key.name())
                })
                .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, click, _, cx| {
                        if !is_left_click(click) || this.any_composing(cx) {
                            return;
                        }
                        let value = (field.value)(this.edits.pending.pending())
                            .saturating_add_signed(delta)
                            .clamp(*field.range.start(), *field.range.end());
                        this.edits.set(key, PendingValue::Number(value));
                        this.edits.field_mut(key).reset(value.to_string(), cx);
                        cx.notify();
                    }))
                })
        };
        let control = theme::settings_stepper(theme, scale)
            .child(button(
                "minus",
                ready && value > *field.range.start(),
                -field.step,
            ))
            .child(
                theme::settings_stepper_value(theme, scale)
                    .child(self.text_field(key, None, scale, cx)),
            )
            .child(button(
                "plus",
                ready && value < *field.range.end(),
                field.step,
            ));
        self.field_row(key, Some(field.label), control, scale, cx)
    }

    fn text_field(
        &self,
        key: SettingKey,
        placeholder: Option<&'static str>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let input = self.edit_input(key).expect("편집 입력 칸");
        let input_state = input.read(cx);
        let text = (!matches!(key, CustomMacroCommands | GameExeNames)
            || !input_state.is_composing())
        .then(|| input_state.text());
        let theme = cx.global::<Theme>();
        let selector = key.name();
        let field = div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .debug_selector(move || format!("settings-{selector}"));
        if self.edits.is_saving() {
            return field.child(
                theme::settings_field(theme, scale)
                    .flex_1()
                    .min_w_0()
                    .text_color(theme::MUTED_TEXT)
                    .child(
                        div()
                            .truncate()
                            .child(SharedString::from(text.unwrap_or_default())),
                    ),
            );
        }
        field
            .capture_any_mouse_down(cx.listener(
                move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if event.button != gpui::MouseButton::Left {
                        return;
                    }
                    let target = this.edit_input(key).expect("편집 입력 칸");
                    let target = target.read(cx).focus_handle(cx);
                    if this.defer_input_focus(&target, window, cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .when(key != GameExeNames, |field| {
                        field.debug_selector(|| {
                            format!("settings-{selector}-value:{}", text.unwrap_or_default())
                        })
                    })
                    .child(input.clone()),
            )
            .when_some(
                placeholder.filter(|_| text == Some("")),
                |field, placeholder| {
                    field.child(
                        div()
                            .absolute()
                            .left(theme::settings_field_inset(theme, scale))
                            .right(theme::settings_field_inset(theme, scale))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(theme::SETTINGS_PLACEHOLDER)
                            .child(placeholder),
                    )
                },
            )
    }

    fn field_row(
        &self,
        key: SettingKey,
        label: Option<&'static str>,
        control: Div,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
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
        let control = if matches!(
            key,
            FastTravelDestinations | CustomMacroCommands | GameExeNames
        ) {
            div()
                .flex()
                .flex_col()
                .gap(theme.px(4., scale))
                .children(label.map(|label| self.setting_label(label, value_help(key))))
                .child(control)
        } else {
            theme::settings_single_row(theme, scale)
                .children(label.map(|label| self.setting_label(label, value_help(key))))
                .child(control.min_w_0())
        };
        theme::settings_card_row(theme, scale)
            .justify_center()
            .when(self.edits.recording_key() == Some(key), |row| {
                row.debug_selector(|| "settings-recording".into())
            })
            .gap(theme.px(3., scale))
            .child(control)
            .children(issues.map(field_issue))
            .when(unsupported, |row| {
                row.child(
                    issue("지원 불가".into(), false)
                        .debug_selector(|| "settings-unsupported-key".into()),
                )
            })
    }
}

fn edit_button(
    label: impl Into<SharedString>,
    id: String,
    enabled: bool,
    theme: &Theme,
    scale: f32,
    cx: &Context<SettingsWindow>,
    click: impl Fn(&mut SettingsWindow, &mut Context<SettingsWindow>) + 'static,
) -> gpui::Stateful<Div> {
    bind_edit_button(
        theme::settings_control(label, button_kind(enabled, false), theme, scale),
        id,
        enabled,
        cx,
        click,
    )
}

fn bind_edit_button(
    base: Div,
    id: String,
    enabled: bool,
    cx: &Context<SettingsWindow>,
    click: impl Fn(&mut SettingsWindow, &mut Context<SettingsWindow>) + 'static,
) -> gpui::Stateful<Div> {
    base.id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
            if this.edits.is_saving() || this.any_composing(cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .when(enabled, |button| {
            button.on_click(cx.listener(move |this, event, _, cx| {
                let activate = !matches!(event, ClickEvent::Mouse(_)) || is_left_click(event);
                if activate && !this.edits.is_saving() && !this.any_composing(cx) {
                    click(this, cx);
                }
            }))
        })
}

fn value_help(key: SettingKey) -> Option<&'static str> {
    Some(match key {
        LookaheadSteps => "현재 가이드 단계부터 완료 조건을 확인할 다음 단계 수입니다.",
        Tolerance => "보정 이미지와 비교할 때 허용할 화면 오차입니다.",
        CopyWaitMs => "아이템 정보를 복사한 뒤 클립보드를 읽기까지 기다리는 시간입니다.",
        PasteDelayMs => "검색 문자열을 붙여넣을 때 다음 입력 전까지 기다리는 시간입니다.",
        WheelThrottleMs => "연달아 돌린 휠을 새 붙여넣기로 처리하는 최소 간격입니다.",
        OmniLongPressMs => "Omni 키나 채팅 매크로 키를 길게 눌렀다고 판단하는 시간입니다.",
        ForceRedraw => {
            "입력·로그 이벤트를 묶지 않고 하나씩 처리해 중간 화면을 확인합니다 (디버그용)."
        }
        FastTravelDestinations => {
            "짧게 누르면 /hideout, 길게 누르면 이 순서의 메뉴. PoE2는 guild만 사용"
        }
        CustomMacroCommands => "첫 명령은 짧게 누름, 나머지는 길게 누름 메뉴. 최대 9개",
        LongPressMs => "이전·다음 단계 단축키를 길게 눌렀다고 판단하는 시간입니다.",
        _ => return None,
    })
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
