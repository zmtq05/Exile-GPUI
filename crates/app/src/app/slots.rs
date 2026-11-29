use std::sync::Arc;

use exile_core::{
    input::{Action, ActionKey, ActionPhase},
    pob::PobError,
};
use exile_platform::{clipboard, hook::HookEvent};
use gpui::{BackgroundExecutor, Context, Task};

use super::MenuInput;
use crate::{
    omni::{self, MenuState, PasteState},
    pobbin,
    session::{NoticeLevel, Session, UiNotice},
    slots::{ImportTarget, ImportToken},
    ui::{SessionModel, character_settings::CharacterEvent, search_menu::SearchMenuEvent},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportOrigin {
    Guide,
    Settings(u64),
}

struct ImportJob {
    token: ImportToken,
    origin: ImportOrigin,
    _task: Task<()>,
}

#[derive(Debug)]
pub enum SlotImportError {
    ClipboardUnavailable,
    Pob(PobError),
}

/// The platform read checks privacy markers before reading external text and
/// returns no raw data for inaccessible, privacy-marked, or empty clipboard input.
pub async fn read_slot_clipboard(
    executor: &BackgroundExecutor,
    read: impl FnOnce() -> Option<String> + Send + 'static,
) -> Result<String, SlotImportError> {
    executor
        .spawn(async move { read().filter(|text| !text.trim().is_empty()) })
        .await
        .ok_or(SlotImportError::ClipboardUnavailable)
}

/// The foreground coordinator and the slot event subscription share this owner.
/// Dropping a handle cancels its task; Session independently rejects late tokens.
#[derive(Default)]
pub struct SlotOverlay {
    open: bool,
    // Slot numbers are dense and bounded, so the job map needs no heap nodes.
    jobs: [Option<ImportJob>; 9],
}

impl SlotOverlay {
    pub fn open(&mut self, menu: &mut MenuState, paste: &mut PasteState) {
        self.open = true;
        menu.invalidate(paste);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn start_import(
        &mut self,
        session: &mut Session,
        origin: ImportOrigin,
        target: ImportTarget,
        spawn: impl FnOnce(ImportToken) -> Task<()>,
    ) -> Result<ImportToken, UiNotice> {
        let token = session.begin_import(target)?;
        let job = &mut self.jobs[usize::from(token.slot - 1)];
        if let Some(old) = job.take() {
            session.cancel_import(old.token);
        }
        *job = Some(ImportJob {
            token,
            origin,
            _task: spawn(token),
        });
        Ok(token)
    }

    pub fn finish_import(
        &mut self,
        session: &mut Session,
        token: ImportToken,
        result: Result<crate::slots::ImportedPob, SlotImportError>,
        stamp: &str,
    ) -> Result<bool, UiNotice> {
        let Some(job) = token
            .slot
            .checked_sub(1)
            .and_then(|index| self.jobs.get_mut(usize::from(index)))
        else {
            return Ok(false);
        };
        if job.as_ref().is_none_or(|job| job.token != token) {
            return Ok(false);
        }
        *job = None;
        if !session.import_is_current(token) {
            return Ok(false);
        }
        let import = match result {
            Err(SlotImportError::ClipboardUnavailable) => {
                session.cancel_import(token);
                return Err(UiNotice::new(
                    "pob-clipboard",
                    "클립보드가 비어 있거나 개인정보 보호 표시로 읽을 수 없습니다",
                    NoticeLevel::Error,
                ));
            }
            Err(SlotImportError::Pob(error)) => Err(error),
            Ok(imported) => Ok(imported),
        };
        session.try_finish_import(token, import, stamp)
    }

    pub(super) fn cancel_stale_imports(&mut self, session: &Session) {
        for job in &mut self.jobs {
            if job
                .as_ref()
                .is_some_and(|job| !session.import_is_current(job.token))
            {
                *job = None;
            }
        }
    }

    pub fn close(&mut self, session: &mut Session) {
        self.open = false;
        self.cancel_origin(session, ImportOrigin::Guide);
    }

    pub(super) fn cancel_origin(&mut self, session: &mut Session, origin: ImportOrigin) {
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| j.as_ref().is_some_and(|j| j.origin == origin))
            .filter_map(Option::take)
        {
            session.cancel_import(job.token);
        }
    }
}

/// Whether the coordinator may offer this input to the guide selector. Hook actions already
/// passed the attachment, foreground and epoch gate in `next_menu_input`; UI requests from the
/// search menu are checked here against the epoch they were raised in and the live foreground.
/// Calibration owns the screen, so it blocks the selector (builder decision).
pub(super) fn guide_select_allowed(
    event: &MenuInput,
    attached: bool,
    calibrating: bool,
    game_foreground: bool,
    epoch: &omni::ForegroundEpoch,
) -> bool {
    attached
        && !calibrating
        && match event {
            MenuInput::Ui { generation, .. } => game_foreground && epoch.accepts(*generation),
            _ => true,
        }
}

/// Hook actions here already passed the foreground and epoch gate (see
/// [`guide_select_allowed`] for UI requests). Returns whether the input was the selector's.
pub(super) fn guide_select_input(
    event: &MenuInput,
    slots: &mut SlotOverlay,
    session: &mut Session,
    menu: &mut MenuState,
    paste: &mut PasteState,
) -> bool {
    let toggle = match event {
        MenuInput::Hook {
            event:
                HookEvent::Action {
                    action:
                        Action {
                            key: ActionKey::ToggleGuideSelect,
                            phase: ActionPhase::Press,
                        },
                    ..
                },
            ..
        } => true,
        MenuInput::CoastEntered => false,
        MenuInput::Ui {
            event: SearchMenuEvent::GuideSelect,
            ..
        } if menu.open == Some(omni::MenuRequest::All) => false,
        _ => return false,
    };
    if toggle && slots.is_open() {
        slots.close(session);
    } else {
        slots.open(menu, paste);
    }
    true
}

/// Where a failed import is shown. A settings window shows it in its own error line; a
/// result for a settings window that has since been closed or replaced is dropped.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ImportErrorRoute {
    Notice,
    SettingsLine,
    Discard,
}

