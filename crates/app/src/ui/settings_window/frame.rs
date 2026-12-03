use std::rc::Rc;

use exile_core::geometry::physical_height_ceil;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Context, Element, ElementId,
    Focusable as _, GlobalElementId, InspectorElementId, LayoutId, ModifiersChangedEvent, Pixels,
    Render, SharedString, Style, Window, WindowControlArea, div, prelude::*, relative, size,
};

use super::{
    ERROR_TEXT, LocalKey, SettingsFit, SettingsSection, SettingsWindow, closes_settings, editing,
};
use crate::ui::{
    hotkey_record::{RecordOutcome, record_key},
    map_info::is_left_click,
    theme::{self, ButtonKind, Theme},
};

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
        self.label_width = editing::measure_labels(selected_section, theme, scale, window);
        let content = match selected_section {
            SettingsSection::General => self.general_section(scale, cx),
            SettingsSection::Client => self.client_section(scale, cx),
            SettingsSection::Hotkeys => self.hotkey_section(scale, cx),
            SettingsSection::ScreenChecks => self.screen_section(scale, cx),
            SettingsSection::Guide => self.guide_section(scale, cx),
            SettingsSection::SearchStrings => self.search_section(scale, cx),
        };
        let mut nav = div()
            .id("settings-nav")
            .px(theme.px(5., scale))
            .py(theme.px(4., scale))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h_0()
            .overflow_y_scroll()
            .gap(theme.px(2., scale));
        for section in SettingsSection::ALL {
            let row = theme::settings_choice(section == selected_section, theme, scale);
            nav = nav.child(
                theme::settings_hover(row)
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
                        this.remeasure = true;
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
                    .child(section.label()),
            );
        }
        let save_error = self.settings.read(cx).save_error().map(SharedString::from);
        let frame = theme::panel_frame(theme, scale)
            .gap_0()
            .text_color(gpui::white())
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
                    .pr(theme.px(3., scale))
                    .min_h(theme.px(22., scale))
                    .child(
                        theme::title_row()
                            .flex_auto()
                            .text_color(gpui::white())
                            .px(theme.px(10., scale))
                            .py(theme.px(4., scale))
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        theme::settings_button("✕", ButtonKind::Normal, theme, scale)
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
            .when(self.close_armed, |frame| {
                frame.child(
                    theme::padded(div(), theme, scale)
                        .flex_shrink_0()
                        .text_color(gpui::rgb(ERROR_TEXT))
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
                    .child(nav)
                    .child(
                        theme::padded(div(), theme, scale)
                            .id(selected_section.token())
                            .flex()
                            .flex_col()
                            .flex_auto()
                            .min_w_0()
                            .min_h_0()
                            .overflow_scroll()
                            .child(content)
                            .when_some(save_error, |content, error| {
                                content.child(
                                    div()
                                        .text_color(gpui::rgb(ERROR_TEXT))
                                        .debug_selector(|| "settings-save-error".into())
                                        .child(error),
                                )
                            }),
                    ),
            );
        let frame = frame.when(self.edits.show_band(), |frame| {
            let band = self.apply_band(scale, cx);
            frame.child(band.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                this.disarm_close(cx);
            })))
        });
        let remeasure = std::mem::take(&mut self.remeasure);
        let Some(fit) = &self.fit else {
            return frame.size_full().into_any_element();
        };
        let (max_w, max_h) = fit.limits.get();
        let frame = frame
            .max_w(theme::px(max_w as f32, scale))
            .max_h(theme::px(max_h as f32, scale));
        let frozen = !remeasure && self.input_focused();
        let frame = if let Some((_, (w, h))) = fit.measured.get().filter(|_| frozen) {
            frame
                .w(theme::px(w as f32, scale))
                .h(theme::px(h as f32, scale))
        } else {
            frame
        };
        FittedSettings {
            frame: frame.into_any_element(),
            update: (!frozen).then(|| (fit.clone(), selected_section)),
        }
        .into_any_element()
    }
}

struct FittedSettings {
    frame: AnyElement,
    update: Option<(Rc<SettingsFit>, SettingsSection)>,
}

impl Element for FittedSettings {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let measured = self.frame.layout_as_root(
            size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            window,
            cx,
        );
        if let Some((fit, section)) = &self.update {
            let scale = window.scale_factor();
            let sample = Some((
                *section,
                (
                    physical_height_ceil(measured.width.into(), scale),
                    physical_height_ceil(measured.height.into(), scale),
                ),
            ));
            if fit.measured.replace(sample) != sample {
                let _ = fit.updates.try_send(());
            }
        }
        self.frame.prepaint_at(bounds.origin, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.frame.paint(window, cx);
    }
}
