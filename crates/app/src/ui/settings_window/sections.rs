use exile_core::settings::{GUIDE_FADE_SECONDS_RANGE, Ui};
use gpui::{
    Context, Div, Focusable as _, ScrollStrategy, SharedString, div, prelude::*, uniform_list,
};

use super::{ERROR_TEXT, SettingsEvent, SettingsWindow};
use crate::ui::{
    map_info::is_left_click,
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
        self.remeasure |=
            ui.font_family != self.ui.font_family || ui.font_size != self.ui.font_size;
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

    fn step_button(
        delta: i8,
        enabled: bool,
        selector: &'static str,
        step: fn(&mut Self, i8, &mut Context<Self>),
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let kind = if enabled {
            ButtonKind::Normal
        } else {
            ButtonKind::Disabled
        };
        theme::settings_button(if delta < 0 { "−" } else { "+" }, kind, theme, scale)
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
        let gap = theme.px(3., scale);
        let row_height = theme.px(theme::FONT_SIZE * 1.35 + 4., scale);
        let error_line = |text: SharedString, selector: &'static str| {
            div()
                .flex_shrink_0()
                .text_color(gpui::rgb(ERROR_TEXT))
                .debug_selector(move || selector.into())
                .child(text)
        };
        let step_button = |delta, enabled, selector, step| {
            Self::step_button(delta, enabled, selector, step, scale, cx)
        };
        let fonts = if self.filtered_fonts.is_empty() {
            div()
                .text_color(theme::MUTED_TEXT)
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
                            let row = theme::settings_choice(selected, theme, scale);
                            theme::settings_hover(row)
                                .h(row_height)
                                .flex()
                                .items_center()
                                .gap(theme.px(10., scale))
                                .debug_selector(move || selector)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(name.clone())
                                        .text_color(theme::MUTED_TEXT)
                                        .child(SAMPLE),
                                )
                                .id(name.clone())
                                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                                    if this.any_composing(cx) {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    }
                                }))
                                .on_click(cx.listener(move |this, click, _, cx| {
                                    if is_left_click(click) && !this.any_composing(cx) {
                                        this.pick_font(picked.clone(), cx);
                                    }
                                }))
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
        let list_height = row_height * self.fonts.len().clamp(1, 6) as f32;
        let composing = self.any_composing(cx);
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(theme::settings_heading("글꼴과 크기", theme, scale))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(self.setting_label("글꼴", None, scale, theme))
                    .child(
                        div()
                            .flex()
                            .w(theme.px(210., scale))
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
                        theme::settings_button(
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
                        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                            // The rendered click listener can predate the IME composition.
                            if this.any_composing(cx) {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }))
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
                section.child(error_line("미설치 글꼴".into(), "settings-font-error"))
            })
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(self.setting_label("글자 크기", None, scale, theme))
                    .child(step_button(
                        -1,
                        self.ui.font_size > FONT_SIZE_MIN,
                        "settings-size-minus",
                        Self::step_size,
                    ))
                    .child(
                        div()
                            .min_w(theme.px(28., scale))
                            .flex()
                            .justify_center()
                            .child(self.ui.font_size.to_string()),
                    )
                    .child(step_button(
                        1,
                        self.ui.font_size < FONT_SIZE_MAX,
                        "settings-size-plus",
                        Self::step_size,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h(list_height)
                    .pl(self.label_width)
                    .child(fonts),
            )
            .child(theme::settings_heading("디버그", theme, scale))
            .children(self.debug_flags(scale, cx))
            .child(
                theme::settings_button("진단 정보 복사", ButtonKind::Normal, theme, scale)
                    .self_start()
                    .id("settings-copy-diagnostics")
                    .debug_selector(|| "settings-copy-diagnostics".into())
                    .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                        if this.any_composing(cx) {
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(|this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.copy_diagnostics(cx);
                        }
                    })),
            )
            .when(self.copy_diagnostics_error, |section| {
                section.child(
                    div()
                        .text_color(gpui::rgb(ERROR_TEXT))
                        .debug_selector(|| "settings-copy-diagnostics-error".into())
                        .child(COPY_ERROR),
                )
            })
            .when(self.poe1, |section| {
                section
                    .child(theme::settings_heading("편의", theme, scale))
                    .child(self.map_info_controls(scale, cx))
            })
    }

    pub(super) fn guide_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let fade_enabled = self.ui.guide_fade;
        let gap = theme.px(3., scale);
        let step_button = |delta, enabled, selector| {
            Self::step_button(
                delta,
                enabled,
                selector,
                Self::step_guide_fade_seconds,
                scale,
                cx,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(theme::settings_heading("가이드 표시와 진행", theme, scale))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(self.setting_label("자동 숨김", None, scale, theme))
                    .child(
                        if fade_enabled {
                            theme::settings_button("켬", ButtonKind::Primary, theme, scale)
                        } else {
                            theme::settings_button("끔", ButtonKind::Normal, theme, scale)
                        }
                        .debug_selector(|| "settings-guide-fade".into())
                        .id("settings-guide-fade")
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .on_click(cx.listener(|this, click, _, cx| {
                            if is_left_click(click) && !this.any_composing(cx) {
                                this.toggle_guide_fade(cx);
                            }
                        })),
                    )
                    .child(step_button(
                        -1,
                        fade_enabled
                            && self.ui.guide_fade_seconds > *GUIDE_FADE_SECONDS_RANGE.start(),
                        "settings-guide-fade-minus",
                    ))
                    .child(
                        div()
                            .min_w(theme.px(44., scale))
                            .flex()
                            .justify_center()
                            .when(!fade_enabled, |label| label.text_color(theme::MUTED_TEXT))
                            .child(format!("{}초", self.ui.guide_fade_seconds)),
                    )
                    .child(step_button(
                        1,
                        fade_enabled
                            && self.ui.guide_fade_seconds < *GUIDE_FADE_SECONDS_RANGE.end(),
                        "settings-guide-fade-plus",
                    )),
            )
            .child(
                div().flex().child(
                    theme::settings_hover(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(gap)
                            .p(gap)
                            .child(theme::checkbox(self.ui.campaign_timer, theme, scale))
                            .child("캠페인 타이머"),
                    )
                    .id("settings-campaign-timer")
                    .debug_selector(|| "settings-campaign-timer".into())
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .on_click(cx.listener(|this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.toggle_campaign_timer(cx);
                        }
                    })),
                ),
            )
            .child(
                div().flex().child(
                    theme::settings_hover(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(gap)
                            .p(gap)
                            .child(theme::checkbox(self.ui.zone_layouts, theme, scale))
                            .child("지역 배치 그림"),
                    )
                    .id("settings-zone-layouts")
                    .debug_selector(|| "settings-zone-layouts".into())
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .on_click(cx.listener(|this, click, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            this.toggle_zone_layouts(cx);
                        }
                    })),
                ),
            )
            .when(self.poe1, |section| {
                section.child(
                    div().flex().child(
                        theme::settings_hover(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(gap)
                                .p(gap)
                                .child(theme::checkbox(self.ui.lab_layout, theme, scale))
                                .child("미궁 배치 오버레이"),
                        )
                        .id("settings-lab-layout")
                        .debug_selector(|| "settings-lab-layout".into())
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .on_click(cx.listener(|this, click, _, cx| {
                            if is_left_click(click) && !this.any_composing(cx) {
                                this.toggle_lab_layout(cx);
                            }
                        })),
                    ),
                )
            })
            .children(self.guide_fields(scale, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_auto()
                    .min_h(theme.px(120., scale))
                    .min_w(theme.px(510., scale))
                    .child(self.character.clone()),
            )
    }
}
