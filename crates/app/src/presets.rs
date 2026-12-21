use crate::{
    save_queue::{SaveDone, SaveQueue},
    session::{NoticeLevel, UiNotice},
    startup_messages::state_recovery_notice,
};
use exile_core::{
    cheatsheets::{RewardRank, RewardRanks},
    map_info::{MapModOverrides, ModDanger},
    state::{
        BetrayalPresets, Loaded, MapModPresets, PresetBook, PresetError, betrayal_presets_path,
        load_or_default, map_mod_presets_path, to_json_bytes,
    },
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetChip {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetSaveFollowUp {
    None,
    ReportFailure,
    FlushPending,
}

struct PresetFile<T> {
    path: PathBuf,
    book: PresetBook<T>,
    writable: bool,
    dirty: bool,
    revision: u64,
    retry_at: Option<Instant>,
    pending_generation: Option<u64>,
    last_error: Option<String>,
}

impl<T> PresetFile<T> {
    fn new(path: PathBuf, book: PresetBook<T>, writable: bool) -> Self {
        Self {
            path,
            book,
            writable,
            dirty: false,
            revision: 0,
            retry_at: None,
            pending_generation: None,
            last_error: None,
        }
    }

    fn loaded(path: PathBuf, loaded: Loaded<PresetBook<T>>, notices: &mut Vec<UiNotice>) -> Self {
        for notice in loaded.notices {
            notices.push(state_recovery_notice(
                format!("preset-load-{}", path.display()),
                &notice,
            ));
        }
        Self::new(path, loaded.value, loaded.writable)
    }

    fn chips(&self) -> Vec<PresetChip> {
        self.book
            .presets()
            .iter()
            .map(|p| PresetChip {
                id: p.id.clone(),
                name: p.name.clone(),
                active: p.id == self.book.active_id(),
            })
            .collect()
    }

    fn edit(
        &mut self,
        op: impl FnOnce(&mut PresetBook<T>) -> Result<bool, PresetError>,
    ) -> Result<bool, UiNotice> {
        let error = |text: String| UiNotice::new("preset-edit", text, NoticeLevel::Error);
        if !self.writable {
            return Err(error("읽기 전용 프리셋은 변경할 수 없습니다".into()));
        }
        let before = self.book.active_id().to_owned();
        let changed = op(&mut self.book).map_err(|e| error(e.to_string()))?;
        if changed {
            self.dirty = true;
            if before != self.book.active_id() {
                self.revision += 1;
            }
        }
        Ok(changed)
    }

    fn has_due_retry(&self, now: Instant) -> bool {
        self.dirty && self.pending_generation.is_none() && self.retry_at.is_some_and(|at| now >= at)
    }

    fn enqueue_dirty(
        &mut self,
        queue: &SaveQueue,
        now: Instant,
        serialize: impl FnOnce(&PresetBook<T>) -> Vec<u8>,
    ) {
        if self.dirty
            && self.pending_generation.is_none()
            && self.retry_at.is_none_or(|at| now >= at)
        {
            self.enqueue(queue, serialize);
        }
    }

    fn enqueue(
        &mut self,
        queue: &SaveQueue,
        serialize: impl FnOnce(&PresetBook<T>) -> Vec<u8>,
    ) -> Option<(PathBuf, u64)> {
        if !self.writable || !(self.dirty || self.pending_generation.is_some()) {
            return None;
        }
        let generation = queue.request(self.path.clone(), serialize(&self.book));
        self.pending_generation = Some(generation);
        self.dirty = false;
        Some((self.path.clone(), generation))
    }

    fn finish(&mut self, done: &SaveDone, now: Instant) -> PresetSaveFollowUp {
        if self.pending_generation != Some(done.generation) {
            return PresetSaveFollowUp::None;
        }
        self.pending_generation = None;
        if let Err(error) = &done.result {
            self.dirty = true;
            self.retry_at = Some(now + Duration::from_secs(3));
            self.last_error = Some(error.clone());
            return PresetSaveFollowUp::ReportFailure;
        }
        self.retry_at = None;
        self.last_error = None;
        if self.dirty {
            PresetSaveFollowUp::FlushPending
        } else {
            PresetSaveFollowUp::None
        }
    }
}

pub struct PresetModel {
    map_mods: PresetFile<MapModOverrides>,
    betrayal: PresetFile<Option<RewardRanks>>,
}

impl Default for PresetModel {
    fn default() -> Self {
        let dir = Path::new("");
        Self {
            map_mods: PresetFile::new(map_mod_presets_path(dir), PresetBook::default(), true),
            betrayal: PresetFile::new(betrayal_presets_path(dir), PresetBook::default(), true),
        }
    }
}

type SaveTicket = Option<(PathBuf, u64)>;
impl PresetModel {
    pub fn load(state_dir: &Path) -> (Self, Vec<UiNotice>) {
        let mut notices = Vec::new();
        let map = map_mod_presets_path(state_dir);
        let ranks = betrayal_presets_path(state_dir);
        let map_mods = PresetFile::loaded(map.clone(), load_or_default(&map), &mut notices);
        let betrayal = PresetFile::loaded(ranks.clone(), load_or_default(&ranks), &mut notices);
        (Self { map_mods, betrayal }, notices)
    }

    pub fn map_mod_revision(&self) -> u64 {
        self.map_mods.revision
    }

    pub fn betrayal_revision(&self) -> u64 {
        self.betrayal.revision
    }

    pub fn has_due_retry(&self, now: Instant) -> bool {
        self.map_mods.has_due_retry(now) || self.betrayal.has_due_retry(now)
    }

    pub fn enqueue_dirty(&mut self, queue: &SaveQueue, now: Instant) {
        self.map_mods.enqueue_dirty(queue, now, to_json_bytes);
        self.betrayal.enqueue_dirty(queue, now, to_json_bytes);
    }

    pub fn enqueue_shutdown(&mut self, queue: &SaveQueue) -> (SaveTicket, SaveTicket) {
        (
            self.map_mods.enqueue(queue, to_json_bytes),
            self.betrayal.enqueue(queue, to_json_bytes),
        )
    }

    pub fn handles_path(&self, path: &Path) -> bool {
        self.map_mods.path == path || self.betrayal.path == path
    }

    pub fn finish_save(&mut self, done: &SaveDone, now: Instant) -> PresetSaveFollowUp {
        if done.path == self.map_mods.path {
            self.map_mods.finish(done, now)
        } else if done.path == self.betrayal.path {
            self.betrayal.finish(done, now)
        } else {
            PresetSaveFollowUp::None
        }
    }

    pub(crate) fn finish_and_notify(
        &mut self,
        done: &SaveDone,
        now: Instant,
        cx: &mut gpui::Context<Self>,
    ) -> PresetSaveFollowUp {
        let result = self.finish_save(done, now);
        cx.notify();
        result
    }

    pub fn active_map_mod_overrides(&self) -> &MapModOverrides {
        &self.map_mods.book.active().data
    }

    pub fn active_betrayal_ranks(&self) -> Option<&RewardRanks> {
        self.betrayal.book.active().data.as_ref()
    }

    pub fn set_active_map_mod_danger(
        &mut self,
        id: &str,
        danger: Option<ModDanger>,
    ) -> Result<bool, UiNotice> {
        self.map_mods
            .edit(|book| book.set_active_danger(id, danger))
    }

    pub(crate) fn reset_map_mod_danger_if_current(
        &mut self,
        id: &str,
        revision: u64,
    ) -> Result<bool, UiNotice> {
        if revision != self.map_mod_revision() {
            return Ok(false);
        }
        self.set_active_map_mod_danger(id, None)
    }

    pub(crate) fn reset_betrayal_if_current(
        &mut self,
        revision: u64,
        key: Option<String>,
    ) -> Result<bool, UiNotice> {
        if revision != self.betrayal_revision() {
            return Ok(false);
        }
        match key {
            Some(key) => self.set_active_betrayal_rank(key, None),
            None => {
                let active = self.betrayal_book().active_id().to_owned();
                self.reset_betrayal_preset(&active)
            }
        }
    }

    pub fn set_active_betrayal_rank(
        &mut self,
        key: String,
        rank: Option<RewardRank>,
    ) -> Result<bool, UiNotice> {
        self.betrayal
            .edit(|book| Ok(book.set_active_rank(key, rank)))
    }

    pub fn reset_map_mod_preset(&mut self, id: &str) -> Result<bool, UiNotice> {
        self.map_mods.edit(|book| book.reset(id))
    }

    pub fn can_reset_map_mod_preset(&self, id: &str) -> bool {
        self.map_mods.book.can_reset(id)
    }

    pub fn reset_betrayal_preset(&mut self, id: &str) -> Result<bool, UiNotice> {
        self.betrayal.edit(|book| book.reset(id))
    }

    pub fn can_reset_betrayal_preset(&self, id: &str) -> bool {
        self.betrayal.book.can_reset(id)
    }

    pub fn map_mod_book(&self) -> &MapModPresets {
        &self.map_mods.book
    }

    pub fn map_mod_chips(&self) -> Vec<PresetChip> {
        self.map_mods.chips()
    }

    pub fn map_mod_writable(&self) -> bool {
        self.map_mods.writable
    }

    pub fn map_mod_error(&self) -> Option<&str> {
        self.map_mods.last_error.as_deref()
    }

    pub fn select_map_mod_preset(&mut self, id: &str) -> Result<bool, UiNotice> {
        self.map_mods.edit(|book| book.select(id))
    }

    pub fn add_map_mod_preset(&mut self, name: &str) -> Result<bool, UiNotice> {
        self.map_mods
            .edit(|book| book.add(name, Default::default()).map(|_| true))
    }

    pub fn duplicate_map_mod_preset(
        &mut self,
        source_id: &str,
        name: &str,
    ) -> Result<bool, UiNotice> {
        self.map_mods
            .edit(|book| book.duplicate(source_id, name).map(|_| true))
    }

    pub fn delete_map_mod_preset(&mut self, id: &str) -> Result<bool, UiNotice> {
        self.map_mods.edit(|book| book.delete(id).map(|()| true))
    }

    pub fn rename_map_mod_preset(&mut self, id: &str, name: &str) -> Result<bool, UiNotice> {
        self.map_mods.edit(|book| book.rename(id, name))
    }

    pub fn betrayal_book(&self) -> &BetrayalPresets {
        &self.betrayal.book
    }

    pub fn betrayal_chips(&self) -> Vec<PresetChip> {
        self.betrayal.chips()
    }

    pub fn betrayal_writable(&self) -> bool {
        self.betrayal.writable
    }

    pub fn betrayal_error(&self) -> Option<&str> {
        self.betrayal.last_error.as_deref()
    }

    pub fn select_betrayal_preset(&mut self, id: &str) -> Result<bool, UiNotice> {
        self.betrayal.edit(|book| book.select(id))
    }

    pub fn add_betrayal_preset(&mut self, name: &str) -> Result<bool, UiNotice> {
        self.betrayal
            .edit(|book| book.add(name, Default::default()).map(|_| true))
    }

    pub fn duplicate_betrayal_preset(
        &mut self,
        source_id: &str,
        name: &str,
    ) -> Result<bool, UiNotice> {
        self.betrayal
            .edit(|book| book.duplicate(source_id, name).map(|_| true))
    }

    pub fn delete_betrayal_preset(&mut self, id: &str) -> Result<bool, UiNotice> {
        self.betrayal.edit(|book| book.delete(id).map(|()| true))
    }

    pub fn rename_betrayal_preset(&mut self, id: &str, name: &str) -> Result<bool, UiNotice> {
        self.betrayal.edit(|book| book.rename(id, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::state::DEFAULT_PRESET_ID;

    #[test]
    fn betrayal_resets_ignore_old_clicks_and_keep_default_ranks() {
        let mut model = PresetModel::default();
        let key = "Gravicius/transportation";
        let first = model.betrayal_revision();
        model.add_betrayal_preset("other").unwrap();
        let other = model.betrayal_book().active_id().to_owned();
        assert_eq!(
            model.reset_betrayal_if_current(first, Some(key.into())),
            Ok(false)
        );
        assert!(model.active_betrayal_ranks().is_none());
        model
            .set_active_betrayal_rank(key.into(), Some(RewardRank::Third))
            .unwrap();
        assert_eq!(model.reset_betrayal_if_current(first, None), Ok(false));
        assert_eq!(
            model.active_betrayal_ranks().unwrap()[key],
            RewardRank::Third
        );

        model.select_betrayal_preset(DEFAULT_PRESET_ID).unwrap();
        let current = model.betrayal_revision();
        model
            .set_active_betrayal_rank(key.into(), Some(RewardRank::Second))
            .unwrap();
        for target in [Some(key.into()), None] {
            assert_eq!(model.reset_betrayal_if_current(first, target), Ok(false));
            assert_eq!(
                model.active_betrayal_ranks().unwrap()[key],
                RewardRank::Second
            );
        }
        assert_eq!(
            model.reset_betrayal_if_current(current, Some(key.into())),
            Ok(true)
        );
        assert!(!model.active_betrayal_ranks().unwrap().contains_key(key));
        assert_eq!(model.reset_betrayal_if_current(current, None), Ok(true));
        assert!(model.active_betrayal_ranks().is_none());
        model.select_betrayal_preset(&other).unwrap();
        assert_eq!(
            model.active_betrayal_ranks().unwrap()[key],
            RewardRank::Third
        );
    }

    #[test]
    fn betrayal_round_trip_invalidates_digits_but_keeps_the_duplicate_source() {
        let mut model = PresetModel::default();
        let source = model.betrayal_book().active_id().to_owned();
        let revision = model.betrayal_revision();
        model
            .set_active_betrayal_rank("cell".into(), Some(RewardRank::First))
            .unwrap();
        assert_eq!(model.betrayal_revision(), revision);
        model.add_betrayal_preset("other").unwrap();
        let other = model.betrayal_book().active_id().to_owned();
        model.select_betrayal_preset(&source).unwrap();
        assert!(model.betrayal_revision() > revision);
        model.select_betrayal_preset(&other).unwrap();
        model.duplicate_betrayal_preset(&source, "copy").unwrap();
        assert_eq!(model.betrayal_book().active_id(), other);
        let copy = model.betrayal_book().presets().last().unwrap().id.clone();
        model.select_betrayal_preset(&copy).unwrap();
        assert_eq!(
            model.active_betrayal_ranks().unwrap()["cell"],
            RewardRank::First
        );
    }

    #[test]
    fn map_reset_ignores_old_clicks_after_a_switch_and_return() {
        let mut model = PresetModel::default();
        let id = "reflect_phys";
        let first = model.map_mod_revision();
        model.add_map_mod_preset("other").unwrap();
        let other = model.map_mod_book().active_id().to_owned();
        model
            .set_active_map_mod_danger(id, Some(ModDanger::Safe))
            .unwrap();
        assert_eq!(model.reset_map_mod_danger_if_current(id, first), Ok(false));
        assert_eq!(model.active_map_mod_overrides()[id], ModDanger::Safe);

        model.select_map_mod_preset(DEFAULT_PRESET_ID).unwrap();
        let current = model.map_mod_revision();
        model
            .set_active_map_mod_danger(id, Some(ModDanger::Warn))
            .unwrap();
        assert_eq!(model.reset_map_mod_danger_if_current(id, first), Ok(false));
        assert_eq!(model.active_map_mod_overrides()[id], ModDanger::Warn);
        assert_eq!(model.reset_map_mod_danger_if_current(id, current), Ok(true));
        assert!(!model.active_map_mod_overrides().contains_key(id));
        model.select_map_mod_preset(&other).unwrap();
        assert_eq!(model.active_map_mod_overrides()[id], ModDanger::Safe);
    }

    #[test]
    fn inactive_preset_duplicate_and_reset_keep_the_active_preset() {
        let mut model = PresetModel::default();
        model.add_map_mod_preset("other").unwrap();
        let other = model.map_mod_book().active_id().to_owned();
        model
            .set_active_map_mod_danger("reflect_phys", Some(ModDanger::Safe))
            .unwrap();
        model.select_map_mod_preset(DEFAULT_PRESET_ID).unwrap();
        assert!(model.can_reset_map_mod_preset(&other));
        assert!(!model.can_reset_map_mod_preset(DEFAULT_PRESET_ID));
        model.duplicate_map_mod_preset(&other, "copy").unwrap();
        assert_eq!(model.map_mod_book().active_id(), DEFAULT_PRESET_ID);
        assert_eq!(model.reset_map_mod_preset(&other), Ok(true));
        assert!(!model.can_reset_map_mod_preset(&other));
        assert_eq!(model.map_mod_book().active_id(), DEFAULT_PRESET_ID);
        model
            .duplicate_map_mod_preset(DEFAULT_PRESET_ID, "mine")
            .unwrap();
        assert_ne!(model.map_mod_book().active_id(), DEFAULT_PRESET_ID);

        model
            .set_active_betrayal_rank("cell".into(), Some(RewardRank::First))
            .unwrap();
        assert!(model.can_reset_betrayal_preset(DEFAULT_PRESET_ID));
        assert_eq!(model.reset_betrayal_preset(DEFAULT_PRESET_ID), Ok(true));
        assert!(!model.can_reset_betrayal_preset(DEFAULT_PRESET_ID));
    }

    #[test]
    fn failed_preset_waits_three_seconds_then_saves_latest_edit() {
        let dir = tempfile::tempdir().unwrap();
        let (mut model, _) = PresetModel::load(dir.path());
        let path = model.map_mods.path.clone();
        std::fs::create_dir(&path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        let now = Instant::now();
        model.add_map_mod_preset("first").unwrap();
        model.enqueue_dirty(&queue, now);
        let failed = rx.recv_blocking().unwrap();
        model.add_map_mod_preset("second").unwrap();
        model.enqueue_dirty(&queue, now);
        assert_eq!(
            model.finish_save(&failed, now),
            PresetSaveFollowUp::ReportFailure
        );
        std::fs::remove_dir(&path).unwrap();
        model.enqueue_dirty(&queue, now);
        assert!(model.map_mods.pending_generation.is_none());
        assert!(model.map_mods.dirty);
        assert!(model.map_mod_error().is_some());
        let due = now + Duration::from_secs(3);
        assert_eq!(model.map_mods.retry_at, Some(due));
        model.add_map_mod_preset("latest").unwrap();
        let early = due - Duration::from_millis(1);
        assert!(!model.has_due_retry(early));
        model.enqueue_dirty(&queue, early);
        assert!(model.map_mods.pending_generation.is_none());
        assert!(model.has_due_retry(due));
        model.enqueue_dirty(&queue, due);
        assert!(!model.has_due_retry(due));
        assert!(model.map_mod_error().is_some());
        assert!(model.map_mods.pending_generation.is_some());
        let saved = rx.recv_blocking().unwrap();
        assert_eq!(saved.result, Ok(()));
        assert_eq!(model.finish_save(&saved, due), PresetSaveFollowUp::None);
        assert!(!model.map_mods.dirty);
        assert_eq!(model.map_mods.retry_at, None);
        assert_eq!(model.map_mod_error(), None);
        queue.shutdown();
        assert_eq!(
            PresetModel::load(dir.path()).0.map_mod_book(),
            model.map_mod_book()
        );
    }

    #[test]
    fn shutdown_requeues_pending_and_failed_books_and_ignores_stale_completion() {
        let dir = tempfile::tempdir().unwrap();
        let (mut model, _) = PresetModel::load(dir.path());
        let (tx, _rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        let now = Instant::now();
        model.add_map_mod_preset("map").unwrap();
        model.add_betrayal_preset("rank").unwrap();
        model.enqueue_dirty(&queue, now);
        let mut done = SaveDone {
            path: model.map_mods.path.clone(),
            generation: model.map_mods.pending_generation.unwrap(),
            result: Err("failed".into()),
        };
        assert_eq!(
            model.finish_save(&done, now),
            PresetSaveFollowUp::ReportFailure
        );
        assert!(model.map_mods.dirty);
        assert_eq!(model.map_mods.pending_generation, None);
        assert_eq!(model.map_mod_error(), Some("failed"));
        let old = model.betrayal.pending_generation.unwrap();
        let (map, ranks) = model.enqueue_shutdown(&queue);
        assert_ne!(ranks.unwrap().1, old);
        done.result = Ok(());
        assert_eq!(model.finish_save(&done, now), PresetSaveFollowUp::None);
        assert_eq!(
            model.map_mods.pending_generation,
            Some(map.as_ref().unwrap().1)
        );
        assert_eq!(model.map_mod_error(), Some("failed"));
        done.generation = map.unwrap().1;
        model.add_map_mod_preset("next").unwrap();
        assert_eq!(
            model.finish_save(&done, now),
            PresetSaveFollowUp::FlushPending
        );
        assert_eq!(model.map_mod_error(), None);
        model.enqueue_dirty(&queue, now);
        queue.shutdown();
        let (saved, notices) = PresetModel::load(dir.path());
        assert!(notices.is_empty());
        assert_eq!(saved.map_mod_book(), model.map_mod_book());
        assert_eq!(saved.betrayal_book(), model.betrayal_book());
    }

    #[test]
    fn future_book_blocks_only_its_own_edits() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            map_mod_presets_path(dir.path()),
            r#"{"format_version":999}"#,
        )
        .unwrap();
        let (mut model, notices) = PresetModel::load(dir.path());
        assert!(!notices.is_empty());
        assert!(model.add_map_mod_preset("map").is_err());
        assert!(!model.map_mods.dirty);
        assert!(model.add_betrayal_preset("rank").unwrap());
    }
}
