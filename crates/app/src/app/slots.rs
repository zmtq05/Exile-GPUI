use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use exile_core::{
    input::{Action, ActionKey, ActionPhase},
    pob::PobError,
};
use exile_platform::{clipboard, hook::HookEvent};
use gpui::{BackgroundExecutor, Context, Task};

use super::MenuInput;
use crate::{
    copy::notice,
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
    selection_generation: u64,
    _task: Task<()>,
}

#[derive(Debug)]
pub enum SlotImportError {
    ClipboardUnavailable,
    Pob(PobError),
}

pub async fn read_slot_clipboard(
    executor: &BackgroundExecutor,
    read: impl FnOnce() -> Option<String> + Send + 'static,
) -> Result<String, SlotImportError> {
    executor
        .spawn(async move { read().filter(|text| !text.trim().is_empty()) })
        .await
        .ok_or(SlotImportError::ClipboardUnavailable)
}

#[derive(Default)]
pub(super) struct PobCopies {
    latest: AtomicU64,
    clipboard: Mutex<()>,
}

impl PobCopies {
    fn submit(&self) -> u64 {
        self.latest.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn is_latest(&self, ticket: u64) -> bool {
        self.latest.load(Ordering::Acquire) == ticket
    }

    pub(super) fn publish(
        &self,
        session: &mut Session,
        ticket: u64,
        generation: u64,
        copied: bool,
    ) -> bool {
        if !self.is_latest(ticket) || session.view_generation() != generation {
            return false;
        }
        let (message, level) = if copied {
            (notice::POB_COPIED, NoticeLevel::Info)
        } else {
            (notice::COPY_FAILED, NoticeLevel::Error)
        };
        session.set_pob_copy_notice(UiNotice::new("copy-pob", message, level));
        true
    }

    fn run<T>(
        &self,
        ticket: u64,
        capture: impl FnOnce() -> Option<T>,
        write: impl FnOnce(T) -> bool,
    ) -> Option<bool> {
        let _clipboard = self.clipboard.lock().expect("PoB copy lock poisoned");
        if !self.is_latest(ticket) {
            return None;
        }
        let saved = capture();
        self.is_latest(ticket).then(|| saved.is_some_and(write))
    }
}

/// Dropping a handle cancels its task; Session independently rejects late tokens.
#[derive(Default)]
pub struct SlotOverlay {
    open: bool,
    jobs: [Option<ImportJob>; 9],
    pob_copies: Arc<PobCopies>,
}

impl SlotOverlay {
    pub(super) fn submit_pob_copy(&self) -> (Arc<PobCopies>, u64) {
        let copies = Arc::clone(&self.pob_copies);
        let ticket = copies.submit();
        (copies, ticket)
    }

    pub(super) fn invalidate_pob_copy(&self) {
        self.pob_copies.submit();
    }

    pub fn open(&mut self, menu: &mut MenuState, paste: &mut PasteState) {
        self.open = true;
        menu.invalidate(paste);
    }

