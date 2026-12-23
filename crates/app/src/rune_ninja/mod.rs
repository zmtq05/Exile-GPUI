pub mod economy;
pub mod scan;
#[cfg(test)]
mod tests;
use crate::capture_worker::RuneCapture;
use crate::ui::rune_ninja::{RuneNinjaDebugWindow, RuneNinjaOverlayWindow};
use exile_core::{geometry::PhysicalRect, rune_ninja::*, settings::RuneNinjaSettings};
use exile_platform::send;
use gpui::{AsyncApp, Task};
use scan::RuneNinjaScanOutput;
use std::time::{Duration, Instant};

#[derive(Default)]
struct CtrlHoldGuard {
    held: bool,
}
impl CtrlHoldGuard {
    fn is_held(&self) -> bool {
        self.held
    }
    async fn drain_ctrl_release_with<F: Future<Output = ()>>(
        &mut self,
        mut wait: impl FnMut() -> F,
        mut release: impl FnMut(&mut Self) -> bool,
    ) {
        for _ in 0..5 {
            wait().await;
            if release(self) {
                break;
            }
        }
    }
    fn engage(&mut self, pid: u32) {
        self.held |= send::hold_lcontrol(pid)
    }
    fn release(&mut self) -> bool {
        self.release_with(send::release_lcontrol)
    }
    fn release_with(&mut self, send_up: impl FnOnce() -> bool) -> bool {
        if self.held && send_up() {
            self.held = false;
        }
        !self.held
    }
}
impl Drop for CtrlHoldGuard {
    fn drop(&mut self) {
        self.release();
    }
}
#[derive(Clone, Copy)]
struct Scan {
    token: u64,
    generation: u64,
    client_rect: PhysicalRect,
    scale: f32,
    debug: bool,
}
#[derive(Default)]
enum RuneNinjaHoldState {
    #[default]
    Idle,
    WaitingOcr {
        scan: Scan,
        _task: Task<()>,
    },
    Showing {
        scan: Scan,
        rows: Vec<ScannedRow>,
        window: RuneNinjaOverlayWindow,
    },
}
#[derive(Default)]
enum PricePhase {
    #[default]
    Cold,
    Reading(Task<economy::EconomyCache>),
    Ready,
    Discovering(Task<Result<(Vec<NinjaLeague>, String), String>>),
    Fetching(Task<Result<PriceSnapshot, String>>),
    Failed {
        league: String,
        at: Instant,
    },
}

