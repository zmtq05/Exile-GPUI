use exile_core::settings::{
    FieldError, Hotkey, PICTURE_SCALE_RANGE, PICTURE_SCALE_STEP, SettingKey, SettingKey::*,
    VENDOR_ALERT_MAX_LEVEL_RANGE, VendorAlert as VendorAlertMode, binding_label,
};
use gpui::{ClickEvent, Context, Div, Focusable as _, SharedString, div, prelude::*};

use super::{
    super::SettingsWindow,
    CAPTURE_TOLERANCE, CLIENT_PATHS, COMMON_HOTKEYS, DEBUG_FLAGS, GAME_EXE_NAMES_LABEL,
    GUIDE_HOTKEYS, GUIDE_PATH, HotkeyField, LOOKAHEAD, NumberField, SAVE_FAILED_CAPTURE_LABEL,
    TIMINGS, button_kind, issue,
    reorder::{self, DraggedRow},
    state::Recording,
};
use crate::copy::{action, feature, status};
use crate::ui::{
    hotkey_record::{allows_esc, cancel_hint},
    pending_settings::PendingValue,
    theme::{self, Theme},
    widgets::{self, is_left_click, single_line},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn reset_hotkeys_row(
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
        widgets::settings_card_row(theme, scale).child(reset)
    }
    pub(in crate::ui::settings_window) fn common_hotkeys(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        widgets::settings_card_rows(
            self.hotkey_rows(&COMMON_HOTKEYS, scale, cx),
            cx.global::<Theme>(),
            scale,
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
                (
                    VendorAlertMode::Off,
                    status::OFF,
                    "settings-vendor-alert-off",
                ),
                (VendorAlertMode::Town, "마을", "settings-vendor-alert-town"),
                (
                    VendorAlertMode::LevelUp,
                    "레벨업",
                    "settings-vendor-alert-level-up",
                ),
            ]
            .map(|(choice, label, id)| {
                let kind = button_kind(ready, choice == mode);
                widgets::settings_control(label, kind, theme, scale)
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
            widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(self.setting_label("상인 알림 시점", Some("새 레벨이 상한 이하일 때만 레벨 업 직후 또는 레벨 업 후 처음 마을에 들어갈 때 상인 알림 배지를 표시합니다."), theme, scale))
                    .child(choices),
            ),
            widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(self.setting_label("상인 알림 레벨 상한", Some("캐릭터가 이 레벨 이하일 때만 상인 알림 배지를 표시합니다."), theme, scale))
                    .child(
                        widgets::settings_stepper(theme, scale)
                            .child(step(
                                -1,
                                enabled && level > *VENDOR_ALERT_MAX_LEVEL_RANGE.start(),
                                "settings-vendor-alert-level-minus",
                            ))
                            .child(
                                widgets::settings_stepper_value(theme, scale)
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

    pub(in crate::ui::settings_window) fn picture_size_rows(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let guide = &self.edits.pending.pending().guide;
        [
            (LayoutScale, guide.layout_scale),
            (HintScale, guide.hint_scale),
        ]
        .map(|(key, value)| {
            let control = widgets::percent_slider(
                key.name(),
                value,
                *PICTURE_SCALE_RANGE.start(),
                PICTURE_SCALE_STEP,
                theme,
                scale,
                cx.listener(move |this, value: &u32, _, cx| {
                    if !this.edits.is_saving() && !this.any_composing(cx) {
                        this.edits.set(key, PendingValue::Number(*value));
                        cx.notify();
                    }
                }),
            )
            .capture_any_mouse_down(cx.listener(Self::block_composing_press));
            self.field_row(key, Some(key.label()), control, scale, cx)
        })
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

    pub(super) fn remove_button(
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
            widgets::settings_control(
                action::DELETE,
                widgets::ButtonKind::Danger.enabled(enabled),
                theme,
                scale,
            ),
            format!("{prefix}-remove"),
            enabled,
            cx,
            move |this, cx| {
                this.edits.remove_list_item(key, i);
                cx.notify();
            },
        )
        .h(theme.px(26., scale))
        .px(theme.px(7., scale))
    }

    /// Put a drag grip before a string-list row and accept drops of the same list onto it.
    pub(super) fn reorder_row(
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
                            .text_size(theme.px(theme::TEXT_SM, scale))
                            .line_height(theme.px(15., scale))
                            .text_color(theme::DIM_TEXT)
                            .child("입력, 로그 이벤트를 묶지 않고 하나씩 처리해 중간 화면을 확인합니다 (디버그용)"),
                    )
                } else {
                    row
                }
            })
    }

    pub(in crate::ui::settings_window) fn client_groups(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        [
            widgets::settings_card_rows(
                CLIENT_PATHS
                    .iter()
                    .map(|&(key, label, placeholder)| {
                        self.path_row(key, label, placeholder, scale, cx)
                    })
                    .chain([self.datapack_auto_restart_row(scale, cx)])
                    .chain(self.datapack_update_row(scale, cx)),
                theme,
                scale,
            ),
            widgets::settings_card_rows([self.game_exe_names_row(scale, cx)], theme, scale),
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
                let dragged = DraggedRow::new("settings-game_exe_names", index, single_line(&name));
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
                            .child(single_line(&name)),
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
                        action::ADD,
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
                        |this, cx| this.add_list_draft(GameExeNames, cx),
                    )),
            );
        self.field_row(GameExeNames, Some(GAME_EXE_NAMES_LABEL), column, scale, cx)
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
        widgets::settings_card_rows(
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
        let toggle = widgets::settings_toggle(checked, theme, scale)
            .when(ready, |toggle| {
                widgets::settings_control_hover(toggle, false)
            })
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
                        if key == MapInfoEnabled && checked {
                            for field in super::MAP_THRESHOLDS {
                                let value = (field.value)(this.edits.pending.pending());
                                this.edits.set(field.key, PendingValue::Number(value));
                                this.edits.field_mut(field.key).reset(value.to_string(), cx);
                            }
                        }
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
        let label = value.map(|key| key.label());
        let debug_label = label.clone().unwrap_or_else(|| "(없음)".to_owned());
        let ready = !self.edits.is_saving()
            && (key != ToggleAnoints || self.edits.pending.pending().anoints.enabled)
            && (key != MapInfoRecall || self.edits.pending.pending().map_info.enabled)
            && (key != ToggleNotepad || self.edits.pending.pending().qol.notepad_enabled)
            && (key != ToggleAlarm || self.edits.pending.pending().qol.alarm_enabled);
        let control = widgets::settings_key(label.as_deref(), ready, theme, scale)
            .id(key.name())
            .debug_selector(move || format!("settings-{}-value:{debug_label}", key.name()))
            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
            .when(ready, |control| {
                control.on_click(cx.listener(move |this, click, window, cx| {
                    if is_left_click(click) && !this.any_composing(cx) {
                        this.record_hotkey(key, value, window, cx);
                    }
                }))
            });
        let control = div()
            .min_w_0()
            .debug_selector(move || format!("settings-{}", key.name()))
            .child(control);
        let label = if key == FastTravel {
            feature::FAST_TRAVEL
        } else {
            binding_label(key.name())
        };
        self.field_row(key, Some(label), control, scale, cx)
    }

    /// Open the key recording modal for `key`, showing `current` as its present key.
    pub fn record_hotkey(
        &mut self,
        key: SettingKey,
        current: Option<Hotkey>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_input_focus = None;
        self.edits.recording = Some(Recording {
            current: current.map(|key| key.label()),
            key,
            unsupported: false,
            conflict: None,
        });
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn recording_modal(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let recording = self.edits.recording.as_ref()?;
        let key = recording.key;
        let theme = cx.global::<Theme>();
        let optional = matches!(
            key,
            GuideHint
                | ZoneLayout
                | Universal
                | ToggleGuide
                | ToggleGuideSelect
                | ToggleSettings
                | MenuWidget
                | ToggleDebug
                | ToggleCheatSheet
                | ToggleNotepad
                | ToggleAlarm
                | ToggleAnoints
                | ToggleMapTracker
                | MapInfoRecall
                | FastTravel
                | CustomMacros
        );

        let title = if key == FastTravel {
            feature::FAST_TRAVEL
        } else {
            binding_label(key.name())
        };
        let esc_cancels = !allows_esc(key);
        let cancel = record_button(action::CANCEL, theme, scale)
            .gap(theme.px(5., scale))
            .when(esc_cancels, |button| {
                button.child(widgets::keycap_sm("Esc", theme, scale).text_color(theme::DIM_TEXT))
            });
        let actions = div()
            .flex()
            .justify_end()
            .gap(theme.px(6., scale))
            .when(optional && recording.current.is_some(), |row| {
                row.child(bind_edit_button(
                    record_button("단축키 해제", theme, scale),
                    format!("settings-{}-clear", key.name()),
                    true,
                    cx,
                    move |this, cx| {
                        this.edits.cancel_recording();
                        this.edits.set(key, PendingValue::Hotkey(None));
                        cx.notify();
                    },
                ))
            })
            .child(bind_edit_button(
                cancel,
                "settings-record-cancel".into(),
                true,
                cx,
                |this, cx| {
                    this.edits.cancel_recording();
                    cx.notify();
                },
            ));
        let current = match recording.current.as_deref() {
            Some(label) => record_keycap(label, theme, scale),
            None => record_keycap(status::NONE, theme, scale)
                .text_color(theme::DIM_TEXT)
                .font_weight(gpui::FontWeight::NORMAL),
        };
        let pressed = recording.conflict.as_ref().map(|(label, _)| label.as_str());
        let new_key = match pressed {
            Some(label) => record_keycap(label, theme, scale)
                .border_color(theme::DANGER_BORDER)
                .bg(theme::DANGER_BG)
                .text_color(theme::DANGER_TEXT),
            None => record_keycap("?", theme, scale)
                .border_dashed()
                .border_b(gpui::px(theme::BORDER_WIDTH * scale))
                .border_color(theme::ACCENT_BORDER)
                .bg(theme::ACCENT_BG)
                .text_color(theme::ACCENT_TEXT),
        };
        let slot = |caption: &'static str, cap: Div| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(theme.px(4., scale))
                .child(
                    div()
                        .text_size(theme.px(theme::TEXT_XS, scale))
                        .line_height(theme.px(12., scale))
                        .text_color(theme::DIM_TEXT)
                        .child(caption),
                )
                .child(cap)
        };
        let keys = div()
            .flex()
            .items_end()
            .justify_center()
            .gap(theme.px(10., scale))
            .child(slot("현재", current).debug_selector(|| "settings-recording-current".into()))
            .child(
                div()
                    .h(theme.px(RECORD_KEYCAP_HEIGHT, scale))
                    .flex()
                    .items_center()
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .text_color(theme::DIM_TEXT)
                    .child("→"),
            )
            .child(slot("새 키", new_key).debug_selector(|| "settings-recording-new".into()));
        let conflict = recording.conflict.as_ref().map(|(_, conflict)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap_x(theme.px(2., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
                .text_color(theme::SETTINGS_ERROR)
                .debug_selector({
                    let label = conflict.label;
                    move || format!("settings-recording-conflict:{label}")
                })
                .child(
                    div()
                        .px(theme.px(5., scale))
                        .rounded(theme.px(theme::RADIUS, scale))
                        .border(gpui::px(theme::BORDER_WIDTH * scale))
                        .border_color(theme::LINE_STRONG)
                        .bg(theme::FILL_STRONG)
                        .text_color(theme::TEXT)
                        .child(conflict.label),
                )
                .child(format!(
                    "{} 같은 키예요. 다른 키를 누르세요",
                    conflict.particle
                ))
        });
        let card = div()
            .occlude()
            .flex()
            .flex_col()
            .gap(theme.px(16., scale))
            .min_w(theme.px(240., scale))
            .max_w(theme.px(340., scale))
            .px(theme.px(24., scale))
            .py(theme.px(22., scale))
            .rounded(theme.px(theme::PANEL_RADIUS, scale))
            .bg(theme::SETTINGS_BACKGROUND)
            .border_1()
            .border_color(theme::SETTINGS_CONTROL_BORDER)
            .debug_selector(|| "settings-recording".into())
            .child(
                div().flex().justify_center().child(
                    div()
                        .px(theme.px(10., scale))
                        .py(theme.px(3., scale))
                        .rounded(theme.px(theme::RADIUS, scale))
                        .border(gpui::px(theme::BORDER_WIDTH * scale))
                        .border_color(theme::ACCENT_BORDER)
                        .bg(theme::ACCENT_BG)
                        .text_size(theme.px(theme::FONT_SIZE, scale))
                        .line_height(theme.px(20., scale))
                        .text_color(theme::ACCENT_TEXT)
                        .font_weight(gpui::FontWeight::BOLD)
                        .debug_selector(move || format!("settings-recording-title:{title}"))
                        .child(title),
                ),
            )
            .child(keys)
            .children(conflict)
            .when(recording.unsupported, |card| {
                card.child(
                    issue("지원하지 않는 키예요. 다른 키를 누르세요".into(), false)
                        .text_center()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .debug_selector(|| "settings-unsupported-key".into()),
                )
            })
            .when(!esc_cancels, |card| {
                card.child(
                    widgets::settings_secondary(theme, scale)
                        .text_center()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .line_height(theme.px(14., scale))
                        .debug_selector(|| "settings-recording-hint".into())
                        .child(cancel_hint(key)),
                )
            })
            .child(actions);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui::rgba(0x000000aa))
                        .id("record-backdrop")
                        .on_click(cx.listener(|this, event, _, cx| {
                            if is_left_click(event) {
                                this.edits.cancel_recording();
                                cx.notify();
                            }
                        })),
                )
                .child(card),
        )
    }
    fn number_row(&self, field: &'static NumberField, scale: f32, cx: &Context<Self>) -> Div {
        self.field_row(
            field.key,
            Some(field.label),
            self.number_control(field, true, scale, cx),
            scale,
            cx,
        )
    }
    pub(super) fn number_control(
        &self,
        field: &'static NumberField,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let key = field.key;
        let theme = cx.global::<Theme>();
        let value = (field.value)(self.edits.pending.pending());
        let input = self.edit_input(key).expect("숫자 입력 칸").read(cx);
        let ready = enabled && !self.edits.is_saving() && !input.is_composing();
        let button = |suffix, enabled, delta| {
            widgets::settings_stepper_button(delta > 0, enabled, theme, scale)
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
        widgets::settings_stepper(theme, scale)
            .child(button(
                "minus",
                ready && value > *field.range.start(),
                -field.step,
            ))
            .child(
                widgets::settings_stepper_value(theme, scale).child(if enabled {
                    self.text_field(key, None, scale, cx)
                } else {
                    div().child(value.to_string())
                }),
            )
            .child(button(
                "plus",
                ready && value < *field.range.end(),
                field.step,
            ))
    }

    pub(super) fn text_field(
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
                widgets::settings_field(theme, scale)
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
                            .left(widgets::settings_field_inset(theme, scale))
                            .right(widgets::settings_field_inset(theme, scale))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(theme::SETTINGS_PLACEHOLDER)
                            .child(placeholder),
                    )
                },
            )
    }

    pub(in crate::ui) fn field_row(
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
        let control = if matches!(
            key,
            FastTravelDestinations
                | CustomMacroCommands
                | GameExeNames
                | MapTrackerUntrackedMechanics
        ) {
            div()
                .flex()
                .flex_col()
                .gap(theme.px(4., scale))
                .children(
                    label.map(|label| self.setting_label(label, value_help(key), theme, scale)),
                )
                .child(control)
        } else {
            widgets::settings_single_row(theme, scale)
                .when(matches!(key, LayoutScale | HintScale), |row| {
                    row.flex_wrap()
                })
                .children(
                    label.map(|label| self.setting_label(label, value_help(key), theme, scale)),
                )
                .child(control.min_w_0())
        };
        widgets::settings_card_row(theme, scale)
            .justify_center()
            .gap(theme.px(3., scale))
            .child(control)
            .children(issues.map(field_issue))
    }
}

