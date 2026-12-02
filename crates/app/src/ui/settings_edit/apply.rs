use gpui::{App, Context, Div, SharedString, Window, div, prelude::*};

use super::{super::SettingsWindow, button_kind, issue};
use crate::ui::theme::{self, Theme};

impl SettingsWindow {
    pub fn apply_save_error(&self) -> Option<&str> {
        self.edits.save_error.as_deref()
    }

    fn can_apply(&self, cx: &App) -> bool {
        self.edits.changed != 0
            && !self.edits.is_saving()
            && !self.edits.pending.has_errors()
            && !self
                .edits
                .recording
                .as_ref()
                .is_some_and(|recording| recording.unsupported)
            && !self.input.read(cx).is_composing()
            && !self
                .edits
                .fields()
                .any(|field| field.entity.read(cx).is_composing())
    }

    fn apply_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_apply(cx) {
            return;
        }
        self.edits.saving = true;
        self.edits.save_error = None;
        self.edits.cancel_recording();
        window.focus(&self.focus_handle, cx);
        self.settings.update(cx, |settings, cx| {
            settings.submit_apply(self.edits.pending.pending(), self.section.get(), cx)
        });
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn apply_band(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.can_apply(cx);
        let saving = self.edits.is_saving();
        let count: SharedString = format!("변경 {}개", self.edits.changed).into();
        let control = theme::settings_button(
            if saving {
                "다시 시작하는 중…"
            } else {
                "다시 시작해서 적용"
            },
            button_kind(enabled, true),
            theme,
            scale,
        )
        .id("settings-apply")
        .debug_selector(move || {
            if enabled {
                "settings-apply"
            } else {
                "settings-apply-disabled"
            }
            .into()
        })
        .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
            if !this.can_apply(cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .when(enabled, |button| {
            button.on_click(cx.listener(|this, _, window, cx| this.apply_edits(window, cx)))
        });
        div()
            .debug_selector(|| "settings-apply-band".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .px(theme.px(9., scale))
            .py(theme.px(6., scale))
            .border_t(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::BUTTON_BORDER)
            .children(
                self.edits
                    .pending
                    .errors()
                    .iter()
                    .filter(|error| error.key.is_none())
                    .map(|error| issue(SharedString::from(error.message.as_str()), error.warning)),
            )
            .when_some(self.apply_save_error(), |band, message| {
                band.child(
                    issue(message.into(), false).debug_selector(|| "settings-apply-error".into()),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .justify_end()
                    .gap(theme.px(7., scale))
                    .child(
                        div()
                            .debug_selector(|| format!("settings-change-count:{count}"))
                            .child(count),
                    )
                    .child(
                        theme::settings_button(
                            "되돌리기",
                            button_kind(!saving, false),
                            theme,
                            scale,
                        )
                        .id("settings-revert")
                        .debug_selector(|| "settings-revert".into())
                        .when(!saving, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                this.edits.revert(cx);
                                cx.notify();
                            }))
                        }),
                    )
                    .child(control),
            )
    }
}
