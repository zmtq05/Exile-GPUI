use super::Coordinator;
use crate::rune_ninja::Target;
use exile_core::{
    game::Game,
    rune_ninja::{PRICE_GROUPS, PriceIndex},
    settings::Settings,
};
use gpui::AsyncApp;
impl Coordinator {
    /// 룬 닌자를 켜거나 리그를 바꾸면 PoE2에 붙어 있을 때 시세를 다시 불러온다. 끄면 진행 중인 인식을 멈춘다.
    pub(super) fn apply_rune_ninja(&mut self, cx: &mut AsyncApp, previous: &Settings) {
        let next = &self.settings.rune_ninja;
        if !next.enabled {
            if previous.rune_ninja.enabled {
                self.rune_ninja.close_all(cx);
                self.cancel_unused_prices();
            }
            return;
        }
        if previous.rune_ninja.ocr_language != next.ocr_language {
            self.rune_ninja.reset_scan(cx);
            self.rune_ninja.clear_ocr_cache();
        }
        if !previous.rune_ninja.enabled || previous.prices.league != self.settings.prices.league {
            self.start_rune_prices(cx);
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

    fn uses_rune_prices(&self) -> bool {
        self.settings.rune_ninja.enabled
            && self.app_state.game == Game::Poe2
            && self.attached.is_some()
    }

    pub(super) fn start_rune_prices(&mut self, cx: &mut AsyncApp) {
        if self.uses_rune_prices() {
            self.load_prices(cx);
            self.update_rune_index(cx);
            self.refresh_rune_prices(cx, false);
        }
    }

    /// 지금 리그의 시세로 바꾸고 떠 있는 보상 가격을 다시 적는다.
    pub(super) fn update_rune_index(&mut self, cx: &mut AsyncApp) {
        if !self.uses_rune_prices() {
            return;
        }
        let prices = self.prices.rune_prices(&self.settings.prices.league);
        let now = crate::poe_ninja::unix();
        self.prices.rune_expiry = prices
            .values()
            .map(|q| q.expires)
            .filter(|&at| at > now && at != u64::MAX)
            .min();
        let (index, pack_dir) = self.model.read_with(cx, |model, _| {
            let pack = model.session.pack();
            (
                PriceIndex::from_quotes(&prices, pack, now),
                pack.dir.clone(),
            )
        });
        self.rune_ninja.set_index(index, pack_dir);
        self.rune_ninja.refresh_rows(self.rune_target(), cx);
    }

    pub(super) fn expire_rune_prices(&mut self, cx: &mut AsyncApp) {
        if self
            .prices
            .rune_expiry
            .is_some_and(|at| at <= crate::poe_ninja::unix())
        {
            self.prices.rune_expiry = None;
            self.update_rune_index(cx);
        }
    }

    pub(super) fn refresh_rune_prices(&mut self, cx: &AsyncApp, notify: bool) {
        if self.uses_rune_prices() {
            self.refresh_prices(cx, PRICE_GROUPS, notify);
        }
    }
}
