use crate::ui::widgets::Pressable as _;
use gpui::{
    Bounds, Context, EntityInputHandler as _, FontWeight, ModifiersChangedEvent, PathBuilder,
    Pixels, Point, Render, Rgba, Window, WindowControlArea, canvas, div, point, prelude::*, px,
};

use super::{
    LocalKey, SettingsSection, SettingsWindow, closes_settings, help::section_help, layers::Layer,
};
use crate::copy::status;
use crate::ui::{
    hotkey_record::{RecordOutcome, allows_esc, record_key},
    theme::{self, Theme},
    widgets::{self, TRACK_WIDTH},
};

impl SettingsSection {
    fn description(self) -> &'static str {
        match self {
            Self::General => "오버레이 글꼴과 공통 단축키",
            Self::Hotkeys => "모든 기능의 단축키와 길게 누르는 시간",
            Self::Advanced => "게임 경로, 실행 파일, 키 입력 간격, 화면 감지와 디버그 옵션",
            Self::Guide => "캠페인 진행 단계와 가이드 오버레이 표시 방식",
            Self::MapInfo => "지도 모드를 위험도별로 표시하는 방식",
            Self::MapTracker => "맵 시간과 완료 기록",
            Self::CheatSheets => "게임 내 참고표와 열기 단축키",
            Self::Qol => "스티커 메모와 알람 프리셋",
            Self::RuneNinja => "PoE2 룬형성 시세와 문자 인식",
            Self::StashNinja => "보관함 탭 칸 위에 poe.ninja 시세 표시",
            Self::Anoints => "보유 재고로 가능한 조합",
            Self::ChatMacros => "빠른 이동 목적지, 채팅 명령과 실행 단축키",
            Self::SearchStrings => "게임 검색창에 붙여넣을 정규식",
        }
    }
}