pub(super) fn edit_button(
    label: impl Into<SharedString>,
    id: String,
    enabled: bool,
    theme: &Theme,
    scale: f32,
    cx: &Context<SettingsWindow>,
    click: impl Fn(&mut SettingsWindow, &mut Context<SettingsWindow>) + 'static,
) -> gpui::Stateful<Div> {
    bind_edit_button(
        widgets::settings_control(label, button_kind(enabled, false), theme, scale),
        id,
        enabled,
        cx,
        click,
    )
}

const RECORD_KEYCAP_HEIGHT: f32 = 28.;

/// A large keycap for the key recording modal.
fn record_keycap(label: &str, theme: &Theme, scale: f32) -> Div {
    widgets::keycap(label.to_owned(), theme, scale)
        .h(theme.px(RECORD_KEYCAP_HEIGHT, scale))
        .min_w(theme.px(36., scale))
        .px(theme.px(7., scale))
        .text_size(theme.px(theme::TEXT_MD, scale))
        .line_height(theme.px(16., scale))
        .whitespace_nowrap()
}

/// A compact button for the key recording modal.
fn record_button(label: &'static str, theme: &Theme, scale: f32) -> Div {
    widgets::settings_control(label, button_kind(true, false), theme, scale)
        .h(theme.px(22., scale))
        .px(theme.px(8., scale))
        .text_size(theme.px(theme::TEXT_MD, scale))
}

