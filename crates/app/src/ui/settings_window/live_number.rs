use exile_core::settings::{
    AUTO_CLOSE_MINUTES_RANGE, GUIDE_FADE_SECONDS_RANGE, OverlayKind, SettingKey,
    VENDOR_ALERT_MAX_LEVEL_RANGE, VendorAlert,
};
use gpui::{App, Context, Div, Entity, Focusable as _, SharedString, Window, div, prelude::*};

use super::{ButtonPress, SettingsWindow, window_overrides::WindowField};
use crate::{
    copy::status,
    ui::{
        pending_settings::PendingValue,
        text_input::{TextInput, TextInputEvent},
        theme::Theme,
        widgets,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LiveNumber {
    AutoClose,
    GuideFade,
    VendorAlertLevel,
    Window(WindowField, OverlayKind),
}

pub(super) struct NumberInput {
    number: LiveNumber,
    pub(super) entity: Entity<TextInput>,
    editing: bool,
    stored_text: String,
}

struct CurrentNumber {
    value: u32,
    own: bool,
}

impl LiveNumber {
    fn all() -> impl Iterator<Item = Self> {
        let windows = [WindowField::FontSize, WindowField::Opacity]
            .into_iter()
            .flat_map(|field| {
                let kinds = field.value().kinds.iter();
                kinds.map(move |&kind| Self::Window(field, kind))
            });
        [Self::AutoClose, Self::GuideFade, Self::VendorAlertLevel]
            .into_iter()
            .chain(windows)
    }

    fn limits(self) -> (u32, u32) {
        match self {
            Self::AutoClose => (
                u32::from(*AUTO_CLOSE_MINUTES_RANGE.start()),
                u32::from(*AUTO_CLOSE_MINUTES_RANGE.end()),
            ),
            Self::GuideFade => (
                u32::from(*GUIDE_FADE_SECONDS_RANGE.start()),
                u32::from(*GUIDE_FADE_SECONDS_RANGE.end()),
            ),
            Self::VendorAlertLevel => (
                *VENDOR_ALERT_MAX_LEVEL_RANGE.start(),
                *VENDOR_ALERT_MAX_LEVEL_RANGE.end(),
            ),
            Self::Window(field, _) => {
                let range = &field.value().range;
                (u32::from(*range.start()), u32::from(*range.end()))
            }
        }
    }

    fn step(self) -> i32 {
        match self {
            Self::AutoClose => 5,
            Self::GuideFade | Self::VendorAlertLevel => 1,
            Self::Window(field, _) => i32::from(field.value().step),
        }
    }

    fn label(self, value: u32) -> String {
        match self {
            Self::AutoClose | Self::GuideFade if value == 0 => status::OFF.into(),
            Self::AutoClose => format!("{value}분"),
            Self::GuideFade => format!("{value}초"),
            Self::VendorAlertLevel => value.to_string(),
            Self::Window(field, _) => format!("{value}{}", field.value().unit),
        }
    }

    fn selector(self, part: &str) -> String {
        match self {
            Self::AutoClose => format!("settings-auto-close-{part}"),
            Self::GuideFade => format!("settings-guide-fade-{part}"),
            Self::VendorAlertLevel => format!("settings-vendor-alert-level-{part}"),
            Self::Window(field, kind) => {
                format!(
                    "settings-window-{}-{part}-{}",
                    field.value().name,
                    kind.name()
                )
            }
        }
    }

    fn value_selector(self, value: u32, own: bool) -> String {
        match self {
            Self::AutoClose | Self::GuideFade => {
                self.selector(&format!("value:{}", self.label(value)))
            }
            Self::VendorAlertLevel => format!("settings-vendor-alert-level:{value}"),
            Self::Window(field, kind) => {
                let state = if own { "own" } else { "shared" };
                let name = field.value().name;
                format!("settings-window-{name}-{}:{state}:{value}", kind.name())
            }
        }
    }

    fn parse(self, text: &str) -> Option<u32> {
        let (min, max) = self.limits();
        let value: i64 = text.trim().parse().ok()?;
        u32::try_from(value.clamp(i64::from(min), i64::from(max))).ok()
    }
}

impl NumberInput {
    fn draft(&self, cx: &App) -> Option<u32> {
        self.editing
            .then(|| self.number.parse(self.entity.read(cx).text()))
            .flatten()
    }

    fn has_typed_draft(&self, cx: &App) -> bool {
        self.editing && self.entity.read(cx).text() != self.stored_text
    }
}

impl SettingsWindow {
    pub(super) fn has_typed_numbers(&self, cx: &App) -> bool {
        self.number_inputs
            .iter()
            .any(|input| input.has_typed_draft(cx))
    }

    pub(super) fn watch_number_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for number in LiveNumber::all() {
            let entity = cx.new(|cx| {
                TextInput::new("", cx)
                    .with_stepper_style(true)
                    .with_max_chars(4)
            });
            let focus = entity.read(cx).focus_handle(cx);
            self._subscriptions.extend([
                cx.subscribe(
                    &entity,
                    move |this, _, event: &TextInputEvent, cx| match event {
                        TextInputEvent::Submit => this.commit_number(number, cx),
                    },
                ),
                cx.observe(&entity, |this, _, cx| {
                    this.disarm_close(cx);
                    cx.notify();
                }),
                cx.on_focus(&focus, window, move |this, _, cx| {
                    this.begin_number(number, cx);
                }),
                cx.on_blur(&focus, window, move |_, window, cx| {
                    cx.defer_in(window, move |this, _, cx| this.finish_number(number, cx));
                }),
            ]);
            self.number_inputs.push(NumberInput {
                number,
                entity,
                editing: false,
                stored_text: String::new(),
            });
        }
    }

    fn number_input(&mut self, number: LiveNumber) -> Option<&mut NumberInput> {
        self.number_inputs
            .iter_mut()
            .find(|input| input.number == number)
    }

    fn current_number(&self, number: LiveNumber, cx: &Context<Self>) -> CurrentNumber {
        let live = self.live(cx);
        let own = |value| CurrentNumber { value, own: true };
        match number {
            LiveNumber::AutoClose => own(u32::from(live.app.auto_close_minutes)),
            LiveNumber::GuideFade => own(u32::from(live.guide.guide_fade_seconds)),
            LiveNumber::VendorAlertLevel => {
                own(self.edits.pending.pending().vendor_alert_max_level)
            }
            LiveNumber::Window(field, kind) => {
                let field = field.value();
                let own = (field.get)(&live.ui, kind);
                let value = own.unwrap_or_else(|| (field.shared)(&live.ui));
                CurrentNumber {
                    value: u32::from(value),
                    own: own.is_some(),
                }
            }
        }
    }

    fn set_number(&mut self, number: LiveNumber, value: u32, cx: &mut Context<Self>) {
        let byte = u8::try_from(value).unwrap_or(u8::MAX);
        match number {
            LiveNumber::AutoClose => self.update_live(cx, |live| {
                live.app.auto_close_minutes = u16::try_from(value).unwrap_or(u16::MAX);
            }),
            LiveNumber::GuideFade => {
                self.update_live(cx, |live| live.guide.guide_fade_seconds = byte);
            }
            LiveNumber::VendorAlertLevel => {
                let off = self.edits.pending.pending().vendor_alert == VendorAlert::Off;
                if !off && !self.is_applying(cx) {
                    self.edits
                        .set(SettingKey::VendorAlertMaxLevel, PendingValue::Number(value));
                    cx.notify();
                }
            }
            LiveNumber::Window(field, kind) => {
                self.update_live(cx, |live| {
                    (field.value().set)(&mut live.ui, kind, Some(byte))
                });
            }
        }
    }

    fn show_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        let text = self.current_number(number, cx).value.to_string();
        let Some(input) = self.number_input(number) else {
            return;
        };
        input.stored_text.clone_from(&text);
        let entity = input.entity.clone();
        if entity.read(cx).text() != text {
            entity.update(cx, |input, cx| input.set_text(text, cx));
        }
    }

    fn begin_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        self.show_number(number, cx);
        let Some(input) = self.number_input(number) else {
            return;
        };
        input.editing = true;
        let entity = input.entity.clone();
        entity.update(cx, |input, cx| input.select_all(cx));
        cx.notify();
    }

    fn commit_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        let Some(input) = self.number_input(number) else {
            return;
        };
        if !input.editing {
            return;
        }
        let typed = input.draft(cx);
        if let Some(value) = typed.filter(|&value| value != self.current_number(number, cx).value) {
            self.set_number(number, value, cx);
        }
        self.show_number(number, cx);
    }

    pub(super) fn commit_numbers(&mut self, cx: &mut Context<Self>) {
        for number in LiveNumber::all() {
            self.commit_number(number, cx);
        }
    }

    fn finish_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        self.commit_number(number, cx);
        if let Some(input) = self.number_input(number) {
            input.editing = false;
        }
        cx.notify();
    }

    fn step_number(&mut self, number: LiveNumber, delta: i32, cx: &mut Context<Self>) {
        let typed = self.number_input(number).and_then(|input| input.draft(cx));
        let (min, max) = number.limits();
        let value = typed
            .unwrap_or_else(|| self.current_number(number, cx).value)
            .saturating_add_signed(delta)
            .clamp(min, max);
        self.set_number(number, value, cx);
        self.show_number(number, cx);
    }

    pub(super) fn live_number(
        &self,
        number: LiveNumber,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let CurrentNumber {
            value: current,
            own,
        } = self.current_number(number, cx);
        let (min, max) = number.limits();
        let Some(input) = self
            .number_inputs
            .iter()
            .find(|input| input.number == number)
        else {
            return div();
        };
        let stepped_from = input.draft(cx).unwrap_or(current);
        let button = |part: &str, delta: i32, limit: u32| {
            let id = number.selector(part);
            let selector = id.clone();
            let enabled = enabled && stepped_from != limit;
            Self::bind_press(
                widgets::settings_stepper_button(delta > 0, enabled, theme, scale)
                    .debug_selector(move || selector),
                SharedString::from(id),
                enabled,
                ButtonPress::Action,
                cx,
                move |this, cx| this.step_number(number, delta, cx),
            )
        };
        let editing = input.editing && self.rendered_text_input.as_ref() == Some(&input.entity);
        let value = widgets::settings_stepper_value(theme, scale)
            .relative()
            .when(number == LiveNumber::GuideFade, |value| {
                value.w(theme.px(78., scale))
            })
            .debug_selector(move || number.value_selector(current, own))
            .when(enabled, |value| {
                value.child(
                    div()
                        .flex()
                        .size_full()
                        .debug_selector(move || number.selector("input"))
                        .child(input.entity.clone()),
                )
            })
            .when(!editing, |value| {
                value.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.colors.settings_inset)
                        .when(!own || !enabled, |label| {
                            label.text_color(theme.colors.muted_text)
                        })
                        .debug_selector(move || number.selector("label"))
                        .child(number.label(current)),
                )
            });
        widgets::number_stepper(
            button("minus", -number.step(), min),
            value,
            button("plus", number.step(), max),
            theme,
            scale,
        )
    }
}
