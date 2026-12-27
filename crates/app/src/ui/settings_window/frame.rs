use crate::ui::widgets::Pressable as _;
use gpui::{
    Context, EntityInputHandler as _, FontWeight, ModifiersChangedEvent, Render, Window,
    WindowControlArea, canvas, div, point, prelude::*, px,
};

use super::{LocalKey, SettingsSection, SettingsWindow, closes_settings, layers::Layer};
use crate::ui::{
    hotkey_record::{RecordOutcome, allows_esc, record_key},
    theme::{self, Theme},
    widgets,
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
            if self.feature_switch_focus.is_focused(window)
                || self.focused_control(window).is_some()
            {
                window.focus(&self.focus_handle, cx);
            }
            self.size_blur = super::SizeBlur::Pressed;
            self.page_hold_scroll_y = self.page_scroll_y();
        }
    }

    /// 홈 타일의 `키 없음`. 단축키 말고는 열 방법이 없는 기능에 키가 하나도 없을 때만 붙인다.
    /// 만능 키, 빠른 메뉴, 화면 감지로도 여는 기능은 키가 없어도 쓸 수 있다.
    pub(super) fn cannot_be_opened(&self, section: SettingsSection) -> bool {
        match section {
            SettingsSection::ChatMacros => self.chat_macros_missing_hotkey(),
            SettingsSection::General
            | SettingsSection::Hotkeys
            | SettingsSection::Advanced
            | SettingsSection::Windows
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
        if self.section.get() == SettingsSection::General {
            self.home_scroll_y = self.page_scroll_y();
        }
        self.close_floating(window, cx);
        self.finish_preset_rename(cx);
        self.conditions_hold.clear();
        self.page_hold.clear();
        // 찾기 결과가 같은 화면을 가리키면 편집 중인 줄과 되돌리기를 유지한다.
        if self.section.get() != section {
            self.added_windows.clear();
            self.timers.update(cx, |timers, _| timers.leave());
            self.map_notes.update(cx, |notes, _| notes.leave());
            self.deleted_row = None;
            self.character
                .update(cx, |view, _| view.reset_view_drafts());
        } else if section == SettingsSection::Alarm {
            self.timers.update(cx, |timers, _| timers.cancel_hold());
        }
        self.section.set(section);
        if section == SettingsSection::RuneNinja {
            self.load_ocr_languages(cx);
        }
        let scroll_y = if section == SettingsSection::General {
            self.home_scroll_y
        } else {
            px(0.)
        };
        self.content_scroll.set_offset(point(px(0.), scroll_y));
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

    // 수정키를 먼저 놓아도 같은 글쇠다. Windows에서 Shift+숫자·기호는 key()가 원래 글쇠를 준다.
    fn matches_held_close_key(
        &self,
        keystroke: &gpui::Keystroke,
        numpad: Option<bool>,
        cx: &Context<Self>,
    ) -> bool {
        self.held_close_key.as_ref().is_some_and(|(name, pad)| {
            numpad.is_none_or(|pressed| pressed == *pad)
                && cx
                    .keyboard_mapper()
                    .map_key_equivalent(keystroke.clone(), false)
                    .key()
                    == name
        })
    }

    fn handle_key(&mut self, key: LocalKey<'_>, window: &mut Window, cx: &mut Context<Self>) {
        if let LocalKey::Down {
            keystroke,
            numpad,
            is_held,
        } = key
        {
            let closing = self.matches_held_close_key(keystroke, Some(numpad), cx);
            if is_held && (self.consume_recorded_repeats || closing) {
                cx.stop_propagation();
                return;
            }
            if !is_held {
                self.consume_recorded_repeats = false;
                // 같은 키를 새로 눌러야 이전 닫기 입력의 반복이 끝난 것으로 본다.
                if closing {
                    self.held_close_key = None;
                }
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
        let escape = matches!(key, LocalKey::Down { keystroke, .. }
            if keystroke.key == "escape" && keystroke.modifiers == gpui::Modifiers::default());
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
            if let LocalKey::Down {
                keystroke, numpad, ..
            } = key
            {
                let binding = cx
                    .keyboard_mapper()
                    .map_key_equivalent(keystroke.clone(), false);
                self.held_close_key = Some((binding.key().to_owned(), numpad));
            }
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
        if layer.is_none()
            && let LocalKey::Down { keystroke, .. } = key
            && keystroke.modifiers == gpui::Modifiers::default()
            && matches!(keystroke.key.as_str(), "up" | "down")
            && self.finder.is_focused(window, cx)
            && self.is_finding(cx)
        {
            cx.stop_propagation();
            self.move_finder_selection(keystroke.key == "down", window, cx);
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
            // Ctrl·Alt·Win과 함께 누른 Tab은 넘기고, 위에 뜬 것이 있으면 그 뒤로 가지 않는다.
            if self.top_layer().is_some() {
                return;
            }
            if modifiers == gpui::Modifiers::shift() {
                window.focus_prev(cx);
            } else if modifiers == gpui::Modifiers::default() {
                window.focus_next(cx);
            } else {
                return;
            }
            cx.stop_propagation();
            if self.feature_switch_focus.is_focused(window) {
                self.content_scroll.set_offset(point(px(0.), px(0.)));
                window.refresh();
            } else if let Some(bounds) = self.focused_control(window) {
                let viewport = self.content_scroll.bounds();
                let bottom = viewport.bottom() - self.message_band_height.get();
                let margin = cx.global::<Theme>().px(6., window.scale_factor());
                let shift = (viewport.top() + margin - bounds.top()).max(px(0.))
                    + (bottom - margin - bounds.bottom()).min(px(0.));
                if shift != px(0.) {
                    self.content_scroll
                        .set_offset(self.content_scroll.offset() + point(px(0.), shift));
                    window.refresh();
                }
            }
        }
    }

    fn focused_control(&self, window: &Window) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.control_focus
            .borrow()
            .values()
            .find(|slot| slot.handle.is_focused(window))
            .map(|slot| slot.bounds.get())
    }

    pub(super) fn option_switch(
        &self,
        button: gpui::Stateful<gpui::Div>,
        label: &'static str,
        checked: bool,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.global::<Theme>();
        let border = theme::border_width(scale);
        let inset = theme.px(4., scale);
        button
            .role(gpui::Role::Switch)
            .aria_label(label)
            .aria_toggled(checked.into())
            .when(enabled, |button| {
                let button = button
                    .rounded(theme.radius(theme::Radius::Control, scale))
                    .px(inset)
                    .mx(-(inset + border));
                self.focusable_control(button, scale, cx)
            })
    }

    pub(super) fn focusable_control(
        &self,
        button: gpui::Stateful<gpui::Div>,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let color = cx.global::<Theme>().colors.focus_border;
        let id = gpui::Element::id(&button).expect("설정 단추의 ID");
        let mut controls = self.control_focus.borrow_mut();
        let slot = controls.entry(id).or_insert_with(|| super::ControlFocus {
            handle: cx.focus_handle().tab_stop(true),
            bounds: Default::default(),
        });
        let bounds = slot.bounds.clone();
        button
            .track_focus(&slot.handle)
            .border(theme::border_width(scale))
            .border_color(gpui::transparent_black())
            .focus_visible(move |style| style.border_color(color))
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            )
    }

    fn navigation_button(
        &self,
        section: SettingsSection,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.global::<Theme>();
        let home = section == SettingsSection::General;
        let selected = !self.is_finding(cx) && self.section.get() == section;
        let kind = if selected {
            widgets::ButtonKind::On
        } else {
            widgets::ButtonKind::Normal
        };
        let label = div()
            .flex()
            .items_center()
            .gap(theme.px(6., scale))
            .when(home, |button| {
                button.child(widgets::icon(widgets::Icon::Left, theme.px(16., scale)))
            })
            .child(section.label(self.game()));
        widgets::settings_control_content(label, kind, theme, scale)
            .h(theme.px(32., scale))
            .debug_selector(move || {
                if home {
                    "settings-page-home".into()
                } else {
                    format!("settings-section-{}", section.token())
                }
            })
            .pressable(
                ("settings-navigation", section as usize),
                true,
                cx.listener(move |this, _, window, cx| {
                    this.disarm_close(cx);
                    this.select_external_section(section, window, cx);
                }),
            )
    }

    fn header(&self, window: &Window, scale: f32, cx: &Context<Self>) -> gpui::Div {
        let theme = cx.global::<Theme>();
        let compact = window.viewport_size().width < theme.px(720., scale);
        let game = self.game();
        let border = theme::border_width(scale);
        let gap = theme.px(if compact { 6. } else { 8. }, scale);
        let home = self.section.get() == SettingsSection::General && !self.is_finding(cx);
        let title = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(theme.px(32., scale))
            .mr(theme.px(4., scale))
            .text_size(theme.px(theme::TEXT_HEAD, scale))
            .font_weight(FontWeight::BOLD)
            .whitespace_nowrap()
            .child(if compact {
                "Exile-GPUI"
            } else {
                "Exile-GPUI 설정"
            })
            .debug_selector(|| "settings-section-general".into())
            .when(home, |title| {
                title.window_control_area(WindowControlArea::Drag)
            })
            .pressable(
                "settings-title",
                !home,
                cx.listener(|this, _, window, cx| {
                    this.disarm_close(cx);
                    this.select_external_section(SettingsSection::General, window, cx);
                }),
            );
        let row = || div().flex().items_center().gap(gap).min_w_0();
        let primary = row().child(title).child(self.finder_bar(window, scale, cx));
        let pack = &self.session.read(cx).session.pack().meta.patch;
        let shortcuts = row()
            .child(self.navigation_button(SettingsSection::Hotkeys, scale, cx))
            .child(self.navigation_button(SettingsSection::Advanced, scale, cx))
            .when(compact, |row| {
                row.child(
                    div()
                        .flex_1()
                        .h(theme.px(32., scale))
                        .window_control_area(WindowControlArea::Drag),
                )
            })
            .child(
                widgets::ledger_tag(game.label(), theme.colors.text, theme, scale)
                    .rounded(theme.radius(theme::Radius::Key, scale))
                    .px(theme.px(6., scale))
                    .border(border)
                    .font_weight(FontWeight::SEMIBOLD)
                    .border_color(theme.colors.text)
                    .debug_selector(|| "settings-current-game".into()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text)
                    .window_control_area(WindowControlArea::Drag)
                    .debug_selector(|| "settings-pack-version".into())
                    .child(format!("데이터 팩 {pack}")),
            );
        let close = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(theme.px(32., scale))
            .rounded(theme.radius(theme::Radius::Control, scale))
            .text_color(theme.colors.muted_text)
            .hover(|style| {
                style
                    .bg(theme.colors.settings_control)
                    .text_color(theme.colors.text)
            })
            .child(widgets::icon(widgets::Icon::Close, theme.px(16., scale)))
            .debug_selector(|| "settings-close".into())
            .pressable(
                "settings-close",
                true,
                cx.listener(|this, _, _, cx| {
                    this.request_close(cx);
                }),
            );
        let header = if compact {
            div()
                .flex()
                .flex_col()
                .gap(gap)
                .child(primary.child(close))
                .child(shortcuts)
        } else {
            primary.child(shortcuts).child(close)
        };
        let drag_strip = |selector: &'static str| {
            div()
                .h(theme.px(if compact { 6. } else { 12. }, scale))
                .window_control_area(WindowControlArea::Drag)
                .debug_selector(move || selector.into())
        };
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(drag_strip("settings-drag-top"))
            .child(header.px(theme.px(if compact { 8. } else { 16. }, scale)))
            .child(drag_strip("settings-drag-bottom"))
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
            SettingsSection::Windows => self.window_overrides(window, scale, cx),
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
                self.search_section(window, has_band.then_some(bottom_padding), scale, cx)
            }
        };
        let main_switch = self.main_switch(selected_section);
        let off = main_switch.is_some() && self.feature_is_off(selected_section);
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
                        .px(theme.px(16., scale))
                        .pt(theme.px(2., scale))
                        .pb(bottom_padding)
                },
            )
            .children((selected_section != SettingsSection::General).then(|| {
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(theme.px(10., scale))
                    .min_h(theme.px(32., scale))
                    .mb(theme.px(theme::SETTINGS_GROUP_GAP, scale))
                    .child(self.navigation_button(SettingsSection::General, scale, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.px(theme::TEXT_HEAD, scale))
                            .font_weight(FontWeight::BOLD)
                            .line_height(theme.px(26., scale))
                            .text_color(theme.colors.text)
                            .debug_selector(|| "settings-page-title".into())
                            .child(selected_section.label(self.game())),
                    )
                    .children(main_switch.map(|key| self.page_switch(key, scale, cx)))
            }))
            .children((off || how_to_open.is_some()).then(|| {
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap_x(theme.px(16., scale))
                    .gap_y(theme.px(4., scale))
                    .mb(theme.px(theme::SETTINGS_GROUP_GAP, scale))
                    .when(off, |row| {
                        let hint = if selected_section == SettingsSection::Guide {
                            "가이드 설정을 바꾸려면 가이드를 켜세요"
                        } else {
                            "설정을 바꾸려면 먼저 기능을 켜세요"
                        };
                        row.child(
                            widgets::settings_secondary(hint, theme, scale)
                                .text_color(theme.colors.text)
                                .debug_selector(|| "settings-enable-hint".into()),
                        )
                    })
                    .children(how_to_open)
            }))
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
        let finding = self.is_finding(cx);
        let show_search = !finding && self.section.get() == SettingsSection::SearchStrings;
        if show_search {
            self.update_search_focus(window, cx);
            self.prepare_search_render(cx);
        }
        let has_unsaved_edits = self.has_unsaved_edits(cx);
        self.close_armed &= has_unsaved_edits;
        self.restart_blocked = self.restart_blocked && self.blocks_external_restart(cx);
        let page_message = self.active_page_message(has_unsaved_edits, cx);
        if page_message.is_none() {
            self.message_band_height.set(px(0.));
        }
        self.drop_hidden_hold(page_message.as_ref());
        let content = if finding {
            self.finder_results(scale, page_message.is_some(), cx)
        } else {
            let page = self.page_content(window, scale, page_message.is_some(), cx);
            if let Some((_, anchor)) = self.reveal.take() {
                anchor.scroll_to(window, cx);
                window.on_next_frame(|window, _| window.refresh());
            }
            page
        };
        let footer = if show_search {
            self.search_footer(scale, cx)
        } else {
            None
        };
        let theme = cx.global::<Theme>();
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
            .capture_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _, cx| {
                // 일반 Enter와 숫자패드 Enter의 해제는 구별할 수 없어 여기서 반복 차단을 풀지 않는다.
                if this.matches_held_close_key(&event.keystroke, None, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    let was_on = std::mem::replace(&mut this.capslock, event.capslock.on);
                    this.handle_key(LocalKey::Capslock { was_on, event }, window, cx);
                }),
            )
            .child(Self::press_tracker(cx))
            .child(self.header(window, scale, cx))
            .child(
                div()
                    .flex()
                    .flex_auto()
                    .min_h_0()
                    .capture_any_mouse_up(cx.listener(|this, _, _, cx| this.disarm_close(cx)))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_auto()
                            .min_w_0()
                            .child(content)
                            .children(page_message.map(|message| {
                                self.render_message_band(message, footer.is_some(), scale, cx)
                            })),
                    ),
            );
        let frame = frame.when_some(footer, |frame, footer| {
            frame.child(footer.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                this.disarm_close(cx);
            })))
        });
        frame
            .children(self.character_modal(window, scale, cx))
            .children(self.layer_backdrop(cx))
            .children(context_menu)
            .children(self.render_note_color_popup(scale, cx))
    }
}