pub(super) fn bind_edit_button(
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
        LookaheadSteps => {
            "지역에 들어오면 현재 단계부터 다음 몇 페이지까지 확인해 완료 조건에 맞는 단계로 자동 이동합니다."
        }
        GuideDir => {
            "경로를 비워 두고 ‘폴더 열기’로 연 기본 폴더에 act-1.toml만 넣으면 1막만 바뀌고 나머지 막은 데이터 팩에서 읽습니다. 경로를 직접 지정하면 해당 폴더만 읽고 빠진 막은 채우지 않습니다."
        }
        Tolerance => "보정 이미지와 비교할 때 허용할 화면 오차입니다.",
        CopyWaitMs => "아이템 정보를 복사한 뒤 클립보드를 읽기까지 기다리는 시간입니다.",
        PasteDelayMs => "검색 문자열을 붙여넣을 때 다음 입력 전까지 기다리는 시간입니다.",
        WheelThrottleMs => "연달아 돌린 휠을 새 붙여넣기로 처리하는 최소 간격입니다.",
        GuideHintHoldMs => {
            "그림 힌트와 지역 배치도가 열릴 때까지 키를 누르는 시간입니다 (1~60000ms). 다음 누름부터 적용됩니다."
        }
        ZoneLayout => {
            "그림 힌트와 같은 키를 지정하면 함께 표시합니다. 해제하면 단축키로 열리지 않습니다."
        }
        MenuWidget => {
            "비워 두면 ESC를 길게 눌러 엽니다. 키를 정하면 ESC 길게 누르기는 쓰지 않습니다."
        }
        OmniLongPressMs => "Omni 키나 채팅 매크로 키를 길게 눌렀다고 판단하는 시간입니다.",
        ForceRedraw => {
            "입력, 로그 이벤트를 묶지 않고 하나씩 처리해 중간 화면을 확인합니다 (디버그용)."
        }
        FastTravelDestinations => {
            "짧게 누르면 /hideout, 길게 누르면 이 순서의 메뉴. PoE2는 guild만 사용"
        }
        MapInfoRecall => {
            "마지막으로 Omni 키로 확인한 지도의 정보를 다시 보여 줍니다. 맵 안에서 위험 모드를 다시 볼 때 씁니다."
        }
        MapTrackerUntrackedMechanics => {
            "끈 콘텐츠는 맵 기록과 복귀 리마인더에 남기지 않습니다. 이미 기록한 판은 그대로 둡니다."
        }
        CustomMacroCommands => "첫 명령은 짧게 누름, 나머지는 길게 누름 메뉴. 최대 9개",
        LongPressMs => "이전 / 다음 단계 단축키를 길게 눌렀다고 판단하는 시간입니다.",
        _ => return None,
    })
}

pub(super) fn field_issue(error: &FieldError) -> Div {
    let key = error.key.expect("칸 오류에 키가 없습니다");
    issue(error.message.as_str().into(), error.warning).debug_selector(|| {
        if error.warning {
            format!("settings-{}-warning", key.name())
        } else {
            format!("settings-{}-error:{}", key.name(), error.message)
        }
    })
}