#[derive(Default)]
pub(crate) struct RuneNinjaController {
    ocr: std::sync::Arc<exile_platform::ocr::OcrEngineCache>,
    hold: RuneNinjaHoldState,
    ctrl: CtrlHoldGuard,
    retry: Option<Task<()>>,
    retry_id: u64,
    attempts: u8,
    retry_callback: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
    saves: Option<async_channel::Sender<economy::EconomyCache>>,
    omni_held_generation: Option<u64>,
    omni_alt_chord: bool,
    debug: Option<(u64, RuneNinjaDebugWindow, Task<()>)>,
    cache: economy::EconomyCache,
    prices: PricePhase,
    index: std::sync::Arc<PriceIndex>,
    settings: RuneNinjaSettings,
}
#[derive(Clone, Copy)]
pub(crate) struct Target {
    pub generation: u64,
    pub rect: PhysicalRect,
    pub scale: f32,
    pub pid: u32,
}
impl Target {
    fn valid(self, scan: Scan) -> bool {
        self.generation == scan.generation
            && self.rect == scan.client_rect
            && self.scale == scan.scale
    }
}
impl RuneNinjaController {
    pub fn new(callback: impl Fn(u64) + Send + Sync + 'static) -> Self {
        Self {
            retry_callback: Some(std::sync::Arc::new(callback)),
            ..Default::default()
        }
    }
    pub fn select_prices(
        &mut self,
        setting: &str,
        pack: &exile_core::datapack::DataPack,
        cx: &AsyncApp,
        dir: &std::path::Path,
    ) {
        match &self.prices {
            PricePhase::Cold => {
                let dir = dir.to_owned();
                self.prices = PricePhase::Reading(
                    cx.background_executor()
                        .spawn(async move { economy::EconomyCache::load(&dir) }),
                );
            }
            PricePhase::Reading(_) => return,
            PricePhase::Fetching(_) | PricePhase::Discovering(_) => self.prices = PricePhase::Ready,
            PricePhase::Failed { league, .. } if league != self.cache.league(setting) => {
                self.prices = PricePhase::Ready
            }
            PricePhase::Ready | PricePhase::Failed { .. } => {}
        }
        self.reindex(setting, pack);
    }
    pub fn reindex(&mut self, setting: &str, pack: &exile_core::datapack::DataPack) {
        self.index = PriceIndex::new(self.cache.prices(setting), pack).into();
    }
    pub fn prices_busy(&self) -> bool {
        matches!(
            self.prices,
            PricePhase::Reading(_) | PricePhase::Discovering(_) | PricePhase::Fetching(_)
        )
    }
    pub fn begin_prices(&mut self, setting: &str, time: u64, now: Instant, cx: &AsyncApp) {
        match &self.prices {
            PricePhase::Cold
            | PricePhase::Reading(_)
            | PricePhase::Discovering(_)
            | PricePhase::Fetching(_) => return,
            PricePhase::Failed { league, at }
                if league == self.cache.league(setting)
                    && now.duration_since(*at) < Duration::from_secs(600) =>
            {
                return;
            }
            PricePhase::Ready | PricePhase::Failed { .. } => {}
        }
        if self.cache.fresh(setting, time) {
            return;
        }
        let mut leagues = self.cache.leagues.clone();
        self.prices = PricePhase::Discovering(cx.background_executor().spawn(async move {
            let agent = exile_core::http_identity::user_agent(env!("CARGO_PKG_VERSION"))
                .map_err(|e| e.to_string())?;
            match economy::fetch_leagues(exile_core::game::Game::Poe2, &agent) {
                Ok(fetched) if !fetched.is_empty() => leagues = fetched,
                Ok(_) => log::warn!("poe.ninja: 빈 리그 목록"),
                Err(e) => log::warn!("poe.ninja: {e}"),
            }
            Ok((leagues, agent))
        }));
    }

