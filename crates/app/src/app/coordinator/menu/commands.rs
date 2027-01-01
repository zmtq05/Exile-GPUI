use std::time::SystemTime;

use exile_core::{
    chat_macros,
    gear::GearEdit,
    input::{Action, ActionKey, ActionPhase},
    settings::{Feature, OverlayKind},
};
use exile_platform::{clipboard, instance::open_url};
use gpui::AsyncApp;

use super::super::overlays::overlay_open_failed;
use super::Coordinator;
use crate::{
    app::{
        MenuInput, SavedWindow,
        item_menu::{ItemMenuChoice, OpenItemMenu},
        lab_import::POELAB,
        pumps::sample_campaign_timer,
        saved_at,
        slots::{
            GuideSelectInput, ImportErrorRoute, SlotImportError, SlotOverlay, import_error_route,
        },
    },
    copy::notice,
    restart,
    session::{NoticeLevel, Session, UiNotice},
    slots::{ImportToken, ImportedPob},
    tray::TrayCommand,
    ui::{
        SessionModel,
        guide_panel::GuidePanelEvent,
        icon_set::IconSet,
        item_menu::{ItemMenuWindow, icon_row_fits},
        menu_widget::WidgetCommand,
        notepad::QolModel,
        search_menu::SearchMenuEvent,
        settings_window::SettingsWindow,
        theme::Theme,
        toast::PublishedNotice,
        widgets::single_line,
    },
};

fn finish_slot_import(
    slots: &mut SlotOverlay,
    session: &mut Session,
    route: &ImportErrorRoute,
    token: ImportToken,
    result: Result<ImportedPob, SlotImportError>,
    stamp: &str,
) -> Result<Option<UiNotice>, UiNotice> {
    let mut result = slots.finish_import(session, token, result, stamp);
    if *route == ImportErrorRoute::SettingsLine {
        let notice = match &mut result {
            Ok(Some(notice)) | Err(notice) => notice,
            Ok(None) => return result,
        };
        if let Some(target) = inactive_import_target(session, token) {
            notice.text = format!("{target}: {}", notice.text);
        }
        slots.invalidate_pob_copy();
        if let Ok(Some(summary)) = &result {
            session.set_pob_copy_notice(summary.clone());
        } else {
            session.clear_pob_copy_notice();
        }
    }
    result
}

fn inactive_import_target(session: &Session, token: ImportToken) -> Option<String> {
    let slot = token.slot;
    if token.is_new || slot == session.active_slot() {
        return None;
    }
    // Only the target's authored name can appear in the result.
    let name = single_line(session.slot_state(slot)?.guide_name.trim());
    let rank = session.slot_rank(slot);
    Some(if name.is_empty() {
        format!("{rank}번 슬롯")
    } else {
        format!("{name} ({rank}번)")
    })
}

fn manual_restart_failed(_: std::io::Error) -> UiNotice {
    UiNotice::new(
        "restart",
        "앱을 재시작하지 못했습니다. 종료한 뒤 직접 실행하세요",
        NoticeLevel::Error,
    )
}

fn apply_timer_event(
    model: &mut SessionModel,
    event: GuidePanelEvent,
    mut sample: impl FnMut(&mut SessionModel, bool) -> bool,
    stamp: impl FnOnce() -> String,
) -> Result<bool, UiNotice> {
    match event {
        GuidePanelEvent::ToggleTimer { view } => {
            if view != model.session.view_generation() {
                return Ok(false);
            }
            let foreground = model.debug.game_foreground;
            sample(model, foreground);
            let result = model.session.toggle_campaign_timer(stamp);
            sample(model, foreground);
            result
        }
        GuidePanelEvent::ResetTimer { view } => model.session.reset_campaign_timer(view),
        GuidePanelEvent::ContentSize(_) | GuidePanelEvent::Handle(_) => Ok(false),
    }
}

impl Coordinator {
    pub(in crate::app::coordinator) fn allow_external_restart(&self, cx: &mut AsyncApp) -> bool {
        SettingsWindow::allow_external_restart(
            &self.settings_store,
            self.settings_door
                .open
                .as_ref()
                .map(|(_, open)| open.handle()),
            cx,
        ) && !self.qol.model.read_with(cx, |model, _| model.has_unsaved())
    }

