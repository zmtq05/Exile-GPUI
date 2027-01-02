use super::super::{
    color_palette::ColorUse,
    finder_routes::{RevealTarget, shown_in_game},
};
use super::{SettingsSection, SettingsWindow, rows::edit_button};
use crate::ui::{pending_settings::PendingValue, text_input::TextInput, theme::Theme, widgets};
use exile_core::{
    settings::{Feature, SettingKey::*},
    stash_ninja::{
        Tab,
        config::{Config, Field},
    },
};
use gpui::{App, Context, Div, Entity, div, prelude::*};

impl SettingsWindow {
    /// 프로필 입력란. `index`는 0부터 센다.
    pub fn stash_profile_input<'a>(
        &self,
        index: usize,
        field: Field,
        cx: &'a App,
    ) -> Option<&'a Entity<TextInput>> {
        self.stash.read(cx).input(index, field)
    }

    /// 앱이 반영한 탭 설정. `Ok(None)`은 아직 읽지 않았고 `Err`는 읽지 못했다.
    /// `tab`은 열렸거나 게임 창이 뒤로 가서 접힌 탭과 지금 간격이다.
    pub fn set_stash_config(
        &mut self,
        config: Result<Option<Config>, String>,
        tab: Option<(Tab, i32)>,
        cx: &mut Context<Self>,
    ) {
        self.stash
            .update(cx, |stash, cx| stash.set_config(config, tab, cx));
    }

    /// 상류 `stash-ninja` 설정. 위쪽은 저장해야 반영되는 설정이고, 아래쪽 탭 설정은 즉시 반영한다.
    pub(in crate::ui::settings_window) fn stash_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.feature_on(Feature::StashNinja);
        let ready = enabled && !self.is_applying(cx);
        let mut toggles = vec![StashNinjaHistory];
        // 상류 PoE1은 엑잘 환산을 보이지 않는다.
        if shown_in_game(self.game(), StashNinjaShowExalt) {
            toggles.push(StashNinjaShowExalt);
        }
        let rows: Vec<_> = toggles
            .into_iter()
            .map(|key| self.toggle_row_enabled(key, key.label(self.game()), enabled, scale, cx))
            .collect();
        let mut display = vec![
            self.field_row(
                StashNinjaFontSize,
                Some(super::STASH_FONT.label),
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(self.number_control(&super::STASH_FONT, enabled, scale, cx))
                    .child(edit_button(
                        "앱 글자 크기",
                        "stash-font-reset".into(),
                        ready
                            && self
                                .edit_input(StashNinjaFontSize)
                                .is_some_and(|input| input.read(cx).text() != "0"),
                        theme,
                        scale,
                        cx,
                        |this, cx| {
                            this.edits.set(StashNinjaFontSize, PendingValue::Number(0));
                            if let Some(field) = this.edits.field_mut(StashNinjaFontSize) {
                                field.reset("0".into(), cx);
                            }
                            cx.notify();
                        },
                    )),
                scale,
                cx,
            ),
        ];
        // 상류처럼 북마크를 켠 탭이 있을 때만 북마크 색을 보인다.
        let bookmarking = self.stash.read(cx).any_bookmarking();
        let colors = [
            (StashNinjaTextColor, ColorUse::Text, true),
            (StashNinjaBackgroundColor, ColorUse::Background, true),
            (StashNinjaBookmarkTextColor, ColorUse::Text, bookmarking),
            (
                StashNinjaBookmarkBackgroundColor,
                ColorUse::Background,
                bookmarking,
            ),
        ];
        display.extend(
            colors
                .into_iter()
                .filter(|&(.., shown)| shown)
                .map(|(key, color_use, _)| {
                    self.color_setting_row(key, color_use, ready, scale, cx)
                }),
        );
        // PoE2만 조각 탭과 전용 탭에 함께 있는 아이템이 있다. 꺼 두면 게임처럼 조각 탭을 연다.
        let dedicated = shown_in_game(self.game(), StashNinjaOpenBreachTab).then(|| {
            let rows = [
                StashNinjaOpenBreachTab,
                StashNinjaOpenDeliriumTab,
                StashNinjaOpenRitualTab,
                StashNinjaOpenAbyssTab,
            ]
            .map(|key| self.toggle_row_enabled(key, key.label(self.game()), enabled, scale, cx));
            widgets::settings_card_section("겹치는 아이템을 전용 탭으로 열기", rows, theme, scale)
        });
        let tabs = Feature::StashNinja
            .is_on(self.edits.pending.base())
            .then(|| {
                div()
                    .children(self.reveal_anchor(RevealTarget::StashTabs))
                    .child(self.stash.clone())
            });
        self.feature_page(
            SettingsSection::StashNinja,
            [
                widgets::settings_card_section("시세", rows, theme, scale),
                widgets::settings_card_section("표시", display, theme, scale),
            ]
            .into_iter()
            .chain(dedicated)
            .chain(tabs),
            scale,
            cx,
        )
    }
}
