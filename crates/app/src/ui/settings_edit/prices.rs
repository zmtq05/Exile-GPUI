//! 일반 > 게임에서 두 시세 기능이 함께 쓰는 리그와 컨트롤러 화면 설정.

use super::SettingsWindow;
use crate::ui::{
    pending_settings::PendingValue,
    settings_window::SettingsEvent,
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};
use exile_core::{game::Game, rune_ninja::NinjaLeague, settings::SettingKey::*};
use gpui::{Context, Div, ScrollHandle, SharedString, Window, div, prelude::*};

/// 앱이 마지막으로 받은 poe.ninja 리그 목록과 드롭다운 상태.
#[derive(Default)]
pub(in crate::ui::settings_window) struct PriceLeagues {
    list: Vec<NinjaLeague>,
    scroll: ScrollHandle,
    loading: bool,
    loaded: bool,
    failed: bool,
    open: bool,
}

impl PriceLeagues {
    pub(in crate::ui::settings_window) fn is_open(&self) -> bool {
        self.open
    }

    pub(in crate::ui::settings_window) fn close(&mut self) {
        self.open = false;
    }
}

impl SettingsWindow {
    pub fn set_price_leagues(
        &mut self,
        list: Vec<NinjaLeague>,
        failed: bool,
        cx: &mut Context<Self>,
    ) {
        self.price_leagues.loading = false;
        self.price_leagues.failed = failed;
        self.price_leagues.loaded = !failed;
        self.set_cached_price_leagues(list, cx);
    }

    /// 디스크나 시세 갱신으로 받은 목록은 이 창의 조회를 끝내지 않는다.
    pub fn set_cached_price_leagues(&mut self, list: Vec<NinjaLeague>, cx: &mut Context<Self>) {
        self.price_leagues.list = list;
        cx.notify();
    }

    pub(in crate::ui::settings_window) fn price_rows(
        &self,
        window: &Window,
        scale: f32,
        cx: &Context<Self>,
    ) -> [Div; 2] {
        let theme = cx.global::<Theme>();
        let ready = !self.is_applying(cx);
        let (game, key) =
            if super::super::finder_routes::shown_in_game(self.game(), PricesLeaguePoe1) {
                (Game::Poe1, PricesLeaguePoe1)
            } else {
                (Game::Poe2, PricesLeague)
            };
        let chosen = self.edits.pending.pending().prices.league(game).trim();
        let leagues = &self.price_leagues;
        let current_label: SharedString = if chosen.is_empty() {
            "자동".into()
        } else {
            leagues
                .list
                .iter()
                .find(|league| league.name == chosen)
                .map(|league| league.display_name.clone())
                .unwrap_or_else(|| chosen.to_owned())
                .into()
        };
        let button = widgets::tab_stop(
            widgets::select_box(current_label.clone(), Some(leagues.open), theme, scale)
                .debug_selector(move || format!("settings-{}", key.name()))
                .pressable(
                    "price-leagues",
                    ready,
                    cx.listener(|this, _, _, cx| {
                        let opening = !this.price_leagues.open;
                        this.price_leagues.open = opening;
                        if opening && !this.price_leagues.loading && !this.price_leagues.loaded {
                            this.price_leagues.loading = true;
                            this.price_leagues.failed = false;
                            cx.emit(SettingsEvent::LoadPriceLeagues);
                        }
                        cx.notify();
                    }),
                ),
            ready,
            cx,
        );
        let panel = leagues.open.then(|| {
            let mut choices: Vec<(String, String)> =
                Vec::with_capacity(leagues.list.len().saturating_add(2));
            choices.push(("자동".to_owned(), String::new()));
            choices.extend(
                leagues
                    .list
                    .iter()
                    .map(|league| (league.display_name.clone(), league.name.clone())),
            );
            if !chosen.is_empty() && !leagues.list.iter().any(|league| league.name == chosen) {
                choices.push((chosen.to_owned(), chosen.to_owned()));
            }
            let items = choices.into_iter().enumerate().map(|(i, (label, name))| {
                let selected = chosen == name;
                let selector = format!("price-league-{i}");
                let id = SharedString::from(selector.clone());
                widgets::settings_control_hover(
                    widgets::settings_choice(selected, theme, scale),
                    selected,
                    theme,
                )
                .debug_selector(move || selector)
                .child(div().min_w_0().truncate().child(label))
                .pressable(
                    id,
                    ready,
                    cx.listener(move |this, _, _, cx| {
                        this.edits.set(key, PendingValue::Text(name.clone()));
                        this.price_leagues.open = false;
                        cx.notify();
                    }),
                )
            });
            widgets::select_panel(window, theme, scale)
                .debug_selector(|| "price-leagues-popup".into())
                .child(widgets::scroll_area(
                    div().id("price-league-list").children(items),
                    &leagues.scroll,
                    "price-league-list",
                    scale,
                ))
                .when(leagues.loading, |panel| {
                    panel.child(
                        div()
                            .flex()
                            .items_center()
                            .min_h(theme.px(28., scale))
                            .px(theme.px(8., scale))
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .debug_selector(|| "price-leagues-loading".into())
                            .child("불러오는 중…"),
                    )
                })
        });
        let dropdown = widgets::select_dropdown(button, panel, theme, scale)
            .debug_selector(move || format!("price-league-selected:{current_label}"));
        let league = self.field_row_with_message(
            key,
            Some(key.label(self.game())),
            dropdown,
            leagues.failed.then(|| {
                widgets::settings_field_message(
                    "price-leagues-error",
                    crate::session::NoticeLevel::Error,
                    "리그 목록을 불러오지 못했습니다.",
                    theme,
                    scale,
                )
                .debug_selector(|| "price-leagues-error".into())
            }),
            scale,
            cx,
        );
        [
            league,
            self.toggle_row(
                PricesControllerMode,
                PricesControllerMode.label(self.game()),
                scale,
                cx,
            ),
        ]
    }
}
