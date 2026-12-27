use crate::ui::widgets::Pressable as _;
use gpui::{
    Context, EntityInputHandler as _, FontWeight, ModifiersChangedEvent, Render, Window,
    WindowControlArea, canvas, div, point, prelude::*, px,
};

use super::{LocalKey, SettingsSection, SettingsWindow, closes_settings, layers::Layer};
use crate::ui::{
    hotkey_record::{RecordOutcome, allows_esc, record_key},
    theme::{self, Theme},
    widgets::{self, TRACK_WIDTH},
};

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
            self.page_hold_scroll_y = self.page_scroll_y();
        }
    }

    /// 왼쪽 목록의 `키 없음`. 단축키 말고는 열 방법이 없는 기능에 키가 하나도 없을 때만 붙인다.
    /// 만능 키, 빠른 메뉴, 화면 감지로도 여는 기능은 키가 없어도 쓸 수 있다.
    fn cannot_be_opened(&self, section: SettingsSection) -> bool {
        match section {
            SettingsSection::ChatMacros => self.chat_macros_missing_hotkey(),
            SettingsSection::General
            | SettingsSection::Hotkeys
            | SettingsSection::Advanced
            | SettingsSection::Guide
            | SettingsSection::MapInfo
            | SettingsSection::MapTracker
            | SettingsSection::MapEvents
            | SettingsSection::CheatSheets
            | SettingsSection::Anoints
            | SettingsSection::RuneNinja
            | SettingsSection::StashNinja
            | SettingsSection::Memo
            | SettingsSection::Alarm
            | SettingsSection::SearchStrings => false,
        }
    }

    pub(crate) fn select_external_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.section.get() != section {
            self.select_section(section, window, cx);
        } else {
            self.finder.clear(cx);
            if self.finder.is_focused(window, cx) {
                window.focus(&self.focus_handle, cx);
            }
        }
    }

    pub(crate) fn select_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal = None;
        self.finder.clear(cx);
        self.close_floating(window, cx);
        self.finish_preset_rename(cx);
        self.added_windows.clear();
        self.conditions_hold.clear();
        self.page_hold.clear();
        self.timers.update(cx, |timers, _| timers.leave());
        self.map_notes.update(cx, |notes, _| notes.leave());
        self.deleted_row = None;
        self.character
            .update(cx, |view, _| view.reset_view_drafts());
        self.section.set(section);
        if section == SettingsSection::RuneNinja {
            self.load_ocr_languages(cx);
        }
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
        if self
            .text_inputs(cx)
            .any(|input| input.read(cx).is_composing())
        {
            return;
        }
        let mapper = cx.keyboard_mapper().clone();
        let shifted = move |keystroke| mapper.map_key_equivalent(keystroke, false).inner().clone();
        let escape = matches!(key, LocalKey::Down { keystroke, .. } if keystroke.key == "escape");
        let layer = self.top_layer();
        if escape && matches!(key, LocalKey::Down { is_held: true, .. }) {
            cx.stop_propagation();
            return;
        }
        match layer {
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
                | Layer::FontList
                | Layer::NoteColor
                | Layer::PriceLeagues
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
        if escape && !self.finder.input.read(cx).text().is_empty() {
            cx.stop_propagation();
            self.finder.clear(cx);
            return;
        }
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
            return;
        }
        if layer.is_none()
            && matches!(key, LocalKey::Down { keystroke, .. }
                if keystroke.key == "f" && keystroke.modifiers == gpui::Modifiers::control())
        {
            cx.stop_propagation();
            self.finder.focus(window, cx);
            return;
        }
        if escape {
            cx.stop_propagation();
            if !self.focus_handle.is_focused(window) {
                window.focus(&self.focus_handle, cx);
            } else if self.section.get() != SettingsSection::General {
                self.select_section(SettingsSection::General, window, cx);
            }
            return;
        }
        // 이 화면의 글쇠는 창이 먼저 받으므로, 끈 화면의 글쇠도 여기서 거른다.
        let search_page = self.section.get() == SettingsSection::SearchStrings
            && !self.is_finding(cx)
            && !self.finder.is_focused(window, cx)
            && !self.feature_is_off(SettingsSection::SearchStrings);
        if search_page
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
        if search_page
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
        if let Some(modifiers) = tab {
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
    fn page_content(
        &self,
        window: &Window,
        scale: f32,
        has_band: bool,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let selected_section = self.section.get();
        let theme = cx.global::<Theme>();
        let bottom_padding = self.page_bottom_padding(has_band, theme, scale);
        let content = match selected_section {
            SettingsSection::General => self.general_section(window, scale, cx),
            SettingsSection::Hotkeys => self.hotkeys_section(scale, cx),
            SettingsSection::Advanced => self.advanced_section(scale, cx),
            SettingsSection::Guide => self.guide_section(scale, cx),
            SettingsSection::MapInfo => self.map_info_controls(scale, cx),
            SettingsSection::MapTracker => self.map_tracker_section(scale, cx),
            SettingsSection::MapEvents => self.map_events_section(scale, cx),
            SettingsSection::CheatSheets => self.cheatsheets_section(scale, cx),
            SettingsSection::RuneNinja => self.rune_section(scale, cx),
            SettingsSection::StashNinja => self.stash_section(scale, cx),
            SettingsSection::Anoints => self.anoints_section(scale, cx),
            SettingsSection::Memo => self.memo_section(scale, cx),
            SettingsSection::Alarm => self.alarm_section(scale, cx),
            SettingsSection::ChatMacros => self.chat_macro_section(scale, cx),
            SettingsSection::SearchStrings => {
                self.search_section(has_band.then_some(bottom_padding), scale, cx)
            }
        };
        let how_to_open = self.how_to_open_line(selected_section, scale, cx);
        let content = div()
            .id(selected_section.token())
            .on_scroll(cx.listener(Self::on_page_scroll))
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
                    .items_center()
                    .flex_shrink_0()
                    .gap(theme.px(8., scale))
                    .min_h(theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale))
                    .when(how_to_open.is_none(), |title| {
                        title.mb(theme.px(10., scale))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.px(theme::TEXT_HEAD, scale))
                            .line_height(theme.px(26., scale))
                            .text_color(theme.colors.text)
                            .debug_selector(|| "settings-page-title".into())
                            .child(selected_section.label(self.game())),
                    )
                    .children(
                        self.main_switch(selected_section)
                            .map(|key| self.switch(key, true, scale, cx)),
                    ),
            )
            .children(how_to_open.map(|line| line.mb(theme.px(10., scale))))
            .child(content);
        widgets::scroll_area(content, &self.content_scroll, "settings-content", scale)
            .flex_row()
            .flex_auto()
            .min_w_0()
    }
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
        self.cancel_scrolled_page_hold();
        let context_menu = self.render_context_menu(window, scale, cx);
        if context_menu.is_none() && self.context_menu.is_some() {
            self.close_menu(cx);
        }
        let now = cx.background_executor().now();
        if (self.context_menu.is_some() && self.menu_hold.is_animating(now))
            || self.conditions_hold.is_animating(now)
            || self.page_hold.is_animating(now)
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
        let finding = self.is_finding(cx);
        let content = if finding {
            let padding =
                self.page_bottom_padding(page_message.is_some(), cx.global::<Theme>(), scale);
            self.finder_results(scale, cx).mb(padding)
        } else {
            let page = self.page_content(window, scale, page_message.is_some(), cx);
            if let Some((_, anchor)) = self.reveal.take() {
                anchor.scroll_to(window, cx);
                window.on_next_frame(|window, _| window.refresh());
            }
            page
        };
        let theme = cx.global::<Theme>();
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
            .border_r(border)
            .border_color(theme.colors.line)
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
                    widgets::divider(theme, scale)
                        .w_auto()
                        .mx(theme.px(10., scale))
                        .my(theme.px(8., scale))
                        .bg(theme.colors.line),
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
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .line_height(theme.px(16., scale))
                    .text_color(theme.colors.muted_text)
                    .debug_selector(move || format!("settings-group-{label}")),
            );
            for &section in sections.iter().filter(|section| section.shown_in(game)) {
                let selected = section == selected_section;
                let off = self.feature_is_off(section);
                let no_hotkey = self.cannot_be_opened(section);
                nav = nav.child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(theme.px(4., scale))
                        .flex_shrink_0()
                        .h(theme.px(28., scale))
                        .mx(theme.px(8., scale))
                        .pl(theme.px(10., scale))
                        .pr(theme.px(6., scale) + theme::px(TRACK_WIDTH, scale))
                        .rounded(theme.radius(theme::Radius::Control, scale))
                        .whitespace_nowrap()
                        .when(selected, |row| {
                            widgets::selected_label(row.bg(theme.colors.settings_selected), theme)
                        })
                        .when(off, |row| row.text_color(theme.colors.muted_text))
                        .when(!selected, |row| {
                            row.hover(|style| {
                                style
                                    .bg(theme.colors.settings_control_hover)
                                    .text_color(theme.colors.text)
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
                                .gap(theme.px(8., scale))
                                .when(off, |label| {
                                    label.debug_selector(move || {
                                        format!("settings-section-{}-off", section.token())
                                    })
                                })
                                .child(
                                    widgets::section_icon(section, theme.px(16., scale))
                                        .when(selected && !off, |icon| {
                                            icon.text_color(theme.colors.accent)
                                        }),
                                )
                                .child(div().min_w_0().truncate().child(section.label(game))),
                        )
                        .when(no_hotkey, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme.colors.warning_text)
                                    .debug_selector(move || {
                                        format!("settings-section-{}-no-hotkey", section.token())
                                    })
                                    .child("키 없음"),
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
                .border_color(theme.colors.line)
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .child(pack_version),
        );
        let frame = widgets::panel_frame(theme, scale)
            .rounded(theme.radius(theme::Radius::Window, scale))
            .size_full()
            .gap_0()
            .bg(theme.colors.settings_chrome)
            .border_color(theme.colors.line_strong)
            .text_color(theme.colors.text)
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
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(theme.px(10., scale))
                    .pr(theme.px(10., scale))
                    .border_b(border)
                    .border_color(theme.colors.line)
                    .child(
                        widgets::ledger_header_sub(
                            "Exile-GPUI 설정",
                            Some(subtitle.into()),
                            theme,
                            scale,
                        )
                        .min_w_0()
                        .flex_shrink(1.)
                        .border_color(gpui::transparent_black())
                        .window_control_area(WindowControlArea::Drag),
                    )
                    .child(self.finder_bar(scale, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(theme.px(28., scale))
                            .rounded(theme.radius(theme::Radius::Control, scale))
                            .text_color(theme.colors.muted_text)
                            .hover(|style| {
                                style
                                    .bg(theme.colors.danger_bg)
                                    .text_color(theme.colors.danger_text)
                            })
                            .child(widgets::icon(widgets::Icon::Close, theme.px(16., scale)))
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
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_auto()
                            .min_w_0()
                            .child(content)
                            .children(
                                page_message
                                    .map(|message| self.render_message_band(message, scale, cx)),
                            ),
                    ),
            );
        let frame = frame.when(
            !finding && selected_section == SettingsSection::SearchStrings,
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
            .children(self.layer_backdrop(cx))
            .children(context_menu)
            .children(self.render_note_color_popup(scale, cx))
    }
}
