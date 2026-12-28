use crate::ui::settings_window::finder_routes::shown_in_game;
use crate::ui::settings_window::{ButtonPress, page_hold::PageHold, undo::TextList};
use crate::ui::widgets::Pressable as _;
use exile_core::game::Game;
use exile_core::settings::{
    Feature, FieldError, HotkeyTarget, PICTURE_SCALE_RANGE, PICTURE_SCALE_STEP, SettingKey,
    SettingKey::*, VENDOR_ALERT_MAX_LEVEL_RANGE, VendorAlert as VendorAlertMode, binding_label,
};
use gpui::{Context, Div, SharedString, Stateful, div, prelude::*};

use super::{
    super::{SettingsSection, SettingsWindow},
    CAPTURE_TOLERANCE, CLIENT_PATHS, DEBUG_FLAGS, GAME_EXE_NAMES_LABEL, GUIDE_HOTKEYS, GUIDE_PATH,
    LOOKAHEAD, NumberField, PACK_PATH, SAVE_FAILED_CAPTURE_LABEL, TIMINGS, button_kind,
    chat_group_title,
    reorder::{self, DraggedRow},
    state::{ListDraft, Recording, RefusedKey},
    with_help,
};
use crate::copy::{action, feature, hotkey, status};
use crate::session::NoticeLevel;
use crate::ui::{
    hotkey_record::cancel_hint,
    pending_settings::PendingValue,
    theme::{self, Theme},
    widgets::{self, Disable, single_line},
};

pub(super) enum KeyBox {
    /// 설정 이름과 안내를 포함한 줄 전체가 단추다.
    Row(gpui::AnyElement),
    /// 채팅 묶음 이름 입력칸 옆에 놓는다.
    Inline,
    /// 정규식 목록의 머리글이 폭을 정한다.
    Narrow,
}

struct KeyTooltip(String);

