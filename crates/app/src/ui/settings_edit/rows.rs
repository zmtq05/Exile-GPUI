use exile_core::{
    chat_macros::{FAST_TRAVEL_DESTINATIONS, MAX_CUSTOM_COMMANDS, normalize_command},
    map_info::{ModDanger, all_rules, effective_danger},
    settings::{FieldError, Hotkey, SettingKey, SettingKey::*, binding_label},
};
use gpui::{ClickEvent, Context, Div, Focusable as _, SharedString, div, prelude::*};

use super::{
    super::SettingsWindow, CAPTURE_TOLERANCE, CLIENT_PATHS, CUSTOM_MACRO_LABEL, DEBUG_FLAGS,
    FAST_TRAVEL_LABEL, GAME_EXE_NAMES_LABEL, GUIDE_PATH, HOTKEYS, LOOKAHEAD, NumberField,
    SAVE_FAILED_CAPTURE_LABEL, TIMINGS, button_kind, issue, state::Recording,
};
use crate::ui::{
    map_info::is_left_click,
    pending_settings::PendingValue,
    theme::{self, Theme},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn hotkey_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let keys = &self.edits.pending.pending().hotkeys;
        let theme = cx.global::<Theme>();
        let can_reset = self.edits.can_restore_hotkey_defaults();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("프로그램 단축키", theme, scale))
            .child(
                div().flex().flex_wrap().child(edit_button(
                    "기본 단축키로 복원",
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
                            this.remeasure = true;
                            cx.notify();
                        }
                    },
                )),
            )
            .children(
                HOTKEYS
                    .into_iter()
                    .zip([
                        Some(keys.guide_prev),
                        Some(keys.guide_next),
                        keys.guide_hint,
                        Some(keys.omni),
                        keys.universal,
                        keys.toggle_guide,
                        keys.toggle_guide_select,
                        keys.toggle_settings,
                        keys.toggle_debug,
                        keys.toggle_cheatsheet,
                        keys.toggle_map_tracker,
                        keys.fast_travel,
                        keys.custom_macros,
                    ])
                    .map(|(key, value)| self.key_row(key, value, scale, cx)),
            )
            .child(theme::settings_heading("게임 키", theme, scale))
            .child(self.key_row(GamePassiveTree, Some(keys.game_passive_tree), scale, cx))
            .child(theme::settings_heading("키 타이밍 (ms)", theme, scale))
            .children(
                TIMINGS
                    .iter()
                    .map(|field| self.number_row(field, scale, cx)),
            )
            .child(theme::settings_heading("채팅 매크로", theme, scale))
            .child(self.fast_travel_row(scale, cx))
            .child(self.custom_macro_row(scale, cx))
    }

    fn fast_travel_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let list = &self.edits.pending.pending().chat_macros.fast_travel;
        let ready = !self.edits.is_saving();
        let column = div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(theme.px(2., scale))
            .child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child("짧게 누름: /hideout (고정)"),
            )
            .children(list.iter().enumerate().map(|(i, dest)| {
                let prefix = format!("settings-fast_travel-{i}");
                let selector = format!("{prefix}:{dest}");
                div()
                    .flex()
                    .items_center()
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
                    .children(self.list_buttons(
                        FastTravelDestinations,
                        &prefix,
                        i,
                        list.len(),
                        scale,
                        cx,
                    ))
            }))
            .child(
                div().flex().flex_wrap().gap(theme.px(4., scale)).children(
                    FAST_TRAVEL_DESTINATIONS
                        .into_iter()
                        .filter(|dest| !list.iter().any(|item| item == dest))
                        .map(|dest| {
                            edit_button(
                                format!("/{dest}"),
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
                                    this.remeasure = true;
                                    cx.notify();
                                },
                            )
                            .border(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(theme::BUTTON_BORDER)
                            .rounded(theme.px(4., scale))
                        }),
                ),
            )
            .when(!self.poe1, |column| {
                column.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| "settings-fast_travel-poe2-note".into())
                        .child("PoE2에서는 /guild만 메뉴에 나옵니다"),
                )
            });
        self.field_row(FastTravelDestinations, FAST_TRAVEL_LABEL, column, scale, cx)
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
            .flex_1()
            .gap(theme.px(2., scale))
            .children(list.iter().enumerate().map(|(i, cmd)| {
                let prefix = format!("settings-custom-{i}");
                let selector = format!("{prefix}:{cmd}");
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(theme::MUTED_TEXT)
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
                    .children(self.list_buttons(
                        CustomMacroCommands,
                        &prefix,
                        i,
                        list.len(),
                        scale,
                        cx,
                    ))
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
        self.field_row(CustomMacroCommands, CUSTOM_MACRO_LABEL, column, scale, cx)
    }

    fn list_buttons(
        &self,
        key: SettingKey,
        prefix: &str,
        i: usize,
        len: usize,
        scale: f32,
        cx: &Context<Self>,
    ) -> [gpui::Stateful<Div>; 3] {
        let theme = cx.global::<Theme>();
        let ready = !self.edits.is_saving();
        [
            ("▲", "up", i > 0, Some(i.saturating_sub(1))),
            ("▼", "down", i + 1 < len, Some(i + 1)),
            ("삭제", "remove", true, None),
        ]
        .map(|(label, suffix, available, target)| {
            edit_button(
                label,
                format!("{prefix}-{suffix}"),
                ready && available,
                theme,
                scale,
                cx,
                move |this, cx| {
                    if let Some(target) = target {
                        this.edits.edit_string_list(key, |list| {
                            if i < list.len() && target < list.len() {
                                list.swap(i, target);
                            }
                        });
                    } else {
                        this.edits.edit_string_list(key, |list| {
                            if i < list.len() {
                                list.remove(i);
                            }
                        });
                        this.remeasure = true;
                    }
                    cx.notify();
                },
            )
        })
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
        self.remeasure = true;
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn debug_flags(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Div> {
        let debug = &self.edits.pending.pending().debug;
        DEBUG_FLAGS
            .into_iter()
            .zip([debug.panel, debug.force_redraw])
            .map(move |((key, label), checked)| self.toggle_row(key, label, checked, scale, cx))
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
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .child(self.toggle_row(
                MapInfoEnabled,
                binding_label(MapInfoEnabled.name()),
                settings.enabled,
                scale,
                cx,
            ))
            .when(settings.enabled, |controls| {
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
                let reset = theme::settings_button(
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
                let controls = controls
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.px(4., scale))
                            .debug_selector(move || {
                                format!("settings-map_info-override-count:{count_label}")
                            })
                            .child(
                                div()
                                    .debug_selector(|| "settings-map_info-override-count".into())
                                    .child(count),
                            )
                            .child(reset),
                    )
                    .child(self.map_mod_search_field(scale, cx));
                let query = self.map_mod_query.as_str();
                let mut rules = all_rules()
                    .iter()
                    .filter(|rule| {
                        query.is_empty()
                            || [rule.label, rule.id]
                                .into_iter()
                                .chain(rule.patterns.iter().copied())
                                .any(|text| text.to_lowercase().contains(query))
                    })
                    .peekable();
                if rules.peek().is_none() {
                    return controls.child(
                        div()
                            .text_color(theme::MUTED_TEXT)
                            .debug_selector(|| "settings-map_info-search-empty".into())
                            .child("검색 결과 없음"),
                    );
                }
                controls.child(div().flex().flex_wrap().gap(theme.px(4., scale)).children(
                    rules.map(|rule| {
                        let id = rule.id;
                        let danger = effective_danger(rule, settings);
                        let (badge, color) = match danger {
                            ModDanger::Critical => ("치명", gpui::rgb(0xFF7069)),
                            ModDanger::Warn => ("주의", gpui::rgb(0xFFAD5C)),
                            ModDanger::Info => ("참고", theme::TEXT),
                            ModDanger::Safe => ("무시", theme::MUTED_TEXT),
                        };
                        div()
                            .flex()
                            .items_center()
                            .max_w_full()
                            .whitespace_nowrap()
                            .gap(theme.px(5., scale))
                            .px(theme.px(5., scale))
                            .py(theme.px(2., scale))
                            .rounded(theme.px(4., scale))
                            .border(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(if danger == rule.default_danger {
                                theme::BUTTON_BORDER
                            } else {
                                theme::ACCENT
                            })
                            .when(ready, theme::settings_hover)
                            .id(id)
                            .debug_selector(move || format!("map-mod-chip-{id}"))
                            .child(div().min_w_0().truncate().child(rule.label))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(color)
                                    .debug_selector(move || {
                                        format!("map-mod-chip-{id}-badge:{badge}")
                                    })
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
                    }),
                ))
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
                        .left(theme.px(7., scale))
                        .right(theme.px(7., scale))
                        .truncate()
                        .text_color(theme::MUTED_TEXT)
                        .child("모드 검색"),
                )
            })
    }

    pub(in crate::ui::settings_window) fn client_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("경로", theme, scale))
            .children(CLIENT_PATHS.iter().map(|&(key, label, placeholder)| {
                self.path_row(key, label, placeholder, scale, cx)
            }))
            .child(self.game_exe_names_row(scale, cx))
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
            .flex_1()
            .gap(theme.px(2., scale))
            .children(names.iter().enumerate().map(|(index, name)| {
                let prefix = format!("settings-game_exe_names-{index}");
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .child(
                        div()
                            .flex_auto()
                            .w(theme.px(120., scale))
                            .max_w_full()
                            .min_w_0()
                            .truncate()
                            .debug_selector(|| prefix.clone())
                            .child(name.replace(['\r', '\n'], " ")),
                    )
                    .children(self.list_buttons(
                        GameExeNames,
                        &prefix,
                        index,
                        names.len(),
                        scale,
                        cx,
                    ))
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        self.text_field(GameExeNames, Some("파일 이름"), scale, cx)
                            .flex_auto()
                            .w(theme.px(120., scale))
                            .max_w_full(),
                    )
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
                                this.remeasure = true;
                                cx.notify();
                            }
                        },
                    )),
            );
        self.field_row(GameExeNames, GAME_EXE_NAMES_LABEL, column, scale, cx)
    }

    pub(in crate::ui::settings_window) fn screen_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("감지와 캡처", theme, scale))
            .child(self.number_row(&CAPTURE_TOLERANCE, scale, cx))
            .child(self.toggle_row(
                SaveFailedCaptures,
                SAVE_FAILED_CAPTURE_LABEL,
                self.edits.pending.pending().debug.save_failed_captures,
                scale,
                cx,
            ))
    }

    pub(in crate::ui::settings_window) fn guide_fields(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let (key, label, placeholder) = GUIDE_PATH;
        [
            self.number_row(&LOOKAHEAD, scale, cx),
            self.path_row(key, label, placeholder, scale, cx),
        ]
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
            .w(theme.px(250., scale));
        self.field_row(key, label, control, scale, cx)
    }

    fn toggle_row(
        &self,
        key: SettingKey,
        label: &'static str,
        checked: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let ready = !self.edits.is_saving();
        let toggle = div()
            .p(theme.px(3., scale))
            .when(ready, theme::settings_hover)
            .id(key.name())
            .debug_selector(move || format!("settings-{}", key.name()))
            .child(theme::checkbox(checked, theme, scale))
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
        self.field_row(key, label, div().flex().child(toggle), scale, cx)
    }

    fn key_row(
        &self,
        key: SettingKey,
        value: Option<Hotkey>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let editing = self.edits.recording_key() == Some(key);
        let label: SharedString = if editing {
            "키 입력…".into()
        } else {
            value.map_or_else(|| "(없음)".into(), |key| key.label().into())
        };
        let debug_label = label.clone();
        let ready = !self.edits.is_saving();
        let control = theme::settings_button(label, button_kind(ready, editing), theme, scale)
            .min_w(theme.px(84., scale))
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
                    .debug_selector(move || format!("settings-{}", key.name()))
                    .child(control),
            )
            .when(
                matches!(
                    key,
                    GuideHint
                        | Universal
                        | ToggleGuide
                        | ToggleGuideSelect
                        | ToggleSettings
                        | ToggleDebug
                        | ToggleCheatSheet
                        | ToggleMapTracker
                        | FastTravel
                        | CustomMacros
                ),
                |row| {
                    row.child(
                        theme::settings_button(
                            "해제",
                            button_kind(ready && value.is_some(), false),
                            theme,
                            scale,
                        )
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
            );
        self.field_row(key, binding_label(key.name()), control, scale, cx)
    }

    fn number_row(&self, field: &'static NumberField, scale: f32, cx: &Context<Self>) -> Div {
        let key = field.key;
        let theme = cx.global::<Theme>();
        let value = (field.value)(self.edits.pending.pending());
        let input = self.edit_input(key).expect("숫자 입력 칸").read(cx);
        let ready = !self.edits.is_saving() && !input.is_composing();
        let button = |label, suffix, enabled, delta| {
            theme::settings_button(label, button_kind(enabled, false), theme, scale)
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
        let control = div()
            .flex()
            .items_center()
            .gap(theme.px(5., scale))
            .child(button(
                "−",
                "minus",
                ready && value > *field.range.start(),
                -field.step,
            ))
            .child(
                div()
                    .w(theme.px(65., scale))
                    .child(self.text_field(key, None, scale, cx)),
            )
            .child(button(
                "+",
                "plus",
                ready && value < *field.range.end(),
                field.step,
            ));
        self.field_row(key, field.label, control, scale, cx)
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
            return field
                .text_color(theme::MUTED_TEXT)
                .child(SharedString::from(text.unwrap_or_default()));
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
                            .left(theme.px(7., scale))
                            .right(theme.px(7., scale))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(theme::MUTED_TEXT)
                            .child(placeholder),
                    )
                },
            )
    }

    fn field_row(
        &self,
        key: SettingKey,
        label: &'static str,
        control: Div,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let label_width = self.label_width;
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
        div()
            .flex()
            .flex_col()
            .when(self.edits.recording_key() == Some(key), |row| {
                row.debug_selector(|| "settings-recording".into())
            })
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(theme.px(20., scale))
                    .child(self.setting_label(label, value_help(key), scale, theme))
                    .child(control.min_w_0()),
            )
            .children(issues.map(|error| field_issue(error).pl(label_width)))
            .when(unsupported, |row| {
                row.child(
                    issue("지원 불가".into(), false)
                        .pl(label_width)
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
    theme::settings_button(label, button_kind(enabled, false), theme, scale)
        .id(SharedString::from(id.clone()))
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
        OmniLongPressMs => "omni 키나 채팅 매크로 키를 길게 눌렀다고 판단하는 시간입니다.",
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
