use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

use exile_core::{
    acquire::{self, BuildPlan},
    datapack::DataPack,
    game::Game,
    guide::{Guide, VisibleStep, validate_acquire_anchors, visible_steps},
    ids::{GemId, OfferId},
    pob::{self, Pob, PobError, notes::PobNotes},
    progress::{Progress, ProgressNotice},
    state::{
        Loaded, SlotState, initial_tree_selection, to_json_bytes, validate_skill_selection,
        validate_tree_selection,
    },
    timer::CampaignTimer,
};

use crate::copy::notice;
use crate::session::{NoticeLevel, UiNotice};

pub struct RuntimeSlot {
    pub state: SlotState,
    /// 가이드 없이 저장된 지역은 검색에 쓰되, 첫 진입은 아직 처리하지 않았다.
    pub(crate) follow_saved_area: bool,
    pub writable: bool,
    pub pob: Option<Pob>,
    pub(crate) notes: Option<Arc<PobNotes>>,
    pub build: Option<BuildPlan>,
    pub dirty: bool,
    pub(crate) save_retry: Option<SaveRetry>,
}

/// 접속할 때의 진도. 이름 없는 로그 줄이 바꾸는 값만 담는다.
pub(crate) struct LoginCopy {
    progress: Progress,
    acquired: Vec<GemId>,
    claimed_rewards: BTreeMap<GemId, OfferId>,
    area_hides_guide: bool,
    campaign_timer: CampaignTimer,
    permanent_bonuses: BTreeSet<String>,
}

impl LoginCopy {
    pub(crate) fn of(state: &SlotState) -> Self {
        let SlotState {
            format_version: _,
            character_name: _,
            guide_name: _,
            last_level: _,
            last_league: _,
            conditions: _,
            pob: _,
            skill_set_selection: _,
            gem_cut_only_eligible: _,
            tree_selection: _,
            gem_choices: _,
            acquired,
            claimed_rewards,
            permanent_bonuses,
            progress,
            area_hides_guide,
            tree_stage: _,
            campaign_timer,
        } = state;
        Self {
            progress: progress.clone(),
            area_hides_guide: *area_hides_guide,
            acquired: acquired.clone(),
            claimed_rewards: claimed_rewards.clone(),
            campaign_timer: campaign_timer.clone(),
            permanent_bonuses: permanent_bonuses.clone(),
        }
    }

    pub(crate) fn restore(self, state: &mut SlotState) {
        let Self {
            progress,
            area_hides_guide,
            acquired,
            claimed_rewards,
            campaign_timer,
            permanent_bonuses,
        } = self;
        state.progress = progress;
        state.area_hides_guide = area_hides_guide;
        state.acquired = acquired;
        state.claimed_rewards = claimed_rewards;
        state.campaign_timer = campaign_timer;
        state.permanent_bonuses = permanent_bonuses;
    }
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
    pub request: u64,
    pub is_new: bool,
}

pub struct ImportedPob {
    pub raw: String,
    pub pob: Pob,
    pub(crate) notes: Option<Arc<PobNotes>>,
}

impl ImportedPob {
    pub fn parse(raw: String, pack: &DataPack) -> Result<Self, PobError> {
        let xml = pob::decode::decode(&raw)?;
        Ok(Self {
            raw,
            pob: pob::xml::parse_xml(&xml, pack)?,
            notes: notes_from_xml(&xml),
        })
    }
}

