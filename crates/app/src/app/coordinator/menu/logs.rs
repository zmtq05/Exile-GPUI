use std::time::{Duration, Instant};

use exile_core::log::LogEvent;
use exile_platform::hook::tick_ms;
use gpui::AsyncApp;

use super::Coordinator;
use crate::app::{
    MenuInput, TrackingInput,
    pumps::{OmniProfileSink, apply_sampled_log_event, sample_queued_foreground},
};

impl Coordinator {
    pub(super) async fn handle_tracking_input(&mut self, cx: &mut AsyncApp, input: TrackingInput) {
        self.track_input(cx, &input);
        let current = self.attached.as_ref().map(|a| a.attachment_id);
        match input {
            TrackingInput::Log {
                event,
                attachment_id,
                observed_at,
                foreground,
                input_age,
            } => {
                self.handle_map_event_log(cx, &event, attachment_id);
                let sample = (current == Some(attachment_id)).then_some((
                    observed_at,
                    foreground,
                    input_age,
                ));
                self.handle_session_log(cx, &event, sample).await;
            }
            TrackingInput::Foreground { .. } => self.model.update(cx, |model, cx| {
                if sample_queued_foreground(&mut model.session, current, &input) {
                    cx.notify();
                }
            }),
            TrackingInput::TogglePause { .. } => self.sync_log_pause(cx),
            TrackingInput::StartPatch(patch) => self.handle_start_patch(cx, patch.as_deref()),
        }
    }

    async fn handle_session_log(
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
            self.inbox.ready.push_front(MenuInput::CoastEntered);
        }
        self.yield_for_forced_redraw(cx).await;
    }

    fn handle_start_patch(&mut self, cx: &mut AsyncApp, patch: Option<&str>) {
        self.model.update(cx, |model, cx| {
            model.session.apply_start_patch(patch);
            cx.notify();
        });
        log::info!("start patch={}", patch.unwrap_or("unknown"));
    }
}
