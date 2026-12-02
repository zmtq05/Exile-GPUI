use exile_core::{
    map_info::{ModDanger, all_rules, effective_danger},
    settings::{FieldError, Hotkey, SettingKey, SettingKey::*, binding_label},
};
use gpui::{Context, Div, Focusable as _, SharedString, div, prelude::*};

use super::{
    super::SettingsWindow, CAPTURE_TOLERANCE, CHAT_LISTS, DEBUG_FLAGS, GUIDE_PATH, HOTKEYS,
    LOOKAHEAD, NumberField, PATHS, SAVE_FAILED_CAPTURE_LABEL, TIMINGS, button_kind, issue,
    state::Recording,
};
use crate::ui::{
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
        div()
            .flex()
            .flex_col()
            .gap(theme.px(2., scale))
            .child(theme::settings_heading("프로그램 단축키", theme, scale))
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
            .child(theme::settings_heading(
                "채팅 매크로 목록 (TOML 배열)",
                theme,
                scale,
            ))
            .children(CHAT_LISTS.map(|(key, label)| self.path_row(key, label, None, scale, cx)))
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
                controls.child(div().flex().flex_wrap().gap(theme.px(4., scale)).children(
                    all_rules().iter().map(|rule| {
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
                            .when(ready, |chip| {
                                chip.on_click(cx.listener(move |this, _, _, cx| {
                                    this.edits.cycle_map_mod_danger(id);
                                    cx.notify();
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
            .children(PATHS[..4].iter().map(|&(key, label, placeholder)| {
                self.path_row(key, label, placeholder, scale, cx)
            }))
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
            .when(ready, |control| {
                control.on_click(cx.listener(move |this, _, _, cx| {
                    this.edits.set(key, PendingValue::Bool(!checked));
                    cx.notify();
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
            .when(ready, |control| {
                control.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.pending_input_focus = None;
                        this.edits.recording = Some(Recording {
                            key,
                            unsupported: false,
                        });
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }),
                )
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
                        .when(ready && value.is_some(), |button| {
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                this.edits.set(key, PendingValue::Hotkey(None));
                                cx.notify();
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
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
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
        let text = input.read(cx).text();
        let theme = cx.global::<Theme>();
        let selector = match key {
            FastTravelDestinations => "fast_travel_destinations",
            _ => key.name(),
        };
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
                .child(SharedString::from(text));
        }
        field
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                let target = this.edit_input(key).expect("편집 입력 칸");
                let target = target.read(cx).focus_handle(cx);
                if this.defer_input_focus(&target, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| format!("settings-{selector}-value:{text}"))
                    .child(input.clone()),
            )
            .when_some(
                placeholder.filter(|_| text.is_empty()),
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

fn value_help(key: SettingKey) -> Option<&'static str> {
    Some(match key {
        LookaheadSteps => "현재 가이드 단계부터 완료 조건을 확인할 다음 단계 수입니다.",
        Tolerance => "보정 이미지와 비교할 때 허용할 화면 오차입니다.",
        CopyWaitMs => "아이템 정보를 복사한 뒤 클립보드를 읽기까지 기다리는 시간입니다.",
        PasteDelayMs => "검색 문자열을 붙여넣을 때 다음 입력 전까지 기다리는 시간입니다.",
        WheelThrottleMs => "연달아 돌린 휠을 새 붙여넣기로 처리하는 최소 간격입니다.",
        OmniLongPressMs => "omni 키나 채팅 매크로 키를 길게 눌렀다고 판단하는 시간입니다.",
        FastTravelDestinations => "허용할 이동 목적지를 메뉴 순서대로 입력합니다. 예: [\"guild\"]",
        CustomMacroCommands => {
            "첫 명령은 짧게 눌렀을 때, 이후 명령은 길게 눌렀을 때의 메뉴에 씁니다. 예: [\"/exit\", \"/dnd\"]"
        }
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