    // 현재 단계의 작업만 읽으므로 교체된 작업은 캐시와 화면에 반영되지 않는다.
    pub fn poll_prices(
        &mut self,
        setting: &str,
        now: Instant,
        cx: &AsyncApp,
        dir: &std::path::Path,
    ) -> bool {
        use futures::FutureExt;
        let result = match &mut self.prices {
            PricePhase::Reading(task) => {
                let Some(cache) = task.now_or_never() else {
                    return false;
                };
                self.cache = cache;
                self.prices = PricePhase::Ready;
                return true;
            }
            PricePhase::Discovering(task) => match task.now_or_never() {
                None => return false,
                Some(Err(e)) => Err(e),
                Some(Ok((leagues, agent))) => {
                    let league = economy::select_league(&leagues, setting).to_owned();
                    let changed = self.cache.league(setting) != league;
                    self.cache.leagues = leagues;
                    self.save_cache(cx, dir);
                    let previous = self
                        .cache
                        .prices(setting)
                        .map(|s| s.items.clone())
                        .unwrap_or_default();
                    self.prices =
                        PricePhase::Fetching(cx.background_executor().spawn(async move {
                            economy::fetch_prices(&league, previous, &agent)
                        }));
                    return changed;
                }
            },
            PricePhase::Fetching(task) => {
                let Some(result) = task.now_or_never() else {
                    return false;
                };
                result
            }
            PricePhase::Cold | PricePhase::Ready | PricePhase::Failed { .. } => return false,
        };
        self.prices = PricePhase::Ready;
        let league = self.cache.league(setting);
        match result {
            Ok(snapshot) if snapshot.league == league => {
                self.cache.snapshot = Some(snapshot);
                self.save_cache(cx, dir);
            }
            Ok(_) => {}
            Err(e) => {
                log::warn!("{e}");
                self.prices = PricePhase::Failed {
                    league: league.to_owned(),
                    at: now,
                };
            }
        }
        true
    }
    fn save_cache(&mut self, cx: &AsyncApp, dir: &std::path::Path) {
        let tx = self.saves.get_or_insert_with(|| {
            let dir = dir.to_owned();
            let (tx, rx) = async_channel::bounded::<economy::EconomyCache>(1);
            cx.background_executor()
                .spawn(async move {
                    while let Ok(cache) = rx.recv().await {
                        cache.save(&dir);
                    }
                })
                .detach();
            tx
        });
        let _ = tx.force_send(self.cache.clone());
    }
    fn schedule_retry(&mut self, cx: &AsyncApp) {
        let Some(callback) = self.retry_callback.clone() else {
            return;
        };
        self.retry_id += 1;
        let id = self.retry_id;
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(30));
        self.retry = Some(cx.background_executor().spawn(async move {
            timer.await;
            callback(id);
        }));
    }
    pub fn retry_release(
        &mut self,
        cx: &AsyncApp,
        id: u64,
        send_up: impl FnOnce() -> bool,
    ) -> bool {
        if id != self.retry_id || self.retry.take().is_none() {
            return false;
        }
        if self.ctrl.release_with(send_up) {
            return false;
        }
        self.attempts += 1;
        if self.attempts == 5 {
            return true;
        }
        self.schedule_retry(cx);
        false
    }
    fn release_ctrl(&mut self, cx: &AsyncApp) {
        if self.retry.is_none() && !self.ctrl.release() {
            self.attempts = 0;
            self.schedule_retry(cx);
        }
    }
    pub fn debug_requested(&self, troubleshoot: bool) -> bool {
        troubleshoot && self.omni_alt_chord
    }
    pub fn on_omni_press(&mut self, generation: u64, alt_chord: bool) {
        self.omni_held_generation = Some(generation);
        self.omni_alt_chord = alt_chord;
    }
    pub fn on_omni_release(&mut self, cx: &mut AsyncApp, _generation: u64) {
        if self.omni_held_generation.is_some() {
            self.release_hold(cx);
        }
    }
    fn release_hold(&mut self, cx: &mut AsyncApp) {
        self.omni_held_generation = None;
        self.release_ctrl(cx);
        match &self.hold {
            RuneNinjaHoldState::WaitingOcr { scan, .. } if scan.debug => {}
            RuneNinjaHoldState::Idle
            | RuneNinjaHoldState::WaitingOcr { .. }
            | RuneNinjaHoldState::Showing { .. } => self.clear_scan(cx),
        }
    }
    fn clear_scan(&mut self, cx: &mut AsyncApp) {
        if let RuneNinjaHoldState::Showing { window, .. } = std::mem::take(&mut self.hold) {
            window.close(cx)
        }
    }
    pub fn reset_scan(&mut self, cx: &mut AsyncApp) {
        self.release_ctrl(cx);
        self.omni_held_generation = None;
        self.omni_alt_chord = false;
        self.clear_scan(cx);
    }
    pub fn cancel(&mut self, cx: &mut AsyncApp) {
        self.reset_scan(cx);
        self.close_debug_if_open(cx);
    }
    fn close_debug_if_open(&mut self, cx: &mut AsyncApp) {
        if let Some((_, window, _)) = self.debug.take() {
            window.close(cx)
        }
    }
    pub fn close_debug(&mut self, cx: &mut AsyncApp, id: u64) {
        if self.debug.as_ref().is_some_and(|(token, ..)| *token == id) {
            self.close_debug_if_open(cx);
        }
    }
    pub async fn close_all_and_drain(&mut self, cx: &mut AsyncApp) {
        self.close_all(cx);
        if self.ctrl.is_held() {
            self.retry = None;
            self.ctrl
                .drain_ctrl_release_with(
                    || {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(30))
                    },
                    CtrlHoldGuard::release,
                )
                .await;
        }
    }
    pub fn clear_ocr_cache(&mut self) {
        self.ocr = std::sync::Arc::new(exile_platform::ocr::OcrEngineCache::new());
    }
    pub fn close_all(&mut self, cx: &mut AsyncApp) {
        self.cancel(cx);
        self.clear_ocr_cache();
        self.index = Default::default();
        match self.prices {
            PricePhase::Reading(_) => self.prices = PricePhase::Cold,
            PricePhase::Discovering(_) | PricePhase::Fetching(_) => self.prices = PricePhase::Ready,
            PricePhase::Cold | PricePhase::Ready | PricePhase::Failed { .. } => {}
        }
    }
    pub fn start(
        &mut self,
        cx: &AsyncApp,
        target: Target,
        id: u64,
        capture: RuneCapture,
        s: &RuneNinjaSettings,
        done: impl FnOnce(u64, Result<RuneNinjaScanOutput, String>) + Send + 'static,
    ) {
        let debug = self.debug_requested(s.troubleshoot);
        if capture.controller_mode != s.controller_mode
            || !s.enabled
            || (!debug && self.omni_held_generation != Some(target.generation))
        {
            return;
        }
        self.omni_alt_chord = false;
        self.settings = s.clone();
        if !debug && s.hold_ctrl {
            self.retry = None;
            self.ctrl.engage(target.pid)
        }
        let scan = Scan {
            token: id,
            generation: target.generation,
            client_rect: target.rect,
            scale: target.scale,
            debug,
        };
        let lang = OcrLanguage::parse(&self.settings.ocr_language).unwrap_or(OcrLanguage::Auto);
        let RuneCapture {
            image,
            controller_mode: controller,
        } = capture;
        let ocr = std::sync::Arc::clone(&self.ocr);
        let (index, rules) = (std::sync::Arc::clone(&self.index), self.rules());
        let task = cx.background_executor().spawn(async move {
            done(
                scan.token,
                scan::run_ocr_scan(
                    image,
                    scan.client_rect.height,
                    controller,
                    scan.debug,
                    lang,
                    &ocr,
                    |text| index.recognizes(text, &rules),
                ),
            )
        });
        self.hold = RuneNinjaHoldState::WaitingOcr { scan, _task: task };
    }
    fn rules(&self) -> Vec<AutocorrectRule> {
        self.settings
            .autocorrect
            .iter()
            .filter_map(|s| AutocorrectRule::parse(s))
            .collect()
    }
    fn price(&self, rows: &[ScannedRow]) -> Vec<PricedRow> {
        evaluate_rows(rows, &self.rules(), &self.index)
    }
    pub fn refresh_rows(&self, target: Option<Target>, cx: &mut AsyncApp) {
        if let Some((_, window, _)) = &self.debug {
            window.refresh_prices(cx, &self.index);
        }
        if let RuneNinjaHoldState::Showing { rows, window, scan } = &self.hold
            && target.is_some_and(|t| t.valid(*scan))
        {
            window.update_rows(cx, self.price(rows))
        }
    }
    pub fn on_scanned(
        &mut self,
        cx: &mut AsyncApp,
        target: Option<Target>,
        token: u64,
        result: Result<RuneNinjaScanOutput, String>,
        close: impl Fn() + Send + Sync + Clone + 'static,
    ) -> anyhow::Result<bool> {
        let RuneNinjaHoldState::WaitingOcr { scan, .. } = self.hold else {
            return Ok(false);
        };
        if token != scan.token {
            return Ok(false);
        }
        let Some(t) = target.filter(|t| t.valid(scan)) else {
            self.reset_scan(cx);
            return Ok(false);
        };
        self.hold = RuneNinjaHoldState::Idle;
        let output = match result {
            Ok(o) => o,
            Err(e) => {
                self.release_ctrl(cx);
                anyhow::bail!("{e}")
            }
        };
        let priced = self.price(&output.rows);
        if let Some(debug) = output.debug {
            self.close_debug_if_open(cx);
            let window = RuneNinjaDebugWindow::open(
                cx,
                t.rect,
                t.scale,
                t.pid,
                debug,
                priced,
                close.clone(),
            )?;
            let executor = cx.background_executor().clone();
            let esc = cx.background_executor().spawn(async move {
                loop {
                    executor.timer(std::time::Duration::from_millis(16)).await;
                    if send::escape_held() && exile_platform::game::foreground_pid() == Some(t.pid)
                    {
                        close();
                        break;
                    }
                }
            });
            self.debug = Some((token, window, esc));
            return Ok(false);
        }
        if self.omni_held_generation != Some(scan.generation) {
            self.release_ctrl(cx);
            return Ok(false);
        }
        if priced.is_empty() {
            return Ok(false);
        }
        let window = RuneNinjaOverlayWindow::open(
            cx,
            t.rect,
            t.scale,
            t.pid,
            &self.settings,
            output.first_row,
            priced,
        )
        .inspect_err(|_| self.release_ctrl(cx))?;
        self.hold = RuneNinjaHoldState::Showing {
            scan,
            rows: output.rows,
            window,
        };
        Ok(true)
    }
}
