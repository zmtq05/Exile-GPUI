use exile_core::{
    input::{ActionPhase, Mode},
    item_text,
};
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
        OmniBarriers, OmniCommand, OmniInput, omni_fallback, route_omni_press,
        windows::{attached_context, reset_wheel},
    },
    capture_worker::CaptureJob,
    omni::MenuEffect,
    paste::PasteOutcome,
    session::UiNotice,
    ui::acquire_popup::{AcquireWindow, Input as AcquireInput},
};

fn acquire_popup_open_failed(_: anyhow::Error) -> UiNotice {
    overlay_open_failed("획득함")
}

impl Coordinator {
    pub(super) fn handle_omni_input(
        &mut self,
        cx: &mut AsyncApp,
        input: OmniInput,
    ) -> Option<MenuEffect> {
        let current = self.attached.as_ref().expect("연결");
        let hook = current.hook.as_deref();
        let debug = input.rune_debug(self.app_state.game, &self.settings.rune_ninja);
        // 에센스 표는 Omni를 누르는 동안만 보인다. 새로 누르거나 떼면 닫는다.
        match input.phase {
            ActionPhase::Press | ActionPhase::Pending => {
                self.overlays.close_essence_table(cx);
                self.overlays.omni_down = true;
            }
            ActionPhase::Release | ActionPhase::Short => {
                self.overlays.close_essence_table(cx);
                self.overlays.omni_down = false;
            }
            ActionPhase::Long => {}
        }
        if input.phase == ActionPhase::Press {
            self.rune_ninja.reset_scan(cx);
            self.rune_ninja.on_omni_press(input.generation, debug);
            let s = &self.settings.rune_ninja;
            self.menu_state.set_rune_ninja(s.enabled, s.controller_mode);
        } else if input.phase == ActionPhase::Release {
            self.rune_ninja.on_omni_release(cx, input.generation);
        }
        let calibrating = self.calibration.is_active();
        let selector_open = self.slots.borrow().is_open();
        if matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) {
            self.overlays.close_map_info(cx);
            self.publish_shared_digits();
            let cursor = cursor_physical();
            self.overlays.tree.close(cx, hook);
            let fallback = self
                .model
                .read_with(cx, |model, _| omni_fallback(&model.session));
            // The clipboard worker waits for Alt-up, which would lose the debug chord.
            // PoE1 Stash-Ninja의 Alt+Omni 정수 표도 누를 때의 Alt를 기억해야 한다.
            let alt = exile_platform::send::alt_held();
            let mut skipped_copy = None;
            route_omni_press(
                &mut self.menu_state,
                input,
                cursor,
                OmniBarriers {
                    stash_enabled: self.settings.stash_ninja.enabled,
                    debug,
                    calibrating,
                    selector_open,
                    links_open: self.overlays.gem_links.is_some()
                        || self.overlays.gem_cut.is_some(),
                    fallback,
                },
                (&self.search, &self.templates.cache),
                || attached_context(current),
                |command| match command {
                    OmniCommand::CloseLinks => {
                        if let Some(popup) = self.overlays.gem_links.take() {
                            popup.close(cx, hook);
                        }
                        if let Some(popup) = self.overlays.gem_cut.take() {
                            popup.close(cx, hook);
                        }
                    }
                    OmniCommand::CloseSelector => self.model.update(cx, |model, _| {
                        self.slots.borrow_mut().close(&mut model.session)
                    }),
                    OmniCommand::ResetPaste => {
                        self.paste_state.clear();
                        reset_wheel(hook);
                    }
                    OmniCommand::SkipCopy(id) => skipped_copy = Some(id),
                    OmniCommand::Copy(id) => {
                        self.worker.copy(id, self.settings.timing.copy_wait_ms)
                    }
                    OmniCommand::Detect {
                        id,
                        targets,
                        client_size,
                    } => {
                        self.detection_ticket = hook.map(HookHandle::mode_ticket);
                        let worker = current.capture.as_ref().expect("캡처 작업자");
                        worker.submit_with_omni_press(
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
                    }
                },
            );
            self.menu_state.set_omni_alt(input.generation, alt);
            if let Some(id) = skipped_copy {
                self.menu_state.omni_copy(id, input.generation, None);
                return Some(self.resolve_omni(cx, input.generation));
            }
            Some(MenuEffect::None)
        } else if !calibrating
            && !selector_open
            && self.menu_state.omni_hold(
                input.generation,
                input.phase,
                input.at,
                self.settings.timing.omni_long_press_ms,
            )
        {
            Some(self.resolve_omni(cx, input.generation))
        } else {
            None
        }
    }

    pub(super) fn resolve_omni(&mut self, cx: &mut AsyncApp, generation: u64) -> MenuEffect {
        let current = self.attached.as_ref().expect("연결");
        self.menu_state.set_anoints_state(
            self.settings.anoints.enabled,
            self.overlays.anoints.is_open(),
        );
        self.model.read_with(cx, |model, _| {
            let pack = model.session.pack().as_ref();
            self.menu_state
                .set_anoint_recipes(model.session.anoints.0.clone());
            self.menu_state.omni_effect(
                model.session.search_context(),
                generation,
                |clip| item_text::parse(clip, pack).map(|item| (item, pack)),
                &self.search,
                || attached_context(current),
                &self.templates.cache,
            )
        })
    }

    pub(super) fn handle_paste_outcome(&mut self, cx: &mut AsyncApp, outcome: PasteOutcome) {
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
            if let Some(old) = self.overlays.acquire.take() {
                old.close(cx);
            }
            let current = self.attached.as_ref().expect("foreground attachment");
            match AcquireWindow::open(
                cx,
                &self.model,
                purchase,
                current.rect,
                current.scale,
                current.hook.as_ref(),
                &self.acquire_input,
            )
            .map_err(acquire_popup_open_failed)
            {
                Ok(window) => self.overlays.acquire = Some(window),
                Err(notice) => {
                    can_open = false;
                    self.windows.notices.push(notice);
                }
            }
        }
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
            } else if !was_wheel && let Some(wheel) = self.paste_state.wheel.as_mut() {
                if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
                    self.overlays.tree.close(cx, Some(hook));
                    wheel.epoch = Some(wheel_epoch(hook.set_mode(Mode::Wheel)));
                } else {
                    self.paste_state.clear();
                    return;
                }
            }
            self.windows.notices.push(notice);
        }
    }

    pub(super) fn handle_acquire_input(&mut self, cx: &mut AsyncApp, id: u64, event: AcquireInput) {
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
            AcquireInput::Drag(point) => window.start_drag(point),
            AcquireInput::Release(point) => window.release(point),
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
    assert_eq!(notice.text, "획득함 창을 열지 못했습니다. 다시 눌러 보세요");
    assert!(!notice.text.contains(sentinel));
}
