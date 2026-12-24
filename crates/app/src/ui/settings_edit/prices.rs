//! 룬 닌자와 창고 시세 화면이 함께 보이는 시세 리그와 컨트롤러 설정.

use super::{
    SettingsWindow,
    rows::{bind_edit_button, edit_button},
};
use crate::ui::{
    pending_settings::PendingValue, settings_window::SettingsEvent, theme::Theme, widgets,
};
use exile_core::{game::Game, rune_ninja::NinjaLeague, settings::SettingKey::*};
use gpui::{Context, Div, div, prelude::*};

/// 앱이 마지막으로 받은 poe.ninja 리그 목록.
#[derive(Default)]
pub(in crate::ui::settings_window) struct PriceLeagues {
    list: Vec<NinjaLeague>,
    loading: bool,
    failed: bool,
}

impl SettingsWindow {
    pub fn set_price_leagues(
        &mut self,
        list: Vec<NinjaLeague>,
        failed: bool,
        cx: &mut Context<Self>,
    ) {
        self.price_leagues = PriceLeagues {
            list,
            loading: false,
            failed,
        };
        cx.notify();
    }

    pub(super) fn price_rows(&self, enabled: bool, scale: f32, cx: &Context<Self>) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let ready = enabled && !self.is_applying(cx);
        let (game, key) = if self.poe1 {
            (Game::Poe1, PricesLeaguePoe1)
        } else {
            (Game::Poe2, PricesLeague)
        };
        let chosen = self.edits.pending.pending().prices.league(game).trim();
        let leagues = &self.price_leagues;
        let row = || div().flex().items_center().gap(theme.px(6., scale));
        let input = if enabled {
            self.text_field(key, Some("비우면 활성 리그 자동 선택"), scale, cx)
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
        };
        let load = edit_button(
            if leagues.loading {
                "불러오는 중…"
            } else {
                "리그 목록 불러오기"
            },
            "price-leagues".into(),
            ready && !leagues.loading,
            theme,
            scale,
            cx,
            |this, cx| {
                this.price_leagues.loading = true;
                this.price_leagues.failed = false;
                cx.emit(SettingsEvent::LoadPriceLeagues);
                cx.notify();
            },
        );
        let choices = std::iter::once(("자동".to_owned(), String::new())).chain(
            leagues
                .list
                .iter()
                .map(|l| (l.display_name.clone(), l.name.clone())),
        );
        let choices = choices.enumerate().map(|(i, (label, name))| {
            bind_edit_button(
                widgets::filter_chip(
                    label,
                    widgets::ChipState::on(chosen == name),
                    ready,
                    widgets::Surface::Settings,
                    theme,
                    scale,
                ),
                format!("price-league-{i}"),
                ready,
                cx,
                move |this, cx| {
                    this.edits.field_mut(key).reset(name.clone(), cx);
                    this.edits.set(key, PendingValue::Text(name.clone()));
                    cx.notify();
                },
            )
        });
        let league = self.field_row_with_message(
            key,
            Some(key.label(self.game())),
            div()
                .flex()
                .flex_col()
                .gap(theme.px(4., scale))
                .child(row().child(input).child(load))
                .child(row().flex_wrap().children(choices)),
            leagues.failed.then(|| {
                widgets::settings_field_message(
                    "price-leagues-error",
                    crate::session::NoticeLevel::Error,
                    "리그 목록을 불러오지 못했습니다.",
                    theme,
                    scale,
                )
            }),
            scale,
            cx,
        );
        [
            league,
            self.toggle_row_enabled(
                PricesControllerMode,
                PricesControllerMode.label(self.game()),
                enabled,
                scale,
                cx,
            ),
        ]
    }
}