fn notes_from_xml(xml: &[u8]) -> Option<Arc<PobNotes>> {
    pob::notes::parse_notes(&pob::notes::notes_text(xml)?).map(Arc::new)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportOrigin {
    Guide,
    Settings(u64),
}

pub(crate) struct ImportJob {
    pub token: ImportToken,
    pub origin: ImportOrigin,
    pub auto_select: bool,
    _task: gpui::Task<()>,
}

struct SlotCell {
    resident: Option<RuntimeSlot>,
    epoch: u64,
    next_request: u64,
    pending: Option<ImportJob>,
}

impl Default for SlotCell {
    fn default() -> Self {
        Self {
            resident: None,
            epoch: 1,
            next_request: 0,
            pending: None,
        }
    }
}

impl SlotCell {
    fn retire(&mut self) {
        self.resident = None;
        self.epoch = self.epoch.checked_add(1).expect("slot epoch overflow");
        self.pending = None;
    }
}

pub struct SlotBank {
    pub(crate) active: u8,
    cells: Box<[SlotCell; 9]>,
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
            active,
            cells: Box::default(),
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
            bank.install(slot, runtime);
        }
        if bank.residents().next().is_none() {
            let runtime = RuntimeSlot::restore(
                SlotState::default(),
                true,
                (None, None),
                pack,
                guide,
                guide_enabled,
                &mut bank.notices,
            )?;
            bank.install(1, runtime);
        }
        if bank.get(active).is_none() {
            bank.active = bank.first_slot();
        }
        Ok(bank)
    }

    /// 설정을 읽지 못하면 사용자 가이드 폴더도 몰라 다른 가이드에 진도를 맞춘다. 복원 직후 그렇게
    /// 옮겨진(`dirty`) 슬롯은 이번 실행에 저장하지 않아 설정을 고치면 원래 위치로 돌아온다.
    pub(crate) fn protect_relocated(&mut self) -> Option<UiNotice> {
        let mut slots = Vec::new();
        for (slot, cell) in (1..=9).zip(self.cells.iter_mut()) {
            if let Some(runtime) = cell.resident.as_mut().filter(|runtime| runtime.dirty) {
                runtime.writable = false;
                slots.push(slot.to_string());
            }
        }
        (!slots.is_empty()).then(|| {
            UiNotice::new(
                "settings-read-only-slots",
                format!(
                    "설정을 읽지 못해 {}번 슬롯은 이번 실행에서 읽기 전용입니다. 저장된 진도는 그대로입니다",
                    slots.join(", ")
                ),
                NoticeLevel::Error,
            )
        })
    }

    pub(crate) fn residents(&self) -> impl Iterator<Item = (u8, &RuntimeSlot)> {
        (1..=9)
            .zip(self.cells.iter())
            .filter_map(|(n, cell)| Some((n, cell.resident.as_ref()?)))
    }

    /// `name`을 추적하는 슬롯. 이름이 비면 없다.
    pub(crate) fn tracking(&self, name: &str) -> impl Iterator<Item = u8> {
        self.residents()
            .filter(move |(_, slot)| !name.is_empty() && slot.state.character_name == name)
            .map(|(number, _)| number)
    }

    fn first_slot(&self) -> u8 {
        self.residents().next().expect("nonempty bank").0
    }

    pub(crate) fn get(&self, slot: u8) -> Option<&RuntimeSlot> {
        self.cells
            .get(usize::from(slot.checked_sub(1)?))?
            .resident
            .as_ref()
    }

    pub(crate) fn install(&mut self, slot: u8, runtime: RuntimeSlot) {
        self.cells[usize::from(slot - 1)].resident = Some(runtime);
    }

    /// 저장 파일 없이 시작한 기본 슬롯은 아직 파일이 없다. 새 슬롯만 파일로 남으면 비정상 종료 뒤
    /// 기본 슬롯을 다시 열 수 없으므로 두 번째 슬롯이 생길 때 함께 저장한다.
    pub(crate) fn install_new(&mut self, slot: u8, runtime: RuntimeSlot) {
        if self.residents().count() == 1 {
            self.current_mut().dirty = true;
        }
        self.install(slot, runtime);
    }

    pub(crate) fn current(&self) -> &RuntimeSlot {
        self.get(self.active).expect("active slot exists")
    }

    pub(crate) fn current_mut(&mut self) -> &mut RuntimeSlot {
        self.slot_mut(self.active).expect("active slot exists")
    }

    pub(crate) fn slot_mut(&mut self, slot: u8) -> Result<&mut RuntimeSlot, UiNotice> {
        slot.checked_sub(1)
            .and_then(|i| self.cells.get_mut(usize::from(i)))
            .and_then(|cell| cell.resident.as_mut())
            .ok_or_else(|| UiNotice::new("slot-missing", notice::NO_SLOT, NoticeLevel::Error))
    }

    pub(crate) fn epoch(&self, slot: u8) -> Option<u64> {
        self.cells
            .get(usize::from(slot).checked_sub(1)?)
            .map(|life| life.epoch)
    }

    fn free_slot(&self) -> Result<u8, UiNotice> {
        (1..=9)
            .zip(self.cells.iter())
            .find_map(|(n, cell)| (cell.resident.is_none() && cell.pending.is_none()).then_some(n))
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
            (None, None),
            pack,
            guide,
            guide_enabled,
            &mut self.notices,
        )
        .map_err(|text| UiNotice::new("empty-guide", text, NoticeLevel::Error))?;
        runtime.dirty = true;
        self.install_new(slot, runtime);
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
            .get(source)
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
            gem_choices,
            acquired: _,
            claimed_rewards: _,
            permanent_bonuses: _,
            progress: _,
            area_hides_guide: _,
            tree_stage: _,
            campaign_timer: _,
            last_league: _,
        } = current.state.clone();
        let pob = (current.pob.clone(), current.notes.clone());
        let slot = self.free_slot()?;
        let state = SlotState {
            guide_name,
            conditions,
            pob: raw,
            skill_set_selection,
            gem_cut_only_eligible,
            tree_selection,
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
        self.install_new(slot, runtime);
        Ok(slot)
    }

    pub(crate) fn begin_import(
        &mut self,
        target: ImportTarget,
        origin: ImportOrigin,
        spawn: impl FnOnce(ImportToken) -> gpui::Task<()>,
    ) -> Result<ImportToken, UiNotice> {
        let is_new = target == ImportTarget::New;
        let slot = if is_new {
            self.free_slot()?
        } else {
            if !self.current().writable {
                return Err(read_only());
            }
            self.active
        };
        let life = &mut self.cells[usize::from(slot - 1)];
        life.next_request = life
            .next_request
            .checked_add(1)
            .expect("import request overflow");
        let token = ImportToken {
            slot,
            request: life.next_request,
            is_new,
        };
        life.pending = Some(ImportJob {
            token,
            origin,
            auto_select: is_new && origin == ImportOrigin::Guide,
            _task: spawn(token),
        });
        Ok(token)
    }

    pub(crate) fn jobs(&self) -> impl Iterator<Item = &ImportJob> {
        self.cells.iter().filter_map(|cell| cell.pending.as_ref())
    }

    pub(crate) fn take_import(&mut self, token: ImportToken) -> Option<ImportJob> {
        self.cells
            .get_mut(usize::from(token.slot.checked_sub(1)?))?
            .pending
            .take_if(|job| job.token == token)
    }

    pub(crate) fn invalidate_import(&mut self, slot: u8) {
        self.cells[usize::from(slot - 1)].pending = None;
    }

    pub(crate) fn revoke_auto_select(&mut self) {
        for job in self
            .cells
            .iter_mut()
            .filter_map(|cell| cell.pending.as_mut())
        {
            job.auto_select = false;
        }
    }

    pub(crate) fn cancel_origin(&mut self, origin: ImportOrigin) {
        for cell in self.cells.iter_mut() {
            cell.pending.take_if(|job| job.origin == origin);
        }
    }

    pub(crate) fn cancel_imports(&mut self) {
        for cell in self.cells.iter_mut() {
            cell.pending = None;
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
            .get(slot)
            .ok_or_else(|| UiNotice::new("slot-missing", notice::NO_SLOT, NoticeLevel::Error))?;
        if !runtime.writable {
            return Err(read_only());
        }
        let replacement = if self.residents().count() == 1 {
            Some(
                RuntimeSlot::restore(
                    SlotState::default(),
                    true,
                    (None, None),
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
        let life = &mut self.cells[usize::from(slot - 1)];
        life.retire();
        self.removals.push(SlotRemoval {
            slot,
            epoch: life.epoch,
        });
        if let Some(mut replacement) = replacement {
            if slot != 1 {
                self.cells[0].retire();
            }
            replacement.dirty = true;
            self.install(1, replacement);
            self.active = 1;
        } else if self.active == slot {
            self.active = self.first_slot();
        }
        Ok(())
    }

    pub(crate) fn take_removals(&mut self) -> Vec<SlotRemoval> {
        std::mem::take(&mut self.removals)
    }

    pub(crate) fn snapshots(&mut self, final_save: bool, now: Instant) -> Vec<SlotSnapshot> {
        let mut saves = Vec::new();
        for (slot, cell) in (1..=9).zip(self.cells.iter_mut()) {
            let Some(runtime) = &mut cell.resident else {
                continue;
            };
            let due = if final_save {
                // 활성 슬롯에는 아직 저장할 때가 안 된 캠페인 시간이 있을 수 있다.
                // 그 밖의 바뀌지 않은 슬롯은 밖에서 되살린 파일을 덮지 않게 둔다.
                runtime.dirty || slot == self.active
            } else {
                runtime.dirty && runtime.save_retry.is_none_or(|retry| retry.is_due(now))
            };
            if runtime.writable && due {
                saves.push(SlotSnapshot {
                    slot,
                    epoch: cell.epoch,
                    bytes: to_json_bytes(runtime.saved_state().as_ref()),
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
    /// 첫 진입 전에 종료해도 시작 위치를 이미 따라간 진도로 저장하지 않는다.
    pub(crate) fn saved_state(&self) -> Cow<'_, SlotState> {
        if self.follow_saved_area && self.state.progress.last_area.is_some() {
            let mut saved = self.state.clone();
            saved.progress = Progress {
                last_area: saved.progress.last_area,
                ..Default::default()
            };
            Cow::Owned(saved)
        } else {
            Cow::Borrowed(&self.state)
        }
    }

    pub(crate) fn restore(
        mut state: SlotState,
        writable: bool,
        (pob, notes): (Option<Pob>, Option<Arc<PobNotes>>),
        pack: &DataPack,
        guide: &Guide,
        guide_enabled: bool,
        notices: &mut Vec<UiNotice>,
    ) -> Result<Self, String> {
        acquire::restore_gem_keys(&mut state, pack);
        if let Some(pob) = &pob {
            if state.tree_selection.is_empty() {
                // 저장된 선택이 없으면 가져올 때처럼 모든 트리를 고른다.
                state.tree_selection = initial_tree_selection(pob);
            }
            if let Err(error) = validate_tree_selection(&state.tree_selection, pob) {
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
            && (!state.progress.has_position()
                || !Self::has_acquired_guide_offer(&state, guide, build.as_ref()))
        {
            return Err(notice::NO_VISIBLE_STEP.into());
        }
        state.progress.last_manual_at = None;
        let mut follow_saved_area = false;
        // 꺼진 가이드도 읽혀 있으면 슬롯 선택 알림·PoB 메모가 표시 위치를 쓰므로 그 가이드에 맞춘다.
        let dirty = (!no_guide || !view.is_empty())
            && Self::relocate_progress(&mut state.progress, &mut follow_saved_area, &view, notices);
        Ok(Self {
            state,
            follow_saved_area,
            writable,
            pob,
            notes,
            build,
            dirty,
            save_retry: None,
        })
    }

    pub(crate) fn relocate_progress(
        progress: &mut Progress,
        follow_saved_area: &mut bool,
        view: &[VisibleStep<'_>],
        notices: &mut Vec<UiNotice>,
    ) -> bool {
        if view.is_empty() {
            notices.push(UiNotice::empty_acquisition_view());
            return false;
        }
        if !progress.has_position() {
            *follow_saved_area = progress.last_area.is_some();
            *progress = Progress {
                last_area: progress.last_area.take(),
                ..Progress::start(view)
            };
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
            .filter_map(|candidate| candidate.anchor.as_ref())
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

fn saved_pob(
    slot: &SlotState,
    pack: &DataPack,
    notices: &mut Vec<UiNotice>,
) -> (Option<Pob>, Option<Arc<PobNotes>>) {
    let Some(raw) = &slot.pob else {
        return (None, None);
    };
    // 스킬 세트를 복원하지 못하는 옛 빌드도 노트는 읽을 수 있다.
    let xml = pob::decode::decode(&raw.raw);
    let notes = xml.as_deref().ok().and_then(notes_from_xml);
    let pob = xml
        .and_then(|xml| pob::xml::parse_xml(&xml, pack))
        .inspect_err(|error| {
            notices.push(UiNotice::new(
                "pob-parse",
                error.to_string(),
                NoticeLevel::Error,
            ));
        });
    (pob.ok(), notes)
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
