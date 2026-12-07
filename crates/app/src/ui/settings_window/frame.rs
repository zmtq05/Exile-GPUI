use gpui::{
    ClickEvent, Context, Focusable as _, FontWeight, ModifiersChangedEvent, Render, SharedString,
    Window, WindowControlArea, div, prelude::*,
};

use super::{LocalKey, SettingsSection, SettingsWindow, closes_settings};
use crate::ui::{
    hotkey_record::{RecordOutcome, record_key},
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, Theme},
};

impl SettingsSection {
    fn description(self) -> &'static str {
        match self {
            Self::General => "오버레이에 표시할 글꼴과 글자 크기",
            Self::Client => "게임 로그와 데이터 경로, 감지할 실행 파일",
            Self::Hotkeys => "기능별 설정에 속하지 않는 공통 키와 게임 키",
            Self::Advanced => "키 입력 간격, 화면 감지와 디버그 옵션",
            Self::Guide => "캠페인 진행 단계와 가이드 오버레이 표시 방식",
            Self::MapInfo => "지도 모드를 위험도별로 표시하는 방식",
            Self::ChatMacros => "빠른 이동 목적지, 채팅 명령과 실행 단축키",
            Self::SearchStrings => "게임 검색창에 붙여넣을 문자열과 목록",
        }
    }
}

