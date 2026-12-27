use super::super::finder_routes::{RevealTarget, shown_in_game};
use super::{SettingsSection, SettingsWindow, rows::edit_button};
use crate::ui::{pending_settings::PendingValue, text_input::TextInput, theme::Theme, widgets};
use exile_core::{
    rune_ninja::parse_hex_rgb,
    settings::{Feature, SettingKey::*, StashNinjaSettings},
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
        let bookmarking = |view: &Self, cx: &App| view.stash.read(cx).any_bookmarking();
        let before = bookmarking(self, cx);
        self.stash
            .update(cx, |stash, cx| stash.set_config(config, tab, cx));
        if before && !bookmarking(self, cx) {
            self.edits.reset_stash_bookmark_colors(cx);
            cx.notify();
        }
    }

    /// 상류 `stash-ninja` 설정. 위쪽은 저장해야 반영되는 설정이고, 아래쪽 탭 설정은 즉시 반영한다.
    pub(in crate::ui::settings_window) fn stash_section(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let s = &self.edits.pending.pending().stash_ninja;
        let enabled = self.feature_on(Feature::StashNinja);
        let ready = enabled && !self.is_applying(cx);
        let field = |key, placeholder| {
            if enabled {
                self.text_field(key, placeholder, scale, cx)
            } else {
                div().flex_1().min_w_0().child(widgets::read_only_field(
                    self.edit_input(key)
                        .expect("입력 칸")
                        .read(cx)
                        .text()
                        .to_owned(),
                    theme,
                    scale,
                ))
            }
        };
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
                            this.edits
                                .field_mut(StashNinjaFontSize)
                                .reset("0".into(), cx);
                            cx.notify();
                        },
                    )),
                scale,
                cx,
            ),
        ];
        let defaults = StashNinjaSettings::default();
        let mut colors = vec![
            (StashNinjaTextColor, &s.text_color, defaults.text_color),
            (
                StashNinjaBackgroundColor,
                &s.background_color,
                defaults.background_color,
            ),
        ];
        // 상류처럼 북마크를 켠 탭이 있을 때만 북마크 색을 보인다.
        if self.stash.read(cx).any_bookmarking() {
            colors.extend([
                (
                    StashNinjaBookmarkTextColor,
                    &s.bookmark_text_color,
                    defaults.bookmark_text_color,
                ),
                (
                    StashNinjaBookmarkBackgroundColor,
                    &s.bookmark_background_color,
                    defaults.bookmark_background_color,
                ),
            ]);
        }
        for (key, value, default) in colors {
            display.push(
                self.field_row(
                    key,
                    Some(key.label(self.game())),
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(6., scale))
                        .w(theme.px(215., scale))
                        .child(widgets::color_swatch(
                            parse_hex_rgb(value).unwrap_or_default(),
                            theme,
                            scale,
                        ))
                        .child(field(key, Some("RRGGBB")))
                        .child(edit_button(
                            "기본값",
                            format!("stash-reset-{}", key.name()),
                            ready,
                            theme,
                            scale,
                            cx,
                            move |this, cx| {
                                this.edits.field_mut(key).reset(default.clone(), cx);
                                this.edits.set(key, PendingValue::Text(default.clone()));
                                cx.notify();
                            },
                        )),
                    scale,
                    cx,
                ),
            );
        }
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