impl SettingsWindow {
    /// 창 어디를 누르든 [`Self::press_anywhere`]를 먼저 부른다. 띠, 모달, 떠 있는 목록이 뒤쪽의
    /// 마우스를 막으므로 요소의 영역에 매이지 않고 받는다. 가장 먼저 그려야 먼저 받는다.
    fn press_tracker(cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        view.update(cx, |this, cx| this.press_anywhere(event, window, cx))
                            .ok();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// 조합 중인 글자를 확정한다.
    fn press_anywhere(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composing = self
            .text_inputs(cx)
            .filter(|input| input.read(cx).is_composing())
            .cloned()
            .collect::<Vec<_>>();
        for input in composing {
            input.update(cx, |input, cx| input.unmark_text(window, cx));
        }
        if event.button == gpui::MouseButton::Left {
            self.size_blur = super::SizeBlur::Pressed;
        }
    }

    pub(super) fn select_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_floating(window, cx);
        self.conditions_hold.clear();
        self.character
            .update(cx, |view, _| view.reset_view_drafts());
        self.section.set(section);
        if section == SettingsSection::RuneNinja {
            self.load_ocr_languages(cx);
        }
        self.help_open = false;
        self.content_scroll.set_offset(point(px(0.), px(0.)));
        if section == SettingsSection::SearchStrings {
            self.enter_search(cx);
        }
        if section == SettingsSection::CheatSheets {
            self.refresh_user_sheets(cx);
        }
        self.diagnostics_feedback.clear();
        self.guide_transfer_done = None;
        self.shortcut_error = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn handle_key(&mut self, key: LocalKey<'_>, window: &mut Window, cx: &mut Context<Self>) {
        if let LocalKey::Down { is_held, .. } = key {
            if self.consume_recorded_repeats && is_held {
                cx.stop_propagation();
                return;
            }
            if !is_held {
                self.consume_recorded_repeats = false;
            }
        }
        if let LocalKey::Down { keystroke, .. } = key
            && (matches!(keystroke.key.as_str(), "enter" | "escape")
                || (keystroke.modifiers.alt && matches!(keystroke.key.as_str(), "up" | "down")))
            && self
                .text_inputs(cx)
                .any(|input| input.read(cx).is_composing())
        {
            return;
        }
        let mapper = cx.keyboard_mapper().clone();
        let shifted = move |keystroke| mapper.map_key_equivalent(keystroke, false).inner().clone();
        let escape = matches!(key, LocalKey::Down { keystroke, .. } if keystroke.key == "escape");
        match self.top_layer() {
            // 기록하는 동안의 ESC는 아래 `record_key`가 취소인지 키인지 정한다.
            Some(Layer::Recording) => {}
            Some(layer) if escape => {
                cx.stop_propagation();
                self.close_layer(layer, window, cx);
                return;
            }
            Some(Layer::Menu) if matches!(key, LocalKey::Down { .. }) => self.close_menu(cx),
            Some(
                Layer::Menu
                | Layer::AreaPicker
                | Layer::CharacterModal
                | Layer::FontModal
                | Layer::PresetDraft,
            )
            | None => {}
        }
        if let Some(target) = self.edits.recording_target() {
            self.disarm_close(cx);
            // KeyDown 전파를 멈춰야 WM_SYSKEYDOWN이 시스템 메뉴나 창 닫기로 가지 않는다.
            cx.stop_propagation();
            if matches!(key, LocalKey::Capslock { .. }) && !window.is_window_active() {
                return;
            }
            let allow_esc = matches!(
                target,
                exile_core::settings::HotkeyTarget::Setting(field) if allows_esc(field)
            );
            match record_key(key, &shifted, allow_esc) {
                RecordOutcome::Pending => return,
                RecordOutcome::Unsupported => self.edits.unsupported_key(),
                RecordOutcome::Cancel => {
                    self.edits.cancel_recording();
                }
                RecordOutcome::Recorded(hotkey) => {
                    self.consume_recorded_repeats = true;
                    self.edits.recorded(target, hotkey);
                }
            }
            cx.notify();
            return;
        }
        if self.section.get() == SettingsSection::SearchStrings
            && let LocalKey::Down { keystroke, .. } = key
            && keystroke.modifiers == gpui::Modifiers::alt()
            && matches!(keystroke.key.as_str(), "up" | "down")
        {
            // Alt alone would also reach the system menu as WM_SYSKEYDOWN.
            cx.stop_propagation();
            if !cx.has_active_drag() {
                self.search_reorder_key(keystroke.key == "down", window, cx);
            }
            return;
        }
        if self.section.get() == SettingsSection::SearchStrings
            && matches!(key, LocalKey::Down { keystroke, .. }
                if keystroke.key == "enter" && keystroke.modifiers == gpui::Modifiers::default())
            && self.search_enter(window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let tab = match key {
            LocalKey::Down { keystroke, .. } if keystroke.key == "tab" => Some(keystroke.modifiers),
            LocalKey::Down { .. } | LocalKey::Capslock { .. } => None,
        };
        if closes_settings(
            self.settings
                .read(cx)
                .running()
                .hotkeys
                .toggle_settings
                .as_ref(),
            window.is_window_active(),
            key,
            &shifted,
        ) {
            cx.stop_propagation();
            self.request_close(cx);
        } else if let Some(modifiers) = tab {
            self.disarm_close(cx);
            // 단축키 칸 사이를 옮긴다. Ctrl·Alt·Win과 함께 누른 Tab은 넘기고, 위에 뜬 것이 있으면
            // 그 뒤의 칸으로 가지 않는다.
            if self.top_layer().is_some() {
                return;
            }
            if modifiers == gpui::Modifiers::shift() {
                window.focus_prev(cx);
                cx.stop_propagation();
            } else if modifiers == gpui::Modifiers::default() {
                window.focus_next(cx);
                cx.stop_propagation();
            }
        }
    }
}

impl SettingsWindow {
    fn help_toggle(&self, scale: f32, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let open = self.help_open;
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(theme.px(24., scale))
            .mt(theme.px(1., scale))
            .rounded(theme::radius(scale))
            .border(theme::border_width(scale))
            .border_color(if open {
                theme::BONE
            } else {
                theme::LINE_STRONG
            })
            .when(open, |button| button.bg(theme::FILL_STRONG))
            .text_size(theme.px(theme::TEXT_MD, scale))
            .font_weight(FontWeight::BOLD)
            .text_color(if open { theme::BONE } else { theme::MUTED_TEXT })
            .hover(|style| style.bg(theme::FILL_STRONG).text_color(theme::BONE))
            .child("?")
            .debug_selector(move || {
                if open {
                    "settings-help-toggle-open"
                } else {
                    "settings-help-toggle"
                }
                .into()
            })
            .pressable(
                "settings-help-toggle",
                true,
                cx.listener(|this, _, _, cx| {
                    this.help_open = !this.help_open;
                    cx.notify();
                }),
            )
    }
}

fn help_box(lines: &'static [&'static str], theme: &Theme, scale: f32) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(theme.px(2., scale))
        .mb(theme.px(10., scale))
        .px(theme.px(10., scale))
        .py(theme.px(8., scale))
        .rounded(theme::radius(scale))
        .border(theme::border_width(scale))
        .border_color(theme::LINE)
        .bg(theme::SETTINGS_BOX)
        .text_color(theme::BODY_TEXT)
        .text_size(theme.px(theme::TEXT_MD, scale))
        .line_height(theme.px(17., scale))
        .debug_selector(|| "settings-help".into())
        .children(lines.iter().map(widgets::sentence))
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_rendered_input_focus(window, cx);
        if std::mem::take(&mut self.focus_preset_name) {
            let target = gpui::Focusable::focus_handle(self.preset_name.read(cx), cx);
            cx.defer_in(window, move |_, window, cx| window.focus(&target, cx));
        }
        let scale = window.scale_factor();
        self.cancel_scrolled_menu_hold();
        let context_menu = self.render_context_menu(window, scale, cx);
        if context_menu.is_none() && self.context_menu.is_some() {
            self.close_menu(cx);
        }
        let now = cx.background_executor().now();
        if (self.context_menu.is_some() && self.menu_hold.is_animating(now))
            || self.conditions_hold.is_animating(now)
        {
            window.request_animation_frame();
        }
        self.update_search_focus(window, cx);
        let has_unsaved_edits = self.has_unsaved_edits(cx);
        self.close_armed &= has_unsaved_edits;
        self.restart_blocked = self.restart_blocked && self.blocks_external_restart(cx);
        let page_message = self.active_page_message(has_unsaved_edits, cx);
        self.drop_hidden_hold(page_message.as_ref());
        let selected_section = self.section.get();
        let help = section_help(selected_section, self.poe1);
        let theme = cx.global::<Theme>();
        let bottom_padding = self.page_bottom_padding(page_message.is_some(), theme, scale);
        let content = match selected_section {
            SettingsSection::General => self.general_section(scale, cx),
            SettingsSection::Hotkeys => self.hotkeys_section(scale, cx),
            SettingsSection::Advanced => self.advanced_section(scale, cx),
            SettingsSection::Guide => self.guide_section(
                window.viewport_size().width >= theme.px(770., scale),
                scale,
                cx,
            ),
            SettingsSection::MapInfo => self.map_info_controls(scale, cx),
            SettingsSection::MapTracker => self.map_tracker_section(scale, cx),
            SettingsSection::CheatSheets => self.cheatsheets_section(scale, cx),
            SettingsSection::RuneNinja => self.rune_section(scale, cx),
            SettingsSection::StashNinja => self.stash_section(scale, cx),
            SettingsSection::Anoints => self.anoints_section(scale, cx),
            SettingsSection::Qol => self.qol_section(scale, cx),
            SettingsSection::ChatMacros => self.chat_macro_section(scale, cx),
            SettingsSection::SearchStrings => {
                self.search_section(page_message.is_some().then_some(bottom_padding), scale, cx)
            }
        };
        let border = theme::border_width(scale);
        let session = &self.session.read(cx).session;
        let subtitle = format!(
            "v{} | {}",
            env!("CARGO_PKG_VERSION"),
            session.game().label()
        );
        let pack_version = format!("데이터 팩 {}", session.pack().meta.patch);
        let game = self.game();
        let mut nav = div()
            .id("settings-nav")
            .bg(theme::SETTINGS_CHROME)
            .border_r(border)
            .border_color(theme::SETTINGS_DIVIDER)
            .w(theme.px(184., scale))
            .py(theme.px(12., scale))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h_0()
            .gap(theme.px(2., scale));
        for (index, (label, sections)) in SettingsSection::GROUPS.into_iter().enumerate() {
            if index > 0 {
                nav = nav.child(
                    widgets::divider(scale)
                        .w_auto()
                        .mx(theme.px(10., scale))
                        .my(theme.px(8., scale))
                        .bg(theme::SETTINGS_DIVIDER),
                );
            }
            nav = nav.child(
                widgets::section_title(label, theme, scale)
                    .font_weight(gpui::FontWeight::NORMAL)
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .py(theme.px(4., scale))
                    .px(theme.px(20., scale))
                    .text_size(theme.px(theme::TEXT_XS, scale))
                    .line_height(theme.px(16., scale))
                    .text_color(theme::DIM_TEXT)
                    .debug_selector(move || format!("settings-group-{label}")),
            );
            for &section in sections {
                let selected = section == selected_section;
                let off = self.feature_is_off(section);
                let no_hotkey =
                    section == SettingsSection::ChatMacros && self.chat_macros_missing_hotkey();
                nav = nav.child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme.px(4., scale))
                        .flex_shrink_0()
                        .h(theme.px(30., scale))
                        .mx(theme.px(8., scale))
                        .pl(theme.px(10., scale))
                        .pr(theme.px(6., scale) + theme::px(TRACK_WIDTH, scale))
                        .rounded(theme::radius(scale))
                        .whitespace_nowrap()
                        .when(off, |row| row.text_color(theme::SETTINGS_LABEL))
                        .when(selected, |row| {
                            widgets::selected_label(row.bg(theme::SETTINGS_CHOICE))
                                .child(widgets::selection_rail(scale))
                        })
                        .when(!selected, |row| {
                            row.hover(|style| {
                                style
                                    .bg(theme::SETTINGS_CONTROL_HOVER)
                                    .text_color(theme::SETTINGS_TITLE)
                            })
                        })
                        .debug_selector(move || format!("settings-section-{}", section.label(game)))
                        .pressable(
                            section.label(game),
                            true,
                            cx.listener(move |this, _, window, cx| {
                                if this.section.get() == section {
                                    return;
                                }
                                this.select_section(section, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .min_w_0()
                                .child(section_icon(
                                    section,
                                    if selected {
                                        theme::ACCENT
                                    } else {
                                        theme::MUTED_TEXT
                                    },
                                    theme,
                                    scale,
                                ))
                                .child(div().min_w_0().truncate().child(section.label(game))),
                        )
                        .when(off || no_hotkey, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme.px(theme::TEXT_SM, scale))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(if no_hotkey {
                                        theme::WARNING_TEXT
                                    } else {
                                        theme::SETTINGS_PLACEHOLDER
                                    })
                                    .debug_selector(move || {
                                        let state = if no_hotkey { "no-hotkey" } else { "off" };
                                        format!("settings-section-{}-{state}", section.token())
                                    })
                                    .child(if no_hotkey { "키 없음" } else { status::OFF }),
                            )
                        }),
                );
            }
        }
        nav = nav.child(div().flex_1()).child(
            div()
                .flex_shrink_0()
                .mx(theme.px(10., scale))
                .pt(theme.px(8., scale))
                .border_t(border)
                .border_color(theme::SETTINGS_DIVIDER)
                .text_size(theme.px(theme::TEXT_XS, scale))
                .text_color(theme::SETTINGS_PLACEHOLDER)
                .child(pack_version),
        );
        let frame = widgets::panel_frame(theme, scale)
            .size_full()
            .gap_0()
            .bg(theme::SETTINGS_BACKGROUND)
            .border_color(theme::SETTINGS_CONTROL_BORDER)
            .text_color(theme::SETTINGS_BODY_TEXT)
            .line_height(theme.px(19., scale))
            .track_focus(&self.focus_handle)
            .on_drag_move::<widgets::SliderDrag>(|event, window, cx| {
                if !event.event.dragging() {
                    cx.stop_active_drag(window);
                    return;
                }
                if let Some(drag) = event.dragged_item().downcast_ref::<widgets::SliderDrag>() {
                    drag.update(window, cx);
                }
            })
            .on_drop::<widgets::SliderDrag>(widgets::SliderDrag::update)
            .capture_any_mouse_up(cx.listener(|this, event: &gpui::MouseUpEvent, window, cx| {
                if event.button == gpui::MouseButton::Left {
                    this.finish_size_press(window, cx);
                }
            }))
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.finish_size_press(window, cx);
                }),
            )
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_key(
                    LocalKey::Down {
                        keystroke: &event.keystroke,
                        is_held: event.is_held,
                        numpad: exile_platform::keys::numpad_down(&event.keystroke.key),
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
            .child(Self::press_tracker(cx))
            .child(
                widgets::ledger_header_sub("Exile-GPUI 설정", Some(subtitle.into()), theme, scale)
                    .relative()
                    .bg(theme::SETTINGS_CHROME)
                    .border_color(theme::SETTINGS_GOLD_RULE)
                    .child(div().flex_1())
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .right(theme.px(38., scale))
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.px(28., scale))
                            .pb(theme.px(1., scale))
                            .rounded(theme::radius(scale))
                            .text_color(theme::SETTINGS_LABEL)
                            .hover(|style| {
                                style.bg(theme::SETTINGS_EMBER).text_color(gpui::white())
                            })
                            .child(theme::glyph::CLOSE)
                            .debug_selector(|| "settings-close".into())
                            .pressable(
                                "settings-close",
                                true,
                                cx.listener(|this, _, _, cx| {
                                    this.request_close(cx);
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_auto()
                    .min_h_0()
                    .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.disarm_close(cx)))
                    .child(
                        widgets::scroll_area(nav, &self.nav_scroll, "settings-nav", scale)
                            .flex_row()
                            .flex_shrink_0(),
                    )
                    .child({
                        let content = div()
                            .id(selected_section.token())
                            .flex()
                            .flex_col()
                            .flex_auto()
                            .min_w_0()
                            .min_h_0()
                            .when_else(
                                selected_section == SettingsSection::SearchStrings,
                                |content| {
                                    content
                                        .flex_1()
                                        .px(theme.px(super::editing::SEARCH_PAGE_PADDING, scale))
                                        .pt(theme.px(12., scale))
                                        .pb_0()
                                },
                                |content| {
                                    content
                                        .px(theme.px(20., scale))
                                        .pt(theme.px(14., scale))
                                        .pb(bottom_padding)
                                },
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .flex_shrink_0()
                                    .gap(theme.px(8., scale))
                                    .mb(theme.px(10., scale))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(theme.px(theme::TEXT_LG, scale))
                                                    .line_height(theme.px(26., scale))
                                                    .text_color(theme::SETTINGS_TITLE)
                                                    .child(selected_section.label(self.game())),
                                            )
                                            .child(
                                                widgets::settings_secondary(
                                                    selected_section.description(),
                                                    theme,
                                                    scale,
                                                )
                                                .line_height(theme.px(16., scale)),
                                            ),
                                    )
                                    .when(help.is_some(), |header| {
                                        header.child(self.help_toggle(scale, cx))
                                    }),
                            )
                            .when_some(help.filter(|_| self.help_open), |content, lines| {
                                content.child(help_box(lines, theme, scale))
                            })
                            .when(
                                selected_section == SettingsSection::SearchStrings,
                                |content| content.child(self.search_controls(scale, cx)),
                            )
                            .child(content);
                        div()
                            .relative()
                            .flex()
                            .flex_auto()
                            .min_w_0()
                            .child(
                                widgets::scroll_area(
                                    content,
                                    &self.content_scroll,
                                    "settings-content",
                                    scale,
                                )
                                .flex_row()
                                .flex_auto()
                                .min_w_0(),
                            )
                            .children(
                                page_message
                                    .map(|message| self.render_message_band(message, scale, cx)),
                            )
                    }),
            );
        let frame = frame.when(
            selected_section == SettingsSection::SearchStrings,
            |frame| {
                frame.when_some(self.search_footer(scale, cx), |frame, footer| {
                    frame.child(footer.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                        this.disarm_close(cx);
                    })))
                })
            },
        );
        frame
            .children(self.character_modal(window, scale, cx))
            .children(self.font_modal(window, scale, cx))
            .children(self.layer_backdrop(cx))
            .children(context_menu)
    }
}