impl SettingsWindow {
    fn handle_key(&mut self, key: LocalKey<'_>, window: &Window, cx: &mut Context<Self>) {
        if let LocalKey::Down { is_held, .. } = key {
            if self.consume_recorded_repeats && is_held {
                cx.stop_propagation();
                return;
            }
            if !is_held {
                self.consume_recorded_repeats = false;
            }
        }
        let mapper = cx.keyboard_mapper().clone();
        let shifted = move |keystroke| mapper.map_key_equivalent(keystroke, false).inner().clone();
        if let Some(field) = self.edits.recording_key() {
            self.disarm_close(cx);
            // KeyDown 전파를 멈춰야 WM_SYSKEYDOWN이 시스템 메뉴나 창 닫기로 가지 않는다.
            cx.stop_propagation();
            if matches!(key, LocalKey::Capslock { .. }) && !window.is_window_active() {
                return;
            }
            match record_key(
                key,
                &shifted,
                field == exile_core::settings::SettingKey::GamePassiveTree,
            ) {
                RecordOutcome::Pending => return,
                RecordOutcome::Unsupported => self.edits.unsupported_key(),
                RecordOutcome::Cancel => {
                    self.edits.cancel_recording();
                }
                RecordOutcome::Recorded(hotkey) => {
                    self.consume_recorded_repeats = true;
                    self.edits.recorded(field, hotkey);
                }
            }
            cx.notify();
            return;
        }
        let is_tab = matches!(key, LocalKey::Down { keystroke, .. } if keystroke.key == "tab");
        if closes_settings(
            self.hotkey.as_ref(),
            window.is_window_active(),
            key,
            &shifted,
        ) {
            cx.stop_propagation();
            self.request_close(cx);
        } else if is_tab {
            self.disarm_close(cx);
        }
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_rendered_input_focus(window, cx);
        let scale = window.scale_factor();
        let selected_section = self.section.get();
        let theme = cx.global::<Theme>();
        let content = match selected_section {
            SettingsSection::General => self.general_section(scale, cx),
            SettingsSection::Client => self.client_section(scale, cx),
            SettingsSection::Hotkeys => self.hotkey_section(scale, cx),
            SettingsSection::Advanced => self.advanced_section(scale, cx),
            SettingsSection::Guide => self.guide_section(
                window.viewport_size().width >= theme.px(770., scale),
                scale,
                cx,
            ),
            SettingsSection::MapInfo => self.map_info_controls(scale, cx),
            SettingsSection::ChatMacros => self.chat_macro_section(scale, cx),
            SettingsSection::SearchStrings => self.search_section(scale, cx),
        };
        let border = theme::px(theme::BORDER_WIDTH, scale);
        let mut nav = div()
            .id("settings-nav")
            .bg(theme::SETTINGS_CHROME)
            .border_r(border)
            .border_color(theme::SETTINGS_DIVIDER)
            .w(theme.px(156., scale))
            .py(theme.px(12., scale))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll)
            .gap(theme.px(2., scale));
        for (index, ((label, sections), caption)) in SettingsSection::GROUPS
            .into_iter()
            .zip(["BASICS", "FEATURES"])
            .enumerate()
        {
            if index > 0 {
                nav = nav.child(
                    div()
                        .flex_shrink_0()
                        .mx(theme.px(10., scale))
                        .my(theme.px(8., scale))
                        .h(border)
                        .bg(theme::SETTINGS_DIVIDER),
                );
            }
            nav = nav.child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(theme.px(7., scale))
                    .py(theme.px(4., scale))
                    .px(theme.px(20., scale))
                    .text_size(theme.px(11., scale))
                    .line_height(theme.px(16., scale))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::SETTINGS_LABEL)
                    .debug_selector(move || format!("settings-group-{label}"))
                    .child(label)
                    .child(
                        div()
                            .font_weight(FontWeight::NORMAL)
                            .text_size(theme.px(10., scale))
                            .text_color(theme::SETTINGS_PLACEHOLDER)
                            .child(caption),
                    ),
            );
            for section in sections {
                if section == SettingsSection::MapInfo && !self.poe1 {
                    continue;
                }
                let selected = section == selected_section;
                let off = self.feature_is_off(section);
                nav = nav.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_shrink_0()
                        .h(theme.px(32., scale))
                        .ml(theme.px(10., scale))
                        .pl(theme.px(8., scale))
                        .pr(theme.px(6., scale) + theme::px(TRACK_WIDTH, scale))
                        .rounded_l(theme.px(4., scale))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .when(off, |row| row.text_color(theme::SETTINGS_LABEL))
                        .when(selected, |row| {
                            row.bg(theme::SETTINGS_CHOICE)
                                .border_r(border)
                                .border_color(theme::SETTINGS_GOLD_RULE)
                                .text_color(theme::SETTINGS_ACCENT_TEXT)
                                .font_weight(FontWeight::BOLD)
                        })
                        .when(!selected, |row| {
                            row.hover(|style| {
                                style
                                    .bg(theme::SETTINGS_CONTROL_HOVER)
                                    .text_color(theme::SETTINGS_TITLE)
                            })
                        })
                        .debug_selector(move || format!("settings-section-{}", section.label()))
                        .id(section.label())
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .on_click(cx.listener(move |this, click, window, cx| {
                            if !(matches!(click, ClickEvent::Keyboard(_)) || is_left_click(click))
                                || this.section.get() == section
                                || this.any_composing(cx)
                            {
                                return;
                            }
                            this.character.update(cx, |view, _| view.reset());
                            this.edits.cancel_recording();
                            this.section.set(section);
                            this.content_scroll
                                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                            if section == SettingsSection::SearchStrings {
                                this.enter_search(cx);
                            }
                            if section == SettingsSection::General {
                                this.scroll_to_current_font();
                                let target = this.input.read(cx).focus_handle(cx);
                                if !this.defer_input_focus(&target, window, cx) {
                                    window.focus(&target, cx);
                                }
                            } else {
                                this.pending_input_focus = None;
                                window.focus(&this.focus_handle, cx);
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .w(theme.px(11., scale))
                                        .mr(theme.px(8., scale))
                                        .text_size(theme.px(10., scale))
                                        .text_color(if selected {
                                            theme::SETTINGS_ACCENT_TEXT
                                        } else {
                                            theme::SETTINGS_PLACEHOLDER
                                        })
                                        .child(if selected { "◆" } else { "◇" }),
                                )
                                .child(section.label()),
                        )
                        .when(off, |row| {
                            row.child(
                                div()
                                    .text_size(theme.px(11., scale))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme::SETTINGS_PLACEHOLDER)
                                    .child("끔"),
                            )
                        }),
                );
            }
        }
        let save_error = self.settings.read(cx).save_error().map(SharedString::from);
        let frame = theme::panel_frame(theme, scale)
            .size_full()
            .gap_0()
            .bg(theme::SETTINGS_BACKGROUND)
            .border_color(theme::SETTINGS_CONTROL_BORDER)
            .text_color(theme::SETTINGS_BODY_TEXT)
            .line_height(theme.px(19., scale))
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_key(
                    LocalKey::Down {
                        keystroke: &event.keystroke,
                        is_held: event.is_held,
                    },
                    window,
                    cx,
                );
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    let was_on = std::mem::replace(&mut this.capslock, event.capslock.on);
                    this.handle_key(LocalKey::Capslock { was_on, event }, window, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .bg(theme::SETTINGS_CHROME)
                    .border_b(border)
                    .border_color(theme::SETTINGS_GOLD_RULE)
                    .pr(theme.px(6., scale))
                    .h(theme.px(38., scale))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .self_stretch()
                            .flex_auto()
                            .gap(theme.px(8., scale))
                            .px(theme.px(14., scale))
                            .text_size(theme.px(13., scale))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::SETTINGS_TITLE)
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                div()
                                    .text_size(theme.px(11., scale))
                                    .text_color(theme::SETTINGS_ACCENT)
                                    .child("◆"),
                            )
                            .child("설정"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.px(28., scale))
                            .pb(theme.px(1., scale))
                            .rounded(theme.px(5., scale))
                            .text_color(theme::SETTINGS_LABEL)
                            .cursor_pointer()
                            .hover(|style| {
                                style.bg(theme::SETTINGS_EMBER).text_color(gpui::white())
                            })
                            .child("✕")
                            .debug_selector(|| "settings-close".into())
                            .id("settings-close")
                            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                            .on_click(cx.listener(|this, click, _, cx| {
                                if (matches!(click, ClickEvent::Keyboard(_))
                                    || is_left_click(click))
                                    && !this.any_composing(cx)
                                {
                                    this.request_close(cx);
                                }
                            })),
                    ),
            )
            .child(div().flex_shrink_0().h(border).bg(theme::SETTINGS_INK_EDGE))
            .when(self.close_armed, |frame| {
                frame.child(
                    theme::settings_notice(true, theme, scale)
                        .debug_selector(|| "settings-close-warning".into())
                        .child("저장하지 않은 변경이 있습니다. 다시 닫으면 버립니다"),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_auto()
                    .min_h_0()
                    // Let the click finish before removing the warning and shifting the form.
                    .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.disarm_close(cx)))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_shrink_0()
                            .min_h_0()
                            .child(nav)
                            .child(vertical_scrollbar(&self.nav_scroll, "settings-nav", scale)),
                    )
                    .child({
                        let content = div()
                            .id(selected_section.token())
                            .flex()
                            .flex_col()
                            .flex_auto()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.content_scroll)
                            .px(theme.px(20., scale))
                            .pt(theme.px(14., scale))
                            .pb(theme.px(10., scale))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_shrink_0()
                                    .mb(theme.px(10., scale))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(theme.px(20., scale))
                                            .line_height(theme.px(26., scale))
                                            .text_color(theme::SETTINGS_TITLE)
                                            .child(selected_section.label()),
                                    )
                                    .child(
                                        theme::settings_secondary(theme, scale)
                                            .line_height(theme.px(16., scale))
                                            .child(selected_section.description()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(theme.px(5., scale))
                                            .mt(theme.px(5., scale))
                                            .h(theme.px(10., scale))
                                            .child(
                                                div()
                                                    .w(theme.px(22., scale))
                                                    .h(border)
                                                    .bg(theme::SETTINGS_GOLD_RULE),
                                            )
                                            .child(
                                                div()
                                                    .text_size(theme.px(8., scale))
                                                    .line_height(theme.px(10., scale))
                                                    .text_color(theme::SETTINGS_ACCENT)
                                                    .child("◆"),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .h(border)
                                                    .bg(theme::SETTINGS_GOLD_RULE),
                                            ),
                                    ),
                            )
                            .child(content)
                            .when_some(save_error, |content, error| {
                                content.child(
                                    theme::settings_notice(false, theme, scale)
                                        .debug_selector(|| "settings-save-error".into())
                                        .child(error),
                                )
                            })
                            .when(
                                matches!(
                                    selected_section,
                                    SettingsSection::General
                                        | SettingsSection::Client
                                        | SettingsSection::Hotkeys
                                        | SettingsSection::Advanced
                                        | SettingsSection::ChatMacros
                                ) || (selected_section == SettingsSection::MapInfo
                                    && self.feature_is_off(selected_section)),
                                |content| {
                                    content.child(
                                        div()
                                            .flex_shrink_0()
                                            .mt(theme.px(4., scale))
                                            .text_center()
                                            .text_size(theme.px(10., scale))
                                            .text_color(theme::SETTINGS_CARD_BORDER)
                                            .child("─── ◆ ───"),
                                    )
                                },
                            );
                        div()
                            .relative()
                            .flex()
                            .flex_auto()
                            .min_w_0()
                            .min_h_0()
                            .child(content)
                            .child(vertical_scrollbar(
                                &self.content_scroll,
                                "settings-content",
                                scale,
                            ))
                    }),
            );
        frame.when(self.edits.show_band(), |frame| {
            let band = self.apply_band(scale, cx);
            frame.child(band.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                this.disarm_close(cx);
            })))
        })
    }
}
