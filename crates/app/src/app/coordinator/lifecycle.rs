use std::{
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_platform::{game, keys::last_input_age, window};
use gpui::AsyncApp;

use super::{
    Coordinator, LOG_TARGET,
    map_tracker::{enqueue_map_runs, finish_departing_tracker},
    overlays::TransientOverlays,
};
use crate::{
    app::{
        pumps::{drain_departing_campaign, sample_campaign_timer},
        settings_door::NativeSettings,
        windows::reset_wheel,
    },
    save_queue::SaveQueue,
    session::{NoticeLevel, Session, UiNotice},
    ui::{
        guide_select,
        settings_window::{SettingsSection, UiSettings},
        theme,
        toast::PublishedNotice,
    },
};

pub(super) fn enqueue_campaign_runs(session: &mut Session, path: &Path, queue: &SaveQueue) {
    for csv in session.take_campaign_runs() {
        queue.append_csv(path.to_owned(), csv);
    }
}

fn save_failure_notice(message: String) -> UiNotice {
    UiNotice::new("save-error", message, NoticeLevel::Error)
}

fn shutdown_save_failure_message(message: &str) -> String {
    format!("종료 중 {message}")
}

impl Coordinator {
    pub(super) async fn run(
        mut self,
        cx: &mut AsyncApp,
        startup_notices: Vec<PublishedNotice>,
        restart_section: Option<SettingsSection>,
    ) {
        for notice in startup_notices {
            self.windows.notices.publish(notice);
        }
        log::info!(target: LOG_TARGET, "startup ready; waiting for game");
        if let Some(section) = restart_section {
            let game = game::find_game(&self.settings.paths.game_exe_names).map(|game| game.hwnd);
            self.open_settings(cx, section, game);
        }
        self.tray.sync(self.app_state.debug_open, self.paused);
        let mut select_size_key = None;
        let mut tray_overlay_key = None;
        loop {
            let prev_select_size = self.windows.select_size;
            let prev_font_size = self.windows.font_size;
            let font_size = cx.update(|cx| cx.global::<theme::Theme>().font_size);
            self.windows.font_size = font_size;
            let rows = self.model.read_with(cx, |m, _| m.session.occupied_slots());
            let key = (font_size, rows);
            if select_size_key != Some(key) {
                self.windows.select_size = guide_select::physical_size(font_size, rows);
                select_size_key = Some(key);
            }
            let prev_guide_height = self.windows.guide_height;
            let prev_debug_height = self.windows.debug_height;
            self.poll_fallback_foreground(cx);
            // A tray click can cancel a queued open before foreground events consume it.
            if self.poll_tray(cx) {
                break;
            }
            self.drain_save_and_notices(cx);
            let now = Instant::now();
            let (mut refresh_targets, mut guide_client_changed) =
                self.poll_attachment(cx, now).await;
            guide_client_changed |= prev_font_size != font_size;
            let debug_open = self.app_state.debug_open;
            let restarting = self
                .drain_menu_inputs(cx, &mut refresh_targets, &mut guide_client_changed)
                .await;
            if debug_open != self.app_state.debug_open {
                self.tray.sync(self.app_state.debug_open, self.paused);
            }
            if restarting {
                break;
            }
            self.poll_settings_calibration(cx);
            self.sync_pending_map_tracker_open(cx);
            self.poll_campaign_timer(cx);
            if self.shown.search
                && self.menu_state.open.is_some()
                && self.menu_state.exit.left(
                    exile_platform::mouse_pos::cursor_physical(),
                    self.windows.menu_rect,
                )
            {
                self.menu_state.open = None;
            }
            if refresh_targets {
                self.refresh_calibration_targets(cx);
            }
            self.sync_lab(cx);
            let (next_fade_check, item_menu_waiting) = self.sync_panels(
                cx,
                prev_select_size,
                prev_guide_height,
                prev_debug_height,
                guide_client_changed,
            );
            self.poll_debug_stats(cx, now);
            let delay = self.next_wait_delay(next_fade_check, item_menu_waiting);
            let overlay_key = (
                self.attached.is_some(),
                self.overlays.cheatsheet.is_some(),
                self.pending_cheatsheet_open,
                self.overlays.map_tracker.is_some(),
                self.pending_map_tracker_open,
            );
            if tray_overlay_key != Some(overlay_key) {
                self.sync_tray_overlay_labels();
                tray_overlay_key = Some(overlay_key);
            }
            self.sync_tray_status(cx);
            self.wait_next(cx, delay).await;
        }
        self.graceful_quit(cx).await;
    }

    fn poll_campaign_timer(&mut self, cx: &mut AsyncApp) {
        let now = Instant::now();
        if now < self.next_campaign_tick {
            return;
        }
        self.next_campaign_tick = now + Duration::from_secs(1);
        self.model.update(cx, |model, cx| {
            if model.debug.game_foreground && sample_campaign_timer(model, true) {
                cx.notify();
            }
        });
        if !self.paused
            && let Some(current) = &self.attached
        {
            let foreground = self
                .model
                .read_with(cx, |model, _| model.debug.game_foreground);
            self.sample_map_tracker_at(
                cx,
                current.attachment_id,
                now,
                foreground,
                last_input_age(),
            );
        }
    }

    pub(super) fn close_transient_overlays(&mut self, cx: &mut AsyncApp) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays.close_transient(cx, hook);
        self.calibration.cancel(cx);
    }

    fn drain_save_and_notices(&mut self, cx: &mut AsyncApp) {
        if let Some(rx) = &self.map_history_rx {
            match rx.try_recv() {
                Ok(runs) => {
                    self.map_history_rx = None;
                    self.map_history_task = None;
                    if self.map_tracker.seed_history(runs)
                        && let Some(popup) = &self.overlays.map_tracker
                    {
                        popup.sync_snapshot(cx, self.map_tracker.snapshot());
                    }
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.map_history_rx = None;
                    self.map_history_task = None;
                }
                Err(async_channel::TryRecvError::Empty) => {}
            }
        }
        while let Ok(done) = self.done_rx.try_recv() {
            if done.path == self.campaign_runs_file {
                if let Err(error) = done.result {
                    self.windows.notices.push(UiNotice::new(
                        "campaign-save",
                        format!(
                            "캠페인 기록을 저장하지 못했습니다(다음 기록 때 다시 시도): {error}"
                        ),
                        NoticeLevel::Error,
                    ));
                }
                continue;
            }
            if done.path == self.map_runs_file {
                if let Err(error) = done.result {
                    self.windows.notices.push(UiNotice::new(
                        "map-tracker-save",
                        format!("맵 기록을 저장하지 못했습니다(다음 기록 때 다시 시도): {error}"),
                        NoticeLevel::Error,
                    ));
                }
                continue;
            }
            let current = if done.path == self.app_file {
                self.placement_save == Some(done.generation)
            } else {
                self.model.read_with(cx, |model, _| {
                    self.tracker
                        .borrow()
                        .accepts(&done, |slot| model.session.slot_epoch(slot))
                })
            };
            if current && let Err(error) = done.result {
                if done.path != self.app_file
                    && let Some((_, window)) = &self.settings_door.open
                {
                    window
                        .character
                        .update(cx, |v, cx| v.set_error(Some(error), cx));
                    continue;
                }
                self.windows.notices.push(save_failure_notice(error));
            }
        }
        while let Ok(notice) = self.notice_rx.try_recv() {
            self.windows.notices.publish(notice);
        }
    }

    async fn graceful_quit(self, cx: &mut AsyncApp) {
        let closed_at = Instant::now();
        let input_age = last_input_age();
        let Self {
            _subscriptions,
            tray,
            mut windows,
            overlays:
                TransientOverlays {
                    acquire,
                    gem_links,
                    gem_cut,
                    item_menu,
                    map_info,
                    cheatsheet,
                    map_tracker: map_tracker_window,
                    menu_widget,
                    mut guide_hint,
                    mut tree,
                },
            mut settings_door,
            settings_wiring,
            watcher,
            watch_task,
            copy_tx,
            worker,
            mut menu_state,
            mut paste_state,
            mut calibration,
            capture_rx,
            attached,
            mut paused,
            copy_task,
            queue,
            tracker,
            mut app_state,
            dirs,
            app_file,
            campaign_runs_file,
            map_runs_file,
            mut map_tracker,
            map_history_rx,
            map_history_task,
            done_rx,
            ready_menu,
            menu_rx,
            ..
        } = self;
        settings_wiring
            .settings
            .read_with(cx, |s, _| s.begin_quit());
        let _keep = (_subscriptions, tray);
        let model = &settings_wiring.model;
        let slots = &settings_wiring.slots;
        let home = &dirs.game_home;
        if let Some(popup) = item_menu {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let Some(popup) = menu_widget {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let Some(popup) = cheatsheet {
            popup.close(cx);
        }
        if let Some(popup) = map_tracker_window {
            popup.close(cx);
        }
        guide_hint.close(cx);
        windows.hide();
        if let Some(popup) = acquire {
            popup.close(cx);
        }
        if let Some(popup) = gem_links {
            popup.close(cx);
        }
        if let Some(popup) = gem_cut {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        tree.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        windows.notices.close(cx);
        let mut host = NativeSettings {
            cx,
            wiring: &settings_wiring,
            game: None,
        };
        settings_door.close(&mut host, None);
        drop(watcher);
        drop(watch_task);
        drop(map_history_task);
        drop(map_history_rx);
        if let Some(tx) = &copy_tx {
            tx.close();
        }
        model.update(cx, |model, _| slots.borrow_mut().close(&mut model.session));
        worker.set_foreground(false);
        menu_state.invalidate(&mut paste_state);
        reset_wheel(attached.as_ref().and_then(|a| a.hook.as_deref()));
        calibration.cancel(cx);
        drop(capture_rx);
        let quit_attachment_id = attached.as_ref().map(|a| a.attachment_id);
        let mut pending = model.update(cx, |model, _| {
            drain_departing_campaign(
                &mut model.session,
                quit_attachment_id,
                ready_menu,
                &menu_rx,
                closed_at,
                input_age,
            )
        });
        super::Attached::stop_after_closing_map_info(
            attached,
            map_info.map(|(popup, _)| popup),
            cx,
        )
        .await;
        model.update(cx, |model, _| {
            // Late log messages may update the session, but the campaign clock is closed.
            pending.extend(drain_departing_campaign(
                &mut model.session,
                None,
                None,
                &menu_rx,
                closed_at,
                input_age,
            ));
            finish_departing_tracker(
                &mut map_tracker,
                &model.session.pack().names,
                quit_attachment_id,
                &mut paused,
                &mut pending,
                closed_at,
                input_age,
            );
        });
        let worker = Rc::try_unwrap(worker)
            .ok()
            .expect("훅 펌프 종료 후 붙여넣기 작업자");
        cx.background_executor()
            .spawn(async move {
                worker.stop();
            })
            .await;
        if let Some(save) = calibration.save {
            save.await;
        }
        if let Some(task) = copy_task {
            task.await;
        }
        UiSettings::drain_saves(&settings_wiring.settings, cx).await;
        let queue = queue.borrow_mut().take();
        let app_generation = model.update(cx, |model, _| {
            queue.as_ref().and_then(|queue| {
                let generation = app_state.enqueue_shutdown(
                    &mut model.session,
                    home,
                    &app_file,
                    queue,
                    &mut tracker.borrow_mut(),
                );
                enqueue_campaign_runs(&mut model.session, &campaign_runs_file, queue);
                generation
            })
        });
        if let Some(queue) = &queue {
            enqueue_map_runs(&mut map_tracker, &map_runs_file, queue);
        }
        cx.background_executor()
            .spawn(async move {
                if let Some(queue) = queue {
                    queue.shutdown();
                }
            })
            .await;
        while let Ok(done) = done_rx.try_recv() {
            let current = if done.path == app_file {
                app_generation == Some(done.generation)
            } else if done.path == campaign_runs_file || done.path == map_runs_file {
                true
            } else {
                model.read_with(cx, |model, _| {
                    tracker
                        .borrow()
                        .accepts(&done, |slot| model.session.slot_epoch(slot))
                })
            };
            if current && let Err(error) = done.result {
                log::error!(target: LOG_TARGET, "{}", shutdown_save_failure_message(&error));
            }
        }
        for hwnd in windows.hwnds {
            window::forget(hwnd);
        }
        log::info!(target: LOG_TARGET, "graceful quit complete");
        cx.update(|cx| cx.quit());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{fs, os::windows::fs::OpenOptionsExt};

    #[test]
    fn locked_save_and_delete_report_only_the_failed_operation() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("private-slot.json");
        fs::write(&path, b"original").unwrap();
        let _locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);

        queue.request(path.clone(), b"updated".to_vec());
        let save_error = rx.recv_blocking().unwrap().result.unwrap_err();
        queue.remove(path);
        let delete_error = rx.recv_blocking().unwrap().result.unwrap_err();
        queue.shutdown();
        let shutdown_error = rx.try_recv().unwrap().result.unwrap_err();

        assert_eq!(
            shutdown_save_failure_message(&save_error),
            "종료 중 파일 저장 실패"
        );
        assert_eq!(save_failure_notice(save_error).text, "파일 저장 실패");
        assert_eq!(save_failure_notice(delete_error).text, "파일 삭제 실패");
        assert_eq!(
            shutdown_save_failure_message(&shutdown_error),
            "종료 중 파일 삭제 실패"
        );
    }
}
