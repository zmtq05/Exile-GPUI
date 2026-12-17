pub mod economy;
pub mod scan;
#[cfg(test)]
mod tests;
use crate::{
    capture_worker::{CaptureJob, CaptureResult, CaptureWorker},
    ui::rune_ninja::{RuneNinjaDebugWindow, RuneNinjaOverlayWindow},
};
use exile_core::{geometry::PhysicalRect, rune_ninja::*, settings::RuneNinjaSettings};
use exile_platform::send;
use gpui::{AsyncApp, Task};
use scan::RuneNinjaScanOutput;

#[derive(Default)]
struct CtrlHoldGuard {
    held: bool,
}
impl CtrlHoldGuard {
    fn engage(&mut self, pid: u32) {
        self.held = send::hold_lcontrol(pid)
    }
    fn release(&mut self) {
        if self.held {
            send::release_lcontrol();
            self.held = false;
        }
    }
}
impl Drop for CtrlHoldGuard {
    fn drop(&mut self) {
        self.release()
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
    WaitingCapture {
        scan: Scan,
        capture_id: u64,
    },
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
    hold: RuneNinjaHoldState,
    ctrl: CtrlHoldGuard,
    omni_held_generation: Option<u64>,
    omni_alt_chord: bool,
    debug: Option<(u64, RuneNinjaDebugWindow, Task<()>)>,
    pub cache: economy::EconomyCache,
    pub loading: bool,
    pub request: u64,
    pub index: PriceIndex,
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
    pub fn on_omni_press(&mut self, generation: u64, alt_chord: bool) {
        self.omni_held_generation = Some(generation);
        self.omni_alt_chord = alt_chord;
    }
    pub fn on_omni_release(&mut self, cx: &mut AsyncApp, generation: u64) {
        if self.omni_held_generation == Some(generation) {
            self.release_hold(cx);
        }
    }
    fn cancel_all(&mut self) -> Option<RuneNinjaOverlayWindow> {
        self.ctrl.release();
        self.omni_held_generation = None;
        self.omni_alt_chord = false;
        if let RuneNinjaHoldState::Showing { window, .. } = std::mem::take(&mut self.hold) {
            Some(window)
        } else {
            None
        }
    }
    fn end_hold(&mut self) -> Option<RuneNinjaOverlayWindow> {
        self.omni_held_generation = None;
        self.ctrl.release();
        match &self.hold {
            RuneNinjaHoldState::WaitingOcr { scan, .. }
            | RuneNinjaHoldState::WaitingCapture { scan, .. }
                if scan.debug =>
            {
                None
            }
            _ => self.cancel_all(),
        }
    }
    pub fn release_hold(&mut self, cx: &mut AsyncApp) {
        if let Some(window) = self.end_hold() {
            window.close(cx)
        }
    }
    pub fn cancel(&mut self, cx: &mut AsyncApp) {
        if let Some(window) = self.cancel_all() {
            window.close(cx)
        }
    }
    pub fn close_debug(&mut self, cx: &mut AsyncApp, id: u64) {
        if let Some((_, window, _)) = self.debug.take_if(|(token, ..)| *token == id) {
            window.close(cx)
        }
    }
    pub fn close_all(&mut self, cx: &mut AsyncApp) {
        self.cancel(cx);
        if let Some((_, window, _)) = self.debug.take() {
            window.close(cx)
        }
        self.index = PriceIndex::default();
        self.request += 1;
        self.loading = false;
        self.cache.in_flight = false;
    }
    pub fn start(
        &mut self,
        target: Target,
        id: u64,
        worker: &CaptureWorker,
        s: &RuneNinjaSettings,
    ) {
        let debug = s.troubleshoot && (self.omni_alt_chord || send::alt_held());
        if !s.enabled || (!debug && self.omni_held_generation != Some(target.generation)) {
            return;
        }
        self.omni_alt_chord = false;
        self.settings = s.clone();
        if !debug && s.hold_ctrl {
            self.ctrl.engage(target.pid)
        }
        let rect = target.rect;
        self.hold = RuneNinjaHoldState::WaitingCapture {
            scan: Scan {
                token: id,
                generation: target.generation,
                client_rect: rect,
                scale: target.scale,
                debug,
            },
            capture_id: id,
        };
        worker.submit(
            id,
            CaptureJob::Region(RuneshapeGeometry::capture_rect(
                (rect.width, rect.height),
                s.controller_mode,
            )),
        );
    }
    pub fn capture_pending(&self, id: u64) -> bool {
        matches!(self.hold,RuneNinjaHoldState::WaitingCapture{capture_id,..} if capture_id==id)
    }
    pub fn on_region_captured(
        &mut self,
        cx: &mut AsyncApp,
        target: Option<Target>,
        result: CaptureResult,
        done: impl FnOnce(u64, Result<RuneNinjaScanOutput, String>) + Send + 'static,
    ) {
        let RuneNinjaHoldState::WaitingCapture { scan, .. } = self.hold else {
            return;
        };
        if !target.is_some_and(|t| t.valid(scan)) {
            self.cancel(cx);
            return;
        }
        let CaptureResult::Region(image) = result else {
            if let CaptureResult::Error(e) = result {
                log::warn!("룬 닌자 캡처: {e}")
            }
            self.cancel(cx);
            return;
        };
        let lang = OcrLanguage::parse(&self.settings.ocr_language).unwrap_or(OcrLanguage::Auto);
        let controller = self.settings.controller_mode;
        let task = cx.background_executor().spawn(async move {
            done(
                scan.token,
                scan::run_ocr_scan(image, scan.client_rect.height, controller, lang),
            )
        });
        self.hold = RuneNinjaHoldState::WaitingOcr { scan, _task: task };
    }
    fn price(&self, rows: &[ScannedRow]) -> Vec<PricedRow> {
        let rules = self
            .settings
            .autocorrect
            .iter()
            .filter_map(|s| AutocorrectRule::parse(s))
            .collect::<Vec<_>>();
        evaluate_rows(rows, &rules, &self.index)
    }
    pub fn refresh_rows(&self, target: Option<Target>, cx: &mut AsyncApp) {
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
            self.cancel(cx);
            return Ok(false);
        };
        self.hold = RuneNinjaHoldState::Idle;
        let output = match result {
            Ok(o) => o,
            Err(e) => {
                self.ctrl.release();
                anyhow::bail!("{e}")
            }
        };
        let priced = self.price(&output.rows);
        if scan.debug {
            if let Some((_, old, _)) = self.debug.take() {
                old.close(cx)
            }
            let window = RuneNinjaDebugWindow::open(
                cx,
                t.rect,
                t.scale,
                t.pid,
                output,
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
        if self.omni_held_generation != Some(scan.generation) || priced.is_empty() {
            self.ctrl.release();
            return Ok(false);
        }
        let window =
            RuneNinjaOverlayWindow::open(cx, t.rect, t.scale, t.pid, &self.settings, priced)
                .inspect_err(|_| self.ctrl.release())?;
        self.hold = RuneNinjaHoldState::Showing {
            scan,
            rows: output.rows,
            window,
        };
        Ok(true)
    }
}
