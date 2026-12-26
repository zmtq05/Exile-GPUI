pub mod scan;
#[cfg(test)]
mod tests;
use crate::capture_worker::RuneCapture;
use crate::ui::rune_ninja::{RuneNinjaDebugWindow, RuneNinjaOverlayWindow};
use exile_core::{
    geometry::PhysicalRect,
    rune_ninja::*,
    settings::{RuneNinjaSettings, Settings},
};
use exile_platform::send;
use gpui::{AsyncApp, Task};
use scan::RuneNinjaScanOutput;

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
    controller_mode: bool,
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
pub(crate) struct RuneNinjaController {
    ocr: std::sync::Arc<exile_platform::ocr::OcrEngineCache>,
    hold: RuneNinjaHoldState,
    ctrl: CtrlHoldGuard,
    retry: Option<Task<()>>,
    retry_id: u64,
    attempts: u8,
    retry_callback: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
    omni_held_generation: Option<u64>,
    omni_alt_chord: bool,
    debug: Option<(u64, RuneNinjaDebugWindow, Task<()>)>,
    index: std::sync::Arc<PriceIndex>,
    pack_dir: std::path::PathBuf,
    /// `pack_dir`의 룬 그림. 처음 읽을 때 뒤쪽 스레드에서 채운다.
    runes: std::sync::Arc<std::sync::OnceLock<RuneBook>>,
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
    /// 시세를 새로 받았거나 리그가 바뀌면 그 리그의 시세로 바꾼다.
    pub fn set_index(&mut self, index: PriceIndex, pack_dir: std::path::PathBuf) {
        self.index = index.into();
        if self.pack_dir != pack_dir {
            self.pack_dir = pack_dir;
            self.runes = Default::default();
        }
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

    pub(crate) fn is_open(&self) -> bool {
        self.debug.is_some() || matches!(self.hold, RuneNinjaHoldState::Showing { .. })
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
    }
    pub fn start(
        &mut self,
        cx: &AsyncApp,
        target: Target,
        id: u64,
        capture: RuneCapture,
        settings: &Settings,
        done: impl FnOnce(u64, Result<RuneNinjaScanOutput, String>) + Send + 'static,
    ) {
        let s = &settings.rune_ninja;
        let debug = self.debug_requested(s.troubleshoot);
        if capture.controller_mode != settings.prices.controller_mode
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
            controller_mode: capture.controller_mode,
            debug,
        };
        let lang = OcrLanguage::parse(&self.settings.ocr_language).unwrap_or(OcrLanguage::Auto);
        let RuneCapture {
            image,
            controller_mode: controller,
        } = capture;
        let ocr = std::sync::Arc::clone(&self.ocr);
        let (index, rules) = (std::sync::Arc::clone(&self.index), self.rules());
        let (runes, pack_dir) = (std::sync::Arc::clone(&self.runes), self.pack_dir.clone());
        let task = cx.background_executor().spawn(async move {
            let runes = runes.get_or_init(|| {
                RuneBook::load(&pack_dir).unwrap_or_else(|error| {
                    log::warn!("룬 그림을 읽지 못해 글자만 읽는다: {error}");
                    RuneBook::default()
                })
            });
            done(
                scan.token,
                scan::run_ocr_scan(
                    image,
                    scan.client_rect.height,
                    controller,
                    scan.debug,
                    RewardNames {
                        runes,
                        index: &index,
                        rules: &rules,
                    },
                    |image| ocr.with_engine(lang, |engine| engine.recognize(image)),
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
        evaluate_rows(rows, &self.index)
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
            RuneshapeGeometry::overlay_origin(t.rect, scan.controller_mode, output.first_row),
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
