use std::ops::RangeInclusive;

use exile_core::settings::{
    DisplaySettings, FONT_SIZE_RANGE, OVERLAY_OPACITY_RANGE, OverlayFontSizes, OverlayKind,
    OverlayOpacities,
};
use gpui::{Bounds, Context, Div, Pixels, SharedString, canvas, div, prelude::*};

use super::{ButtonPress, SettingsWindow, context_menu::MenuTarget, undo::Deleted};
use crate::copy::{overlay_name, scope_help};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, Pressable as _},
};

/// 전체 값 하나와 창별 값을 함께 두는 설정.
struct WindowValue {
    name: &'static str,
    kinds: &'static [OverlayKind],
    shared: fn(&DisplaySettings) -> u8,
    get: fn(&DisplaySettings, OverlayKind) -> Option<u8>,
    set: fn(&mut DisplaySettings, OverlayKind, Option<u8>),
    range: RangeInclusive<u8>,
    step: i8,
    unit: &'static str,
}

impl WindowValue {
    fn stepped(&self, current: u8, delta: i8) -> u8 {
        current
            .saturating_add_signed(delta)
            .clamp(*self.range.start(), *self.range.end())
    }
}

static FONT_SIZE: WindowValue = WindowValue {
    name: "font-size",
    kinds: OverlayFontSizes::KINDS,
    shared: |ui| ui.font_size,
    get: |ui, kind| ui.overlay_font_sizes.get(kind),
    set: |ui, kind, value| ui.overlay_font_sizes.set(kind, value),
    range: FONT_SIZE_RANGE,
    step: 1,
    unit: "",
};

static OPACITY: WindowValue = WindowValue {
    name: "opacity",
    kinds: OverlayOpacities::KINDS,
    shared: |ui| ui.overlay_opacity,
    get: |ui, kind| ui.overlay_opacities.get(kind),
    set: |ui, kind, value| ui.overlay_opacities.set(kind, value),
    range: OVERLAY_OPACITY_RANGE,
    step: 5,
    unit: "%",
};

const VALUE_WIDTH: f32 = 130.;

impl SettingsWindow {
    pub(super) fn has_window_row(&self, kind: OverlayKind, cx: &gpui::App) -> bool {
        let ui = &self.live(cx).ui;
        self.added_windows.contains(&kind)
            || [&FONT_SIZE, &OPACITY]
                .iter()
                .any(|value| (value.get)(ui, kind).is_some())
    }

    /// `+ 창 추가`에 나올 창.
    pub(super) fn windows_to_add(&self, cx: &gpui::App) -> Vec<OverlayKind> {
        OPACITY
            .kinds
            .iter()
            .copied()
            .filter(|&kind| !self.has_window_row(kind, cx))
            .collect()
    }

    fn remove_window_row(&mut self, kind: OverlayKind, cx: &mut Context<Self>) {
        let ui = &self.live(cx).ui;
        let content = Deleted::Window {
            kind,
            font_size: (FONT_SIZE.get)(ui, kind),
            opacity: (OPACITY.get)(ui, kind),
        };
        self.added_windows.retain(|&added| added != kind);
        self.update_live(cx, |live| {
            for value in [&FONT_SIZE, &OPACITY] {
                (value.set)(&mut live.ui, kind, None);
            }
        });
        let name = overlay_name(kind, self.game()).to_owned();
        // 줄은 늘 창 차례로 놓이므로 자리는 `kind`가 정한다.
        self.row_deleted(0, name, content, cx);
    }

    pub(super) fn restore_window_row(
        &mut self,
        kind: OverlayKind,
        font_size: Option<u8>,
        opacity: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        if font_size.is_none() && opacity.is_none() {
            self.added_windows.push(kind);
            return;
        }
        self.update_live(cx, |live| {
            (FONT_SIZE.set)(&mut live.ui, kind, font_size);
            (OPACITY.set)(&mut live.ui, kind, opacity);
        });
    }

