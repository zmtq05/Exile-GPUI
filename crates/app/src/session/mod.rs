use std::{sync::Arc, time::Duration};

use exile_core::{
    acquire::BuildPlan,
    datapack::DataPack,
    game::Game,
    guide::{Guide, visible_steps},
    ids::AreaId,
    pob::{Pob, PobError},
    settings::Settings,
    state::{PobRaw, SlotState, initial_skill_selection, initial_tree_selection},
    timer::{CampaignClock, CampaignCsv},
};
use exile_platform::log_reader::LogStatus;

use crate::slots::{
    ImportTarget, ImportToken, ImportedPob, RuntimeSlot, SlotBank, SlotRemoval, SlotSnapshot,
};

mod campaign;
mod edits;
mod guide;

#[cfg(test)]
mod tests;

pub use guide::{DisplayedLine, DisplayedStep};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchState {
    Unknown,
    /// 같은 리그(핫픽스 차이 포함).
    Same,
    DifferentMinor {
        pack: String,
        log: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAction {
    ResetCopy { act: u8 },
    KeepCopy { act: u8 },
}

impl NoticeAction {
    pub(crate) fn act(self) -> u8 {
        let (Self::ResetCopy { act } | Self::KeepCopy { act }) = self;
        act
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ResetCopy { .. } => "기본으로",
            Self::KeepCopy { .. } => "유지",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiNotice {
    pub key: String,
    pub text: String,
    pub level: NoticeLevel,
    pub actions: Vec<NoticeAction>,
}

impl UiNotice {
    pub fn new(key: impl Into<String>, text: impl Into<String>, level: NoticeLevel) -> Self {
        Self {
            key: key.into(),
            text: text.into(),
            level,
            actions: Vec::new(),
        }
    }

    pub(crate) fn empty_acquisition_view() -> Self {
        Self::new(
            "acquire-update",
            "현재 조건에 보이는 가이드 단계가 없습니다",
            NoticeLevel::Error,
        )
    }
}

/// Labels are for display in the slot window only, never for notices or logs.
pub struct SlotSummary {
    pub number: u8,
    pub label: String,
    pub occupied: bool,
    pub writable: bool,
    pub guide_max_act: Option<u8>,
}

impl SlotSummary {
    pub fn can_delete(&self) -> bool {
        self.occupied && self.writable
    }
}

pub struct Session {
    pack: Arc<DataPack>,
    guide: Guide,
    bank: SlotBank,
    view_generation: u64,
    guide_page_generation: u64,
    area_generation: u64,
    lookahead: usize,
    omni_label: String,
    patch: PatchState,
    log_status: LogStatus,
    notices: Vec<UiNotice>,
    pob_copy_notice: Option<UiNotice>,
    last_observed_area: Option<AreaId>,
    campaign_timer_enabled: bool,
    campaign_clock: CampaignClock,
    campaign_since_save: Duration,
    campaign_runs: Vec<CampaignCsv>,
}

impl Session {
    pub fn new(
        pack: Arc<DataPack>,
        guide: Guide,
        mut bank: SlotBank,
        settings: &Settings,
    ) -> Result<Session, UiNotice> {
        let game = pack.meta.game;
        for runtime in bank.entries.values() {
            if !(game == Game::Poe2 && guide.files.is_empty())
                && visible_steps(&guide, &runtime.state.conditions, runtime.build.as_ref())
                    .is_empty()
                && !RuntimeSlot::has_acquired_guide_offer(
                    &runtime.state,
                    &guide,
                    runtime.build.as_ref(),
                )
            {
                return Err(UiNotice::new(
                    "empty-guide",
                    "현재 조건에 보이는 가이드 단계가 없습니다",
                    NoticeLevel::Error,
                ));
            }
        }
        let notices = std::mem::take(&mut bank.notices);
        let mut session = Session {
            pack,
            guide,
            bank,
            view_generation: 1,
            guide_page_generation: 0,
            area_generation: 0,
            lookahead: settings.progress.lookahead_steps as usize,
            omni_label: settings.hotkeys.omni.label(),
            patch: PatchState::Unknown,
            log_status: LogStatus::Healthy,
            notices,
            pob_copy_notice: None,
            last_observed_area: None,
            campaign_timer_enabled: settings.ui.campaign_timer,
            campaign_clock: CampaignClock::default(),
            campaign_since_save: Duration::ZERO,
            campaign_runs: Vec::new(),
        };
        session.refresh_guide_page_warning();
        Ok(session)
    }

    pub fn game(&self) -> Game {
        self.pack.meta.game
    }

    pub(crate) fn guide_missing(&self) -> bool {
        self.guide.files.is_empty()
    }

    pub(crate) fn guide_uses_optionals(&self) -> bool {
        self.guide.uses_optionals()
    }

    pub(crate) fn guide_acts(&self) -> impl Iterator<Item = u8> + '_ {
        self.guide.files.iter().map(|file| file.meta.act)
    }

    pub fn active_slot(&self) -> u8 {
        self.bank.active
    }

    pub(crate) fn occupied_slots(&self) -> usize {
        self.bank.entries.len()
    }

    pub fn slot_summaries(&self) -> Vec<SlotSummary> {
        self.summaries(false)
    }

    pub fn guide_slot_summaries(&self) -> Vec<SlotSummary> {
        self.summaries(true)
    }

    fn summaries(&self, guide: bool) -> Vec<SlotSummary> {
        let guide_missing = self.guide_missing();
        (1..=9)
            .map(|number| {
                let entry = self.bank.entries.get(&number);
                SlotSummary {
                    number,
                    label: entry.map_or_else(
                        || "—".into(),
                        |entry| {
                            let profession = entry.pob.as_ref().and_then(|pob| {
                                let names = &self.pack.names;
                                pob.ascendancy
                                    .as_ref()
                                    .and_then(|id| names.ascendancies.get(id))
                                    .map(|name| name.ko.as_str())
                                    .or_else(|| {
                                        names
                                            .characters
                                            .get(&pob.class)
                                            .map(|name| name.ko.as_str())
                                    })
                            });
                            if guide {
                                let profession = profession.unwrap_or("—");
                                if guide_missing {
                                    profession.to_owned()
                                } else {
                                    format!("{profession} · {}막", entry.progress.display.act)
                                }
                            } else {
                                let name = if entry.state.character_name.is_empty() {
                                    "새 슬롯"
                                } else {
                                    &entry.state.character_name
                                };
                                profession.map_or_else(
                                    || name.to_owned(),
                                    |job| format!("{name} / {job}"),
                                )
                            }
                        },
                    ),
                    occupied: entry.is_some(),
                    writable: entry.is_some_and(|entry| entry.writable),
                    guide_max_act: entry
                        .map(|entry| entry.progress.max.act)
                        .filter(|&act| !guide_missing && act > 0),
                }
            })
            .collect()
    }

    pub fn active_state(&self) -> &SlotState {
        &self.bank.current().state
    }

    pub fn active_pob(&self) -> Option<&Pob> {
        self.bank.current().pob.as_ref()
    }

    pub fn selected_raw_pob(&self) -> Option<&str> {
        self.active_state()
            .pob
            .as_ref()
            .map(|pob| pob.raw.as_str())
            .filter(|raw| !raw.is_empty())
    }

    pub(crate) fn pob_copy_notice(&self) -> Option<&UiNotice> {
        self.pob_copy_notice.as_ref()
    }

    pub(crate) fn set_pob_copy_notice(&mut self, notice: UiNotice) {
        self.pob_copy_notice = Some(notice);
    }

    pub(crate) fn clear_pob_copy_notice(&mut self) {
        self.pob_copy_notice = None;
    }

    pub fn active_plan(&self) -> Option<&BuildPlan> {
        self.build_plan()
    }

    pub(crate) fn pack(&self) -> &Arc<DataPack> {
        &self.pack
    }

    pub fn slot_state(&self, slot: u8) -> Option<&SlotState> {
        self.bank.entries.get(&slot).map(|runtime| &runtime.state)
    }

    /// Includes vacant numbers so deletion/recreation never reuses an epoch.
    pub fn slot_epoch(&self, slot: u8) -> Option<u64> {
        self.bank.epoch(slot)
    }

    pub fn view_generation(&self) -> u64 {
        self.view_generation
    }

    pub(crate) fn area_generation(&self) -> u64 {
        self.area_generation
    }

    pub(crate) fn guide_page_generation(&self) -> u64 {
        self.guide_page_generation
    }

    fn advance_view(&mut self) {
        self.view_generation = self
            .view_generation
            .checked_add(1)
            .expect("view generation overflow");
        self.guide_page_generation += 1;
        self.clear_pob_copy_notice();
    }

    pub fn select_slot(&mut self, slot: u8) -> Result<(), UiNotice> {
        if !self.bank.entries.contains_key(&slot) {
            return Err(UiNotice::new(
                "slot-missing",
                "슬롯이 없습니다",
                NoticeLevel::Error,
            ));
        }
        if self.bank.active != slot {
            self.stop_campaign_timer();
            self.bank.active = slot;
            self.refresh_guide_page_warning();
            self.advance_view();
        }
        Ok(())
    }

    pub fn begin_import(&mut self, target: ImportTarget) -> Result<ImportToken, UiNotice> {
        self.bank.begin_import(target)
    }

    pub(crate) fn import_is_current(&self, token: ImportToken) -> bool {
        self.bank.matches(token)
    }

    pub fn cancel_import(&mut self, token: ImportToken) {
        self.bank.cancel_import(token);
    }

    /// Call alongside dropping foreground import Tasks on disconnect/close.
    pub fn cancel_imports(&mut self) {
        self.bank.cancel_imports();
    }

    pub fn finish_import(
        &mut self,
        token: ImportToken,
        result: Result<ImportedPob, PobError>,
        stamp: &str,
    ) -> bool {
        self.try_finish_import(token, result, stamp)
            .unwrap_or_else(|notice| {
                self.notices.push(notice);
                false
            })
    }

    pub(crate) fn try_finish_import(
        &mut self,
        token: ImportToken,
        result: Result<ImportedPob, PobError>,
        stamp: &str,
    ) -> Result<bool, UiNotice> {
        if !self.bank.matches(token) {
            return Ok(false);
        }
        self.bank.cancel_import(token);
        let imported = result
            .map_err(|error| UiNotice::new("pob-import", error.to_string(), NoticeLevel::Error))?;
        let previous = self
            .bank
            .entries
            .get(&token.slot)
            .map(|runtime| &runtime.state);
        let mut state = SlotState::default();
        if let Some(previous) = previous {
            state.character_name.clone_from(&previous.character_name);
            state.conditions = previous.conditions;
            state.tree_stage = previous.tree_stage;
            state.campaign_timer.clone_from(&previous.campaign_timer);
        }
        if self.game() == Game::Poe1 {
            state.conditions.bandit = imported.pob.bandit;
        }
        state.skill_set_selection = initial_skill_selection(&imported.pob);
        state.tree_selection = initial_tree_selection(&imported.pob);
        state.pob = Some(PobRaw {
            raw: imported.raw,
            imported_at: stamp.into(),
        });
        let mut notices = Vec::new();
        let runtime = RuntimeSlot::restore(
            state,
            true,
            Some(imported.pob),
            &self.pack,
            &self.guide,
            &mut notices,
        );
        let mut runtime =
            runtime.map_err(|text| UiNotice::new("pob-import", text, NoticeLevel::Error))?;
        runtime.dirty = true;
        self.bank.entries.insert(token.slot, runtime);
        self.notices.extend(notices);
        if self.bank.active == token.slot {
            self.refresh_guide_page_warning();
            self.advance_view();
        }
        Ok(true)
    }

    pub fn delete_slot(&mut self, slot: u8) -> Result<(), UiNotice> {
        let deleting_active = slot == self.bank.active;
        self.bank.delete(slot, &self.pack, &self.guide)?;
        if deleting_active {
            self.campaign_clock.stop();
            self.campaign_since_save = Duration::ZERO;
            self.refresh_guide_page_warning();
        }
        self.advance_view();
        Ok(())
    }

    pub fn build_plan(&self) -> Option<&BuildPlan> {
        self.bank.current().build.as_ref()
    }

    pub fn take_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.notices)
    }

    pub fn take_slot_saves(&mut self) -> Vec<SlotSnapshot> {
        self.bank.snapshots(false)
    }

    pub fn final_slot_saves(&mut self) -> Vec<SlotSnapshot> {
        self.cancel_imports();
        self.bank.snapshots(true)
    }

    /// Drain before snapshots so a recreated number's write follows its delete.
    pub fn take_slot_removals(&mut self) -> Vec<SlotRemoval> {
        self.bank.take_removals()
    }
}
