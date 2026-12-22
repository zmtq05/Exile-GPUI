use super::Coordinator;
use crate::{
    app::InboxDrained,
    rune_ninja::{Target, economy},
    session::{NoticeLevel, UiNotice},
};
use exile_core::{game::Game, settings::RuneNinjaSettings};
use gpui::AsyncApp;
impl Coordinator {
    /// 룬 닌자를 켜거나 리그를 바꾸면 PoE2에 붙어 있을 때 시세를 다시 불러온다. 끄면 진행 중인 인식을 멈춘다.
    pub(super) fn apply_rune_ninja(&mut self, cx: &mut AsyncApp, previous: &RuneNinjaSettings) {
        let next = &self.settings.rune_ninja;
        if !next.enabled {
            if previous.enabled {
                self.rune_ninja.close_all(cx);
                self.windows.notices.remove("rune-prices");
            }
            return;
        }
        if previous.ocr_language != next.ocr_language {
            self.rune_ninja.reset_scan(cx);
            self.rune_ninja.clear_ocr_cache();
        }
        if (!previous.enabled || previous.league != next.league)
            && self.attached.is_some()
            && self.app_state.game == Game::Poe2
        {
            self.load_rune_cache(cx);
        }
    }

    pub(super) fn rune_target(&self) -> Option<Target> {
        let a = self.attached.as_ref().filter(|a| a.in_foreground())?;
        Some(Target {
            generation: self.foreground_epoch.current(),
            rect: a.rect,
            scale: a.scale,
            pid: a.game.pid,
        })
    }
    pub(super) fn load_rune_cache(&mut self, cx: &mut AsyncApp) {
        self.model.read_with(cx, |model, _| {
            self.rune_ninja.select_prices(
                &self.settings.rune_ninja.league,
                model.session.pack(),
                cx,
                &self.dirs.state,
            );
        });
        self.rune_ninja.refresh_rows(self.rune_target(), cx);
        self.refresh_rune_prices(cx, false);
    }
    /// 대기 중인 리그 변경을 먼저 처리해야 옛 리그 시세가 새 리그 시세를 덮지 않는다.
    pub(super) fn poll_rune_prices(&mut self, _: InboxDrained, cx: &mut AsyncApp) {
        if self.rune_ninja.poll_prices(
            &self.settings.rune_ninja.league,
            std::time::Instant::now(),
            cx,
            &self.dirs.state,
        ) {
            self.update_rune_index(cx);
            if !self.rune_ninja.prices_busy() {
                self.refresh_rune_prices(cx, false);
            }
        }
    }
    pub(super) fn update_rune_index(&mut self, cx: &mut AsyncApp) {
        self.model.read_with(cx, |model, _| {
            self.rune_ninja
                .reindex(&self.settings.rune_ninja.league, model.session.pack());
        });
        self.rune_ninja.refresh_rows(self.rune_target(), cx);
    }
    pub(super) fn refresh_rune_prices(&mut self, cx: &mut AsyncApp, notify: bool) {
        self.rune_ninja.begin_prices(
            &self.settings.rune_ninja.league,
            economy::unix(),
            std::time::Instant::now(),
            cx,
        );
        if !self.rune_ninja.prices_busy() {
            self.windows.notices.remove("rune-prices");
        } else if notify {
            self.windows.notices.push(UiNotice::new(
                "rune-prices",
                "poe.ninja 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
    }
}