impl Render for KeyTooltip {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        widgets::panel(theme, scale)
            .font(theme.font())
            .debug_selector(|| "settings-key-tooltip".into())
            .child(widgets::key_combo(&self.0, theme, scale))
    }
}

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn reset_hotkeys_row(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let can_reset = !self.is_applying(cx) && self.edits.can_restore_hotkey_defaults();
        div().flex().justify_end().child(self.page_hold_button(
            PageHold::Hotkeys,
            "모든 단축키를 기본값으로 복원",
            "settings-hotkeys-reset",
            can_reset,
            scale,
            cx,
        ))
    }

    pub(in crate::ui::settings_window) fn restore_default_hotkeys(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if !self.is_applying(cx) && self.edits.restore_hotkey_defaults() {
            cx.notify();
        }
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
                widgets::filter_chip_content(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(5., scale))
                        .child(widgets::section_icon(section, theme.px(14., scale)))
                        .child(label),
                    widgets::ChipState::on(checked),
                    ready,
                    widgets::Surface::Settings,
                    theme,
                    scale,
                )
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
            .when_some(value_help(key, self.game()), with_help)
        })
        .collect();
        widgets::settings_box(theme, scale)
            .p_0()
            .pb(theme.px(12., scale))
            .gap(theme.px(2., scale))
            .child(self.key_row(GuideHint, scale, cx))
            .children((!chips.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_wrap()
                    .mx(theme.px(14., scale))
                    .gap(theme.px(6., scale))
                    .debug_selector(|| "settings-hold-view-chips".into())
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
            widgets::joined_group(widgets::Surface::Settings, theme, scale).children(
                [(true, "Hold"), (false, "Toggle")].map(|(value, label)| {
                    let id = format!("settings-recall-{}", label.to_lowercase());
                    let selected = hold == value;
                    let selector = format!("{id}:{selected}");
                    Self::bind_button(
                        widgets::joined_cell(
                            label,
                            selected,
                            ready,
                            widgets::Surface::Settings,
                            theme,
                            scale,
                        )
                        .debug_selector(move || selector),
                        SharedString::from(id),
                        ready,
                        ButtonPress::Edit,
                        cx,
                        move |this, cx| {
                            cx.stop_propagation();
                            this.edits.set(MapInfoRecallHold, PendingValue::Bool(value));
                            cx.notify();
                        },
                    )
                }),
            )
        });
        self.labeled_key_row(MapInfoRecall, feature::MAP_RECALL, mode, scale, cx)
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
        let choices = widgets::joined_group(widgets::Surface::Settings, theme, scale).children(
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
                Self::bind_button(
                    widgets::joined_cell(
                        label,
                        choice == mode,
                        ready,
                        widgets::Surface::Settings,
                        theme,
                        scale,
                    )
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
            self.finder_row(VendorAlert, widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(self.setting_label("상인 알림 시점", Some("새 레벨이 상한 이하일 때만 레벨 업 직후 또는 레벨 업 후 처음 마을에 들어갈 때 상인 알림 배지를 표시합니다."), theme, scale))
                    .child(choices),
            )),
            widgets::settings_sub_rows([self.finder_row(VendorAlertMaxLevel, widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(self.setting_label("상인 알림 레벨 상한", Some("캐릭터가 이 레벨 이하일 때만 상인 알림 배지를 표시합니다."), theme, scale))
                    .child(
                        widgets::number_stepper(step(
                                -1,
                                enabled && level > *VENDOR_ALERT_MAX_LEVEL_RANGE.start(),
                                "settings-vendor-alert-level-minus",
                            ),widgets::settings_stepper_value(theme, scale)
                                    .when(!enabled, |value| {
                                        value.text_color(theme.colors.muted_text)
                                    })
                                    .debug_selector(move || {
                                        format!("settings-vendor-alert-level:{level}")
                                    })
                                    .child(level.to_string()),step(
                                1,
                                enabled && level < *VENDOR_ALERT_MAX_LEVEL_RANGE.end(),
                                "settings-vendor-alert-level-plus",
                            ), theme, scale),
                    ).disabled(!enabled),
            ))], theme, scale),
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
            .filter(move |&&key| shown_in_game(self.game(), key))
            .map(move |&key| self.key_row(key, scale, cx))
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
        DEBUG_FLAGS
            .into_iter()
            .map(move |(key, label)| self.toggle_row(key, label, scale, cx))
    }

    pub(in crate::ui::settings_window) fn client_groups(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let (key, label, placeholder) = PACK_PATH;
        [
            widgets::settings_card_section(
                "데이터 팩",
                [
                    self.path_row(key, label, placeholder, scale, cx),
                    self.datapack_auto_restart_row(scale, cx),
                ]
                .into_iter()
                .chain(self.app_update_row(scale, cx))
                .chain(self.datapack_update_row(scale, cx)),
                theme,
                scale,
            ),
            widgets::settings_card_section(
                "게임 연결",
                CLIENT_PATHS
                    .iter()
                    .map(|&(key, label, placeholder)| {
                        self.path_row(key, label, placeholder, scale, cx)
                    })
                    .chain([self.game_exe_names_row(scale, cx)]),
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
        let ready = !self.is_applying(cx);
        let list = TextList::GameExeNames;
        let group = "settings-game_exe_names";
        let mut rows: Vec<Div> = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let prefix = format!("{group}-{index}");
                let dragged = DraggedRow::new(group, index, single_line(name));
                let row = div()
                    .flex()
                    .w_full()
                    .min_h(theme.px(32., scale))
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        dragged.row(
                            reorder::drag_surface(ready, theme, scale)
                                .self_stretch()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .debug_selector(|| prefix.clone())
                                .child(single_line(name)),
                            ready,
                        ),
                    )
                    .child(bind_edit_button(
                        widgets::trash_button(ready, theme, scale),
                        format!("{prefix}-delete"),
                        ready,
                        cx,
                        self.delete_text_row(list, index),
                    ));
                reorder::drop_target(
                    row,
                    group,
                    index,
                    true,
                    scale,
                    cx,
                    move |this, from, to, _, cx| this.move_text_row(list, from, to, cx),
                )
            })
            .collect();
        if let Some((index, undo)) = self.undo_text_row(list, scale, cx) {
            let undo = reorder::reorder_frame(undo.min_h(theme.px(32., scale)), scale);
            rows.insert(index.min(rows.len()), undo);
        }
        let column = widgets::settings_sub_rows(rows, theme, scale)
            .gap(theme.px(3., scale))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(self.text_field(GameExeNames, Some("파일 이름"), true, scale, cx))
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
                        |this, cx| this.add_list_draft(ListDraft::GameExeNames, cx),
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
            .text_field(key, placeholder, true, scale, cx)
            .flex_initial()
            .w(theme.px(330., scale));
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

    pub(in crate::ui::settings_window) fn page_switch(
        &self,
        key: SettingKey,
        scale: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        let checked = key.flag(self.edits.pending.pending());
        let state = if checked { status::ON } else { status::OFF };
        let focus = theme.colors.focus_border;
        self.bind_switch(key, !self.is_applying(cx), scale, cx)
            .role(gpui::Role::Switch)
            .aria_label(self.section.get().label(self.game()))
            .aria_toggled(checked.into())
            .flex_row_reverse()
            .gap(theme.px(8., scale))
            .px(theme.px(10., scale))
            .min_h(theme.px(32., scale))
            .rounded(theme.radius(theme::Radius::Control, scale))
            .bg(theme.colors.settings_box)
            .border(theme::border_width(scale))
            .border_color(theme.colors.line_strong)
            .when(!self.is_applying(cx), |button| {
                button
                    .track_focus(&self.feature_switch_focus)
                    .focus_visible(move |style| style.border_color(focus))
                    .hover(|style| style.bg(theme.colors.settings_control))
            })
            .child(
                div()
                    .debug_selector(move || format!("settings-switch-state:{state}"))
                    .child(state),
            )
    }

    pub(in crate::ui::settings_window) fn switch(
        &self,
        key: SettingKey,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let ready = enabled && !self.is_applying(cx) && !self.feature_is_off(self.section.get());
        self.option_switch(
            self.bind_switch(key, ready, scale, cx),
            key.label(self.game()),
            key.flag(self.edits.pending.pending()),
            ready,
            scale,
            cx,
        )
    }

    fn bind_switch(
        &self,
        key: SettingKey,
        ready: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        let checked = key.flag(self.edits.pending.pending());
        Self::bind_button(
            widgets::settings_toggle(checked, theme, scale).debug_selector(move || {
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
                // 끄면 표시 시간 칸이 잠기므로 고칠 수 없는 오류를 남기지 않는다.
                if key == MapEventsEnabled && checked {
                    this.edits.reset_number(MapEventNoticeSecs, cx);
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
        self.labeled_key_row(key, binding_label(key.name(), self.game()), None, scale, cx)
    }

    fn labeled_key_row(
        &self,
        key: SettingKey,
        label: &'static str,
        mode: Option<Div>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let ready = !self.is_applying(cx)
            && if matches!(key, ToggleNotepad | QuickNote) {
                self.feature_on(Feature::Notepad)
            } else if key == ToggleAlarm {
                self.feature_on(Feature::Alarm)
            } else {
                !self.feature_is_off(super::apply::key_section(key))
            };
        let target = HotkeyTarget::Setting(key);
        let message = if self.refused_key_in_band() == Some(target) {
            None
        } else if self.edits.recording_target() == Some(target) {
            self.recording_message(target, scale, cx)
        } else {
            self.field_error(key, theme, scale)
                .or_else(|| self.game_key_note(key, scale, cx))
        };
        let lead = div()
            .flex()
            .whitespace_nowrap()
            .items_center()
            .flex_auto()
            .min_w_0()
            .gap_x(theme.px(4., scale))
            .child(super::plain_setting_label(label, value_help(key, self.game())).flex_shrink_0())
            .when(key == GuideHint, |lead| {
                lead.child(widgets::settings_key(
                    widgets::KeyFace::Hint(hotkey::WHILE_HELD),
                    theme,
                    scale,
                ))
            })
            .children(mode.map(|mode| mode.ml(theme.px(8., scale))))
            .children(message);
        let row = self.key_box(
            target,
            KeyBox::Row(lead.into_any_element()),
            ready,
            scale,
            cx,
        );
        self.finder_row(
            key,
            widgets::settings_card_row(theme, scale)
                .py_0()
                .child(row.debug_selector(move || format!("settings-{}", key.name()))),
        )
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
        self.key_box(
            HotkeyTarget::ChatGroup(index),
            KeyBox::Inline,
            ready,
            scale,
            cx,
        )
        .debug_selector(move || format!("settings-chat-group-{index}-key"))
    }

    pub(super) fn key_box(
        &self,
        target: HotkeyTarget,
        layout: KeyBox,
        ready: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let (value, name, group_id) = match target {
            HotkeyTarget::Setting(key) => (key.hotkey(settings), key.name().to_owned(), None),
            HotkeyTarget::ChatGroup(index) => (
                settings
                    .chat_macros
                    .groups
                    .get(index)
                    .and_then(|group| group.key),
                format!("chat-group-{index}"),
                settings.chat_macros.id(index),
            ),
        };
        let label = value.map(|key| key.label());
        let selector = {
            let shown = label.as_deref().unwrap_or("(없음)");
            match target {
                HotkeyTarget::Setting(_) => format!("settings-{name}-value:{shown}"),
                HotkeyTarget::ChatGroup(_) => format!("settings-{name}-key-value:{shown}"),
            }
        };
        let recording = self
            .edits
            .recording
            .as_ref()
            .filter(|recording| recording.target == target);
        let clear = value.is_some() && recording.is_none() && may_be_empty(target);
        let face = match recording {
            Some(Recording {
                refused: Some(RefusedKey::Conflict { pressed, .. }),
                ..
            }) if self.refused_key_in_band() != Some(target) => widgets::KeyFace::Key(pressed),
            Some(_) => widgets::KeyFace::Hint(hotkey::PRESS),
            None => match label.as_deref() {
                Some(key) => widgets::KeyFace::Key(key),
                None if target == HotkeyTarget::Setting(MenuWidget) => {
                    widgets::KeyFace::Hint(hotkey::ESC_HOLD)
                }
                None => widgets::KeyFace::Hint(hotkey::ASSIGN),
            },
        };
        let group = SharedString::from(format!("key-box-{name}"));
        // 누른 뒤 그룹이 바뀌면 새 칸이 누름을 이어받지 않게 한다. 다시 그리기 전의 클릭도 거른다.
        let id = group_id.map_or_else(|| name.clone(), |id| format!("{id:?}"));
        let current = move |view: &Self| {
            group_id.is_none_or(|id| view.edits.pending.pending().chat_macros.group(id).is_some())
        };
        let focus =
            move |style: gpui::StyleRefinement| style.border_color(theme.colors.focus_border);
        let border = theme::border_width(scale);
        // 두 줄로 접히면 36px 행에 키캡 20px, 안내 14px, 테두리 2px이 들어간다.
        let stacked = matches!(layout, KeyBox::Row(_))
            && matches!(face, widgets::KeyFace::Hint(hotkey::PRESS));
        let face = widgets::settings_key(face, theme, scale)
            .when(stacked, |face| face.line_height(theme.px(14., scale)))
            .flex_nowrap()
            .overflow_hidden();
        let slot = div().flex().min_w_0().map(|slot| match &layout {
            KeyBox::Row(_) => slot.flex_grow(1.),
            KeyBox::Inline => slot,
            KeyBox::Narrow => slot.w_full(),
        });
        let row = div()
            .flex()
            .items_center()
            .justify_end()
            .min_w_0()
            .rounded(theme.radius(theme::Radius::Control, scale))
            .border(border)
            .border_color(gpui::transparent_black())
            .group(group.clone())
            .when(ready && recording.is_none(), |row| {
                row.hover(|style| style.bg(theme.colors.settings_control))
            });
        // 취소와 입력 안내는 36px 행 안에서만 두 줄로 나눌 수 있다.
        let cancel = if let HotkeyTarget::Setting(key) = target
            && matches!(layout, KeyBox::Row(_))
            && recording.is_some_and(|r| r.refused.is_none())
        {
            let hint = cancel_hint(key);
            Some(
                widgets::settings_key_hint(hint, theme, scale)
                    .flex_shrink_0()
                    .debug_selector(move || format!("settings-recording-hint:{hint}")),
            )
        } else {
            None
        };
        let row = match layout {
            KeyBox::Row(lead) => row
                .flex_1()
                .min_h(theme.px(36., scale))
                .px(theme.px(14., scale) - border)
                .gap_x(theme.px(12., scale))
                .child(lead),
            KeyBox::Inline => row.min_w(theme.px(96., scale)).min_h(theme.px(28., scale)),
            KeyBox::Narrow => row.w_full().min_h(theme.px(26., scale)).overflow_hidden(),
        };
        let value = div()
            .id("shortcut-value")
            .flex()
            .items_center()
            .min_w_0()
            .flex_shrink(1000.)
            .ml_auto()
            .debug_selector(move || selector)
            .when_some(cancel, |value, cancel| {
                value
                    .flex_wrap()
                    .justify_end()
                    .gap_x(theme.px(12., scale))
                    .child(cancel)
            })
            .when(clear, |value| {
                value.child(
                    widgets::settings_key_clear(group, theme, scale)
                        .debug_selector(move || format!("settings-{name}-clear"))
                        .pressable(
                            format!("{id}-clear"),
                            ready,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if current(this) {
                                    this.clear_hotkey(target, cx);
                                }
                            }),
                        )
                        .border(border)
                        .border_color(gpui::transparent_black())
                        .when(ready, |clear| {
                            clear.tab_index(0).focus_visible(move |style| {
                                focus(style).text_color(theme.colors.text)
                            })
                        }),
                )
            })
            .child(face)
            .when_some(
                label.filter(|key| recording.is_none() && key.contains('+')),
                |value, key| value.tooltip(move |_, cx| cx.new(|_| KeyTooltip(key.clone())).into()),
            );
        let button = row
            .child(value)
            .when_some(recording, |row, recording| {
                let row = row.debug_selector(|| "settings-recording".into());
                if recording.refused.is_some() {
                    widgets::invalid_frame(
                        row.bg(theme.colors.settings_refused),
                        true,
                        theme,
                        scale,
                    )
                } else {
                    row.bg(theme.colors.settings_focus)
                        .border_color(theme.colors.focus_border)
                }
            })
            .pressable(
                id,
                ready,
                cx.listener(move |this, _, window, cx| {
                    if current(this) {
                        this.record_hotkey(target, window, cx);
                    }
                }),
            )
            .when(ready, |key| key.tab_index(0).focus_visible(focus));
        slot.child(button)
    }

    fn clear_hotkey(&mut self, target: HotkeyTarget, cx: &mut Context<Self>) {
        match target {
            HotkeyTarget::Setting(key) => self.edits.set(key, PendingValue::Hotkey(None)),
            HotkeyTarget::ChatGroup(index) => self.edits.edit_chat_groups(|groups| {
                if let Some(group) = groups.get_mut(index) {
                    group.key = None;
                }
            }),
        }
        cx.notify();
    }

    /// 기록하는 칸 왼쪽의 안내. 취소하는 방법이거나, 방금 누른 키를 받지 않은 이유다.
    pub(super) fn recording_message(
        &self,
        target: HotkeyTarget,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let theme = cx.global::<Theme>();
        let recording = self
            .edits
            .recording
            .as_ref()
            .filter(|recording| recording.target == target)?;
        const ID: &str = "settings-recording-message";
        Some(match &recording.refused {
            None => match target {
                HotkeyTarget::Setting(_) => return None,
                HotkeyTarget::ChatGroup(_) => {
                    widgets::settings_key_hint(hotkey::CANCEL, theme, scale)
                        .id(ID)
                        .ml_auto()
                        .flex_shrink_0()
                        .debug_selector(|| format!("settings-recording-hint:{}", hotkey::CANCEL))
                }
            },
            Some(RefusedKey::Unsupported) => widgets::settings_field_message(
                ID,
                NoticeLevel::Error,
                hotkey::UNSUPPORTED,
                theme,
                scale,
            )
            .debug_selector(|| "settings-unsupported-key".into()),
            Some(RefusedKey::Conflict { conflict, .. }) => {
                let selector = format!("settings-recording-conflict:{}", conflict.label);
                widgets::settings_named_field_message(
                    ID,
                    NoticeLevel::Error,
                    &conflict.label,
                    &format!("{} 같은 키", conflict.particle),
                    theme,
                    scale,
                )
                .debug_selector(move || selector)
            }
        })
    }

    pub(super) fn chat_group_key_row(&self, index: usize, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let group = &settings.chat_macros.groups[index];
        let ready = !self.is_applying(cx) && self.feature_on(Feature::ChatMacros);
        let title = chat_group_title(index, group);
        let lead = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(theme.px(8., scale))
            .child(div().min_w_0().truncate().child(title))
            .children(self.chat_group_key_message(index, group.key, scale, cx));
        let row = self
            .key_box(
                HotkeyTarget::ChatGroup(index),
                KeyBox::Row(lead.into_any_element()),
                ready,
                scale,
                cx,
            )
            .debug_selector(move || format!("settings-chat-group-{index}-key"));
        widgets::settings_card_row(theme, scale)
            .py_0()
            .child(row)
            .when(!ready, |row| {
                div().flex_shrink_0().child(row.disabled(true))
            })
    }

    /// `target`의 칸에서 바로 키를 받는다.
    pub fn record_hotkey(
        &mut self,
        target: HotkeyTarget,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.close_floating(window, cx);
        self.edits.recording = Some(Recording {
            target,
            refused: None,
        });
        window.focus(&self.focus_handle, cx);
        cx.notify();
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
    pub(in crate::ui::settings_window) fn map_event_secs_row(
        &self,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let field = &super::MAP_EVENT_SECS;
        let control = self.number_control(field, enabled, scale, cx);
        self.field_row(field.key, Some(field.label), control, scale, cx)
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
            widgets::settings_stepper_value(theme, scale)
                .relative()
                .child(self.text_field(key, None, enabled, scale, cx))
                .when(self.shows_off(key, cx), |value| {
                    // 눌러 고칠 수 있게 입력칸은 아래에 그대로 둔다.
                    value.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(theme.colors.settings_inset)
                            .debug_selector(move || format!("settings-{}-off", key.name()))
                            .child(status::OFF),
                    )
                }),
            button("plus", ready && value < *field.range.end(), field.step),
            theme,
            scale,
        )
    }

    /// 0이면 검사하지 않는 값은 고치는 동안이 아니면 숫자 대신 `끔`으로 보인다.
    fn shows_off(&self, key: SettingKey, cx: &Context<Self>) -> bool {
        super::MAP_THRESHOLDS.iter().any(|field| field.key == key)
            && self.edit_input(key).is_some_and(|input| {
                self.rendered_text_input.as_ref() != Some(input) && input.read(cx).text() == "0"
            })
    }

    pub(super) fn text_field(
        &self,
        key: SettingKey,
        placeholder: Option<&'static str>,
        enabled: bool,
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
        let editable = enabled && !self.is_applying(cx);
        let invalid = self
            .edits
            .visible_errors()
            .any(|error| error.key == Some(key) && !error.warning);
        field.child(
            input
                .read(cx)
                .validated(
                    widgets::input_field(input, placeholder, editable, scale, cx),
                    invalid,
                    theme,
                    scale,
                )
                .when(editable && key != GameExeNames, |field| {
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

    fn field_error(&self, key: SettingKey, theme: &Theme, scale: f32) -> Option<Stateful<Div>> {
        self.edits
            .visible_errors()
            .find(|error| error.key == Some(key))
            .map(|error| field_issue(error, theme, scale))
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
        let message = self.field_error(key, theme, scale).or(extra);
        let control = if matches!(
            key,
            GameExeNames | MapTrackerUntrackedMechanics | RuneNinjaAutocorrect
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
                                self.setting_label(
                                    label,
                                    value_help(key, self.game()),
                                    theme,
                                    scale,
                                )
                                .flex_shrink_0()
                            }))
                            .children(message),
                    )
                })
                .child(control)
        } else {
            let has_message = message.is_some();
            // 한 화면에 이름이 같은 줄이 있어도 툴팁이 섞이지 않게 설정 키로 id를 나눈다.
            let lead = div()
                .id(SharedString::from(format!("settings-row-{}", key.name())))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(theme.px(8., scale))
                .children(label.map(|label| {
                    if matches!(key, RuneNinjaHoldCtrl | RuneNinjaTroubleshoot) {
                        return self.rune_key_label(key, scale, cx);
                    }
                    self.setting_label(label, value_help(key, self.game()), theme, scale)
                        .when(has_message, |label| label.flex_shrink_0())
                }))
                .children(message);
            widgets::settings_single_row(theme, scale)
                .when(matches!(key, LayoutScale | HintScale), |row| {
                    row.flex_wrap()
                })
                .child(lead)
                .child(control.min_w_0())
        };
        self.finder_row(
            key,
            widgets::settings_card_row(theme, scale)
                .justify_center()
                .gap(theme.px(3., scale))
                .child(control),
        )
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

