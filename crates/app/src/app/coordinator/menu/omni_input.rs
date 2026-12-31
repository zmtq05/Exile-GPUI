use exile_core::{input::ActionPhase, item_text};
use exile_platform::{
    game,
    hook::{HookHandle, wheel_epoch},
    mouse_pos::cursor_physical,
};
use gpui::AsyncApp;

use super::super::overlays::overlay_open_failed;
use super::Coordinator;
use crate::{
    app::{
        OmniInput, OmniTarget, omni_fallback,
        windows::{attached_context, reset_wheel},
    },
    capture_worker::CaptureJob,
    omni::{MenuEffect, OmniContext, OmniModifiers},
    paste::PasteOutcome,
    session::UiNotice,
    ui::acquire_popup::{AcquireWindow, Input as AcquireInput},
};

fn acquire_popup_open_failed(_: anyhow::Error) -> UiNotice {
    overlay_open_failed(crate::copy::feature::ACQUIRE)
}

impl Coordinator {
    pub(super) fn handle_omni_input(
        &mut self,
        cx: &mut AsyncApp,
        input: OmniInput,
        mode_ticket: u64,
    ) -> Option<MenuEffect> {
        let hook = self.attached.as_ref().expect("연결").hook.as_deref();
        let debug = input.rune_debug(self.app_state.game, &self.settings.rune_ninja);
        self.overlays.track_omni(input, cx);
        if input.phase == ActionPhase::Press {
            self.rune_ninja.reset_scan(cx);
            self.rune_ninja.on_omni_press(input.generation, debug);
        } else if input.phase == ActionPhase::Release {
            self.rune_ninja.on_omni_release(cx);
        }
        let calibrating = self.calibration.is_active();
        let selector_open = self.slots.borrow().is_open();
        if !matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) {
            return (!calibrating
                && !selector_open
                && self.menu_state.omni_hold(
                    input.generation,
                    input.phase,
                    input.at,
                    self.settings.timing.omni_long_press_ms,
                ))
            .then(|| self.resolve_omni(cx, input.generation));
        }
        self.overlays.close_map_info(cx);
        let cursor = cursor_physical();
        self.overlays.tree.close(cx, hook);
        let fallback = self
            .model
            .read_with(cx, |model, _| omni_fallback(&model.session));
        let Some(profile) = input.press_profile(calibrating, selector_open) else {
            if !calibrating && selector_open && fallback == crate::omni::Fallback::GuideSelect {
                self.model.update(cx, |model, _| {
                    self.slots.borrow_mut().close(&mut model.session)
                });
            }
            return Some(MenuEffect::None);
        };
        if !input.debug_chord {
            self.note_key_used(cx, super::super::attachment::OnceNotice::SmartKey);
        }
        let current = self.attached.as_ref().expect("연결");
        let hook = current.hook.as_deref();
        let close_only = self.menu_state.close_for_omni(&mut self.paste_state, || {
            let links = self.overlays.gem_links.take();
            let cut = self.overlays.gem_cut.take();
            let open = links.is_some() || cut.is_some();
            if let Some(popup) = links {
                popup.close(cx);
            }
            if let Some(popup) = cut {
                popup.close(cx, hook);
            }
            open
        });
        reset_wheel(hook);
        if close_only {
            return Some(MenuEffect::None);
        }

