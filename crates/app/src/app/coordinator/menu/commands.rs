use std::time::SystemTime;

use exile_core::{
    chat_macros,
    input::{Action, ActionKey, ActionPhase},
};
use exile_platform::{
    clipboard,
    hook::{HookEvent, tick_ms},
    instance::open_url,
};
use gpui::AsyncApp;

use super::super::overlays::overlay_open_failed;
use super::Coordinator;
use crate::{
    app::{
        MenuInput,
        item_menu::{ItemMenuChoice, OpenItemMenu},
        lab_import::POELAB,
        pumps::sample_campaign_timer,
        saved_at,
        slots::{ImportErrorRoute, ImportOrigin, SlotImportError, SlotOverlay, import_error_route},
    },
    copy::{feature, notice},
    restart,
    session::{NoticeLevel, Session, UiNotice},
    slots::{ImportToken, ImportedPob},
    tray::TrayCommand,
    ui::{
        icon_set::IconSet,
        item_menu::{ItemMenuWindow, icon_row_fits},
        menu_widget::WidgetCommand,
        theme::Theme,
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
    if name.is_empty() {
        return Some(format!("{slot}번 가이드"));
    }
    if session.has_other_settings_guide_named(slot, &name) {
        return Some(format!("{name} ({slot}번)"));
    }
    Some(name)
}

fn manual_restart_failed(_: std::io::Error) -> UiNotice {
    UiNotice::new(
        "restart",
        "앱을 재시작하지 못했습니다. 종료한 뒤 직접 실행하세요",
        NoticeLevel::Error,
    )
}

impl Coordinator {
    pub(in crate::app::coordinator) fn handle_manual_restart(&mut self, cx: &mut AsyncApp) -> bool {
        let allowed = self
            .settings_door
            .open
            .as_ref()
            .and_then(|(_, open)| {
                open.handle()
                    .update(cx, |view, _, cx| view.allow_external_restart(cx))
                    .ok()
            })
            .unwrap_or_else(|| {
                !self
                    .settings_wiring
                    .settings
                    .read_with(cx, |settings, _| settings.has_pending_apply())
            });
        if !allowed {
            let game = self.attached.as_ref().map(|current| current.game.hwnd);
            self.open_settings(cx, self.settings_door.last_section(), game);
            return false;
        }
        if let Some(reload) = self.dev_reload.as_ref().filter(|reload| reload.is_ready()) {
            if let Err(error) = reload.swap_and_spawn(restart::spawn_without_settings) {
                log::warn!(target: super::super::LOG_TARGET, "{error}");
                self.windows
                    .notices
                    .push(UiNotice::new("dev-reload", error, NoticeLevel::Error));
                return false;
            }
            return true;
        }
        match restart::spawn_without_settings() {
            Ok(()) => true,
            Err(error) => {
                self.windows.notices.push(manual_restart_failed(error));
                false
            }
        }
    }

    pub(super) fn toggle_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if !self.settings.cheatsheets.enabled {
            return;
        }
        if self.overlays.cheatsheet.is_open() {
            self.close_cheatsheet(cx);
        } else {
            self.open_cheatsheet(cx);
        }
    }

    pub(super) fn change_campaign_timer(&mut self, cx: &mut AsyncApp, reset: bool) {
        if !self.settings.guide.enabled {
            return;
        }
        let result = self.model.update(cx, |model, cx| {
            let result = if reset {
                model.session.reset_campaign_timer()
            } else {
                sample_campaign_timer(model, model.debug.game_foreground);
                let result = model
                    .session
                    .toggle_campaign_timer(|| saved_at(SystemTime::now()));
                sample_campaign_timer(model, model.debug.game_foreground);
                result
            };
            if matches!(result, Ok(true)) {
                cx.notify();
            }
            result
        });
        if let Err(notice) = result {
            self.windows.notices.push(notice);
        }
    }

    pub(super) fn handle_widget_command(
        &mut self,
        cx: &mut AsyncApp,
        command: WidgetCommand,
        generation: u64,
    ) -> bool {
        let enabled = match command {
            WidgetCommand::Guide
            | WidgetCommand::GuideSelect
            | WidgetCommand::ToggleTimer
            | WidgetCommand::ResetTimer => self.settings.guide.enabled,
            WidgetCommand::MapTracker => self.settings.map_tracker.enabled,
            WidgetCommand::CheatSheet => self.settings.cheatsheets.enabled,
            WidgetCommand::Anoints => self.settings.anoints.enabled,
            _ => true,
        };
        if !enabled {
            return false;
        }
        let key = match command {
            WidgetCommand::Settings => ActionKey::ToggleSettings,
            WidgetCommand::Guide => ActionKey::ToggleGuide,
            WidgetCommand::GuideSelect => ActionKey::ToggleGuideSelect,
            WidgetCommand::CheatSheet => ActionKey::ToggleCheatSheet,
            WidgetCommand::Notepad => ActionKey::ToggleNotepad,
            WidgetCommand::Alarm => ActionKey::ToggleAlarm,
            WidgetCommand::Anoints => ActionKey::ToggleAnoints,
            WidgetCommand::MapTracker => {
                if self.foreground_epoch.accepts(generation) {
                    self.toggle_map_tracker(cx);
                }
                return false;
            }
            WidgetCommand::Calibrate => {
                return self.handle_tray_command(cx, TrayCommand::Calibrate);
            }
            WidgetCommand::Quit => return self.handle_tray_command(cx, TrayCommand::Quit),
            WidgetCommand::ToggleTimer => {
                self.change_campaign_timer(cx, false);
                return false;
            }
            WidgetCommand::ResetTimer => {
                self.change_campaign_timer(cx, true);
                return false;
            }
            WidgetCommand::Restart => return self.handle_manual_restart(cx),
        };
        self.ready_menu = Some(MenuInput::Hook {
            event: HookEvent::Action {
                action: Action {
                    key,
                    phase: ActionPhase::Press,
                },
                at: tick_ms(),
            },
            generation,
        });
        false
    }

    pub(super) fn handle_slot_import(
        &mut self,
        cx: &mut AsyncApp,
        token: ImportToken,
        result: std::result::Result<ImportedPob, SlotImportError>,
        origin: ImportOrigin,
    ) {
        let stamp = saved_at(SystemTime::now());
        let open = self.settings_door.open.as_ref();
        let route = import_error_route(origin, open.map(|(id, _)| *id));
        let result = self.model.update(cx, |model, cx| {
            let result = finish_slot_import(
                &mut self.slots.borrow_mut(),
                &mut model.session,
                &route,
                token,
                result,
                &stamp,
            );
            cx.notify();
            result
        });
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

    pub(super) fn handle_chat_macro(&mut self, cx: &mut AsyncApp, action: Action, generation: u64) {
        if !self.settings.chat_macros.enabled {
            return;
        }
        let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
            return;
        };
        let settings = &self.settings.chat_macros;
        let hook = current.hook.as_deref();
        if action.phase == ActionPhase::Short {
            let command = match action.key {
                ActionKey::FastTravel => Some(chat_macros::fast_travel_short()),
                ActionKey::CustomMacros => chat_macros::custom_short(settings),
                _ => None,
            };
            if let Some(command) = command {
                if let Some(popup) = self.overlays.item_menu.take() {
                    popup.close(cx, hook);
                }
                self.worker.submit_chat(command.to_owned());
            }
            return;
        }
        let (title, commands, travel) = match (action.key, action.phase) {
            (ActionKey::FastTravel, ActionPhase::Long) => (
                feature::FAST_TRAVEL,
                chat_macros::fast_travel_menu(settings, self.settings.game),
                true,
            ),
            (ActionKey::CustomMacros, ActionPhase::Long) => (
                "사용자 명령",
                chat_macros::custom_menu(settings).to_vec(),
                false,
            ),
            _ => return,
        };
        if commands.is_empty() {
            return;
        }
        self.overlays.close_map_info(cx);
        if let Some(popup) = self.overlays.item_menu.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = self.overlays.menu_widget.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = self.overlays.gem_cut.take() {
            popup.close(cx, hook);
        }
        self.menu_state.close_search();
        let window = ItemMenuWindow::new(
            commands
                .iter()
                .map(|command| command.as_str().into())
                .collect(),
        )
        .with_title(title);
        let icon_row = travel
            && cx.update(|cx| {
                let font_size = cx.global::<Theme>().font_size;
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
        ) {
            Ok(popup) => self.overlays.item_menu = Some(popup),
            Err(_) => {
                log::warn!("채팅 매크로 메뉴 열기 실패");
                self.windows
                    .notices
                    .push(overlay_open_failed("채팅 매크로 메뉴"));
            }
        }
    }

    pub(super) fn handle_item_picked(&mut self, cx: &mut AsyncApp, index: usize) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        let mut popup = self.overlays.item_menu.take().expect("열린 아이템 메뉴");
        let choice = popup.choices.swap_remove(index);
        popup.close(cx, hook);
        let poelab = matches!(&choice, ItemMenuChoice::Link(link) if link.urls.iter().any(|url| url == POELAB));
        let link = match choice {
            ItemMenuChoice::Link(link) => link,
            ItemMenuChoice::Chat(command) => {
                self.worker.submit_chat(command);
                return;
            }
        };
        let launch_sequence = poelab.then(clipboard::sequence);
        match link.open(open_url) {
            Ok(level) => {
                if let Some(level) = level {
                    self.worker.write(level, "아이템 레벨을");
                }
                if let Some(launch_sequence) = launch_sequence {
                    self.start_lab_import(cx, launch_sequence);
                }
            }
            Err(_) => {
                log::warn!("아이템 링크 열기 실패");
                self.windows.notices.push(UiNotice::new(
                    "item-url",
                    notice::OPEN_URL_FAILED,
                    NoticeLevel::Error,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        log::LogEvent,
        pob::{PobError, PobWarning, xml::parse_xml},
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
    fn disabled_chat_macros_block_both_hook_actions_without_blocking_omni() {
        let mut settings = Settings::default();
        settings.chat_macros.enabled = false;
        for key in [ActionKey::FastTravel, ActionKey::CustomMacros] {
            assert!(!super::super::module_action_enabled(&settings, key));
        }
        assert!(super::super::module_action_enabled(
            &settings,
            ActionKey::Omni
        ));
    }

    fn fixture() -> (SlotOverlay, Session) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
        (SlotOverlay::default(), session)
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
        let mut pob = parse_xml(raw.as_bytes(), session.pack()).unwrap();
        pob.warnings = names
            .iter()
            .map(|name| PobWarning {
                name_spec: (*name).into(),
            })
            .collect();
        ImportedPob {
            raw: raw.into(),
            pob,
        }
    }

    #[test]
    fn switched_settings_import_names_the_target_in_success_and_failure_feedback() {
        for (name, other_name, other_character, open_settings, prefix) in [
            ("보스용", "맵핑용", "", Some(1), "보스용: "),
            ("", "맵핑용", "", Some(1), "1번 가이드: "),
            ("보스용", "보스용", "", Some(1), "보스용 (1번): "),
            (
                "FixtureBuild",
                "",
                "FixtureBuild",
                Some(1),
                "FixtureBuild (1번): ",
            ),
            (
                "FixtureBuild",
                "맵핑용",
                "FixtureBuild",
                Some(1),
                "FixtureBuild: ",
            ),
            ("새 가이드", "", "", Some(1), "새 가이드 (1번): "),
            ("보스용", "맵핑용", "", None, ""),
        ] {
            let (mut slots, mut session) = fixture();
            session.rename_slot(1, name).unwrap();
            if name.is_empty() {
                session.apply_log(
                    &LogEvent::LevelUp {
                        character: "FixtureTargetCharacter".into(),
                        level: 2,
                    },
                    0,
                );
            }
            let other = session.add_slot().unwrap();
            session.rename_slot(other, other_name).unwrap();
            if !other_character.is_empty() {
                session.apply_log(
                    &LogEvent::LevelUp {
                        character: other_character.into(),
                        level: 2,
                    },
                    0,
                );
            }
            let route = import_error_route(ImportOrigin::Settings(1), open_settings);
            let value = imported(&session, &[]);
            let mut complete = |value| {
                session.select_slot(1).unwrap();
                let token = start_import(&mut slots, &mut session);
                session.select_slot(other).unwrap();
                let result =
                    finish_slot_import(&mut slots, &mut session, &route, token, value, "fixture");
                assert_eq!(session.active_slot(), other);
                assert!(session.raw_pob(other).is_none());
                assert_eq!(session.raw_pob(1).is_some(), result.is_ok());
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
            assert_eq!(session.pob_copy_notice(), open_settings.map(|_| &summary));
        }
    }

    #[test]
    fn settings_import_failure_clears_the_last_successful_import_or_copy() {
        let (mut slots, mut session) = fixture();
        session.rename_slot(1, "활성 가이드").unwrap();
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
                NoticeLevel::Info,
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
        let notice = UiNotice::new("copy-pob", "PoB 코드를 복사했습니다", NoticeLevel::Info);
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
}