pub(super) fn import_error_route(
    origin: ImportOrigin,
    open_settings: Option<u64>,
) -> ImportErrorRoute {
    match origin {
        ImportOrigin::Guide => ImportErrorRoute::Notice,
        ImportOrigin::Settings(id) if open_settings == Some(id) => ImportErrorRoute::SettingsLine,
        ImportOrigin::Settings(_) => ImportErrorRoute::Discard,
    }
}

pub(super) fn apply_slot_event(
    model: &mut SessionModel,
    cx: &mut Context<SessionModel>,
    slots: &mut SlotOverlay,
    event: &CharacterEvent,
    origin: ImportOrigin,
    tx: &async_channel::Sender<MenuInput>,
) -> Result<(), UiNotice> {
    let session = &mut model.session;
    match event {
        CharacterEvent::Select(slot) => session.select_slot(*slot)?,
        CharacterEvent::Delete(slot) => session.delete_slot(*slot)?,
        CharacterEvent::ResetProgress => session.reset_progress()?,
        CharacterEvent::ConfirmConditions(conditions) => session.set_conditions(*conditions)?,
        CharacterEvent::SkillSet(index, selected) => {
            session.set_skill_selected(*index, *selected)?
        }
        CharacterEvent::SkillSetsAll(selected) => session.set_skill_sets_all(*selected)?,
        CharacterEvent::Tree(index, selected) => session.set_tree_selected(*index, *selected)?,
        CharacterEvent::TreesAll(selected) => session.set_trees_all(*selected)?,
        CharacterEvent::Choice(gem, choice) => session.set_gem_choice(gem, *choice)?,
        CharacterEvent::Acquired(gem, acquired) => session.set_acquired(gem, *acquired)?,
        CharacterEvent::Import(target) => {
            // This runs in the click subscription, before any clipboard or HTTP work.
            let pack = Arc::clone(session.pack());
            slots.start_import(session, origin, *target, |token| {
                let tx = tx.clone();
                let client = cx.http_client();
                let executor = cx.background_executor().clone();
                cx.spawn(async move |_, _| {
                    let result = match read_slot_clipboard(&executor, clipboard::read_text).await {
                        Ok(text) => pobbin::import_text(text, pack, client, executor)
                            .await
                            .map_err(SlotImportError::Pob),
                        Err(error) => Err(error),
                    };
                    let _ = tx.try_send(MenuInput::SlotImport {
                        token,
                        result,
                        origin,
                    });
                })
            })?;
        }
    }
    slots.cancel_stale_imports(session);
    cx.notify();
    Ok(())
}