    pub(super) fn open_for_missing_pob(
        &mut self,
        session: &Session,
        calibrating: bool,
        menu: &mut MenuState,
        paste: &mut PasteState,
    ) -> bool {
        if calibrating || !session.gem_pob_help_available() {
            return false;
        }
        self.open(menu, paste);
        true
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn has_pending_import(&self) -> bool {
        self.jobs.iter().any(Option::is_some)
    }

    pub fn pending_guide_import(&self, session: &Session) -> Option<ImportToken> {
        self.jobs.iter().flatten().find_map(|job| {
            (job.origin == ImportOrigin::Guide
                && job.token.is_new
                && session.import_is_current(job.token))
            .then_some(job.token)
        })
    }

    pub fn start_import(
        &mut self,
        session: &mut Session,
        origin: ImportOrigin,
        target: ImportTarget,
        spawn: impl FnOnce(ImportToken) -> Task<()>,
    ) -> Result<ImportToken, UiNotice> {
        if origin == ImportOrigin::Guide
            && target == ImportTarget::New
            && let Some(token) = self.pending_guide_import(session)
        {
            return Ok(token);
        }
        let token = session.begin_import(target)?;
        let job = &mut self.jobs[usize::from(token.slot - 1)];
        if let Some(old) = job.take() {
            session.cancel_import(old.token);
        }
        *job = Some(ImportJob {
            token,
            origin,
            selection_generation: session.slot_selection_generation(),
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
    ) -> Result<Option<UiNotice>, UiNotice> {
        let Some(job) = token
            .slot
            .checked_sub(1)
            .and_then(|index| self.jobs.get_mut(usize::from(index)))
        else {
            return Ok(None);
        };
        let Some(ImportJob {
            origin,
            selection_generation,
            ..
        }) = job.take_if(|job| job.token == token)
        else {
            return Ok(None);
        };
        if !session.import_is_current(token) {
            return Ok(None);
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
        let summary = session.try_finish_import(token, import, stamp)?;
        if origin == ImportOrigin::Guide
            && token.is_new
            && summary.is_some()
            && selection_generation == session.slot_selection_generation()
        {
            session.select_slot(token.slot)?;
            self.close(session);
        }
        Ok(summary)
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

pub(super) fn guide_select_input(
    event: &MenuInput,
    slots: &mut SlotOverlay,
    session: &mut Session,
    menu: &mut MenuState,
    paste: &mut PasteState,
) -> bool {
    if !session.guide_enabled() {
        return false;
    }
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
        CharacterEvent::Add => {
            session.add_slot()?;
        }
        CharacterEvent::Duplicate(source) => {
            session.duplicate_slot(*source)?;
        }
        CharacterEvent::Rename { slot, name } => session.rename_slot(*slot, name)?,
        CharacterEvent::Delete(slot) => session.delete_slot(*slot)?,
        CharacterEvent::ResetProgress(slot) => session.reset_progress(*slot)?,
        CharacterEvent::ConfirmConditions(conditions) => session.set_conditions(*conditions)?,
        CharacterEvent::SkillSet(index, selected) => {
            session.set_skill_selected(*index, *selected)?
        }
        CharacterEvent::SkillSetsAll(selected) => session.set_skill_sets_all(*selected)?,
        CharacterEvent::Tree(index, selected) => session.set_tree_selected(*index, *selected)?,
        CharacterEvent::TreesAll(selected) => session.set_trees_all(*selected)?,
        CharacterEvent::Choice(gem, choice) => session.set_gem_choice(gem, *choice)?,
        CharacterEvent::Acquired(gem, acquired) => session.set_acquired(gem, *acquired)?,
        CharacterEvent::PermanentBonus(id, gained) => session.set_permanent_bonus(id, *gained)?,
        CharacterEvent::CopyPob { slot, generation } => {
            let generation = *generation;
            if session.view_generation() != generation {
                return Ok(());
            }
            let Some(raw) = session.raw_pob(*slot).map(str::to_owned) else {
                return Ok(());
            };
            let (copies, ticket) = slots.submit_pob_copy();
            session.clear_pob_copy_notice();
            cx.notify();
            let executor = cx.background_executor().clone();
            cx.spawn(async move |model, cx| {
                let worker = Arc::clone(&copies);
                let Some(copied) = executor
                    .spawn(async move {
                        worker.run(
                            ticket,
                            || clipboard::Saved::capture_with_sequence().ok(),
                            |(saved, seq)| {
                                clipboard::set_private_text_if_sequence(&saved, &raw, seq)
                                    .is_ok_and(|sequence| sequence.is_some())
                            },
                        )
                    })
                    .await
                else {
                    return;
                };
                let _ = model.update(cx, |model, cx| {
                    if copies.publish(&mut model.session, ticket, generation, copied) {
                        cx.notify();
                    }
                });
            })
            .detach();
            return Ok(());
        }
        CharacterEvent::Import(target) => {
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

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use super::*;

    #[test]
    fn newer_pob_copy_supersedes_an_older_copy_during_capture() {
        let copies = PobCopies::default();
        let writes = Mutex::new(Vec::new());
        let older = copies.submit();
        let (started, capturing) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        thread::scope(|scope| {
            let copies = &copies;
            let writes = &writes;
            let delayed = scope.spawn(move || {
                copies.run(
                    older,
                    || {
                        started.send(()).unwrap();
                        resume.recv().unwrap();
                        Some("A")
                    },
                    |text| {
                        writes.lock().unwrap().push(text);
                        true
                    },
                )
            });
            capturing.recv().unwrap();
            let newer = copies.submit();
            release.send(()).unwrap();
            let copied = copies.run(
                newer,
                || Some("B"),
                |text| {
                    writes.lock().unwrap().push(text);
                    true
                },
            );
            assert_eq!(copied, Some(true));
            assert_eq!(delayed.join().unwrap(), None);
            assert_eq!(
                copies.run(older, || panic!("stale capture"), |()| true),
                None
            );
        });
        assert_eq!(*writes.lock().unwrap(), ["B"]);
    }
}
