use super::Coordinator;
use crate::{
    app::{MenuInput, RuneInput},
    rune_ninja::{
        Target,
        economy::{self, EconomyCache},
    },
    session::{NoticeLevel, UiNotice},
};
use exile_core::{game::Game, http_identity, settings::RuneNinjaSettings};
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
        let id = self.model.read_with(cx, |model, _| {
            self.rune_ninja
                .select_prices(&self.settings.rune_ninja.league, model.session.pack())
        });
        let Some(id) = id else {
            self.rune_ninja.refresh_rows(self.rune_target(), cx);
            self.refresh_rune_prices(cx, false);
            return;
        };
        let dir = self.dirs.state.clone();
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = tx.try_send(MenuInput::Rune(
                    id,
                    RuneInput::Disk(EconomyCache::load(&dir)),
                ));
            })
            .detach();
    }
    pub(super) fn update_rune_index(&mut self, cx: &mut AsyncApp) {
        self.model.read_with(cx, |model, _| {
            self.rune_ninja
                .reindex(&self.settings.rune_ninja.league, model.session.pack());
        });
        self.rune_ninja.refresh_rows(self.rune_target(), cx);
    }
    pub(super) fn refresh_rune_prices(&mut self, cx: &mut AsyncApp, notify: bool) {
        let setting = self.settings.rune_ninja.league.clone();
        let start =
            self.rune_ninja
                .begin_prices(&setting, economy::unix(), std::time::Instant::now());
        if !self.rune_ninja.prices_busy() {
            self.windows.notices.remove("rune-prices");
        } else if notify {
            self.windows.notices.push(UiNotice::new(
                "rune-prices",
                "poe.ninja 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
        let Some((id, mut leagues)) = start else {
            return;
        };
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let result = (|| {
                    let agent = http_identity::user_agent(env!("CARGO_PKG_VERSION"))
                        .map_err(|e| e.to_string())?;
                    match economy::fetch_leagues(Game::Poe2, &agent) {
                        Ok(fetched) if !fetched.is_empty() => leagues = fetched,
                        Ok(_) => log::warn!("poe.ninja: 빈 리그 목록"),
                        Err(e) => log::warn!("poe.ninja: {e}"),
                    }
                    let league = economy::select_league(&leagues, &setting).to_owned();
                    let _ = tx.try_send(MenuInput::Rune(id, RuneInput::Leagues(leagues)));
                    economy::fetch_prices(&league, &agent)
                })();
                let _ = tx.try_send(MenuInput::Rune(id, RuneInput::Prices(result)));
            })
            .detach();
    }
}