        let id = self.menu_state.begin_omni(
            input.generation,
            profile,
            input.at,
            fallback,
            cursor,
            OmniModifiers::new(&self.settings, input.alt),
        );
        self.omni_target = self.model.read_with(cx, |model, _| {
            OmniTarget::capture(&model.session, Some(mode_ticket))
        });
        input.submit(
            &mut self.menu_state,
            id,
            (&self.search, &self.templates.cache),
            (!debug).then_some(|id| self.worker.copy(id, self.settings.timing.copy_wait_ms)),
            || attached_context(current),
            |id, targets, client_size| {
                current.capture.submit_with_omni_press(
                    id,
                    CaptureJob::Detect {
                        targets,
                        client_size,
                        tolerance: self.settings.capture.tolerance.min(255) as u8,
                        save_failed: self
                            .settings
                            .debug
                            .save_failed_captures
                            .then(|| self.dirs.logs.join("failed-captures")),
                    },
                    (!debug).then_some(input.at),
                );
            },
        );
        if debug {
            return Some(self.resolve_omni(cx, input.generation));
        }
        Some(MenuEffect::None)
    }

    pub(super) fn resolve_omni(&mut self, cx: &mut AsyncApp, generation: u64) -> MenuEffect {
        let current = self.attached.as_ref().expect("연결");
        self.model.read_with(cx, |model, _| {
            let pack = model.session.pack().as_ref();
            let effect = self.menu_state.omni_effect(
                OmniContext {
                    entries: model.session.search_context(),
                    character_confirmed: model.session.can_use_slot_for_omni(),
                    settings: &self.settings,
                    anoints_open: self.overlays.anoints.is_some(),
                    essence_prices_open: self.stash.essence_prices_open(),
                    recipes: Some(&model.session.anoints.0),
                },
                generation,
                |clip| item_text::parse(clip, pack).map(|item| (item, pack)),
                &self.search,
                || attached_context(current),
                &self.templates.cache,
            );
            self.omni_target.validate(
                effect,
                &model.session,
                current.hook.as_deref().map(HookHandle::mode_ticket),
            )
        })
    }

    pub(super) async fn handle_paste_outcome(&mut self, cx: &mut AsyncApp, outcome: PasteOutcome) {
        if self.model.read_with(cx, |model, _| {
            self.paste_state
                .completed_vendor_search(&outcome, &model.session)
        }) {
            self.model.update(cx, |model, cx| {
                model.session.clear_vendor_alert();
                cx.notify();
            });
        }
        let was_wheel = self.paste_state.wheel.is_some();
        let foreground = self
            .attached
            .as_ref()
            .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
            && self.model.read_with(cx, |m, _| m.debug.game_foreground);
        let purchase = self.model.read_with(cx, |model, _| {
            self.paste_state
                .ready_purchase(&outcome, &model.session, foreground)
                .cloned()
        });
        let mut can_open = true;
        if let Some(purchase) = purchase {
            self.close_acquire(cx);
            let current = self.attached.as_ref().expect("foreground attachment");
            match AcquireWindow::open(
                cx,
                &self.model,
                purchase,
                &self.settings,
                current.rect,
                current.scale,
                &self.acquire_input,
            )
            .await
            .map_err(acquire_popup_open_failed)
            {
                Ok(window) => self.overlays.acquire = Some(window),
                Err(notice) => {
                    can_open = false;
                    self.windows.notices.push(notice);
                }
            }
        }
        let ticket = self.paste_state.wheel_ticket(&outcome);
        let notice = if can_open {
            self.model.read_with(cx, |model, _| {
                self.paste_state
                    .complete(outcome, &model.session, foreground)
            })
        } else {
            self.paste_state.outcome(outcome)
        };
        if let Some(notice) = notice {
            if !was_wheel && self.overlays.gem_links.is_some() {
                self.paste_state.wheel = None;
            } else if !was_wheel && self.paste_state.wheel.is_some() {
                let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
                if !self
                    .paste_state
                    .start_wheel(ticket, |ticket| hook?.enter_wheel(ticket).map(wheel_epoch))
                {
                    return;
                }
                self.overlays.tree.close(cx, None);
                self.overlays.cancel_pending_omni();
            }
            self.windows.notices.push(notice);
        }
    }

    pub(super) fn handle_acquire_input(&mut self, cx: &mut AsyncApp, id: u64, event: AcquireInput) {
        if !self
            .paste_state
            .popup
            .as_ref()
            .is_some_and(|p| p.generation == id)
        {
            return;
        }
        let Some(window) = self
            .overlays
            .acquire
            .as_mut()
            .filter(|window| window.generation == id && window.visible())
        else {
            return;
        };
        match event {
            AcquireInput::Close => self.paste_state.popup = None,
            AcquireInput::Drag(press) => window.start_drag(press),
            AcquireInput::Toggle(index) => {
                let result = self.model.update(cx, |model, cx| {
                    let result = self.paste_state.toggle(&mut model.session, id, index);
                    if matches!(result, Ok(true)) {
                        cx.notify();
                    }
                    result
                });
                match result {
                    Ok(true) => window.toggle(index, cx),
                    Err(error) => self.windows.notices.push(error),
                    Ok(false) => {}
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn acquire_popup_open_notice_excludes_the_native_error() {
    let sentinel = "private-native-error";
    let notice = acquire_popup_open_failed(std::io::Error::other(sentinel).into());
    assert_eq!(notice.key, "overlay-open");
    assert_eq!(notice.level, crate::session::NoticeLevel::Error);
    assert_eq!(notice.text, "젬 획득 창을 열지 못했습니다. 다시 누르세요");
    assert!(!notice.text.contains(sentinel));
}

#[cfg(all(test, windows))]
#[gpui::test]
fn only_accepted_smart_key_presses_suppress_the_town_hint(app: &mut gpui::TestAppContext) {
    use super::super::{
        calibration::CalibrationPhase,
        user_window_tests::{attached, coordinator},
    };
    use crate::{save_queue::SaveQueue, ui::toast::NoticeDelivery};
    use exile_core::{
        detect::{CaptureContext, CaptureMethod},
        log::LogEvent,
        state::load_or_default,
    };

    let mut cx = app.to_async();
    let mut c = coordinator(app);
    c.attached = Some(attached());
    c.app_state
        .saved
        .value
        .dismissed_notices
        .push(super::super::attachment::FIRST_CONNECT_NOTICE.into());
    c.model.update(&mut cx, |m, _| {
        m.session.apply_log(
            &LogEvent::AreaGenerated {
                area: "1_1_town".into(),
                level: 1,
                seed: None,
            },
            0,
        )
    });
    let press = OmniInput {
        phase: ActionPhase::Press,
        debug_chord: false,
        at: 1,
        alt: false,
        generation: 1,
    };
    c.sync_connected_notice(&cx);
    c.calibration.phase = CalibrationPhase::Editing {
        id: 1,
        context: CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (640, 480),
            scale: 1.,
        },
    };
    c.handle_omni_input(&mut cx, press, 1);
    c.calibration.cancel(&mut cx);
    c.slots
        .borrow_mut()
        .open(&mut c.menu_state, &mut c.paste_state);
    c.handle_omni_input(&mut cx, press, 1);
    c.model
        .update(&mut cx, |m, _| c.slots.borrow_mut().close(&mut m.session));
    crate::omni::open_calibration_targets(&mut c.menu_state, &c.search);
    c.handle_omni_input(
        &mut cx,
        OmniInput {
            debug_chord: true,
            ..press
        },
        1,
    );
    assert!(!c.app_state.notice_seen("smart-key-used"));
    assert_eq!(
        c.windows.notices.delivery("smart-key"),
        NoticeDelivery::Waiting
    );

    for phase in [ActionPhase::Press, ActionPhase::Pending] {
        let dir = tempfile::tempdir().unwrap();
        c.app_file = dir.path().join("app.json");
        c.app_state.saved = load_or_default(&c.app_file);
        c.app_state
            .saved
            .value
            .dismissed_notices
            .push(super::super::attachment::FIRST_CONNECT_NOTICE.into());
        let (tx, _rx) = async_channel::unbounded();
        c.saves.queue.replace(Some(SaveQueue::start(tx)));
        c.sync_connected_notice(&cx);
        assert_eq!(
            c.windows.notices.delivery("smart-key"),
            NoticeDelivery::Waiting
        );
        crate::omni::open_calibration_targets(&mut c.menu_state, &c.search);
        c.handle_omni_input(&mut cx, OmniInput { phase, ..press }, 1);
        assert_eq!(
            c.windows.notices.delivery("smart-key"),
            NoticeDelivery::Gone
        );
        c.saves.queue.take().unwrap().shutdown();
        c.app_state.saved = load_or_default(&c.app_file);
        assert!(c.app_state.notice_seen("smart-key-used"));
        assert!(!c.app_state.notice_seen("smart-key"));
        c.sync_connected_notice(&cx);
        assert_eq!(
            c.windows.notices.delivery("smart-key"),
            NoticeDelivery::Gone
        );
    }
}
