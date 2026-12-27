use exile_core::settings::SettingKey;
use gpui::{
    Bounds, Context, Div, FocusHandle, FontWeight, Pixels, Window, canvas, div, prelude::*,
};
use std::{cell::Cell, rc::Rc};

use super::{SettingsSection, SettingsWindow, editing::APP_HOTKEYS};
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};

#[test]
fn home_hotkeys_leave_guide_hint_to_the_hold_card() {
    use SettingKey::*;
    assert_eq!(
        home_hotkeys().collect::<Vec<_>>(),
        [Omni, MenuWidget, ToggleSettings]
    );
}

fn home_hotkeys() -> impl Iterator<Item = SettingKey> {
    APP_HOTKEYS
        .into_iter()
        .filter(|&key| key != SettingKey::GuideHint)
}

pub(super) struct HomeTile {
    section: SettingsSection,
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl HomeTile {
    pub(super) fn all(cx: &Context<SettingsWindow>) -> Vec<Self> {
        SettingsSection::GROUPS[1]
            .1
            .iter()
            .map(|&section| Self {
                section,
                focus: cx.focus_handle().tab_stop(true),
                bounds: Default::default(),
            })
            .collect()
    }
}

impl SettingsWindow {
    pub(super) fn focused_home_tile(&self, window: &Window) -> Option<Bounds<Pixels>> {
        self.home_tiles
            .iter()
            .find(|tile| tile.focus.is_focused(window))
            .map(|tile| tile.bounds.get())
    }

    pub(super) fn home_cards(&self, window: &Window, scale: f32, cx: &Context<Self>) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let width = window.viewport_size().width;
        let columns = if width >= theme.px(740., scale) {
            3
        } else if width >= theme.px(510., scale) {
            2
        } else {
            1
        };
        let grid = || div().grid().grid_cols(columns).gap(theme.px(6., scale));
        let (title, _) = SettingsSection::GROUPS[1];
        let tiles = self
            .home_tiles
            .iter()
            .filter(|tile| tile.section.shown_in(self.game()))
            .map(|tile| self.home_tile(tile, scale, cx));
        let keys = home_hotkeys().map(|key| {
            widgets::settings_box(theme, scale)
                .w_full()
                .p_0()
                .child(self.key_row(key, scale, cx).min_h(theme.px(40., scale)))
        });
        [
            widgets::settings_section(
                title,
                [grid()
                    .children(tiles)
                    .debug_selector(|| "settings-home-tiles".into())],
                theme,
                scale,
            ),
            widgets::settings_section("단축키", [grid().children(keys)], theme, scale),
        ]
    }

    fn home_tile(&self, tile: &HomeTile, scale: f32, cx: &Context<Self>) -> Div {
        let section = tile.section;
        let bounds = tile.bounds.clone();
        let theme = cx.global::<Theme>();
        let off = self.feature_is_off(section);
        let token = section.token();
        let switch = self.main_switch(section);
        let focus = theme.colors.focus_border;
        let border = theme::border_width(scale);
        let details = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(theme.px(10., scale))
            .pl(theme.px(14., scale) - border)
            .pr(theme.px(8., scale) - border)
            .font_weight(FontWeight::MEDIUM)
            .when_else(
                switch.is_some(),
                |row| row.rounded_l(theme.radius(theme::Radius::Card, scale)),
                |row| row.rounded(theme.radius(theme::Radius::Card, scale)),
            )
            .hover(|style| {
                style
                    .bg(theme.colors.settings_control_hover)
                    .text_color(theme.colors.text)
            })
            .debug_selector(move || format!("settings-section-{token}"))
            .pressable(
                token,
                true,
                cx.listener(move |this, _, window, cx| {
                    this.select_section(section, window, cx);
                }),
            )
            .role(gpui::Role::Button)
            .aria_label(format!("{} 상세 열기", section.label(self.game())))
            .track_focus(&tile.focus)
            .border(border)
            .border_color(gpui::transparent_black())
            .focus_visible(move |style| style.border_color(focus))
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(
                widgets::section_icon(section, theme.px(16., scale))
                    .text_color(theme.colors.muted_text),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(off, |label| {
                        label.debug_selector(move || format!("settings-section-{token}-off"))
                    })
                    .child(section.label(self.game())),
            )
            .when(self.cannot_be_opened(section), |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px(theme.px(6., scale))
                        .line_height(theme.px(18., scale))
                        .border(theme::border_width(scale))
                        .border_color(theme.colors.settings_warning)
                        .font_weight(FontWeight::SEMIBOLD)
                        .rounded(theme.radius(theme::Radius::Key, scale))
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.settings_warning)
                        .debug_selector(move || format!("settings-section-{token}-no-hotkey"))
                        .child("키 없음"),
                )
            });
        div()
            .flex()
            .w_full()
            .min_h(theme.px(42., scale))
            .rounded(theme.radius(theme::Radius::Card, scale))
            .overflow_hidden()
            .bg(theme.colors.settings_box)
            .child(details)
            .when_some(switch, |tile, key| {
                tile.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .border_l(theme::border_width(scale))
                        .border_color(theme.colors.line_strong)
                        .px(theme.px(12., scale))
                        .child(self.switch(key, true, scale, cx)),
                )
            })
    }
}
