use super::Coordinator;
use crate::{
    app::MenuInput,
    rune_ninja::{
        Target,
        economy::{self, EconomyCache},
    },
    session::{NoticeLevel, UiNotice},
};
use exile_core::{http_identity, rune_ninja::PriceIndex};
use gpui::AsyncApp;
impl Coordinator {
    pub(super) fn rune_target(&self) -> Option<Target> {
        let a = self.attached.as_ref().filter(|a| a.in_foreground())?;
        Some(Target {
            generation: self.foreground_epoch.current(),
            rect: a.rect,
            scale: a.scale,
            pid: a.game.pid,
        })
    }
    pub(super) fn load_rune_cache(&mut self, cx: &AsyncApp) {
        self.rune_ninja.request += 1;
        let id = self.rune_ninja.request;
        self.rune_ninja.loading = true;
        let dir = self.dirs.state.clone();
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = tx.try_send(MenuInput::RuneNinjaDisk(id, EconomyCache::load(&dir)));
            })
            .detach();
    }
    pub(super) fn update_rune_index(&mut self, cx: &mut AsyncApp) {
        self.rune_ninja.index = self
            .rune_ninja
            .cache
            .snapshot
            .as_ref()
            .map(|s| {
                self.model
                    .read_with(cx, |m, _| PriceIndex::new(s, m.session.pack()))
            })
            .unwrap_or_default();
        self.rune_ninja.refresh_rows(self.rune_target(), cx);
    }
    pub(super) fn refresh_rune_prices(&mut self, cx: &mut AsyncApp, notify: bool) {
        let setting = self.settings.rune_ninja.league.clone();
        let cache = &mut self.rune_ninja.cache;
        let start = !self.rune_ninja.loading
            && cache.begin(&setting, economy::unix(), std::time::Instant::now());
        if notify && (start || cache.in_flight || self.rune_ninja.loading) {
            self.windows.notices.push(UiNotice::new(
                "rune-prices",
                "poe.ninja 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
        if !start {
            return;
        }
        self.rune_ninja.request += 1;
        let id = self.rune_ninja.request;
        let dir = self.dirs.state.clone();
        let tx = self.menu_tx.clone();
        let mut leagues = cache.leagues.clone();
        cx.background_executor()
            .spawn(async move {
                let result = (|| {
                    let agent = http_identity::user_agent(env!("CARGO_PKG_VERSION"))
                        .map_err(|e| e.to_string())?;
                    match economy::fetch_leagues(&agent) {
                        Ok(fetched) if !fetched.is_empty() => leagues = fetched,
                        Ok(_) => log::warn!("poe.ninja: 빈 리그 목록"),
                        Err(e) => log::warn!("poe.ninja: {e}"),
                    }
                    let mut disk = EconomyCache::default();
                    disk.leagues = leagues;
                    let league = disk.league(&setting);
                    let _ =
                        tx.try_send(MenuInput::RuneNinjaLeaguesLoaded(id, disk.leagues.clone()));
                    let prices = economy::fetch_prices(&league, &agent);
                    disk.snapshot = prices.as_ref().ok().cloned();
                    disk.save(&dir);
                    prices
                })();
                let _ = tx.try_send(MenuInput::RuneNinjaPricesLoaded(id, result));
            })
            .detach();
    }
}
