use crate::ui::settings_window::{ButtonPress, context_menu::MenuTarget};
use crate::ui::widgets::Pressable as _;
use exile_core::settings::{
    Feature, FieldError, Hotkey, HotkeyTarget, PICTURE_SCALE_RANGE, PICTURE_SCALE_STEP, SettingKey,
    SettingKey::*, VENDOR_ALERT_MAX_LEVEL_RANGE, VendorAlert as VendorAlertMode, binding_label,
};
use gpui::{Context, Div, MouseButton, MouseDownEvent, SharedString, div, prelude::*};

use super::{
    super::{SettingsSection, SettingsWindow, section_icon::section_icon},
    CAPTURE_TOLERANCE, CLIENT_PATHS, DEBUG_FLAGS, GAME_EXE_NAMES_LABEL, GUIDE_HOTKEYS, GUIDE_PATH,
    LOOKAHEAD, NumberField, SAVE_FAILED_CAPTURE_LABEL, SettingHint, TIMINGS, button_kind, issue,
    reorder::{self, DraggedRow},
    state::Recording,
};
use crate::copy::{action, feature, status};
use crate::ui::{
    hotkey_record::{allows_esc, cancel_hint},
    pending_settings::PendingValue,
    theme::{self, Theme},
    widgets::{self, Disable, single_line},
};

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn reset_hotkeys_row(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let can_reset = !self.is_applying(cx) && self.edits.can_restore_hotkey_defaults();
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
    /// 한 키를 누르는 동안 함께 볼 창. 켜 둔 기능의 창만 칩으로 보인다.
    pub(in crate::ui::settings_window) fn hold_view_card(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let ready = !self.is_applying(cx);
        let chips: Vec<_> = [
            (
                HoldViewGuideHint,
                feature::GUIDE_HINT,
                SettingsSection::Guide,
            ),
            (
                HoldViewZoneLayout,
                feature::ZONE_LAYOUT,
                SettingsSection::Guide,
            ),
            (HoldViewFadedGuide, "숨은 가이드", SettingsSection::Guide),
            (HoldViewNotepad, feature::STICKY_NOTE, SettingsSection::Memo),
            (HoldViewAlarm, feature::ALARM, SettingsSection::Alarm),
            (HoldViewMapInfo, feature::MAP_INFO, SettingsSection::MapInfo),
            (
                HoldViewMapTracker,
                feature::MAP_TRACKER,
                SettingsSection::MapTracker,
            ),
        ]
        .into_iter()
        .filter(|&(.., section)| !self.feature_is_off(section))
        .map(|(key, label, section)| {
            let checked = key.flag(self.edits.pending.pending());
            Self::bind_button(
                widgets::filter_chip("", widgets::ChipState::on(checked), ready, theme, scale)
                    .gap(theme.px(5., scale))
                    .child(section_icon(section, theme.px(14., scale)))
                    .child(label)
                    .debug_selector(move || format!("settings-hold-view-{}:{checked}", key.name())),
                (gpui::ElementId::from(key.section()), key.name()),
                ready,
                ButtonPress::Edit,
                cx,
                move |this, cx| {
                    this.edits.set(key, PendingValue::Bool(!checked));
                    cx.notify();
                },
            )
            .when_some(value_help(key), |chip, help| {
                chip.tooltip(move |_, cx| cx.new(|_| SettingHint(help)).into())
            })
        })
        .collect();
        widgets::settings_card(theme, scale)
            .flex_shrink_0()
            .gap(theme.px(6., scale))
            .px(theme.px(12., scale))
            .pt(theme.px(4., scale))
            .pb(theme.px(10., scale))
            .rounded(theme::radius(scale))
            .bg(theme::SETTINGS_CONTROL)
            .child(
                self.key_row(GuideHint, scale, cx)
                    .text_color(theme::BONE)
                    .font_weight(gpui::FontWeight::SEMIBOLD),
            )
            .children((!chips.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.px(6., scale))
                    .children(chips)
            }))
            .debug_selector(|| "settings-hold-view-card".into())
    }

    /// `마지막 맵 다시 보기`의 한 줄. 여는 방식은 그 키에만 쓰이므로 키를 정한 뒤에 나온다.
    pub(super) fn map_recall_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let hold = settings.map_info.recall_hold;
        let ready = !self.is_applying(cx);
        let mode = settings.hotkeys.map_info_recall.is_some().then(|| {
            widgets::joined_group(scale).children([(true, "Hold"), (false, "Toggle")].map(
                |(value, label)| {
                    let id = format!("settings-recall-{}", label.to_lowercase());
                    let selected = hold == value;
                    let selector = format!("{id}:{selected}");
                    Self::bind_button(
                        widgets::joined_cell(label, selected, value, theme, scale)
                            .debug_selector(move || selector),
                        SharedString::from(id),
                        ready,
                        ButtonPress::Edit,
                        cx,
                        move |this, cx| {
                            this.edits.set(MapInfoRecallHold, PendingValue::Bool(value));
                            cx.notify();
                        },
                    )
                },
            ))
        });
        self.labeled_key_row(MapInfoRecall, "단축키", mode, scale, cx)
    }

    fn step_vendor_alert_level(&mut self, delta: i8, cx: &mut Context<Self>) {
        let settings = self.edits.pending.pending();
        if settings.vendor_alert == VendorAlertMode::Off || self.is_applying(cx) {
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
        let ready = !self.is_applying(cx);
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
                Self::bind_button(
                    widgets::settings_control(label, kind, theme, scale)
                        .debug_selector(move || id.into()),
                    id,
                    ready,
                    ButtonPress::Action,
                    cx,
                    move |this, cx| {
                        this.edits
                            .set(SettingKey::VendorAlert, PendingValue::VendorMode(choice));
                        cx.notify();
                    },
                )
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
                        widgets::number_stepper(step(
                                -1,
                                enabled && level > *VENDOR_ALERT_MAX_LEVEL_RANGE.start(),
                                "settings-vendor-alert-level-minus",
                            ),widgets::settings_stepper_value(theme, scale)
                                    .when(!enabled, |value| {
                                        value.text_color(theme::SETTINGS_DISABLED_TEXT)
                                    })
                                    .debug_selector(move || {
                                        format!("settings-vendor-alert-level:{level}")
                                    })
                                    .child(level.to_string()),step(
                                1,
                                enabled && level < *VENDOR_ALERT_MAX_LEVEL_RANGE.end(),
                                "settings-vendor-alert-level-plus",
                            ), scale),
                    ).disabled(!enabled),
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
                    if !this.is_applying(cx) {
                        this.edits.set(key, PendingValue::Number(*value));
                        cx.notify();
                    }
                }),
            );
            self.field_row(key, Some(key.label(self.game())), control, scale, cx)
        })
    }

    pub(super) fn hotkey_rows(
        &self,
        fields: &'static [SettingKey],
        scale: f32,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Div> {
        fields
            .iter()
            .filter(move |&&key| self.poe1 || key != GamePassiveTree)
            .map(move |&key| self.key_row(key, scale, cx))
    }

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
        let grip = reorder::grip(dragged, !self.is_applying(cx), false, theme, scale);
        reorder::drop_target(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(theme.px(4., scale))
                .child(grip)
                .child(row)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.open_menu(
                            MenuTarget::ListRow { key, index },
                            event.position,
                            window,
                            cx,
                        );
                    }),
                ),
            group,
            index,
            true,
            scale,
            cx,
            move |this, from, to, _, cx| {
                if this.is_applying(cx) {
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
        DEBUG_FLAGS.into_iter().map(move |(key,label)| {
            let row = self.toggle_row(key, label, scale, cx);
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
            widgets::settings_section(
                "게임 파일",
                CLIENT_PATHS
                    .iter()
                    .map(|&(key, label, placeholder)| {
                        self.path_row(key, label, placeholder, scale, cx)
                    })
                    .chain([self.game_exe_names_row(scale, cx)]),
                theme,
                scale,
            ),
            widgets::settings_section(
                "업데이트",
                [self.datapack_auto_restart_row(scale, cx)]
                    .into_iter()
                    .chain(self.app_update_row(scale, cx))
                    .chain(self.datapack_update_row(scale, cx)),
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
        let can_add = !self.is_applying(cx) && !input.text().trim().is_empty();
        let column = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(theme.px(3., scale))
            .children(names.iter().enumerate().map(|(index, name)| {
                let prefix = format!("settings-game_exe_names-{index}");
                let dragged = DraggedRow::new("settings-game_exe_names", index, single_line(name));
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
                            .child(single_line(name)),
                    );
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
            self.toggle_row(SaveFailedCaptures, SAVE_FAILED_CAPTURE_LABEL, scale, cx),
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

    /// 기능 화면의 본문. 기능을 끄면 제목 줄 아래 전체가 한 번 흐려지고 눌리지 않는다.
    pub(in crate::ui::settings_window) fn feature_page(
        &self,
        section: SettingsSection,
        groups: impl IntoIterator<Item = Div>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        div().flex().flex_col().child(
            widgets::settings_groups(groups, theme, scale)
                .flex_grow(1.)
                .disabled(self.feature_is_off(section)),
        )
    }

    pub(in crate::ui::settings_window) fn toggle_row(
        &self,
        key: SettingKey,
        label: &'static str,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        self.toggle_row_enabled(key, label, true, scale, cx)
    }

    pub(in crate::ui::settings_window) fn toggle_row_enabled(
        &self,
        key: SettingKey,
        label: &'static str,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let toggle = self.switch(key, enabled, scale, cx);
        self.field_row(key, Some(label), div().flex().child(toggle), scale, cx)
            .when(!enabled || self.is_applying(cx), |row| {
                div().flex_shrink_0().child(row.disabled(true))
            })
    }

    /// 켜고 끄는 스위치만. 기능의 주 스위치는 화면 제목 줄 오른쪽 끝에 이름 없이 놓인다.
    pub(in crate::ui::settings_window) fn switch(
        &self,
        key: SettingKey,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let ready = enabled && !self.is_applying(cx);
        let checked = key.flag(self.edits.pending.pending());
        Self::bind_button(
            widgets::settings_toggle(checked, theme, scale)
                .when(ready, |toggle| {
                    widgets::settings_control_hover(toggle, false)
                })
                .debug_selector(move || {
                    if key.name() == "enabled" {
                        format!("settings-{}-enabled", key.section())
                    } else {
                        format!("settings-{}", key.name())
                    }
                }),
            (gpui::ElementId::from(key.section()), key.name()),
            ready,
            ButtonPress::Action,
            cx,
            move |this, cx| {
                if key == RuneNinjaEnabled && checked {
                    this.edits.reset_rune_display(cx);
                }
                if key == StashNinjaEnabled && checked {
                    this.edits.reset_stash_display(cx);
                }
                if key == MapInfoEnabled && checked {
                    for field in super::MAP_THRESHOLDS {
                        this.edits.reset_number(field.key, cx);
                    }
                }
                this.edits.set(key, PendingValue::Bool(!checked));
                if key == NotepadEnabled && checked {
                    this.qol.update(cx, |model, cx| {
                        if model.dismiss_quick_note() {
                            cx.notify();
                        }
                    });
                }
                cx.notify();
            },
        )
    }

    /// 기능 화면에서 그 기능 자체를 여는 키. 이름 대신 `단축키`라고 적는다.
    pub(in crate::ui::settings_window) fn feature_key_row(
        &self,
        key: SettingKey,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        self.labeled_key_row(key, "단축키", None, scale, cx)
    }

    pub(in crate::ui::settings_window) fn key_row(
        &self,
        key: SettingKey,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let lead = (key == GuideHint).then(|| {
            widgets::settings_secondary("Hold", cx.global::<Theme>(), scale)
                .font_weight(gpui::FontWeight::NORMAL)
        });
        self.labeled_key_row(key, binding_label(key.name(), self.game()), lead, scale, cx)
    }

    fn labeled_key_row(
        &self,
        key: SettingKey,
        label: &'static str,
        lead: Option<Div>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let value = key.hotkey(self.edits.pending.pending());
        let shown = value.map(|key| key.label());
        let debug_label = shown.clone().unwrap_or_else(|| "(없음)".to_owned());
        let ready = !self.is_applying(cx)
            && if matches!(key, ToggleNotepad | QuickNote) {
                self.feature_on(Feature::Notepad)
            } else if key == ToggleAlarm {
                self.feature_on(Feature::Alarm)
            } else {
                !self.feature_is_off(super::apply::key_section(key))
            };
        let control = widgets::settings_key(shown.as_deref(), theme, scale)
            .debug_selector(move || format!("settings-{}-value:{debug_label}", key.name()))
            .pressable(
                key.name(),
                ready,
                cx.listener(move |this, _, window, cx| {
                    this.record_hotkey(HotkeyTarget::Setting(key), value, window, cx);
                }),
            );
        let control = div()
            .min_w_0()
            .debug_selector(move || format!("settings-{}", key.name()))
            .child(control);
        let control = div()
            .flex()
            .items_center()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .children(lead)
            .child(control);
        let note = self.game_key_note(key, scale, cx);
        self.field_row_with_message(key, Some(label), control, note, scale, cx)
            .when(!ready, |row| {
                div().flex_shrink_0().child(row.disabled(true))
            })
    }

    pub(super) fn chat_group_key_control(
        &self,
        index: usize,
        ready: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let value = self
            .edits
            .pending
            .pending()
            .chat_macros
            .groups
            .get(index)
            .and_then(|group| group.key);
        let label = value.map(|key| key.label());
        let debug_label = label.clone().unwrap_or_else(|| "(없음)".to_owned());
        let id = SharedString::from(format!("chat-group-key-{index}"));
        let control = widgets::settings_key(label.as_deref(), theme, scale)
            .debug_selector(move || format!("settings-chat-group-{index}-key-value:{debug_label}"))
            .pressable(
                id,
                ready,
                cx.listener(move |this, _, window, cx| {
                    this.record_hotkey(HotkeyTarget::ChatGroup(index), value, window, cx);
                }),
            );
        div()
            .min_w_0()
            .debug_selector(move || format!("settings-chat-group-{index}-key"))
            .child(control)
    }

    pub(super) fn chat_group_key_row(&self, index: usize, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let group = &settings.chat_macros.groups[index];
        let ready = !self.is_applying(cx) && self.feature_on(Feature::ChatMacros);
        let title = if group.name.trim().is_empty() {
            feature::CHAT_GROUPS[index].to_owned()
        } else {
            group.name.trim().to_owned()
        };
        let row = widgets::settings_single_row(theme, scale)
            .child(div().min_w_0().child(title))
            .child(self.chat_group_key_control(index, ready, scale, cx));
        widgets::settings_card_row(theme, scale)
            .justify_center()
            .gap(theme.px(3., scale))
            .child(row)
            .children(self.chat_group_game_key_note(index, group.key, scale, cx))
            .when(!ready, |row| {
                div().flex_shrink_0().child(row.disabled(true))
            })
    }

    pub fn record_hotkey(
        &mut self,
        target: HotkeyTarget,
        current: Option<Hotkey>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.edits.recording = Some(Recording {
            current: current.map(|key| key.label()),
            target,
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
        let target = recording.target;
        let theme = cx.global::<Theme>();
        let optional = match target {
            HotkeyTarget::ChatGroup(_) => true,
            HotkeyTarget::Setting(key) => matches!(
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
                    | QuickNote
                    | ToggleAlarm
                    | ToggleAnoints
                    | ToggleMapTracker
                    | MapInfoRecall
                    | PortalReminder
            ),
        };
        let title: SharedString = match target {
            HotkeyTarget::Setting(key) => binding_label(key.name(), self.game()).into(),
            HotkeyTarget::ChatGroup(index) => {
                let settings = self.edits.pending.pending();
                if let Some(group) = settings.chat_macros.groups.get(index)
                    && !group.name.trim().is_empty()
                {
                    group.name.trim().to_owned().into()
                } else {
                    feature::CHAT_GROUPS[index].into()
                }
            }
        };
        let esc_cancels = !matches!(target, HotkeyTarget::Setting(key) if allows_esc(key));
        let cancel = record_button(action::CANCEL, theme, scale).when(esc_cancels, |button| {
            widgets::with_esc_keycap(button, theme, scale)
        });
        let clear_id = match target {
            HotkeyTarget::Setting(key) => format!("settings-{}-clear", key.name()),
            HotkeyTarget::ChatGroup(index) => format!("settings-chat-group-{index}-clear"),
        };
        let actions = div()
            .flex()
            .justify_end()
            .gap(theme.px(6., scale))
            .when(optional && recording.current.is_some(), |row| {
                row.child(bind_edit_button(
                    record_button("단축키 해제", theme, scale),
                    clear_id,
                    true,
                    cx,
                    move |this, cx| {
                        this.edits.cancel_recording();
                        match target {
                            HotkeyTarget::Setting(key) => {
                                this.edits.set(key, PendingValue::Hotkey(None));
                            }
                            HotkeyTarget::ChatGroup(index) => {
                                this.edits.edit_chat_groups(|groups| {
                                    if let Some(group) = groups.get_mut(index) {
                                        group.key = None;
                                    }
                                });
                            }
                        }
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
                .border_b(theme::border_width(scale))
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
                    let label = conflict.label.clone();
                    move || format!("settings-recording-conflict:{label}")
                })
                .child(
                    div()
                        .px(theme.px(5., scale))
                        .rounded(theme::radius(scale))
                        .border(theme::border_width(scale))
                        .border_color(theme::LINE_STRONG)
                        .bg(theme::FILL_STRONG)
                        .text_color(theme::TEXT)
                        .child(conflict.label.clone()),
                )
                .child(format!(
                    "{} 같은 키입니다. 다른 키를 누르세요",
                    conflict.particle
                ))
        });
        let card = widgets::modal_card(scale)
            .gap(theme.px(16., scale))
            .min_w(theme.px(240., scale))
            .max_w(theme.px(340., scale))
            .px(theme.px(24., scale))
            .py(theme.px(22., scale))
            .debug_selector(|| "settings-recording".into())
            .child(
                div().flex().justify_center().child(
                    div()
                        .px(theme.px(10., scale))
                        .py(theme.px(3., scale))
                        .rounded(theme::radius(scale))
                        .border(theme::border_width(scale))
                        .border_color(theme::ACCENT_BORDER)
                        .bg(theme::ACCENT_BG)
                        .text_size(theme.px(theme::FONT_SIZE, scale))
                        .line_height(theme.px(20., scale))
                        .text_color(theme::ACCENT_TEXT)
                        .font_weight(gpui::FontWeight::BOLD)
                        .debug_selector({
                            let title = title.clone();
                            move || format!("settings-recording-title:{title}")
                        })
                        .child(title),
                ),
            )
            .child(keys)
            .children(conflict)
            .when(recording.unsupported, |card| {
                card.child(
                    issue("지원하지 않는 키입니다. 다른 키를 누르세요".into(), false)
                        .text_center()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .debug_selector(|| "settings-unsupported-key".into()),
                )
            })
            .when(!esc_cancels, |card| {
                let hint = match target {
                    HotkeyTarget::Setting(key) => cancel_hint(key),
                    HotkeyTarget::ChatGroup(_) => "",
                };
                card.child(
                    widgets::settings_secondary(hint, theme, scale)
                        .text_center()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .line_height(theme.px(14., scale))
                        .debug_selector(|| "settings-recording-hint".into()),
                )
            })
            .child(actions);
        Some(widgets::modal_frame(
            card,
            "record-backdrop",
            cx.listener(|this, _, _, cx| {
                this.edits.cancel_recording();
                cx.notify();
            }),
        ))
    }
    pub(super) fn number_row(
        &self,
        field: &'static NumberField,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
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
        let value = field.key.number(self.edits.pending.pending());
        let ready = enabled && !self.is_applying(cx);
        let button = |suffix, enabled, delta| {
            Self::bind_button(
                widgets::settings_stepper_button(delta > 0, enabled, theme, scale).debug_selector(
                    move || {
                        let state = if enabled { "" } else { "-disabled" };
                        format!("settings-{}-{suffix}{state}", key.name())
                    },
                ),
                (key.name(), u32::from(delta > 0)),
                enabled,
                ButtonPress::Action,
                cx,
                move |this, cx| {
                    let value = field
                        .key
                        .number(this.edits.pending.pending())
                        .saturating_add_signed(delta)
                        .clamp(*field.range.start(), *field.range.end());
                    this.edits.set(key, PendingValue::Number(value));
                    this.edits.field_mut(key).reset(value.to_string(), cx);
                    cx.notify();
                },
            )
        };
        widgets::number_stepper(
            button("minus", ready && value > *field.range.start(), -field.step),
            widgets::settings_stepper_value(theme, scale).child(if enabled {
                self.text_field(key, None, scale, cx)
            } else {
                div().child(value.to_string())
            }),
            button("plus", ready && value < *field.range.end(), field.step),
            scale,
        )
    }

    pub(super) fn text_field(
        &self,
        key: SettingKey,
        placeholder: Option<&'static str>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let input = self.edit_input(key).expect("편집 입력 칸");
        let text = input.read(cx).text();
        let theme = cx.global::<Theme>();
        let selector = key.name();
        let field = div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .debug_selector(move || format!("settings-{selector}"));
        if self.is_applying(cx) {
            return field.child(widgets::read_only_field(
                SharedString::from(text),
                theme,
                scale,
            ));
        }
        field.child(
            widgets::input_with_placeholder(
                input.clone(),
                placeholder.filter(|_| text.is_empty()),
                theme,
                scale,
            )
            .when(key != GameExeNames, |field| {
                field.debug_selector(|| format!("settings-{selector}-value:{text}"))
            }),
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
        self.field_row_with_message(key, label, control, None, scale, cx)
    }

    pub(super) fn field_row_with_message(
        &self,
        key: SettingKey,
        label: Option<&'static str>,
        control: Div,
        extra: Option<gpui::Stateful<Div>>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let message = self
            .edits
            .visible_errors()
            .find(|error| error.key == Some(key))
            .map(|error| field_issue(error, theme, scale))
            .or(extra);
        let control = if matches!(
            key,
            GameExeNames
                | MapTrackerUntrackedMechanics
                | PricesLeague
                | PricesLeaguePoe1
                | RuneNinjaAutocorrect
        ) {
            let has_header = label.is_some() || message.is_some();
            div()
                .flex()
                .flex_col()
                .gap(theme.px(4., scale))
                .when(has_header, |column| {
                    column.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(theme.px(8., scale))
                            .min_w_0()
                            .children(label.map(|label| {
                                self.setting_label(label, value_help(key), theme, scale)
                                    .flex_shrink_0()
                            }))
                            .children(message),
                    )
                })
                .child(control)
        } else {
            // 한 화면에 이름이 같은 줄이 있어도 툴팁이 섞이지 않게 설정 키로 id를 나눈다.
            let lead = div()
                .id(SharedString::from(format!("settings-row-{}", key.name())))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(theme.px(8., scale))
                .children(
                    label.map(|label| self.setting_label(label, value_help(key), theme, scale)),
                )
                .children(message);
            widgets::settings_single_row(theme, scale)
                .when(matches!(key, LayoutScale | HintScale), |row| {
                    row.flex_wrap()
                })
                .child(lead)
                .child(control.min_w_0())
        };
        widgets::settings_card_row(theme, scale)
            .justify_center()
            .gap(theme.px(3., scale))
            .child(control)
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

fn record_keycap(label: &str, theme: &Theme, scale: f32) -> Div {
    widgets::keycap(label.to_owned(), theme, scale)
        .h(theme.px(RECORD_KEYCAP_HEIGHT, scale))
        .min_w(theme.px(36., scale))
        .px(theme.px(7., scale))
        .text_size(theme.px(theme::TEXT_MD, scale))
        .line_height(theme.px(16., scale))
        .whitespace_nowrap()
}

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
    let element_id = SharedString::from(id.clone());
    SettingsWindow::bind_button(
        base.debug_selector(move || id),
        element_id,
        enabled,
        ButtonPress::Edit,
        cx,
        click,
    )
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
        PasteDelayMs => "정규식을 붙여넣을 때 다음 입력 전까지 기다리는 시간입니다.",
        WheelThrottleMs => "연달아 돌린 휠을 새 붙여넣기로 처리하는 최소 간격입니다.",
        GuideHintHoldMs => {
            "모아 보기와 지역 배치도가 열릴 때까지 키를 누르는 시간입니다 (1~60000ms). 다음 누름부터 적용됩니다."
        }
        GuideHint => {
            "누르는 동안 ‘설정 > 일반’에서 고른 창을 보여 줍니다. 짧게 누르거나 보일 것이 없으면 키를 게임에 넘깁니다."
        }
        HoldViewGuideHint => "현재 단계의 그림 힌트를 보여 줍니다.",
        HoldViewZoneLayout => "현재 지역의 배치도와 미궁 배치를 보여 줍니다.",
        HoldViewFadedGuide => "자동으로 숨은 액트 가이드를 다시 보여 줍니다.",
        HoldViewNotepad => "숨긴 스티커 메모를 누르는 동안만 보여 줍니다.",
        HoldViewAlarm => "진행 중인 알람이 있을 때 보여 줍니다.",
        HoldViewMapInfo => {
            "맵과 은신처에서, 마지막으로 만능 키로 확인한 지도의 정보를 보여 줍니다."
        }
        HoldViewMapTracker => "맵과 은신처에서, 기록한 맵이 있을 때 보여 줍니다.",
        ZoneLayout => {
            "별도 단축키로 지역 배치도와 미궁 배치를 엽니다. 비워 두면 모아 보기에서만 엽니다."
        }
        GamePassiveTree => {
            "게임에 연결할 때 게임 설정 파일에서 패시브 트리 키를 읽어 씁니다. 읽지 못할 때만 이 키를 씁니다."
        }
        MenuWidget => {
            "비워 두면 Esc를 길게 눌러 엽니다. 키를 정하면 Esc 길게 누르기는 쓰지 않습니다."
        }
        OmniLongPressMs => "만능 키나 채팅 명령 키를 길게 눌렀다고 판단하는 시간입니다.",
        ForceRedraw => {
            "입력, 로그 이벤트를 묶지 않고 하나씩 처리해 중간 화면을 확인합니다 (디버그용)."
        }
        MapInfoRecall => {
            "마지막으로 만능 키로 확인한 지도의 정보를 다시 보여 줍니다. 맵 안에서 위험 모드를 다시 볼 때 씁니다."
        }
        MapTrackerUntrackedMechanics => {
            "끈 콘텐츠는 맵 기록과 포털 리마인더에 남기지 않습니다. 이미 기록한 판은 그대로 둡니다."
        }
        PortalReminder => {
            "맵 안에서 이 키를 누르면 감지한 리그 콘텐츠를 알려 줍니다. 비워 두면 게임 설정의 포털 주문서 키를 씁니다. 키는 게임에도 그대로 전달됩니다."
        }
        LongPressMs => "이전 / 다음 단계 단축키를 길게 눌렀다고 판단하는 시간입니다.",
        GuidePrev => "길게 누르면 가이드 처음으로 돌아갑니다.",
        GuideNext => "길게 누르면 현재 페이지 뒤에서 현재 구역과 일치하는 첫 단계로 이동합니다.",
        LayoutScale | HintScale => "1080p 기준 원본 대비 비율이며 공간이 좁으면 더 작아집니다.",
        RuneNinjaTroubleshoot => "켜고 Alt + 만능 키를 길게 누르면 인식 결과를 확인할 수 있습니다.",
        ToggleNotepad => "탭을 게임 위에 고정하거나 해제합니다.",
        QuickNote => "게임 안에서 한 줄을 바로 적습니다. 적는 동안 글쇠는 게임에 가지 않습니다.",
        PricesLeague => "룬형성 시세와 보관함 시세가 함께 씁니다.",
        PricesControllerMode => {
            "게임을 컨트롤러 화면으로 할 때 켭니다. 룬형성 시세와 보관함 시세가 함께 씁니다."
        }
        PricesLeaguePoe1
        | VendorAlert
        | VendorAlertMaxLevel
        | RuneNinjaEnabled
        | RuneNinjaHoldCtrl
        | RuneNinjaOcrLanguage
        | RuneNinjaFontSize
        | RuneNinjaColorHigh
        | RuneNinjaColorStack
        | RuneNinjaColorUnknown
        | RuneNinjaAutocorrect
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
        | StashNinjaOpenAbyssTab
        | GameDir
        | LogFile
        | DatapackDir
        | GameExeNames
        | Omni
        | Universal
        | ToggleGuide
        | ToggleGuideSelect
        | ToggleSettings
        | ToggleDebug
        | ToggleCheatSheet
        | ToggleAnoints
        | ToggleAlarm
        | ToggleMapTracker
        | ChatMacroGroups
        | GuideEnabled
        | ChatMacrosEnabled
        | MapInfoEnabled
        | MapInfoMinQuantity
        | MapInfoMinRarity
        | MapInfoMinPackSize
        | MapInfoRecallHold
        | MapTrackerEnabled
        | MapTrackerHideWhenPaused
        | MapTrackerTrackSideAreas
        | MapEventHideout
        | MapEventHideoutT1
        | MapEventHideoutT2
        | MapEventHideoutT3
        | MapEventInfamous
        | MapEventGraftblood
        | NotepadEnabled
        | AlarmEnabled
        | AnointsEnabled
        | CheatSheetsEnabled
        | CheatSheetsEssenceTooltip
        | Panel
        | SaveFailedCaptures => return None,
    })
}

pub(super) fn field_issue(error: &FieldError, theme: &Theme, scale: f32) -> gpui::Stateful<Div> {
    let key = error.key.expect("칸 오류에 키가 없습니다");
    let level = if error.warning {
        crate::session::NoticeLevel::Warning
    } else {
        crate::session::NoticeLevel::Error
    };
    let selector = if error.warning {
        format!("settings-{}-warning", key.name())
    } else {
        format!("settings-{}-error:{}", key.name(), error.message)
    };
    widgets::settings_field_message(
        SharedString::from(format!("settings-field-issue-{}", key.name())),
        level,
        error.message.clone(),
        theme,
        scale,
    )
    .debug_selector(move || selector.clone())
}
