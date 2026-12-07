use exile_core::settings::{GUIDE_FADE_SECONDS_RANGE, Ui};
use gpui::{
    Context, Div, Focusable as _, ScrollStrategy, SharedString, div, prelude::*, uniform_list,
};

use super::{SettingsEvent, SettingsWindow};
use crate::ui::{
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

    pub(super) fn scroll_to_current_font(&mut self) {
        // Reentering General starts with fresh copy feedback.
        self.copy_diagnostics_task = None;
        self.copy_diagnostics_error = false;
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

    fn pick_font(&mut self, name: SharedString, cx: &mut Context<Self>) {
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
        if size != self.ui.font_size {
            let ui = Ui {
                font_size: size,
                ..self.ui.clone()
            };
            self.change(ui, cx);
        }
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

    pub(super) fn general_section(&self, scale: f32, cx: &Context<Self>) -> Div {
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
                                move |this, click, _, cx| {
                                    if is_left_click(click) && !this.any_composing(cx) {
                                        this.pick_font(picked.clone(), cx);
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
        let font = theme::settings_card_row(theme, scale)
            .gap(gap)
            .child(self.setting_label("글꼴", None))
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
                    .h(row_height * 6.)
                    .bg(theme::SETTINGS_INSET)
                    .rounded(theme.px(theme::SETTINGS_RADIUS, scale))
                    .border(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::SETTINGS_INSET_BORDER)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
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
                    .when(self.filtered_fonts.len() > 5, |list| {
                        list.child(
                            theme::settings_secondary(theme, scale)
                                .flex_shrink_0()
                                .px(gap)
                                .py(theme.px(4., scale))
                                .child("스크롤하여 글꼴 더 보기"),
                        )
                    }),
            );
        let size = theme::settings_card_row(theme, scale).child(
            theme::settings_single_row(theme, scale)
                .child(self.setting_label("글자 크기", None))
                .child(
                    theme::settings_stepper(theme, scale)
                        .child(Self::step_button(
                            -1,
                            self.ui.font_size > FONT_SIZE_MIN,
                            "settings-size-minus",
                            Self::step_size,
                            scale,
                            cx,
                        ))
                        .child(
                            theme::settings_stepper_value(theme, scale)
                                .child(format!("{}px", self.ui.font_size)),
                        )
                        .child(Self::step_button(
                            1,
                            self.ui.font_size < FONT_SIZE_MAX,
                            "settings-size-plus",
                            Self::step_size,
                            scale,
                            cx,
                        )),
                ),
        );
        theme::settings_group(
            "글꼴과 크기",
            theme::settings_card_rows([font, size], theme, scale),
            theme,
            scale,
        )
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
                            theme::settings_card_rows(self.screen_fields(scale, cx), theme, scale)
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
                                self.debug_flags(scale, cx).chain([diagnostics]),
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

    pub(super) fn guide_section(&self, wide: bool, scale: f32, cx: &Context<Self>) -> Div {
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
            toggle_row(
                "지역 배치 그림",
                self.ui.zone_layouts,
                "settings-zone-layouts",
                Self::toggle_zone_layouts,
            ),
        ]
        .into_iter()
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
                            "가이드 표시와 진행",
                            theme::settings_card_rows(display_rows, theme, scale),
                            theme,
                            scale,
                        )
                        .when(wide, |group| group.flex_1()),
                    ),
            )
            .child(theme::settings_group(
                "가이드 데이터",
                theme::settings_card_rows([self.guide_folder_row(scale, cx)], theme, scale),
                theme,
                scale,
            ))
            .child(
                theme::settings_card(theme, scale).child(
                    theme::settings_card_row(theme, scale)
                        .h(theme.px(460., scale))
                        .child(self.character.clone()),
                ),
            )
    }
}