    /// 전체 값과 다르게 정한 창만 보이는 표.
    pub(super) fn window_overrides(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let header = |label: &'static str| {
            div()
                .flex_shrink_0()
                .w(theme.px(VALUE_WIDTH, scale))
                .child(label)
        };
        let rows: Vec<Div> = OPACITY
            .kinds
            .iter()
            .filter_map(|&kind| {
                if self.has_window_row(kind, cx) {
                    return Some(self.window_row(kind, scale, cx));
                }
                let own = |row: &Deleted| matches!(row, Deleted::Window { kind: deleted, .. } if *deleted == kind);
                let (_, undo) = self.undo_row(own, scale, cx)?;
                Some(widgets::settings_card_row(theme, scale).child(undo))
            })
            .collect();
        let header = (!rows.is_empty()).then(|| {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .h(theme.px(24., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
                .text_color(theme.colors.muted_text)
                .border_b(theme::border_width(scale))
                .border_color(theme.colors.line)
                .child(div().flex_1())
                .child(header("글자 크기"))
                .child(header("불투명도"))
                .child(div().w(theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale)))
        });
        let add = (!self.windows_to_add(cx).is_empty()).then(|| {
            let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
            let drawn = bounds.clone();
            let id = "settings-window-add";
            widgets::settings_card_row(theme, scale).child(
                widgets::settings_control(
                    format!("{} 창 추가", theme::glyph::PLUS),
                    ButtonKind::Normal,
                    theme,
                    scale,
                )
                .relative()
                .w_full()
                .child(
                    canvas(move |at, _, _| drawn.set(at), |_, (), _, _| ())
                        .absolute()
                        .inset_0(),
                )
                .debug_selector(move || id.into())
                .pressable(
                    id,
                    true,
                    cx.listener(move |this, _, window, cx| {
                        let position = bounds.get().bottom_left();
                        this.open_menu(MenuTarget::AddWindow, position, window, cx);
                    }),
                ),
            )
        });
        widgets::settings_section(
            "창별 설정",
            header.into_iter().chain(rows).chain(add),
            theme,
            scale,
        )
        .debug_selector(|| "settings-windows".into())
    }

    fn window_row(&self, kind: OverlayKind, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let id = SharedString::from(format!("settings-window-remove-{}", kind.name()));
        let selector = id.clone();
        let remove = Self::bind_button(
            widgets::trash_button(true, theme, scale).debug_selector(move || selector.to_string()),
            id,
            true,
            ButtonPress::Action,
            cx,
            move |this, cx| this.remove_window_row(kind, cx),
        );
        let cell = |value: &'static WindowValue| {
            div()
                .flex()
                .flex_shrink_0()
                .w(theme.px(VALUE_WIDTH, scale))
                .children(
                    value
                        .kinds
                        .contains(&kind)
                        .then(|| self.window_value(value, kind, scale, cx)),
                )
        };
        widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .items_center()
                .debug_selector(move || format!("settings-window-{}", kind.name()))
                .child(
                    self.setting_label(
                        overlay_name(kind, self.game()),
                        scope_help(kind),
                        theme,
                        scale,
                    )
                    .flex_1(),
                )
                .child(cell(&FONT_SIZE))
                .child(cell(&OPACITY))
                .child(remove),
        )
    }

    /// 창별 값이 따르는 전체 불투명도.
    pub(super) fn shared_opacity(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let value = self.live(cx).ui.overlay_opacity;
        let step = |this: &mut Self, delta, cx: &mut Context<Self>| {
            this.update_live(cx, |live| {
                live.ui.overlay_opacity = OPACITY.stepped(live.ui.overlay_opacity, delta);
            });
        };
        widgets::number_stepper(
            Self::step_button(
                -OPACITY.step,
                value > *OPACITY.range.start(),
                "settings-overlay-opacity-minus",
                step,
                scale,
                cx,
            ),
            widgets::settings_stepper_value(theme, scale)
                .debug_selector(move || format!("settings-overlay-opacity-value:{value}%"))
                .child(format!("{value}{}", OPACITY.unit)),
            Self::step_button(
                OPACITY.step,
                value < *OPACITY.range.end(),
                "settings-overlay-opacity-plus",
                step,
                scale,
                cx,
            ),
            theme,
            scale,
        )
    }

    /// 정하지 않은 값은 전체 값을 흐리게 보이고, 바꾼 값만 저장한다.
    fn window_value(
        &self,
        value: &'static WindowValue,
        kind: OverlayKind,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let shown = move |ui: &DisplaySettings| (value.get)(ui, kind).unwrap_or((value.shared)(ui));
        let ui = &self.live(cx).ui;
        let own = (value.get)(ui, kind).is_some();
        let current = shown(ui);
        let button = |sign: &'static str, delta: i8, limit: u8| {
            let id = format!("settings-window-{}-{sign}-{}", value.name, kind.name());
            let selector = id.clone();
            let enabled = current != limit;
            Self::bind_button(
                widgets::settings_stepper_button(delta > 0, enabled, theme, scale)
                    .debug_selector(move || selector),
                SharedString::from(id),
                enabled,
                ButtonPress::Action,
                cx,
                move |this, cx| {
                    this.update_live(cx, |live| {
                        let next = value.stepped(shown(&live.ui), delta);
                        (value.set)(&mut live.ui, kind, Some(next));
                    });
                },
            )
        };
        widgets::number_stepper(
            button("minus", -value.step, *value.range.start()),
            widgets::settings_stepper_value(theme, scale)
                .when(!own, |shown| shown.text_color(theme.colors.dim_text))
                .debug_selector(move || {
                    let state = if own { "own" } else { "shared" };
                    format!(
                        "settings-window-{}-{}:{state}:{current}",
                        value.name,
                        kind.name()
                    )
                })
                .child(format!("{current}{}", value.unit)),
            button("plus", value.step, *value.range.end()),
            theme,
            scale,
        )
    }
}
