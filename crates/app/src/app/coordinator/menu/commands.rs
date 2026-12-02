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

use super::Coordinator;
use crate::{
    app::{
        MenuInput,
        item_menu::{ItemMenuChoice, OpenItemMenu},
        lab_import::POELAB,
        pumps::sample_campaign_timer,
        saved_at,
        slots::{ImportErrorRoute, ImportOrigin, SlotImportError, import_error_route},
    },
    restart,
    session::{NoticeLevel, UiNotice},
    slots::{ImportToken, ImportedPob},
    tray::TrayCommand,
    ui::{cheatsheets::CheatSheetWindow, menu_widget::WidgetCommand},
};

impl Coordinator {
    pub(super) fn toggle_cheatsheet(&mut self, cx: &mut AsyncApp) {
        if self.overlays.cheatsheet.is_some() {
            self.pending_cheatsheet_open = false;
            self.close_cheatsheet(cx);
        } else {
            self.open_cheatsheet(cx);
        }
    }

    pub(in super::super) fn open_cheatsheet(&mut self, cx: &mut AsyncApp) {
        let Some(current) = self.attached.as_ref().filter(|game| game.in_foreground()) else {
            return;
        };
        self.pending_cheatsheet_open = false;
        let tx = self.menu_tx.clone();
        let generation = self.foreground_epoch.current();
        match CheatSheetWindow::open(
            cx,
            self.last_cheatsheet_tab,
            current.rect,
            current.scale,
            generation,
            move |window_id, event| {
                let _ = tx.try_send(MenuInput::CheatSheet {
                    window_id,
                    generation,
                    event,
                });
            },
        ) {
            Ok(popup) => self.overlays.cheatsheet = Some(popup),
            Err(error) => log::warn!("치트시트 창 열기 실패: {error}"),
        }
    }

    pub(super) fn handle_widget_command(
        &mut self,
        cx: &mut AsyncApp,
        command: WidgetCommand,
        generation: u64,
    ) -> bool {
        let key = match command {
            WidgetCommand::Settings => ActionKey::ToggleSettings,
            WidgetCommand::Guide => ActionKey::ToggleGuide,
            WidgetCommand::GuideSelect => ActionKey::ToggleGuideSelect,
            WidgetCommand::CheatSheet => ActionKey::ToggleCheatSheet,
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
            WidgetCommand::ToggleTimer | WidgetCommand::ResetTimer => {
                let result = self.model.update(cx, |model, cx| {
                    let result = if matches!(command, WidgetCommand::ToggleTimer) {
                        sample_campaign_timer(model, model.debug.game_foreground);
                        let result = model
                            .session
                            .toggle_campaign_timer(|| saved_at(SystemTime::now()));
                        sample_campaign_timer(model, model.debug.game_foreground);
                        result
                    } else {
                        model.session.reset_campaign_timer()
                    };
                    if matches!(result, Ok(true)) {
                        cx.notify();
                    }
                    result
                });
                if let Err(notice) = result {
                    self.windows.notices.push(notice);
                }
                return false;
            }
            WidgetCommand::Restart => {
                match restart::spawn_without_settings() {
                    Ok(()) => self.ready_menu = Some(MenuInput::RestartStarted),
                    Err(error) => self.windows.notices.push(UiNotice::new(
                        "restart",
                        format!("다시 시작하지 못했습니다: {error}"),
                        NoticeLevel::Error,
                    )),
                }
                return false;
            }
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
        let result = self.model.update(cx, |model, cx| {
            let result =
                self.slots
                    .borrow_mut()
                    .finish_import(&mut model.session, token, result, &stamp);
            cx.notify();
            result
        });
        if let Err(notice) = result {
            let open = self.settings_door.open.as_ref();
            match import_error_route(origin, open.map(|(id, _)| *id)) {
                ImportErrorRoute::Notice => self.windows.notices.push(notice),
                ImportErrorRoute::SettingsLine => {
                    if let Some((_, w)) = open {
                        w.character
                            .update(cx, |v, cx| v.set_error(Some(notice.text), cx));
                    }
                }
                ImportErrorRoute::Discard => {}
            }
        }
    }

    pub(super) fn handle_chat_macro(&mut self, cx: &mut AsyncApp, action: Action, generation: u64) {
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
        let commands = match (action.key, action.phase) {
            (ActionKey::FastTravel, ActionPhase::Long) => {
                chat_macros::fast_travel_menu(settings, self.settings.game)
            }
            (ActionKey::CustomMacros, ActionPhase::Long) => {
                chat_macros::custom_menu(settings).to_vec()
            }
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
        self.menu_state.open = None;
        match OpenItemMenu::open_commands(cx, commands, current, generation, self.menu_tx.clone()) {
            Ok(popup) => self.overlays.item_menu = Some(popup),
            Err(error) => log::warn!("채팅 매크로 메뉴 열기 실패: {error}"),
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
                    self.worker.write(level);
                }
                if let Some(launch_sequence) = launch_sequence {
                    self.start_lab_import(cx, launch_sequence);
                }
            }
            Err(error) => {
                log::warn!("아이템 링크 열기 실패: {error}");
                self.windows.notices.push(UiNotice::new(
                    "item-url",
                    "주소를 열지 못했습니다",
                    NoticeLevel::Error,
                ));
            }
        }
    }
}
