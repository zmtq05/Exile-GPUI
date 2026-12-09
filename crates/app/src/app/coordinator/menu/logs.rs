use std::time::{Duration, Instant};

use exile_core::log::LogEvent;
use exile_platform::hook::tick_ms;
use gpui::AsyncApp;

use super::Coordinator;
use crate::app::{
    MenuInput,
    pumps::{OmniProfileSink, apply_sampled_log_event},
};

impl Coordinator {
    pub(super) async fn handle_session_log(
        &mut self,
        cx: &mut AsyncApp,
        event: &LogEvent,
        sample: Option<(Instant, bool, Option<Duration>)>,
    ) {
        if self.settings.guide.enabled {
            self.lab.on_log(event);
        }
        let hook = self
            .attached
            .as_ref()
            .and_then(|a| a.hook.as_deref())
            .map(|hook| hook as &dyn OmniProfileSink);
        let entered_coast = self.model.update(cx, |model, cx| {
            let entered =
                apply_sampled_log_event(&mut model.session, event, tick_ms(), hook, sample);
            cx.notify();
            entered
        });
        if self.settings.guide.enabled && entered_coast {
            debug_assert!(self.ready_menu.is_none());
            self.ready_menu = Some(MenuInput::CoastEntered);
        }
        self.yield_for_forced_redraw(cx).await;
    }

    pub(super) fn handle_start_patch(&mut self, cx: &mut AsyncApp, patch: Option<&str>) {
        self.model.update(cx, |model, cx| {
            model.session.apply_start_patch(patch);
            cx.notify();
        });
        log::info!("start patch={}", patch.unwrap_or("unknown"));
    }
}
