use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use exile_core::pob::PobError;
use exile_platform::clipboard::{self, ClipboardWriteOutcome};
use gpui::{BackgroundExecutor, Context, Task};

use super::MenuInput;
use crate::{
    copy::notice,
    omni::{self, MenuState, PasteState},
    pobbin,
    session::{NoticeLevel, Session, UiNotice},
    slots::{ImportTarget, ImportToken},
    ui::{SessionModel, character_settings::CharacterEvent},
};

pub use crate::slots::ImportOrigin;

#[derive(Debug)]
pub enum SlotImportError {
    ClipboardUnavailable,
    ClipboardOpen,
    Pob(PobError),
}

pub async fn read_slot_clipboard(
    executor: &BackgroundExecutor,
    read: impl FnOnce() -> Result<(u32, Option<String>), clipboard::ClipboardError> + Send + 'static,
) -> Result<String, SlotImportError> {
    executor
        .spawn(async move {
            let (_, text) = read().map_err(|_| SlotImportError::ClipboardOpen)?;
            text.filter(|text| !text.trim().is_empty())
                .ok_or(SlotImportError::ClipboardUnavailable)
        })
        .await
}

#[derive(Default)]
pub(super) struct PobCopies {
    latest: AtomicU64,
    last_write: Mutex<Option<(u32, u32)>>,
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
            (notice::POB_COPIED, NoticeLevel::Success)
        } else {
            (notice::COPY_FAILED, NoticeLevel::Error)
        };
        session.set_pob_copy_notice(UiNotice::new("copy-pob", message, level));
        true
    }

    fn sequence_matches(expected: u32, current: u32, last_write: Option<(u32, u32)>) -> bool {
        expected != 0 && (expected == current || last_write == Some((expected, current)))
    }

    fn run(
        &self,
        ticket: u64,
        expected: u32,
        sequence: impl FnOnce() -> u32,
        write: impl FnOnce(u32) -> ClipboardWriteOutcome,
    ) -> Option<bool> {
        let mut last_write = self
            .last_write
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.is_latest(ticket) {
            return None;
        }
        let current = sequence();
        if !self.is_latest(ticket) {
            return None;
        }
        if !Self::sequence_matches(expected, current, *last_write) {
            return Some(false);
        }
        let ClipboardWriteOutcome::Written(sequence) = write(current) else {
            return Some(false);
        };
        *last_write = sequence.map(|written| (current, written));
        Some(true)
    }
}

