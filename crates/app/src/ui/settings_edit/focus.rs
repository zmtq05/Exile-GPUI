use std::{cell::Cell, rc::Rc};

use exile_core::settings::SettingKey;
use gpui::{App, Context, Entity, EntityInputHandler as _, FocusHandle, Focusable as _, Window};

use super::super::{SettingsWindow, TextInput};

pub(in crate::ui::settings_window) struct PendingInputFocus {
    target: FocusHandle,
    frame_started: Rc<Cell<bool>>,
    root_drawn: bool,
}

#[derive(Clone, Copy)]
pub(in crate::ui::settings_window) enum InputPress {
    Left,
    Any,
    PreventDefault,
    Search,
}

impl SettingsWindow {
    pub(in crate::ui::settings_window) fn input_press(
        input: &Entity<TextInput>,
        mode: InputPress,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        let target = input.read(cx).focus_handle(cx);
        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
            if matches!(mode, InputPress::Left) && event.button != gpui::MouseButton::Left {
                return;
            }
            if matches!(mode, InputPress::Search) && this.search_busy(cx)
                || this.defer_input_focus(&target, window, cx)
            {
                if matches!(mode, InputPress::PreventDefault | InputPress::Search) {
                    window.prevent_default();
                }
                cx.stop_propagation();
            }
        })
    }

    pub(in crate::ui::settings_window) fn any_composing(&self, cx: &App) -> bool {
        self.text_inputs()
            .any(|input| input.read(cx).is_composing())
            || self.character.read(cx).is_composing_guide_name(cx)
    }

    pub(in crate::ui::settings_window) fn defer_input_focus(
        &mut self,
        target: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.focus_handle.is_focused(window)
            && let Some(pending) = &mut self.pending_input_focus
        {
            pending.target = target.clone();
            return true;
        }
        let leaving_composition = self.rendered_text_input.as_ref().is_some_and(|input| {
            let input = input.read(cx);
            input.is_composing() && &input.focus_handle(cx) != target
        });
        if !leaving_composition {
            return false;
        }
        window.focus(&self.focus_handle, cx);
        let frame_started = Rc::new(Cell::new(false));
        self.pending_input_focus = Some(PendingInputFocus {
            target: target.clone(),
            frame_started: frame_started.clone(),
            root_drawn: false,
        });
        // Key dispatch can also draw the root, outside the Windows paint that updates IME.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            frame_started.set(true);
            let _ = view.update(cx, |this, cx| {
                if this.pending_input_focus.as_ref().is_some_and(|pending| {
                    Rc::ptr_eq(&pending.frame_started, &frame_started) && pending.root_drawn
                }) {
                    this.focus_input_next_frame(window, cx, frame_started);
                }
            });
        });
        true
    }

    fn text_inputs(&self) -> impl Iterator<Item = &Entity<TextInput>> {
        [&self.input, &self.size_input, &self.map_mod_search]
            .into_iter()
            .chain(self.edits.inputs.iter().map(|field| &field.entity))
            .chain(self.search.inputs())
            .chain(self.note_inputs.iter())
            .chain(self.note_color_inputs.iter())
            .chain([
                &self.preset_input,
                &self.quick_note_input,
                &self.timer_name_input,
                &self.timer_time_input,
                &self.preset_name,
            ])
            .chain(self.map_notes.inputs())
            .chain(self.stash.inputs())
    }

    fn focused_input(&self, window: &Window, cx: &App) -> Option<&Entity<TextInput>> {
        self.text_inputs()
            .find(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    pub(in crate::ui::settings_window) fn cancel_text_selections(&self, cx: &mut Context<Self>) {
        for input in self.text_inputs() {
            input.update(cx, |input, _| input.cancel_mouse_selection());
        }
    }

    pub(in crate::ui::settings_window) fn update_rendered_input_focus(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.focused_input(window, cx).cloned();
        if self.rendered_text_input == focused {
            return;
        }
        let Some(blurred) = std::mem::replace(&mut self.rendered_text_input, focused) else {
            return;
        };
        blurred.update(cx, |input, _| input.cancel_mouse_selection());
        if blurred.read(cx).is_composing() {
            // Notify the parent observer outside the draw, when GPUI delivers notifications.
            window.defer(cx, move |window, cx| {
                blurred.update(cx, |input, cx| input.unmark_text(window, cx));
            });
        }
    }

    pub(in crate::ui::settings_window) fn focus_input_after_root_draw(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The root's on_focus runs after GPUI draws the active window without a text handler:
        // Windows `update_ime_enabled` commits and clears the previous input's IME composition here
        // before focusing the target input on the next frame (inactive test windows do not fire root on_focus).
        if let Some(pending) = &mut self.pending_input_focus
            && !pending.root_drawn
        {
            pending.root_drawn = true;
            if pending.frame_started.get() {
                let frame_started = pending.frame_started.clone();
                self.focus_input_next_frame(window, cx, frame_started);
            }
        }
    }

    fn focus_input_next_frame(
        &self,
        window: &Window,
        cx: &Context<Self>,
        frame_started: Rc<Cell<bool>>,
    ) {
        // Stay on the root until the platform frame returns and Windows updates IME.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(pending) = this
                    .pending_input_focus
                    .take_if(|pending| Rc::ptr_eq(&pending.frame_started, &frame_started))
                    && window.is_window_active()
                    && this.focus_handle.is_focused(window)
                    && pending.target.is_rendered(window)
                {
                    window.focus(&pending.target, cx);
                }
            });
        });
    }

    pub fn edit_input(&self, key: SettingKey) -> Option<&Entity<TextInput>> {
        self.edits
            .inputs
            .iter()
            .find(|field| field.key == key)
            .map(|field| &field.entity)
    }
}
