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

/// 설정 파일의 숫자 입력 칸(`number_control`)과 달리 단위와 함께 보이는 숫자.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LiveNumber {
    AutoClose,
    GuideFade,
    VendorAlertLevel,
    Window(WindowField, OverlayKind),
}

/// 숫자 하나의 입력 칸. 고치는 동안에만 단위 대신 보인다.
pub(super) struct NumberInput {
    number: LiveNumber,
    pub(super) entity: Entity<TextInput>,
    editing: bool,
    /// 칸에 넣어 준 글. 칸의 글이 이와 다르면 아직 저장하지 않은 입력이다.
    shown: String,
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

    /// 적은 숫자를 범위 안으로 맞춘다. 숫자가 아니면 `None`이다.
    fn parse(self, text: &str) -> Option<u32> {
        let (min, max) = self.limits();
        let value: i64 = text.trim().parse().ok()?;
        u32::try_from(value.clamp(i64::from(min), i64::from(max))).ok()
    }
}

impl NumberInput {
    /// 고치는 동안 적어 둔 값.
    fn draft(&self, cx: &App) -> Option<u32> {
        self.editing
            .then(|| self.number.parse(self.entity.read(cx).text()))
            .flatten()
    }

    pub(super) fn has_typed_draft(&self, cx: &App) -> bool {
        self.editing && self.entity.read(cx).text() != self.shown
    }
}

impl SettingsWindow {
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
                shown: String::new(),
            });
        }
    }

    fn number_input(&mut self, number: LiveNumber) -> &mut NumberInput {
        self.number_inputs
            .iter_mut()
            .find(|input| input.number == number)
            .expect("숫자 입력 칸")
    }

    /// 지금 값과, 창별 값처럼 따로 정한 값인지.
    fn number(&self, number: LiveNumber, cx: &Context<Self>) -> (u32, bool) {
        let live = self.live(cx);
        match number {
            LiveNumber::AutoClose => (u32::from(live.app.auto_close_minutes), true),
            LiveNumber::GuideFade => (u32::from(live.guide.guide_fade_seconds), true),
            LiveNumber::VendorAlertLevel => {
                (self.edits.pending.pending().vendor_alert_max_level, true)
            }
            LiveNumber::Window(field, kind) => {
                let field = field.value();
                let own = (field.get)(&live.ui, kind);
                let value = own.unwrap_or_else(|| (field.shared)(&live.ui));
                (u32::from(value), own.is_some())
            }
        }
    }

    fn set_number(&mut self, number: LiveNumber, value: u32, cx: &mut Context<Self>) {
        // 범위가 `u8`과 `u16` 안이라 값을 잃지 않는다.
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
        let text = self.number(number, cx).0.to_string();
        let input = self.number_input(number);
        input.shown.clone_from(&text);
        let entity = input.entity.clone();
        if entity.read(cx).text() != text {
            entity.update(cx, |input, cx| input.set_text(text, cx));
        }
    }

    fn begin_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        self.show_number(number, cx);
        let input = self.number_input(number);
        input.editing = true;
        let entity = input.entity.clone();
        entity.update(cx, |input, cx| input.select_all(cx));
        cx.notify();
    }

    /// 적은 값을 저장한다. 숫자가 아니면 지금 값으로 되돌린다.
    fn commit_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        let input = self.number_input(number);
        if !input.editing {
            return;
        }
        let typed = number.parse(input.entity.clone().read(cx).text());
        // 전체 값을 따르는 창에서 숫자를 그대로 두고 나가면 따로 저장하지 않는다.
        if let Some(value) = typed.filter(|&value| value != self.number(number, cx).0) {
            self.set_number(number, value, cx);
        }
        self.show_number(number, cx);
    }

    /// 치던 숫자를 포커스를 잃기 전에 모두 저장한다.
    pub(super) fn commit_numbers(&mut self, cx: &mut Context<Self>) {
        for number in LiveNumber::all() {
            self.commit_number(number, cx);
        }
    }

    fn finish_number(&mut self, number: LiveNumber, cx: &mut Context<Self>) {
        self.commit_number(number, cx);
        self.number_input(number).editing = false;
        cx.notify();
    }

    fn step_number(&mut self, number: LiveNumber, delta: i32, cx: &mut Context<Self>) {
        let typed = self.number_input(number).draft(cx);
        let (min, max) = number.limits();
        let value = typed
            .unwrap_or_else(|| self.number(number, cx).0)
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
        let (current, own) = self.number(number, cx);
        let (min, max) = number.limits();
        let input = self
            .number_inputs
            .iter()
            .find(|input| input.number == number)
            .expect("숫자 입력 칸");
        let stepped_from = input.draft(cx).unwrap_or(current);
        let button = |part: &str, delta: i32, limit: u32| {
            let id = number.selector(part);
            let selector = id.clone();
            let enabled = enabled && stepped_from != limit;
            Self::bind_button(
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
                // 눌러 고칠 수 있게 입력 칸은 아래에 그대로 둔다.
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