fn section_icon(
    section: SettingsSection,
    color: Rgba,
    theme: &Theme,
    scale: f32,
) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .size(theme.px(14., scale))
        .mr(theme.px(8., scale))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, (), window, _| {
                    paint_section_icon(section, bounds, color, window);
                },
            )
            .size_full(),
        )
}

fn paint_section_icon(
    section: SettingsSection,
    bounds: Bounds<Pixels>,
    color: Rgba,
    window: &mut Window,
) {
    let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
    if side <= 0. {
        return;
    }
    let u = side / 16.;
    let ox = f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - side) * 0.5;
    let oy = f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - side) * 0.5;
    let p = |x: f32, y: f32| -> Point<Pixels> { point(px(ox + x * u), px(oy + y * u)) };
    let line = |path: &mut PathBuilder, a: (f32, f32), b: (f32, f32)| {
        path.move_to(p(a.0, a.1));
        path.line_to(p(b.0, b.1));
    };
    let poly = |path: &mut PathBuilder, pts: &[(f32, f32)], closed: bool| {
        if let Some((&(x0, y0), rest)) = pts.split_first() {
            path.move_to(p(x0, y0));
            for &(x, y) in rest {
                path.line_to(p(x, y));
            }
            if closed {
                path.close();
            }
        }
    };
    let circle = |path: &mut PathBuilder, cx: f32, cy: f32, r: f32| {
        let rad = point(px(r * u), px(r * u));
        path.move_to(p(cx - r, cy));
        path.arc_to(rad, px(0.), false, true, p(cx + r, cy));
        path.arc_to(rad, px(0.), false, true, p(cx - r, cy));
        path.close();
    };
    let rounded_rect = |path: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32| {
        let rad = point(px(r * u), px(r * u));
        path.move_to(p(x + r, y));
        path.line_to(p(x + w - r, y));
        path.arc_to(rad, px(0.), false, true, p(x + w, y + r));
        path.line_to(p(x + w, y + h - r));
        path.arc_to(rad, px(0.), false, true, p(x + w - r, y + h));
        path.line_to(p(x + r, y + h));
        path.arc_to(rad, px(0.), false, true, p(x, y + h - r));
        path.line_to(p(x, y + r));
        path.arc_to(rad, px(0.), false, true, p(x + r, y));
        path.close();
    };

    let mut stroke = PathBuilder::stroke(px((1.35 * u).max(1.)));
    match section {
        SettingsSection::General => {
            line(&mut stroke, (1.8, 4.6), (4.3, 4.6));
            circle(&mut stroke, 6.2, 4.6, 1.9);
            line(&mut stroke, (8.1, 4.6), (14.2, 4.6));
            line(&mut stroke, (1.8, 11.4), (7.9, 11.4));
            circle(&mut stroke, 9.8, 11.4, 1.9);
            line(&mut stroke, (11.7, 11.4), (14.2, 11.4));
        }
        SettingsSection::Hotkeys => {
            rounded_rect(&mut stroke, 1.5, 3.6, 13.0, 8.8, 1.3);
            line(&mut stroke, (4.0, 6.6), (5.2, 6.6));
            line(&mut stroke, (7.4, 6.6), (8.6, 6.6));
            line(&mut stroke, (10.8, 6.6), (12.0, 6.6));
            line(&mut stroke, (5.0, 9.5), (11.0, 9.5));
        }
        SettingsSection::Advanced => {
            poly(
                &mut stroke,
                &[
                    (8.0, 1.9),
                    (13.3, 4.95),
                    (13.3, 11.05),
                    (8.0, 14.1),
                    (2.7, 11.05),
                    (2.7, 4.95),
                ],
                true,
            );
            circle(&mut stroke, 8.0, 8.0, 2.3);
        }
        SettingsSection::Guide => {
            poly(
                &mut stroke,
                &[
                    (1.9, 3.3),
                    (6.5, 3.3),
                    (8.0, 4.6),
                    (8.0, 13.0),
                    (6.5, 11.8),
                    (1.9, 11.8),
                ],
                true,
            );
            poly(
                &mut stroke,
                &[
                    (14.1, 3.3),
                    (9.5, 3.3),
                    (8.0, 4.6),
                    (8.0, 13.0),
                    (9.5, 11.8),
                    (14.1, 11.8),
                ],
                true,
            );
        }
        SettingsSection::MapInfo => {
            poly(
                &mut stroke,
                &[
                    (1.9, 4.3),
                    (6.0, 2.5),
                    (10.0, 4.3),
                    (14.1, 2.5),
                    (14.1, 11.7),
                    (10.0, 13.5),
                    (6.0, 11.7),
                    (1.9, 13.5),
                ],
                true,
            );
            line(&mut stroke, (6.0, 2.5), (6.0, 11.7));
            line(&mut stroke, (10.0, 4.3), (10.0, 13.5));
        }
        SettingsSection::MapTracker => {
            circle(&mut stroke, 8.0, 9.0, 5.2);
            line(&mut stroke, (5.9, 1.5), (10.1, 1.5));
            line(&mut stroke, (8.0, 1.5), (8.0, 3.8));
            poly(&mut stroke, &[(8.0, 6.2), (8.0, 9.0), (10.0, 10.5)], false);
        }
        SettingsSection::Qol => {
            rounded_rect(&mut stroke, 2.7, 1.9, 10.6, 12.2, 1.3);
            line(&mut stroke, (5.0, 5.4), (11.0, 5.4));
            line(&mut stroke, (5.0, 8.3), (9.5, 8.3));
        }
        SettingsSection::RuneNinja => {
            poly(
                &mut stroke,
                &[(8., 1.), (13., 8.), (8., 15.), (3., 8.)],
                true,
            );
            line(&mut stroke, (8., 4.), (8., 12.));
        }
        SettingsSection::StashNinja => {
            rounded_rect(&mut stroke, 2.0, 2.0, 12.0, 12.0, 1.3);
            line(&mut stroke, (2.0, 6.0), (14.0, 6.0));
            line(&mut stroke, (6.0, 6.0), (6.0, 14.0));
        }
        SettingsSection::Anoints => {
            poly(
                &mut stroke,
                &[
                    (8.0, 1.9),
                    (13.0, 9.1),
                    (11.0, 13.2),
                    (5.0, 13.2),
                    (3.0, 9.1),
                ],
                true,
            );
        }
        SettingsSection::CheatSheets => {
            rounded_rect(&mut stroke, 2.7, 1.9, 10.6, 12.2, 1.3);
            line(&mut stroke, (4.8, 5.4), (11.2, 5.4));
            line(&mut stroke, (4.8, 8.3), (11.2, 8.3));
            line(&mut stroke, (4.8, 11.2), (11.2, 11.2));
            line(&mut stroke, (7.1, 5.4), (7.1, 11.2));
        }
        SettingsSection::ChatMacros => {
            let rad = point(px(1.5 * u), px(1.5 * u));
            stroke.move_to(p(3.4, 2.5));
            stroke.line_to(p(12.6, 2.5));
            stroke.arc_to(rad, px(0.), false, true, p(14.1, 4.0));
            stroke.line_to(p(14.1, 9.4));
            stroke.arc_to(rad, px(0.), false, true, p(12.6, 10.9));
            stroke.line_to(p(7.0, 10.9));
            stroke.line_to(p(3.9, 13.6));
            stroke.line_to(p(3.9, 10.9));
            stroke.line_to(p(3.4, 10.9));
            stroke.arc_to(rad, px(0.), false, true, p(1.9, 9.4));
            stroke.line_to(p(1.9, 4.0));
            stroke.arc_to(rad, px(0.), false, true, p(3.4, 2.5));
            stroke.close();
            line(&mut stroke, (4.7, 5.7), (11.3, 5.7));
            line(&mut stroke, (4.7, 8.1), (8.9, 8.1));
        }
        SettingsSection::SearchStrings => {
            circle(&mut stroke, 6.8, 6.8, 4.5);
            line(&mut stroke, (10.1, 10.1), (13.9, 13.9));
        }
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
}