#[derive(Default)]
pub struct SlotOverlay {
    /// 열려 있으면 몇 번째로 연 창인지.
    open: Option<u64>,
    openings: u64,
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
        if self.open.is_none() {
            self.openings += 1;
            self.open = Some(self.openings);
        }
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
        self.open.is_some()
    }

    pub(super) fn open_id(&self) -> Option<u64> {
        self.open
    }

    pub fn pending_guide_import(&self, session: &Session) -> Option<ImportToken> {
        session.bank.jobs().find_map(|job| {
            (job.origin == ImportOrigin::Guide && job.token.is_new).then_some(job.token)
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
        session.bank.begin_import(target, origin, spawn)
    }

    pub fn finish_import(
        &mut self,
        session: &mut Session,
        token: ImportToken,
        result: Result<crate::slots::ImportedPob, SlotImportError>,
        stamp: &str,
    ) -> Result<Option<UiNotice>, UiNotice> {
        let Some(job) = session.bank.take_import(token) else {
            return Ok(None);
        };
        let auto_select = job.auto_select;
        let import = match result {
            Err(SlotImportError::ClipboardUnavailable) => {
                return Err(UiNotice::new(
                    "pob-clipboard",
                    "클립보드가 비어 있거나 개인정보 보호 표시로 읽을 수 없습니다",
                    NoticeLevel::Error,
                ));
            }
            Err(SlotImportError::ClipboardOpen) => {
                return Err(UiNotice::new(
                    "pob-clipboard",
                    "클립보드를 열 수 없습니다. 잠시 후 다시 시도하세요",
                    NoticeLevel::Error,
                ));
            }
            Err(SlotImportError::Pob(error)) => Err(error),
            Ok(imported) => Ok(imported),
        };
        let summary = session.apply_import(job, import, stamp)?;
        if auto_select {
            session.select_slot(token.slot)?;
            self.close(session);
        }
        Ok(Some(summary))
    }

    pub fn close(&mut self, session: &mut Session) {
        self.open = None;
        self.cancel_origin(session, ImportOrigin::Guide);
    }

    pub(super) fn cancel_origin(&mut self, session: &mut Session, origin: ImportOrigin) {
        session.bank.cancel_origin(origin);
    }
}

#[derive(Clone, Copy)]
pub(super) enum GuideSelectInput {
    Toggle,
    Start,
    Menu(u64),
}

pub(super) fn guide_select_allowed(
    event: GuideSelectInput,
    attached: bool,
    calibrating: bool,
    game_foreground: bool,
    epoch: &omni::ForegroundEpoch,
) -> bool {
    attached
        && !calibrating
        && match event {
            GuideSelectInput::Menu(generation) => game_foreground && epoch.accepts(generation),
            GuideSelectInput::Start | GuideSelectInput::Toggle => true,
        }
}

pub(super) fn guide_select_input(
    event: GuideSelectInput,
    slots: &mut SlotOverlay,
    session: &mut Session,
    menu: &mut MenuState,
    paste: &mut PasteState,
) -> bool {
    if !session.guide_enabled() {
        return false;
    }
    if matches!(event, GuideSelectInput::Menu(_)) && menu.open != Some(omni::MenuRequest::All) {
        return false;
    }
    if matches!(event, GuideSelectInput::Toggle) && slots.is_open() {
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
        CharacterEvent::MoveSlot { slot, to } => session.move_slot(*slot, *to),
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
            let expected = clipboard::sequence();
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
                        worker.run(ticket, expected, clipboard::sequence, |seq| {
                            clipboard::write_text_if_sequence(&raw, seq)
                                .unwrap_or(ClipboardWriteOutcome::Skipped)
                        })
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
            let sequence = clipboard::sequence();
            let pack = Arc::clone(session.pack());
            slots.start_import(session, origin, *target, |token| {
                let tx = tx.clone();
                let client = cx.http_client();
                let executor = cx.background_executor().clone();
                cx.spawn(async move |_, _| {
                    let read = move || {
                        let (found, text) = clipboard::try_read_text()?;
                        // 누른 뒤 다른 글을 복사했으면 가져오지 않는다.
                        let text = text.filter(|_| clipboard::matches_sequence(found, sequence));
                        Ok((found, text))
                    };
                    let result = match read_slot_clipboard(&executor, read).await {
                        Ok(text) => pobbin::import_text(text, pack, client, executor)
                            .await
                            .map_err(SlotImportError::Pob),
                        Err(error) => Err(error),
                    };
                    let _ = tx.try_send(MenuInput::SlotImport { token, result });
                })
            })?;
        }
    }
    cx.notify();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use super::*;

    #[test]
    fn published_pob_copy_without_sequence_succeeds_without_tracking() {
        let copies = PobCopies::default();
        assert_eq!(
            copies.run(
                copies.submit(),
                10,
                || 10,
                |_| ClipboardWriteOutcome::Written(None)
            ),
            Some(true)
        );
        assert_eq!(*copies.last_write.lock().unwrap(), None);
        assert_eq!(
            copies.run(copies.submit(), 10, || 11, |_| panic!("external copy")),
            Some(false)
        );
    }

    #[test]
    fn pob_copy_preserves_a_newer_external_clipboard() {
        let copies = PobCopies::default();
        let ticket = copies.submit();
        let mut clipboard = "external";
        let copied = copies.run(
            ticket,
            10,
            || 11,
            |_| {
                clipboard = "PoB";
                ClipboardWriteOutcome::Written(Some(12))
            },
        );
        assert_eq!(clipboard, "external");
        assert_eq!(copied, Some(false));
        assert_eq!(
            copies.run(ticket, 0, || 0, |_| panic!("unknown sequence")),
            Some(false)
        );
    }

    #[test]
    fn pob_copy_does_not_follow_a_skipped_write() {
        let copies = PobCopies::default();
        assert_eq!(
            copies.run(
                copies.submit(),
                10,
                || 10,
                |seq| {
                    assert_eq!(seq, 10);
                    ClipboardWriteOutcome::Skipped
                }
            ),
            Some(false)
        );
        assert_eq!(
            copies.run(copies.submit(), 10, || 11, |_| panic!("external copy")),
            Some(false)
        );
    }

    #[test]
    fn newer_pob_copy_follows_only_the_previous_pob_write() {
        let copies = PobCopies::default();
        let older = copies.submit();
        let mut newer = 0;
        let mut board = (10, "old");
        assert_eq!(
            copies.run(
                older,
                board.0,
                || 10,
                |seq| {
                    assert_eq!(seq, 10);
                    newer = copies.submit();
                    board = (11, "A");
                    ClipboardWriteOutcome::Written(Some(board.0))
                },
            ),
            Some(true)
        );
        let opened = board.0;
        let copied = copies.run(
            newer,
            10,
            || opened,
            |seq| {
                assert_eq!(seq, 11);
                board = (12, "B");
                ClipboardWriteOutcome::Written(Some(board.0))
            },
        );
        assert_eq!(board.1, "B");
        assert_eq!(copied, Some(true));
        assert_eq!(
            copies.run(copies.submit(), 11, || 13, |_| panic!("external copy")),
            Some(false)
        );
    }

    #[test]
    fn newer_pob_copy_supersedes_an_older_copy_during_sequence_check() {
        let copies = PobCopies::default();
        let writes = Mutex::new(Vec::new());
        let older = copies.submit();
        let (started, checking) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        thread::scope(|scope| {
            let copies = &copies;
            let writes = &writes;
            let delayed = scope.spawn(move || {
                copies.run(
                    older,
                    1,
                    || {
                        started.send(()).unwrap();
                        resume.recv().unwrap();
                        1
                    },
                    |_| {
                        writes.lock().unwrap().push("A");
                        ClipboardWriteOutcome::Written(Some(2))
                    },
                )
            });
            checking.recv().unwrap();
            let newer = copies.submit();
            release.send(()).unwrap();
            let copied = copies.run(
                newer,
                1,
                || 1,
                |_| {
                    writes.lock().unwrap().push("B");
                    ClipboardWriteOutcome::Written(Some(2))
                },
            );
            assert_eq!(copied, Some(true));
            assert_eq!(delayed.join().unwrap(), None);
            assert_eq!(
                copies.run(
                    older,
                    1,
                    || panic!("stale sequence check"),
                    |_| ClipboardWriteOutcome::Written(Some(2))
                ),
                None
            );
        });
        assert_eq!(*writes.lock().unwrap(), ["B"]);
    }
}