    pub(in crate::app::coordinator) async fn handle_manual_restart(
        &mut self,
        cx: &mut AsyncApp,
    ) -> bool {
        if !self.allow_external_restart(cx) {
            self.open_settings(cx, self.settings_door.last_section(), None)
                .await;
            return false;
        }
        match restart::spawn_without_settings() {
            Ok(()) => true,
            Err(error) => {
                self.windows.notices.push(manual_restart_failed(error));
                false
            }
        }
    }

    pub(super) async fn toggle_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if !self.settings.cheatsheets.enabled {
            return;
        }
        if self.overlays.cheatsheet.is_some() {
            self.close_cheatsheet(cx);
        } else {
            self.open_cheatsheet(cx).await;
        }
    }

    pub(super) fn change_campaign_timer(&mut self, cx: &mut AsyncApp, event: GuidePanelEvent) {
        if !self.settings.guide.enabled {
            return;
        }
        let result = self.model.update(cx, |model, cx| {
            let result = apply_timer_event(model, event, sample_campaign_timer, || {
                saved_at(SystemTime::now())
            });
            if matches!(result, Ok(true)) {
                cx.notify();
            }
            result
        });
        if let Err(notice) = result {
            self.windows.notices.push(notice);
        }
    }

    pub(super) async fn handle_widget_command(
        &mut self,
        cx: &mut AsyncApp,
        command: WidgetCommand,
    ) -> bool {
        match command {
            WidgetCommand::Settings => self.settings_command(cx, None).await,
            WidgetCommand::Guide => self.toggle_window(cx, SavedWindow::Guide),
            WidgetCommand::GuideSelect => self.select_guide(cx, GuideSelectInput::Toggle),
            WidgetCommand::CheatSheet => self.toggle_cheatsheet(cx).await,
            WidgetCommand::Notepad => self.toggle_window(cx, SavedWindow::Notepad),
            WidgetCommand::Alarm => {
                if self.settings.qol.alarm_enabled {
                    self.toggle_alarm(cx).await;
                }
            }
            WidgetCommand::Anoints => self.toggle_anoints(cx).await,
            WidgetCommand::MapTracker => self.toggle_map_tracker(cx).await,
            WidgetCommand::Calibrate => {
                let _ = self.menu_tx.try_send(MenuInput::Ui {
                    event: SearchMenuEvent::Calibrate { opening_id: None },
                    generation: self.foreground_epoch.current(),
                });
            }
            WidgetCommand::Quit => return self.handle_tray_command(cx, TrayCommand::Quit).await,
            WidgetCommand::QuickNote => {
                if Feature::Notepad.is_on(&self.settings) {
                    self.edit_quick_note(cx, QolModel::toggle_quick_draft);
                }
            }
            WidgetCommand::Restart => return self.handle_manual_restart(cx).await,
        }
        false
    }

    pub(super) fn handle_slot_import(
        &mut self,
        cx: &mut AsyncApp,
        token: ImportToken,
        result: Result<ImportedPob, SlotImportError>,
    ) {
        let stamp = saved_at(SystemTime::now());
        let open = self.settings_door.open.as_ref();
        let Some((route, result)) = self.model.update(cx, |model, cx| {
            let origin = model
                .session
                .bank
                .jobs()
                .find(|job| job.token == token)?
                .origin;
            let route = import_error_route(origin, open.map(|(id, _)| *id));
            let result = finish_slot_import(
                &mut self.slots.borrow_mut(),
                &mut model.session,
                &route,
                token,
                result,
                &stamp,
            );
            cx.notify();
            Some((route, result))
        }) else {
            return;
        };
        match (route, result) {
            (ImportErrorRoute::Notice, Ok(Some(notice)) | Err(notice)) => {
                self.windows.notices.push(notice);
            }
            (ImportErrorRoute::SettingsLine, Ok(Some(_))) => {
                if let Some((_, w)) = open {
                    w.character.update(cx, |v, cx| v.set_error(None, cx));
                }
            }
            (ImportErrorRoute::SettingsLine, Err(notice)) => {
                if let Some((_, w)) = open {
                    w.character
                        .update(cx, |v, cx| v.set_error(Some(notice.text), cx));
                }
            }
            _ => {}
        }
    }

    pub(super) async fn handle_chat_macro(
        &mut self,
        cx: &mut AsyncApp,
        action: Action,
        generation: u64,
    ) {
        if !self.settings.chat_macros.enabled {
            return;
        }
        let ActionKey::ChatMacro(id) = action.key else {
            return;
        };
        let Some(group) = self.settings.chat_macros.group(id).cloned() else {
            return;
        };
        let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
            return;
        };
        let hook = current.hook.as_deref();
        if action.phase == ActionPhase::Short {
            if let Some(command) = group.short_command(self.settings.game) {
                self.overlays.close_item_menu(cx, hook);
                self.worker.submit_chat(command.to_owned());
            }
            return;
        }
        if action.phase != ActionPhase::Long {
            return;
        }
        let commands = group.menu_commands(self.settings.game);
        if commands.is_empty() {
            return;
        }
        let title = group.title().to_owned();
        self.menu_state.close_search();
        self.overlays.close_map_info(cx);
        self.overlays.close_item_menu(cx, hook);
        self.overlays.close_menu_widget(cx, hook);
        if let Some(popup) = self.overlays.gem_cut.take() {
            popup.close(cx, hook);
        }
        let window = ItemMenuWindow::new(
            commands
                .iter()
                .map(|command| command.as_str().into())
                .collect(),
        )
        .with_title(title)
        .without_browser_icons();
        let icon_row = chat_macros::is_travel_menu(&commands)
            && cx.update(|cx| {
                let font_size = cx.global::<Theme>().font_sizes().of(OverlayKind::ItemMenu);
                icon_row_fits(commands.len(), font_size, current.rect.width)
                    && cx.try_global::<IconSet>().is_some_and(|icons| {
                        commands.iter().all(|command| icons.has_travel(command))
                    })
            });
        let window = if icon_row {
            window.with_icon_row()
        } else {
            window
        };
        match OpenItemMenu::open_commands(
            cx,
            window,
            commands,
            current,
            generation,
            self.menu_tx.clone(),
        )
        .await
        {
            Ok(popup) => self.overlays.item_menu = Some(popup),
            Err(_) => {
                log::warn!("채팅 명령 메뉴 열기 실패");
                self.windows
                    .notices
                    .push(overlay_open_failed("채팅 명령 메뉴"));
            }
        }
    }

    fn edit_gear(&mut self, cx: &mut AsyncApp, edit: GearEdit) {
        let text = if edit.is_save() {
            notice::GEAR_SAVED
        } else {
            notice::GEAR_CLEARED
        };
        let result = self.model.update(cx, |model, cx| {
            let result = model.session.edit_gear(edit);
            cx.notify();
            result
        });
        self.windows.notices.push(match result {
            Ok(()) => UiNotice::new("gear", text, NoticeLevel::Success),
            Err(notice) => notice,
        });
    }

    pub(super) fn handle_item_picked(&mut self, cx: &mut AsyncApp, index: usize) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        let mut popup = self.overlays.item_menu.take().expect("열린 아이템 링크");
        let choice = popup.choices.swap_remove(index);
        popup.close(cx, hook);
        let link = match choice {
            ItemMenuChoice::Link(link) => link,
            ItemMenuChoice::Chat(command) => {
                self.worker.submit_chat(command);
                return;
            }
            ItemMenuChoice::Gear(edit) => {
                self.edit_gear(cx, edit);
                return;
            }
        };
        let poelab = link.urls.iter().any(|url| url == POELAB);
        let needs_clipboard = poelab || link.clipboard_after.is_some();
        let open = move || {
            link.open(open_url).map_err(|_| {
                log::warn!("아이템 링크 열기 실패");
                UiNotice::new("item-url", notice::OPEN_URL_FAILED, NoticeLevel::Error)
            })
        };
        if !needs_clipboard {
            let notices = self.notices.tx.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Err(notice) = open() {
                        let _ = notices.try_send(PublishedNotice::capture(notice));
                    }
                })
                .detach();
            return;
        }
        let launch_sequence = clipboard::sequence();
        match open() {
            Ok(level) => {
                if let Some(level) = level {
                    self.worker.write(level, "아이템 레벨을", launch_sequence);
                }
                if poelab {
                    self.start_lab_import(cx, launch_sequence);
                }
            }
            Err(notice) => self.windows.notices.push(notice),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::ImportOrigin;
    use std::{path::Path, sync::Arc};

    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        log::LogEvent,
        pob::{PobError, PobWarning},
        settings::Settings,
    };
    use gpui::Task;

    use super::*;
    use crate::slots::{ImportTarget, SlotBank};

    #[test]
    fn manual_restart_notice_suggests_recovery_without_the_native_error() {
        let sentinel = "private-native-restart-error";
        let notice = manual_restart_failed(std::io::Error::other(sentinel));
        assert_eq!(notice.key, "restart");
        assert_eq!(notice.level, NoticeLevel::Error);
        assert_eq!(
            notice.text,
            "앱을 재시작하지 못했습니다. 종료한 뒤 직접 실행하세요"
        );
        assert!(!notice.text.contains(sentinel));
    }

    #[test]
    fn disabled_chat_macros_block_hook_actions_without_blocking_omni() {
        let mut settings = Settings::default();
        let key = ActionKey::ChatMacro(settings.chat_macros.id(0).unwrap());
        assert!(key.enabled(&settings));
        settings.chat_macros.enabled = false;
        assert!(!key.enabled(&settings));
        assert!(ActionKey::Omni.enabled(&settings));
    }

    fn fixture() -> (SlotOverlay, Session) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
        (SlotOverlay::default(), session)
    }

    #[test]
    fn stale_timer_toggle_after_character_switch_is_ignored() {
        let mut session = crate::app::tests::reconnect_session(Default::default());
        session.set_campaign_timer_enabled(true);
        session.set_slot_switch(true);
        session.track_character(1, "Alpha").unwrap();
        session.track_character(2, "Bravo").unwrap();
        let stamp = || "fixture".into();
        assert!(session.toggle_campaign_timer(stamp).unwrap());
        session.apply_log(&LogEvent::LoginServerConnected, 0);
        session.apply_log(
            &LogEvent::AreaGenerated {
                area: "1_1_2".into(),
                level: 2,
                seed: None,
            },
            1,
        );
        let pause = GuidePanelEvent::ToggleTimer {
            view: session.view_generation(),
        };
        let before = session.slot_state(2).unwrap().campaign_timer.clone();
        session.apply_log(
            &LogEvent::LevelUp {
                character: "Bravo".into(),
                level: 7,
            },
            2,
        );
        let mut model = SessionModel {
            session,
            debug: crate::ui::DebugState {
                game_foreground: true,
                ..Default::default()
            },
            force_redraw: false,
        };
        let mut sampled = false;
        let sample = |_: &mut SessionModel, _: bool| {
            sampled = true;
            false
        };
        let changed = apply_timer_event(&mut model, pause, sample, stamp).unwrap();
        assert_eq!(model.session.active_slot(), 2);
        assert!(!model.session.campaign_timer_running());
        assert_eq!(model.session.active_state().campaign_timer, before);
        assert!(!changed);
        assert!(!sampled);

        let view = model.session.view_generation();
        let start = GuidePanelEvent::ToggleTimer { view };
        assert!(apply_timer_event(&mut model, start, |_, _| false, stamp).unwrap());
        assert!(model.session.campaign_timer_running());
        assert!(model.session.active_state().campaign_timer.has_started());
    }

    fn start_import(slots: &mut SlotOverlay, session: &mut Session) -> ImportToken {
        slots
            .start_import(
                session,
                ImportOrigin::Settings(1),
                ImportTarget::Current,
                |_| Task::ready(()),
            )
            .unwrap()
    }

    fn imported(session: &Session, names: &[&str]) -> ImportedPob {
        let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
        let mut imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
        imported.pob.warnings = names
            .iter()
            .map(|name| PobWarning {
                name_spec: (*name).into(),
            })
            .collect();
        imported
    }

    #[test]
    fn switched_settings_import_identifies_the_target_in_success_and_failure_feedback() {
        for (name, open_settings, prefix) in [
            ("보스용", Some(1), "보스용 (2번): "),
            ("", Some(1), "2번 슬롯: "),
            ("보스용", None, ""),
        ] {
            let (mut slots, mut session) = fixture();
            let other = session.active_slot();
            session.rename_slot(other, "맵핑용").unwrap();
            let target = session.add_slot().unwrap();
            session.rename_slot(target, name).unwrap();
            session.apply_log(
                &LogEvent::LevelUp {
                    character: "FixtureTargetCharacter".into(),
                    level: 2,
                },
                0,
            );
            let route = import_error_route(ImportOrigin::Settings(1), open_settings);
            let value = imported(&session, &[]);
            let mut complete = |value| {
                session.select_slot(target).unwrap();
                let token = start_import(&mut slots, &mut session);
                session.select_slot(other).unwrap();
                let result =
                    finish_slot_import(&mut slots, &mut session, &route, token, value, "fixture");
                assert_eq!(session.active_slot(), other);
                assert!(session.raw_pob(other).is_none());
                assert_eq!(session.raw_pob(target).is_some(), result.is_ok());
                result
            };
            let error = complete(Err(SlotImportError::Pob(PobError::Empty))).unwrap_err();
            let summary = complete(Ok(value)).unwrap().unwrap();
            assert_eq!(error.text, format!("{prefix}{}", PobError::Empty));
            assert!(
                summary
                    .text
                    .starts_with(&format!("{prefix}PoB를 불러왔습니다")),
                "{}",
                summary.text
            );
            assert!(!summary.text.contains("FixtureTargetCharacter"));
            assert_eq!(session.pob_copy_notice(), open_settings.map(|_| &summary));
        }
    }

    #[test]
    fn settings_import_failure_clears_the_last_successful_import_or_copy() {
        let (mut slots, mut session) = fixture();
        session.rename_slot(1, "활성 슬롯").unwrap();
        let route = ImportErrorRoute::SettingsLine;
        let token = start_import(&mut slots, &mut session);
        let value = imported(&session, &[]);
        let summary = finish_slot_import(
            &mut slots,
            &mut session,
            &route,
            token,
            Ok(value),
            "fixture",
        )
        .unwrap()
        .unwrap();
        assert!(summary.text.starts_with("PoB를 불러왔습니다"));
        assert_eq!(session.pob_copy_notice(), Some(&summary));
        for previous in [
            None,
            Some(UiNotice::new(
                "copy-pob",
                "PoB 코드를 복사했습니다",
                NoticeLevel::Success,
            )),
        ] {
            if let Some(previous) = previous {
                session.set_pob_copy_notice(previous);
            }
            let token = start_import(&mut slots, &mut session);
            let notice = finish_slot_import(
                &mut slots,
                &mut session,
                &route,
                token,
                Err(SlotImportError::Pob(PobError::Empty)),
                "fixture",
            )
            .unwrap_err();
            assert_eq!(notice.key, "pob-import");
            assert_eq!(notice.text, PobError::Empty.to_string());
            assert!(session.pob_copy_notice().is_none());
        }
    }

    #[test]
    fn settings_import_results_supersede_a_pending_pob_copy() {
        for succeeds in [false, true] {
            let (mut slots, mut session) = fixture();
            let initial = imported(&session, &[]);
            let initial_token = start_import(&mut slots, &mut session);
            assert!(
                finish_slot_import(
                    &mut slots,
                    &mut session,
                    &ImportErrorRoute::Notice,
                    initial_token,
                    Ok(initial),
                    "fixture",
                )
                .unwrap()
                .is_some()
            );
            let generation = session.view_generation();
            let (copies, ticket) = slots.submit_pob_copy();
            let token = slots
                .start_import(
                    &mut session,
                    ImportOrigin::Settings(1),
                    ImportTarget::New,
                    |_| Task::ready(()),
                )
                .unwrap();
            let imported = if succeeds {
                Ok(imported(&session, &[]))
            } else {
                Err(SlotImportError::ClipboardUnavailable)
            };
            let result = finish_slot_import(
                &mut slots,
                &mut session,
                &ImportErrorRoute::SettingsLine,
                token,
                imported,
                "fixture",
            );
            assert_eq!(result.is_ok(), succeeds);
            assert_eq!(session.view_generation(), generation);
            let expected = result.ok().flatten();
            assert!(!copies.publish(&mut session, ticket, generation, true));
            assert_eq!(session.pob_copy_notice(), expected.as_ref());

            let (copies, ticket) = slots.submit_pob_copy();
            assert!(copies.publish(&mut session, ticket, generation, true));
            assert_eq!(session.pob_copy_notice().unwrap().key, "copy-pob");
        }
    }

    #[test]
    fn stale_settings_import_failure_preserves_the_current_notice() {
        let (mut slots, mut session) = fixture();
        let stale = start_import(&mut slots, &mut session);
        let current = start_import(&mut slots, &mut session);
        let notice = UiNotice::new("copy-pob", "PoB 코드를 복사했습니다", NoticeLevel::Success);
        session.set_pob_copy_notice(notice.clone());
        let generation = session.view_generation();
        let (copies, ticket) = slots.submit_pob_copy();
        let result = finish_slot_import(
            &mut slots,
            &mut session,
            &ImportErrorRoute::SettingsLine,
            stale,
            Err(SlotImportError::ClipboardUnavailable),
            "fixture",
        )
        .unwrap();
        assert!(result.is_none());
        assert_eq!(session.pob_copy_notice(), Some(&notice));
        assert!(session.import_is_current(current));

        let latest = session.begin_import(ImportTarget::Current).unwrap();
        let result = finish_slot_import(
            &mut slots,
            &mut session,
            &ImportErrorRoute::SettingsLine,
            current,
            Err(SlotImportError::Pob(PobError::Empty)),
            "fixture",
        )
        .unwrap();
        assert!(result.is_none());
        assert_eq!(session.pob_copy_notice(), Some(&notice));
        assert!(session.import_is_current(latest));
        assert!(copies.publish(&mut session, ticket, generation, true));
    }

    #[test]
    fn import_summary_normalizes_and_deduplicates_names_before_shortening() {
        let (mut slots, mut session) = fixture();
        let token = start_import(&mut slots, &mut session);
        let long = "젬".repeat(40);
        let value = imported(&session, &[&long, " First\r\n  Gem ", "First Gem", " \t　"]);
        let summary = finish_slot_import(
            &mut slots,
            &mut session,
            &ImportErrorRoute::Notice,
            token,
            Ok(value),
            "fixture",
        )
        .unwrap()
        .unwrap();
        assert!(
            summary.text.ends_with(&format!(
                "인식 못한 젬 3개: {}…, First Gem, (이름 없음)",
                "젬".repeat(32),
            )),
            "{}",
            summary.text
        );
    }

    #[cfg(windows)]
    #[test]
    fn quick_menu_calibrate_enqueues_calibration_for_current_generation() {
        use crate::app::coordinator::user_window_tests;
        let mut app = gpui::TestAppContext::single();
        let mut c = user_window_tests::coordinator(&mut app);
        c.attached = Some(user_window_tests::attached());
        let mut cx = app.to_async();
        let executor = app.foreground_executor();
        let quit = executor.block_on(c.handle_widget_command(&mut cx, WidgetCommand::Calibrate));
        assert!(!quit);
        assert!(matches!(
            c.inbox.next(None, || false),
            Some(MenuInput::Ui {
                event: SearchMenuEvent::Calibrate { opening_id: None },
                generation,
            }) if generation == c.foreground_epoch.current()
        ));
    }
}
