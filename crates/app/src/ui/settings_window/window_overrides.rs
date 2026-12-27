use std::ops::RangeInclusive;

use exile_core::settings::{
    DisplaySettings, FONT_SIZE_RANGE, OVERLAY_OPACITY_RANGE, OverlayFontSizes, OverlayKind,
    OverlayOpacities,
};
use gpui::{Bounds, Context, Div, Pixels, SharedString, Window, canvas, div, prelude::*};

use super::{
    ButtonPress, SettingsSection, SettingsWindow, context_menu::MenuTarget, undo::Deleted,
};
use crate::copy::{overlay_name, scope_help};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Pressable as _},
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
const NAME_WIDTH: f32 = 130.;
const STEPPER_HEIGHT: f32 = 30.;
const LABEL_HEIGHT: f32 = 20.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Table,
    Paired,
    Stacked,
}

impl Layout {
    fn for_width(width: Pixels, theme: &Theme, scale: f32) -> Self {
        // 본문과 카드 양쪽 여백을 빼고 이름 한 줄과 두 조절 칸이 들어가는지 본다.
        let available = width - (theme.px(16. + 14., scale) + theme::border_width(scale)) * 2.;
        let controls = theme.px(2. * VALUE_WIDTH, scale);
        if available >= controls + theme.px(NAME_WIDTH + theme::SETTINGS_CONTROL_HEIGHT, scale) {
            Self::Table
        } else if available >= controls {
            Self::Paired
        } else {
            Self::Stacked
        }
    }

    /// 삭제 전후에 같은 높이를 써서 아래 줄이 움직이지 않게 한다.
    fn row_height(self, kind: OverlayKind) -> f32 {
        let controls = match self {
            Self::Table => return STEPPER_HEIGHT,
            Self::Stacked if FONT_SIZE.kinds.contains(&kind) => 2.,
            Self::Paired | Self::Stacked => 1.,
        };
        theme::SETTINGS_CONTROL_HEIGHT + controls * (LABEL_HEIGHT + STEPPER_HEIGHT)
    }
}

impl SettingsWindow {
    pub(super) fn window_settings_link(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let section = SettingsSection::Windows;
        div().flex_shrink_0().child(
            widgets::settings_card_row(theme, scale)
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .rounded(theme.radius(theme::Radius::Control, scale))
                .hover(|style| style.bg(theme.colors.settings_control_hover))
                .child(section.label(self.game()))
                .child(
                    widgets::icon(widgets::Icon::Forward, theme.px(16., scale))
                        .text_color(theme.colors.muted_text),
                )
                .debug_selector(move || format!("settings-section-{}", section.token()))
                .pressable(
                    section.token(),
                    true,
                    cx.listener(move |this, _, window, cx| {
                        this.select_section(section, window, cx)
                    }),
                ),
        )
    }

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
    pub(super) fn window_overrides(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let layout = Layout::for_width(window.viewport_size().width, theme, scale);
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
                let row = if self.has_window_row(kind, cx) {
                    self.window_row(kind, layout, scale, cx)
                } else {
                    let own = |row: &Deleted| matches!(row, Deleted::Window { kind: deleted, .. } if *deleted == kind);
                    self.undo_row(own, scale, cx)?.1
                };
                let height = theme.px(layout.row_height(kind), scale);
                Some(widgets::settings_card_row(theme, scale).child(row.h(height)))
            })
            .collect();
        let header = (layout == Layout::Table && !rows.is_empty()).then(|| {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .h(theme.px(24., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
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
                widgets::settings_add("창 추가", true, theme, scale)
                    .relative()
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
        let rows = header.into_iter().chain(rows).chain(add);
        let card = if layout == Layout::Table {
            widgets::settings_card_section("글자 크기와 불투명도", rows, theme, scale)
        } else {
            widgets::settings_box(theme, scale)
                .px(theme.px(14., scale))
                .py_0()
                .children(rows)
        };
        card.debug_selector(|| "settings-windows".into())
    }

    fn window_row(&self, kind: OverlayKind, layout: Layout, scale: f32, cx: &Context<Self>) -> Div {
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
        let name = self
            .setting_label(
                overlay_name(kind, self.game()),
                scope_help(kind),
                theme,
                scale,
            )
            .flex_1();
        let cell = |value: &'static WindowValue, label: &'static str| {
            div()
                .flex()
                .flex_col()
                .items_start()
                .flex_shrink_0()
                .w(theme.px(VALUE_WIDTH, scale))
                .when(layout != Layout::Table, |cell| {
                    cell.child(
                        div()
                            .h(theme.px(LABEL_HEIGHT, scale))
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .child(label),
                    )
                })
                .children(
                    value
                        .kinds
                        .contains(&kind)
                        .then(|| self.window_value(value, kind, scale, cx)),
                )
        };
        let values = div()
            .flex()
            .justify_between()
            .when(layout == Layout::Stacked, |row| row.flex_col())
            .when(
                layout == Layout::Table || FONT_SIZE.kinds.contains(&kind),
                |row| row.child(cell(&FONT_SIZE, "글자 크기")),
            )
            .child(cell(&OPACITY, "불투명도"));
        let row = div()
            .flex()
            .debug_selector(move || format!("settings-window-{}", kind.name()));
        if layout == Layout::Table {
            row.items_center().child(name).child(values).child(remove)
        } else {
            row.flex_col()
                .child(div().flex().items_center().child(name).child(remove))
                .child(values)
        }
    }

    /// 창별 값이 따르는 전체 불투명도.
    pub(super) fn shared_opacity(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let value = self.live(cx).ui.overlay_opacity;
        widgets::percent_slider(
            "overlay-opacity",
            u32::from(value),
            u32::from(*OPACITY.range.start()),
            OPACITY.step as u32,
            theme,
            scale,
            cx.listener(|this, value: &u32, window, cx| {
                window.focus(&this.focus_handle, cx);
                this.update_live(cx, |live| live.ui.overlay_opacity = *value as u8);
            }),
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
                .when(!own, |shown| shown.text_color(theme.colors.muted_text))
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
