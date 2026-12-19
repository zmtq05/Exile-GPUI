use std::{collections::BTreeMap, time::Instant};

use exile_core::{
    acquire::{self, BuildPlan},
    datapack::DataPack,
    game::Game,
    guide::{Guide, VisibleStep, validate_acquire_anchors, visible_steps},
    pob::{self, Pob},
    progress::{Progress, ProgressNotice},
    state::{
        Loaded, SlotProgress, SlotState, to_json_bytes, validate_skill_selection,
        validate_tree_selection,
    },
};

use crate::copy::notice;
use crate::session::{NoticeLevel, UiNotice};

pub struct RuntimeSlot {
    pub state: SlotState,
    pub writable: bool,
    pub pob: Option<Pob>,
    pub build: Option<BuildPlan>,
    pub progress: Progress,
    pub dirty: bool,
    pub(crate) save_retry: Option<SaveRetry>,
}

#[derive(Clone, Copy)]
pub(crate) enum SaveRetry {
    WaitingUntil(Instant),
    InFlight,
}

impl SaveRetry {
    pub(crate) fn is_due(self, now: Instant) -> bool {
        matches!(self, Self::WaitingUntil(deadline) if now >= deadline)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotSnapshot {
    pub slot: u8,
    pub epoch: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRemoval {
    pub slot: u8,
    pub epoch: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportTarget {
    Current,
    New,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportToken {
    pub slot: u8,
    pub epoch: u64,
    pub request: u64,
    pub is_new: bool,
}

pub struct ImportedPob {
    pub raw: String,
    pub pob: Pob,
}

#[derive(Clone, Copy)]
struct Lifetime {
    epoch: u64,
    next_request: u64,
    latest: Option<u64>,
    reserved: bool,
}

impl Default for Lifetime {
    fn default() -> Self {
        Self {
            epoch: 1,
            next_request: 0,
            latest: None,
            reserved: false,
        }
    }
}

impl Lifetime {
    fn retire(&mut self) {
        self.epoch = self.epoch.checked_add(1).expect("slot epoch overflow");
        self.latest = None;
        self.reserved = false;
    }
}

pub struct SlotBank {
    pub(crate) entries: BTreeMap<u8, RuntimeSlot>,
    pub(crate) active: u8,
    lifetimes: [Lifetime; 9],
    pub(crate) notices: Vec<UiNotice>,
    removals: Vec<SlotRemoval>,
}

impl SlotBank {
    pub fn new(
        loaded: BTreeMap<u8, Loaded<SlotState>>,
        active: u8,
        pack: &DataPack,
        guide: &Guide,
    ) -> Result<SlotBank, String> {
        Self::new_with_guide_enabled(loaded, active, pack, guide, true)
    }

    pub(crate) fn new_with_guide_enabled(
        loaded: BTreeMap<u8, Loaded<SlotState>>,
        active: u8,
        pack: &DataPack,
        guide: &Guide,
        guide_enabled: bool,
    ) -> Result<SlotBank, String> {
        let mut bank = Self {
            entries: BTreeMap::new(),
            active,
            lifetimes: [Lifetime::default(); 9],
            notices: Vec::new(),
            removals: Vec::new(),
        };
        for (slot, loaded) in loaded {
            if !(1..=9).contains(&slot) {
                return Err("슬롯 번호는 1~9여야 합니다".into());
            }
            bank.notices
                .extend(loaded.notices.into_iter().map(|notice| {
                    UiNotice::new(
                        notice.file.to_string_lossy(),
                        notice.message,
                        NoticeLevel::Error,
                    )
                }));
            let pob = saved_pob(&loaded.value, pack, &mut bank.notices);
            let runtime = RuntimeSlot::restore(
                loaded.value,
                loaded.writable,
                pob,
                pack,
                guide,
                guide_enabled,
                &mut bank.notices,
            )?;
            bank.entries.insert(slot, runtime);
        }
        if bank.entries.is_empty() {
            let runtime = RuntimeSlot::restore(
                SlotState::default(),
                true,
                None,
                pack,
                guide,
                guide_enabled,
                &mut bank.notices,
            )?;
            bank.entries.insert(1, runtime);
        }
        if !bank.entries.contains_key(&active) {
            bank.active = *bank.entries.first_key_value().expect("nonempty bank").0;
        }
        Ok(bank)
    }

    pub(crate) fn current(&self) -> &RuntimeSlot {
        &self.entries[&self.active]
    }

    pub(crate) fn current_mut(&mut self) -> &mut RuntimeSlot {
        self.entries
            .get_mut(&self.active)
            .expect("active slot exists")
    }

    pub(crate) fn slot_mut(&mut self, slot: u8) -> Result<&mut RuntimeSlot, UiNotice> {
        self.entries
            .get_mut(&slot)
            .ok_or_else(|| UiNotice::new("slot-missing", notice::NO_SLOT, NoticeLevel::Error))
    }

    pub(crate) fn epoch(&self, slot: u8) -> Option<u64> {
        self.lifetimes
            .get(usize::from(slot).checked_sub(1)?)
            .map(|life| life.epoch)
    }

    fn free_slot(&self) -> Result<u8, UiNotice> {
        (1..=9)
            .find(|slot| {
                !self.entries.contains_key(slot) && !self.lifetimes[usize::from(*slot - 1)].reserved
            })
            .ok_or_else(|| {
                UiNotice::new(
                    "slots-full",
                    "슬롯 9개가 모두 차 있습니다",
                    NoticeLevel::Error,
                )
            })
    }

    pub(crate) fn create(
        &mut self,
        pack: &DataPack,
        guide: &Guide,
        guide_enabled: bool,
    ) -> Result<u8, UiNotice> {
        let slot = self.free_slot()?;
        let mut runtime = RuntimeSlot::restore(
            SlotState::default(),
            true,
            None,
            pack,
            guide,
            guide_enabled,
            &mut self.notices,
        )
        .map_err(|text| UiNotice::new("empty-guide", text, NoticeLevel::Error))?;
        runtime.dirty = true;
        self.entries.insert(slot, runtime);
        Ok(slot)
    }

    /// Copies `source`'s build into a free slot with a fresh run: no character, no
    /// progress, no acquired gems. The build choices (PoB, selections, gem choices, conditions)
    /// and the guide name carry over.
    pub(crate) fn duplicate(
        &mut self,
        source: u8,
        pack: &DataPack,
        guide: &Guide,
        guide_enabled: bool,
    ) -> Result<u8, UiNotice> {
        let current = self
            .entries
            .get(&source)
            .ok_or_else(|| UiNotice::new("slot-missing", notice::NO_SLOT, NoticeLevel::Error))?;
        if !current.writable {
            return Err(read_only());
        }
        let SlotState {
            format_version: _,
            character_name: _,
            guide_name,
            last_level: _,
            conditions,
            pob: raw,
            skill_set_selection,
            gem_cut_only_eligible,
            tree_selection,
            tree_selection_origin,
            gem_choices,
            acquired: _,
            permanent_bonuses: _,
            progress: _,
            tree_stage: _,
            campaign_timer: _,
            last_league: _,
        } = current.state.clone();
        let pob = current.pob.clone();
        let slot = self.free_slot()?;
        let state = SlotState {
            guide_name,
            conditions,
            pob: raw,
            skill_set_selection,
            gem_cut_only_eligible,
            tree_selection,
            tree_selection_origin,
            gem_choices,
            ..SlotState::default()
        };
        let mut runtime = RuntimeSlot::restore(
            state,
            true,
            pob,
            pack,
            guide,
            guide_enabled,
            &mut self.notices,
        )
        .map_err(|text| UiNotice::new("empty-guide", text, NoticeLevel::Error))?;
        runtime.dirty = true;
        self.entries.insert(slot, runtime);
        Ok(slot)
    }

    pub(crate) fn begin_import(&mut self, target: ImportTarget) -> Result<ImportToken, UiNotice> {
        let is_new = target == ImportTarget::New;
        let slot = if is_new {
            self.free_slot()?
        } else {
            if !self.current().writable {
                return Err(read_only());
            }
            self.active
        };
        let life = &mut self.lifetimes[usize::from(slot - 1)];
        life.next_request = life
            .next_request
            .checked_add(1)
            .expect("import request overflow");
        life.latest = Some(life.next_request);
        life.reserved = is_new;
        Ok(ImportToken {
            slot,
            epoch: life.epoch,
            request: life.next_request,
            is_new,
        })
    }

    pub(crate) fn matches(&self, token: ImportToken) -> bool {
        let Some(index) = usize::from(token.slot).checked_sub(1) else {
            return false;
        };
        self.lifetimes.get(index).is_some_and(|life| {
            life.epoch == token.epoch
                && life.latest == Some(token.request)
                && life.reserved == token.is_new
        })
    }

    pub(crate) fn cancel_import(&mut self, token: ImportToken) {
        if self.matches(token) {
            self.invalidate_import(token.slot);
        }
    }

    pub(crate) fn invalidate_import(&mut self, slot: u8) {
        let life = &mut self.lifetimes[usize::from(slot - 1)];
        life.latest = None;
        life.reserved = false;
    }

    pub(crate) fn cancel_imports(&mut self) {
        for life in &mut self.lifetimes {
            life.latest = None;
            life.reserved = false;
        }
    }

    pub(crate) fn delete(
        &mut self,
        slot: u8,
        pack: &DataPack,
        guide: &Guide,
        guide_enabled: bool,
    ) -> Result<(), UiNotice> {
        let runtime = self
            .entries
            .get(&slot)
            .ok_or_else(|| UiNotice::new("slot-missing", notice::NO_SLOT, NoticeLevel::Error))?;
        if !runtime.writable {
            return Err(read_only());
        }
        let replacement = if self.entries.len() == 1 {
            Some(
                RuntimeSlot::restore(
                    SlotState::default(),
                    true,
                    None,
                    pack,
                    guide,
                    guide_enabled,
                    &mut self.notices,
                )
                .map_err(|text| UiNotice::new("empty-guide", text, NoticeLevel::Error))?,
            )
        } else {
            None
        };
        let life = &mut self.lifetimes[usize::from(slot - 1)];
        life.retire();
        self.removals.push(SlotRemoval {
            slot,
            epoch: life.epoch,
        });
        self.entries.remove(&slot);
        if let Some(mut replacement) = replacement {
            if slot != 1 {
                self.lifetimes[0].retire();
            }
            replacement.dirty = true;
            self.entries.insert(1, replacement);
            self.active = 1;
        } else if self.active == slot {
            self.active = *self.entries.first_key_value().expect("remaining slot").0;
        }
        Ok(())
    }

    pub(crate) fn take_removals(&mut self) -> Vec<SlotRemoval> {
        std::mem::take(&mut self.removals)
    }

    pub(crate) fn snapshots(&mut self, final_save: bool, now: Instant) -> Vec<SlotSnapshot> {
        let mut saves = Vec::new();
        for (&slot, runtime) in &mut self.entries {
            if runtime.writable
                && (final_save
                    || runtime.dirty && runtime.save_retry.is_none_or(|retry| retry.is_due(now)))
            {
                runtime.state.progress = runtime.progress_snapshot();
                saves.push(SlotSnapshot {
                    slot,
                    epoch: self.lifetimes[usize::from(slot - 1)].epoch,
                    bytes: to_json_bytes(&runtime.state),
                });
                runtime.dirty = false;
                if runtime.save_retry.is_some() {
                    runtime.save_retry = Some(SaveRetry::InFlight);
                }
            }
        }
        saves
    }
}

impl RuntimeSlot {
    pub(crate) fn progress_snapshot(&self) -> Option<SlotProgress> {
        self.progress.has_position().then(|| SlotProgress {
            max: self.progress.max.clone(),
            display: self.progress.display.clone(),
            last_area: self.progress.last_area.clone(),
        })
    }

    pub(crate) fn restore(
        mut state: SlotState,
        writable: bool,
        pob: Option<Pob>,
        pack: &DataPack,
        guide: &Guide,
        guide_enabled: bool,
        notices: &mut Vec<UiNotice>,
    ) -> Result<Self, String> {
        if let Some(pob) = &pob {
            if state.tree_selection_missing() {
                state.fill_missing_tree_selection(pob);
            } else if let Err(error) = validate_tree_selection(&state.tree_selection, pob) {
                notices.push(UiNotice::new(
                    "pob-tree-selection",
                    error,
                    NoticeLevel::Error,
                ));
            }
        }
        let build = build_plan(&state, pob.as_ref(), pack, guide, notices);
        let view = visible_steps(guide, &state.conditions, build.as_ref());
        let no_guide = !guide_enabled || (pack.meta.game == Game::Poe2 && guide.files.is_empty());
        if !no_guide
            && view.is_empty()
            && (state.progress.is_none()
                || !Self::has_acquired_guide_offer(&state, guide, build.as_ref()))
        {
            return Err(notice::NO_VISIBLE_STEP.into());
        }
        let mut progress = match &state.progress {
            Some(saved) => Progress {
                max: saved.max.clone(),
                display: saved.display.clone(),
                last_area: saved.last_area.clone(),
                last_manual_at: None,
            },
            None => Progress::start(&view),
        };
        // 꺼진 가이드도 읽혀 있으면 슬롯 선택 알림·PoB 메모가 표시 위치를 쓰므로 그 가이드에 맞춘다.
        let dirty = (!no_guide || !view.is_empty())
            && Self::relocate_progress(&mut progress, &view, notices);
        Ok(Self {
            state,
            writable,
            pob,
            build,
            progress,
            dirty,
            save_retry: None,
        })
    }

    pub(crate) fn relocate_progress(
        progress: &mut Progress,
        view: &[VisibleStep<'_>],
        notices: &mut Vec<UiNotice>,
    ) -> bool {
        if view.is_empty() {
            notices.push(UiNotice::empty_acquisition_view());
            return false;
        }
        let change = progress.relocate(view);
        if change.notice == Some(ProgressNotice::Relocated) {
            notices.push(UiNotice::new(
                "relocated",
                format!(
                    "가이드가 바뀌어 {}막 처음으로 옮겼습니다",
                    progress.display.act
                ),
                NoticeLevel::Info,
            ));
        }
        change.max_changed || change.display_changed
    }

    pub(crate) fn has_acquired_guide_offer(
        state: &SlotState,
        guide: &Guide,
        build: Option<&BuildPlan>,
    ) -> bool {
        let Some(plan) = build else { return false };
        plan.gems
            .values()
            .filter(|gem| gem.acquired && !gem.skipped)
            .flat_map(|gem| &gem.candidates)
            .filter_map(|candidate| {
                candidate
                    .offer
                    .as_ref()
                    .or_else(|| plan.vendor_offers_by_quest.get(&candidate.quest))
            })
            .any(|offer| {
                guide
                    .files
                    .iter()
                    .flat_map(|file| &file.sections)
                    .flat_map(|section| &section.pages)
                    .flat_map(|page| &page.steps)
                    .any(|step| {
                        step.reward_offers.contains(offer) && step.when.matches(&state.conditions)
                    })
            })
    }
}

pub(crate) fn read_only() -> UiNotice {
    UiNotice::new(
        "slot-read-only",
        "읽기 전용 슬롯은 변경하거나 삭제할 수 없습니다",
        NoticeLevel::Error,
    )
}

pub(crate) fn saved_pob(
    slot: &SlotState,
    pack: &DataPack,
    notices: &mut Vec<UiNotice>,
) -> Option<Pob> {
    let raw = slot.pob.as_ref()?;
    match pob::parse(&raw.raw, pack) {
        Ok(pob) => Some(pob),
        Err(error) => {
            notices.push(UiNotice::new(
                "pob-parse",
                error.to_string(),
                NoticeLevel::Error,
            ));
            None
        }
    }
}

pub(crate) fn build_plan(
    slot: &SlotState,
    pob: Option<&Pob>,
    pack: &DataPack,
    guide: &Guide,
    notices: &mut Vec<UiNotice>,
) -> Option<BuildPlan> {
    let pob = pob?;
    if let Err(error) = validate_skill_selection(&slot.skill_set_selection, pob) {
        notices.push(UiNotice::new("pob-selection", error, NoticeLevel::Error));
        return None;
    }
    if pack.meta.game != Game::Poe1 {
        return None;
    }
    let build = acquire::plan(slot, pob, pack);
    notices.extend(
        validate_acquire_anchors(guide, &build)
            .into_iter()
            .map(|message| UiNotice::new("acquire-anchor", message, NoticeLevel::Error)),
    );
    Some(build)
}
