use exile_core::settings::SettingKey;
use gpui::{Context, Div, Window, div, prelude::*};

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

impl SettingsWindow {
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
        let (title, features) = SettingsSection::GROUPS[1];
        let tiles = features
            .iter()
            .copied()
            .filter(|section| section.shown_in(self.game()))
            .map(|section| self.home_tile(section, scale, cx));
        let keys = home_hotkeys().map(|key| {
            widgets::settings_box(theme, scale)
                .w_full()
                .py(theme.px(3., scale))
                .child(self.key_row(key, scale, cx))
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

    fn home_tile(&self, section: SettingsSection, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let off = self.feature_is_off(section);
        let token = section.token();
        let switch = self.main_switch(section);
        let details = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(theme.px(8., scale))
            .px(theme.px(12., scale))
            .when_else(
                switch.is_some(),
                |row| row.rounded_l(theme.radius(theme::Radius::Card, scale)),
                |row| row.rounded(theme.radius(theme::Radius::Card, scale)),
            )
            .when(off, |row| row.text_color(theme.colors.muted_text))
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
            .child(widgets::section_icon(section, theme.px(16., scale)))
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
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.warning_text)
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
                        .border_color(theme.colors.line)
                        .px(theme.px(12., scale))
                        .child(self.switch(key, true, scale, cx)),
                )
            })
    }
}
