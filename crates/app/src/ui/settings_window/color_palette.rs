use exile_core::notepad::hex_label;
use gpui::{
    ClickEvent, Context, Div, MouseButton, Pixels, Point, SharedString, Stateful, Window, div,
    prelude::*,
};

use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorUse {
    Text,
    Background,
}

impl ColorUse {
    fn presets(self) -> [u32; 8] {
        match self {
            Self::Text => theme::NOTE_TEXT_COLORS,
            Self::Background => theme::NOTE_BACKGROUNDS,
        }
    }
}

/// `기본`, 바로 고르는 색, `다른 색`을 한 줄에 두고 지금 색에 테두리를 두른다.
pub(super) struct ColorPalette {
    pub(super) id: String,
    pub(super) color_use: ColorUse,
    /// 고른 글자의 색이 섞여 있으면 `None`.
    pub(super) current: Option<Option<u32>>,
    pub(super) enabled: bool,
    pub(super) keeps_editor_focus: bool,
}

#[derive(Clone, Copy)]
pub(super) enum ColorPick {
    Set(Option<u32>),
    Other(Point<Pixels>),
}

impl ColorPalette {
    pub(super) fn render<V: 'static>(
        self,
        scale: f32,
        cx: &Context<V>,
        pick: impl Fn(&mut V, ColorPick, &mut Window, &mut Context<V>) + Copy + 'static,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let presets = self.color_use.presets();
        let Self {
            id,
            color_use,
            current,
            enabled,
            keeps_editor_focus,
        } = self;
        let cell = || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(theme.px(20., scale))
                .rounded(theme.radius(theme::Radius::Key, scale))
                .bg(theme.colors.settings_control)
                .text_size(theme.px(theme::TEXT_SUB, scale))
        };
        let word = |label: &'static str| {
            cell()
                .px(theme.px(6., scale))
                .text_color(theme.colors.muted_text)
                .when(enabled, |cell| {
                    cell.hover(|style| style.bg(theme.colors.settings_control_hover))
                })
                .child(label)
        };
        let choice = |content: Div,
                      name: &str,
                      marked: bool,
                      picked: fn(&ClickEvent, Option<u32>) -> ColorPick,
                      rgb: Option<u32>| {
            let id = format!("{id}-{name}");
            let selector = id.clone();
            let marker = format!("{id}-current");
            let cell: Stateful<Div> = content
                .when(keeps_editor_focus, |cell| {
                    cell.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                })
                .debug_selector(move || selector)
                .pressable(
                    SharedString::from(id),
                    enabled,
                    cx.listener(move |this, event: &ClickEvent, window, cx| {
                        pick(this, picked(event, rgb), window, cx);
                    }),
                );
            let cell = if keeps_editor_focus {
                cell
            } else {
                widgets::framed_tab_stop(cell, enabled, scale, cx)
            };
            div()
                .p(theme::px(1., scale))
                .border(theme::px(2., scale))
                .rounded(theme.radius(theme::Radius::Key, scale))
                .border_color(if marked {
                    theme.colors.accent.into()
                } else {
                    gpui::transparent_black()
                })
                .when(marked, |mark| mark.debug_selector(move || marker))
                .child(cell)
        };
        let set = |_: &ClickEvent, rgb| ColorPick::Set(rgb);
        let custom = current
            .flatten()
            .is_some_and(|color| !presets.contains(&color));
        div()
            .flex()
            .items_center()
            .gap(theme.px(2., scale))
            .child(choice(
                word("기본"),
                "default",
                current == Some(None),
                set,
                None,
            ))
            .children(presets.map(|rgb| {
                let swatch = cell().w(theme.px(20., scale)).map(|cell| match color_use {
                    ColorUse::Text => cell.text_color(gpui::rgb(rgb)).child("가"),
                    ColorUse::Background => cell.bg(gpui::rgb(rgb)),
                });
                let marked = current == Some(Some(rgb));
                choice(swatch, &hex_label(rgb), marked, set, Some(rgb))
            }))
            .child(choice(
                word("다른 색"),
                "other",
                custom,
                |event, _| ColorPick::Other(event.position()),
                None,
            ))
    }
}