/// 비워 둘 수 있는 단축키.
fn may_be_empty(target: HotkeyTarget) -> bool {
    match target {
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
    }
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

pub(super) fn value_help(key: SettingKey, game: Game) -> Option<&'static str> {
    Some(match key {
        MapInfoMinQuantity | MapInfoMinRarity | MapInfoMinPackSize => {
            "단위는 %입니다. 0(끔)이면 검사하지 않습니다."
        }
        LookaheadSteps => super::super::LOOKAHEAD_HELP,
        GuideDir => {
            "경로를 비워 두고 ‘폴더 열기’로 연 기본 폴더에 act-1.toml만 넣으면 1막만 바뀌고 나머지 막은 데이터 팩에서 읽습니다. 경로를 직접 지정하면 해당 폴더만 읽고 빠진 막은 채우지 않습니다."
        }
        Tolerance => "보정 이미지와 비교할 때 허용할 화면 오차입니다.",
        CopyWaitMs => {
            "클립보드 변경 대기와 읽기 재시도를 합친 최대 시간입니다. 아이템 정보가 복사되면 바로 읽습니다."
        }
        PasteDelayMs => "정규식을 붙여넣을 때 다음 입력 전까지 기다리는 시간입니다.",
        StashWheel => {
            "게임에서 Ctrl을 누르고 휠을 돌리면 좌우 방향키를 보냅니다. 보관함이 닫혀 있어도 동작합니다."
        }
        StashWheelReverse => {
            "기본은 휠을 위로 돌리면 왼쪽, 아래로 돌리면 오른쪽으로 이동합니다. 켜면 두 방향이 바뀝니다."
        }
        WheelThrottleMs => "연달아 돌린 휠을 새 붙여넣기로 처리하는 최소 간격입니다.",
        GuideHintHoldMs => {
            "모아 보기와 지역 배치도가 열릴 때까지 키를 누르는 시간입니다 (1~60000ms). 다음 누름부터 적용됩니다."
        }
        Omni => {
            "아이템 위에서 누르면 아이템 정보나 맵 정보를, 보정한 화면에서 누르면 정규식을 엽니다. 젬 링크, 보관함 시세처럼 길게 눌러 여는 창도 있습니다."
        }
        MenuWidget => {
            "설정, 메모, 치트시트 등을 여는 메뉴입니다. 키를 정하면 그 키로 열고 닫으며, ESC 길게 누르기로는 열리지 않습니다."
        }
        GuideHint => {
            "누르는 동안 ‘설정 > 홈 > 모아 보기’에서 고른 창을 보여 줍니다. 짧게 누르거나 보일 것이 없으면 키를 게임에 넘깁니다."
        }
        HoldViewGuideHint => "현재 단계의 그림 힌트를 보여 줍니다.",
        HoldViewZoneLayout => "현재 지역의 배치도와 미궁 배치를 보여 줍니다.",
        HoldViewFadedGuide => "자동으로 숨은 액트 가이드를 다시 보여 줍니다.",
        HoldViewNotepad => "숨긴 스티커 메모를 누르는 동안만 보여 줍니다.",
        HoldViewAlarm => "진행 중인 알람이 있을 때 보여 줍니다.",
        HoldViewMapInfo => match game {
            Game::Poe1 => "맵과 은신처에서, 마지막으로 만능 키로 확인한 지도의 정보를 보여 줍니다.",
            Game::Poe2 => {
                "맵과 은신처에서, 마지막으로 만능 키로 확인한 경로석의 정보를 보여 줍니다."
            }
        },
        HoldViewMapTracker => "맵과 은신처에서, 기록한 맵이 있을 때 보여 줍니다.",
        ZoneLayout => {
            "별도 단축키로 지역 배치도와 미궁 배치를 엽니다. 비워 두면 모아 보기에서만 엽니다."
        }
        GamePassiveTree => {
            "게임에 연결할 때 게임 설정 파일에서 패시브 트리 키를 읽어 씁니다. 읽지 못할 때만 이 키를 씁니다."
        }
        OmniLongPressMs => "만능 키나 채팅 명령 키를 길게 눌렀다고 판단하는 시간입니다.",
        ForceRedraw => {
            "입력, 로그 이벤트를 묶지 않고 하나씩 처리해 중간 화면을 확인합니다 (디버그용)."
        }
        MapInfoRecall => match game {
            Game::Poe1 => {
                "마지막으로 만능 키로 확인한 지도의 정보를 다시 보여 줍니다. 맵 안에서 위험 모드를 다시 볼 때 씁니다."
            }
            Game::Poe2 => {
                "마지막으로 만능 키로 확인한 경로석의 정보를 다시 보여 줍니다. 맵 안에서 위험 모드를 다시 볼 때 씁니다."
            }
        },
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
        RuneNinjaTroubleshoot => {
            "켜고 표시된 조합을 길게 누르면 인식 원문과 교정 결과를 확인할 수 있습니다."
        }
        ToggleNotepad => {
            "고정한 스티커 메모를 한꺼번에 보여 주거나 숨깁니다. 메모 탭을 우클릭해 ‘화면에 고정’을 선택하세요."
        }
        QuickNote => {
            "게임 안에서 한 줄을 바로 적습니다. 글자와 숫자, 문장 부호를 입력할 수 있습니다. 숫자패드의 숫자와 소수점은 Num Lock을 켜야 입력되며, 꺼져 있으면 게임에 전달됩니다."
        }
        MapEventHideout => {
            "맵에 은신처가 생기면 화면에 알립니다. 맵에 들어가고 10초 뒤에도 같은 맵에 있을 때 알립니다."
        }
        MapEventInfamous => {
            "맵에 악명 높은 용병이 나오면 화면에 알립니다. 게임 데이터의 한국어 문구로 찾으며, 실제 게임에서는 아직 확인하지 못했습니다."
        }
        MapEventGraftblood => {
            "벌레집 피가 거의 차면 화면에 알립니다. 게임 데이터의 한국어 문구로 찾으며, 실제 게임에서는 아직 확인하지 못했습니다."
        }
        MapEventNoticeSecs => "알림은 게임 화면 위쪽 가운데에 큰 글자로 뜹니다.",
        StashNinjaOpenBreachTab
        | StashNinjaOpenDeliriumTab
        | StashNinjaOpenRitualTab
        | StashNinjaOpenAbyssTab => {
            "조각 탭에도 있는 아이템을 만능 키로 길게 누를 때 이 탭을 엽니다. 끄면 조각 탭을 엽니다."
        }
        CheatSheetsEssenceTooltip => match game {
            Game::Poe1 => {
                "에센스 위에서 만능 키를 누르면 등급과 타락 결과를 보여 줍니다. 등급이 있는 에센스를 길게 누르면 장비별 효과 표가 뜹니다. 보관함 시세를 켰다면 에센스 시세가 떠 있을 때 길게 누르세요. 시세 없이 열려면 Alt와 함께 누른 뒤 Alt만 바로 떼세요."
            }
            Game::Poe2 => {
                "에센스나 합금 위에서 만능 키를 누르면 쓰는 법과 장비별로 붙는 속성을 보여 줍니다."
            }
        },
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
        | GameDir
        | LogFile
        | DatapackDir
        | GameExeNames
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
        | MapInfoRecallHold
        | MapTrackerEnabled
        | MapTrackerHideWhenPaused
        | MapTrackerTrackSideAreas
        | MapEventsEnabled
        | MapEventHideoutT1
        | MapEventHideoutT2
        | MapEventHideoutT3
        | NotepadEnabled
        | AlarmEnabled
        | AnointsEnabled
        | SearchStringsEnabled
        | CheatSheetsEnabled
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
    .debug_selector(move || selector)
}
